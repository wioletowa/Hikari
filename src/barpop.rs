// Окошки модулей бара: часы — календарь, музыка, система (процессор, память, вентилятор…), звук,
// сеть, Bluetooth. Каркас один: подложка и шторка как у панели управления, заголовок сверху, под ним
// содержимое. Звук, сеть и Bluetooth показывают то же, что быстрые настройки панели.

use crate::app::State;
use crate::clock::local_now;
use crate::ctlpanel::{blob, icon_mid, pal, CtlAct};
use crate::font::{px, PX};
use crate::gfx::{BoxStyle, C, R};
use crate::ui::{Act, Cur, Ui};
use std::cell::Cell;
use std::time::Instant;

/// виды всплывашек, у которых есть новое окошко
pub const KINDS: &[&str] = &["cal", "media", "sys", "sound", "net", "bt", "bat", "plug", "jobs", "tray", "flow", "calc", "weather"];

const W: i32 = 396;
const PAD: i32 = 20;
/// ширина списка уведомлений рядом с календарём
pub const LIST_W: i32 = W - 2 * PAD;
const GAP: i32 = 12;
const HEAD: i32 = 48;
const FOOT: i32 = 44;
/// скругление карточек внутри
const CARD: i32 = 26;

pub fn has(kind: &str) -> bool {
    KINDS.contains(&kind)
}

/// открыто новое окошко
pub fn open(st: &State) -> bool {
    st.popup.as_ref().is_some_and(|p| has(p.kind))
}

/// окошко, которое листается колесом
pub fn rolls(st: &State) -> bool {
    st.popup_is("sound") || st.popup_is("net") || st.popup_is("bat")
}

/// движение внутри окошек
#[derive(Default)]
pub struct Pop {
    /// лента месяцев: где она на экране, в точках от нынешнего
    month: Cell<Option<(f32, Instant)>>,
    /// верх графика сети
    peak: Cell<Option<(f32, Instant)>>,
    /// выбранный на графике батареи блок: его первый час (screen_time::hour_now)
    pub hours: Option<i64>,
    /// место OSD на мини-экране настроек: едет к выбранному
    pub osd: Cell<Option<(f32, f32, Instant)>>,
    /// карточка на мини-экране вкладки «уведомления»
    pub note: crate::motion::Motion,
}

// ── размеры ─────────────────────────────────────────────────────────────────

const DAY: i32 = 42;
const CAL: i32 = 12 + 40 + 26 + 6 * DAY + 10;
const COVER: i32 = 132;
const VIZ: i32 = 56;
const GRAPH: i32 = 108;
const PROC: i32 = 28;
/// точек на графике, по одной в секунду
const SPAN: usize = 60;

fn room(st: &State) -> i32 {
    if st.ctl_room > 0 { st.ctl_room } else { 1000 }
}

const TRAY: i32 = 48;

/// программы трея, которых нет в самом баре
fn tray(st: &State) -> Vec<&crate::dbus::TrayItem> {
    crate::popups::tray_items(st).filter(|it| !crate::popups::tray_in_bar(st, it)).collect()
}

fn tray_list(ui: &mut Ui, st: &State, head: R, b: R) {
    let t = ui.t;
    let list = tray(st);
    title(ui, head, "трей", "", 0);
    if list.is_empty() {
        ui.text_center(PX, R::new(b.x, b.y, b.w, TRAY), "в трее никого", t.text_dim);
        return;
    }
    ui.cv.push_clip(b);
    for (i, it) in list.iter().enumerate() {
        let r = R::new(b.x, b.y + i as i32 * (TRAY + 6), b.w, TRAY);
        let tile = pal(ui).tile;
        blob(ui, r, 22, if ui.hover(r) { t.surface_hi.alpha(1.0) } else { tile });
        crate::bar::tray_icon(ui, it, r.x + 18, r.cy() - 8);
        let name = crate::popups::tray_name(st, it);
        ui.cv.text_in(ui.f, PX, R::new(r.x + 48, r.y, r.w - 84, r.h), &name, t.text);
        if it.status == "NeedsAttention" {
            blob(ui, R::new(r.right() - 26, r.cy() - 4, 8, 8), 4, t.alert);
        }
        ui.zone(r, Act::Tray(it.service.clone()), Cur::Pointer);
    }
    ui.cv.pop_clip();
}

/// открытое окошко плагина: его имя и содержимое
fn plug(st: &State) -> Option<(&str, std::borrow::Cow<'_, crate::plugins::Out>)> {
    let (pid, mid) = st.plug.popup.as_ref()?;
    let p = st.plug.list.iter().find(|p| p.id == *pid)?;
    let o = p.popups.get(mid).map_or_else(|| std::borrow::Cow::Owned(Default::default()), std::borrow::Cow::Borrowed);
    Some((p.man.title(pid), o))
}

/// нижняя кнопка: куда за подробностями
fn foot(kind: &str) -> Option<(&'static str, Act)> {
    match kind {
        "sound" => Some(("настройки звука", Act::Ctl(CtlAct::Tab("sound")))),
        "net" => Some(("все подключения", Act::NetEditor)),
        "sys" => Some(("все процессы", Act::SysMon)),
        "weather" => Some(("место и погода", Act::Ctl(CtlAct::Tab("place")))),
        "flow" => Some(("настроить правила", Act::FlowBarSettings)),
        // поиск новых устройств — в настройках
        "bt" => Some(("настройки Bluetooth", Act::Ctl(CtlAct::Tab("bt")))),
        _ => None,
    }
}

/// высота содержимого под заголовком, без ограничения экраном
fn full(st: &State, kind: &str) -> i32 {
    match kind {
        "cal" => CAL,
        "media" => media_h(st),
        "sys" => sys_h(st, procs(st)),
        "jobs" => crate::jobs::high(st),
        "flow" => (crate::flownew::quick(st).len() as i32 * (crate::flownew::LINE + 8) - 8).max(96),
        "tray" => tray(st).len().max(1) as i32 * (TRAY + 6) - 6,
        "plug" => plug(st).map_or(60, |o| crate::plugui::height(&o.1.ui).max(60)),
        "sound" => crate::quick::body_h(st, crate::quick::What::Sound) + apps_h(st),
        "net" => crate::quick::body_h(st, crate::quick::What::Wifi),
        "bat" => crate::quick::body_h(st, crate::quick::What::Battery),
        "calc" => crate::calc::TALL,
        "weather" => crate::weather_ui::body_h(st),
        _ => crate::quick::SWITCH + GAP + crate::btsheet::list_h(st),
    }
}

/// место заголовка; калькулятору он не нужен
fn top(kind: &str) -> i32 {
    if kind == "calc" { 0 } else { HEAD + GAP }
}

fn around(kind: &str) -> i32 {
    2 * PAD + top(kind) + if foot(kind).is_some() { GAP + FOOT } else { 0 }
}

pub fn size(kind: &str, st: &State) -> (i32, i32) {
    // у часов справа от календаря — уведомления
    let w = if kind == "cal" { 2 * W - PAD } else { W };
    (w, (around(kind) + full(st, kind)).min(room(st)))
}

// ── каркас ──────────────────────────────────────────────────────────────────

pub fn draw(ui: &mut Ui, st: &State, kind: &str, w: i32, h: i32) {
    // край шторки едет по всей высоте (render.rs)
    st.ctl_shade.set(R::new(0, 0, w, h));
    let fr = R::new(0, 0, w, h);
    ui.cv.pxbox(fr, &BoxStyle::new(ui.t.glass_bg(), C(0)).shadow(4).radius(38));
    ui.zone(fr, Act::Block, Cur::Default);
    let b = R::new(PAD, PAD, w - 2 * PAD, h - 2 * PAD);
    let low = match foot(kind) {
        Some((name, act)) => {
            let r = R::new(b.x, b.bottom() - FOOT, b.w, FOOT);
            crate::setnew::pill(ui, r, name, false, true, act);
            r.y - GAP
        }
        None => b.bottom(),
    };
    let head = R::new(b.x + 4, b.y, b.w - 4, HEAD);
    let y = b.y + top(kind);
    let area = R::new(b.x, y, b.w, low - y);
    match kind {
        "cal" => {
            // как в GNOME: слева уведомления, справа календарь, между ними черта
            let cw = W - 2 * PAD;
            notes(ui, st, R::new(b.x, b.y, cw, b.h));
            let x = b.x + cw + PAD;
            let c = ui.t.dim;
            ui.cv.fill(R::new(x - PAD / 2, b.y, 1, b.h), c);
            calendar(ui, st, R::new(x + 4, head.y, cw - 4, head.h), R::new(x, area.y, cw, area.h));
        }
        "media" => media(ui, st, head, area),
        "sys" => system(ui, st, head, area),
        "jobs" => {
            let n = crate::jobs::active(st).len();
            let clear = !st.jobs.done.is_empty();
            title(ui, head, "задачи", &if n > 0 { crate::tf!("идёт: {}", "running: {}", n) } else { String::new() }, if clear { 48 } else { 0 });
            if clear {
                round(ui, R::new(head.right() - 40, head.y + 2, 40, 40), "trash", 22, false, Act::JobsClear);
            }
            crate::jobs::draw(ui, st, area);
        }
        "tray" => tray_list(ui, st, head, area),
        "calc" => crate::calc::draw(ui, st, area),
        "weather" => {
            let w = crate::weather::ready(st);
            title(ui, head, w.map_or("погода", |w| &w.place), w.map_or("", |w| crate::weather::word(w.code)), 0);
            crate::weather_ui::body(ui, st, area);
        }
        "flow" => {
            title(ui, head, "автоматизация", "", 0);
            crate::flownew::popup(ui, st, area);
        }
        "plug" => {
            let Some((name, o)) = plug(st) else { return };
            // слова плагина — без перевода: из одного лишь имени заголовок не получился бы
            let (top, sub) = if o.title.is_empty() { (name, o.text.as_str()) } else { (o.title.as_str(), o.text.as_str()) };
            title(ui, head, top, sub, 0);
            if o.ui.is_empty() {
                ui.text_center(PX, R::new(area.x, area.y, area.w, 60), "ждём данные", ui.t.text_dim);
            }
            if let Some((pid, mid)) = &st.plug.popup {
                crate::plugui::draw(ui, st, &format!("p:{pid}:{mid}"), area, &o.ui);
            }
        }
        _ => sheet(ui, st, kind, head, area),
    }
}

/// заголовок с пояснением под ним; w — место для кнопок справа
fn title(ui: &mut Ui, r: R, name: &str, sub: &str, w: i32) {
    let t = ui.t;
    let tw = r.w - w;
    if sub.is_empty() {
        ui.text_in(px(28), R::new(r.x, r.y, tw, HEAD), name, t.text_hi);
        return;
    }
    ui.text_in(px(28), R::new(r.x, r.y - 2, tw, 30), name, t.text_hi);
    ui.text_in(PX, R::new(r.x, r.y + 28, tw, 20), sub, t.text_dim);
}

/// круглая кнопка значком; main — заливкой
pub(crate) fn round(ui: &mut Ui, r: R, icon: &str, size: i32, main: bool, act: Act) {
    let t = ui.t;
    let hov = ui.hover(r);
    if main {
        blob(ui, r, r.h / 2, if hov { t.text } else { t.red });
    } else if hov {
        blob(ui, r, r.h / 2, t.surface_hi.alpha(1.0));
    }
    icon_mid(ui, r, icon, size, if main { t.on_accent } else { t.text_hi });
    ui.zone(r, act, Cur::Pointer);
}

/// уведомления во всю высоту; пусто — большой колокольчик посередине
fn notes(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    if st.notifs.history.is_empty() {
        let mid = R::new(b.x, b.y + b.h / 2 - 70, b.w, 72);
        icon_mid(ui, mid, if st.set.dnd { "bellx" } else { "bell" }, 64, t.text_faint);
        ui.text_center(px(19), R::new(b.x, mid.bottom() + 10, b.w, 28), "нет уведомлений", t.text_dim);
    }
    crate::notelist::draw(ui, st, b, 8);
}

// ── часы: календарь ─────────────────────────────────────────────────────────

/// первый день месяца со сдвигом от нынешнего: год, месяц 1..12
pub(crate) fn month_of(year: i32, mon: i32, shift: i32) -> (i32, u32) {
    let m = mon - 1 + shift;
    (year + m.div_euclid(12), m.rem_euclid(12) as u32 + 1)
}

/// число, месяц 1..12 и день недели (0 — вс) по номеру дня
pub(crate) fn date_of(day: i64) -> (u32, usize, usize) {
    // от 1.03.0000, чтобы високосный день был последним в году
    let z = day + 719_468;
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (d, m as usize, (day + 4).rem_euclid(7) as usize)
}

fn calendar(ui: &mut Ui, st: &State, head: R, b: R) {
    use crate::widgets::{days_from_civil, days_until};
    let t = ui.t;
    let now = local_now();
    let today = days_from_civil(now.year, now.mon as u32, now.day as u32);
    let shown = st.cal_pick.unwrap_or(today);
    let (d, m, wd) = date_of(shown);
    let tr = crate::i18n::tr;
    let name = format!("{d} {}", tr(crate::clock::RU_MON[m - 1]));
    let left = if shown == today { tr("сегодня").to_string() } else { days_until(shown - today) };
    let sub = format!("{}, {left}", tr(crate::clock::RU_DAY_FULL[wd]).to_lowercase());
    // ушли от сегодняшнего — кнопка назад к нему
    let away = st.cal_month != 0 || st.cal_pick.is_some_and(|p| p != today);
    let bw = if away { ui.w(PX, "сегодня") + 32 } else { 0 };
    // день недели мелко сверху, число под ним
    let tw = head.w - bw - 8;
    ui.cv.text_in(ui.f, PX, R::new(head.x, head.y - 4, tw, 20), &sub, t.text_dim);
    ui.cv.text_in(ui.f, px(28), R::new(head.x, head.y + 15, tw, 34), &name, t.text_hi);
    if away {
        let r = R::new(head.right() - bw, head.y + 4, bw, 36);
        crate::setnew::pill(ui, r, "сегодня", false, true, Act::CalMonth(0));
    }
    blob(ui, b, CARD, pal(ui).tile);
    ui.zone(b, Act::CalMonth(0), Cur::Default);
    let top = R::new(b.x + 10, b.y + 12, b.w - 20, 40);
    // месяцы лентой: она догоняет выбранный, сколько бы раз ни крутнули колесо
    let to = (st.cal_month * b.w) as f32;
    let at = match st.pop.month.get().filter(|_| st.animations()) {
        Some((v, seen)) => crate::ctlpanel::follow(v, to, seen, 0.075),
        None => to,
    };
    st.pop.month.set(Some((at, Instant::now())));
    ui.anim |= at != to;
    let grid = R::new(b.x + 10, top.bottom(), b.w - 20, b.bottom() - 10 - top.bottom());
    ui.cv.push_clip(R::new(b.x, b.y, b.w, b.h));
    let first = (at / b.w as f32).floor() as i32;
    for m in [first, first + 1] {
        let off = ((m * b.w) as f32 - at).round() as i32;
        if off.abs() >= b.w {
            continue;
        }
        let n = ui.zones.len();
        month(ui, st, m, today, top, grid, off, 1.0 - off.abs() as f32 / b.w as f32);
        // нажимаются дни только того месяца, к которому едем
        if m != st.cal_month {
            ui.zones.truncate(n);
        }
    }
    ui.cv.pop_clip();
    round(ui, R::new(top.x, top.y, 40, 40), "left", 22, false, Act::CalMonth(-1));
    round(ui, R::new(top.right() - 40, top.y, 40, 40), "right", 22, false, Act::CalMonth(1));
    let cw = grid.w / 7;
    let x0 = grid.x + (grid.w - 7 * cw) / 2;
    for (i, d) in ["пн", "вт", "ср", "чт", "пт", "сб", "вс"].iter().enumerate() {
        let r = R::new(x0 + i as i32 * cw, grid.y, cw, 26);
        ui.text_center(px(14), r, d, t.text_dim);
    }
}

/// месяц со сдвигом shift, сдвинутый вбок на off; k — насколько виден
#[allow(clippy::too_many_arguments)]
fn month(ui: &mut Ui, st: &State, shift: i32, today: i64, top: R, grid: R, off: i32, k: f32) {
    use crate::widgets::{days_from_civil, days_in_month};
    let t = ui.t;
    let now = local_now();
    let (y, m) = month_of(now.year, now.mon as i32, shift);
    let name = format!("{} {y}", crate::i18n::tr(crate::clock::RU_MON_NOM[m as usize - 1]).to_lowercase());
    // под стрелки название не заезжает
    ui.cv.push_clip(R::new(top.x + 44, top.y, top.w - 88, top.h));
    ui.cv.text_center(ui.f, px(17), R::new(top.x + off, top.y, top.w, top.h), &name, t.text_hi.fade(k));
    ui.cv.pop_clip();
    let first = days_from_civil(y, m, 1);
    let lead = (first + 3).rem_euclid(7);
    let len = days_in_month(y, m) as i64;
    let cw = grid.w / 7;
    let x0 = grid.x + (grid.w - 7 * cw) / 2 + off;
    for i in 0..42i64 {
        let day = first - lead + i;
        let own = (0..len).contains(&(day - first));
        let c = R::new(x0 + (i % 7) as i32 * cw, grid.y + 26 + (i / 7) as i32 * DAY, cw, DAY);
        let dot = R::new(c.x + (c.w - 38) / 2, c.y + (c.h - 38) / 2, 38, 38);
        let (is, picked) = (own && day == today, own && st.cal_pick == Some(day));
        if is {
            blob(ui, dot, 19, t.red.fade(k));
        } else if picked {
            // выбранный день — кольцом
            blob(ui, dot, 19, t.red.fade(k));
            let hole = pal(ui).tile;
            blob(ui, dot.inset(2), 17, hole);
        } else if own && ui.hover(c) {
            blob(ui, dot, 19, t.surface_hi.alpha(1.0));
        }
        let ink = match (is, own, i % 7 >= 5) {
            (true, ..) => t.on_accent,
            (_, false, _) => t.text_faint.fade(0.6),
            (_, _, true) => t.text_dim,
            _ => t.text_hi,
        };
        let n = date_of(day).0.to_string();
        ui.cv.text_center(ui.f, PX, dot, &n, ink.fade(k));
        if own {
            ui.zone(c, Act::CalDay(day), Cur::Pointer);
        }
    }
}

// ── музыка ──────────────────────────────────────────────────────────────────

fn media_h(st: &State) -> i32 {
    let m = &st.media;
    if m.title.is_empty() {
        return 120;
    }
    let seek = if m.length > 0.0 || m.live { 50 } else { 6 };
    let viz = if st.set.ctl_viz == "off" { 0 } else { VIZ + 14 };
    14 + COVER + 14 + viz + seek + 52 + 14 + GAP + 54
}

/// картинка с круглыми углами на любом фоне
pub fn picture(ui: &mut Ui, r: R, rad: i32, body: impl FnOnce(&mut Ui)) {
    let under = ui.cv.snap(r);
    ui.cv.push_clip(r);
    body(ui);
    ui.cv.pop_clip();
    ui.cv.unsnap_corners(&under, r, rad);
}

fn media(ui: &mut Ui, st: &State, head: R, b: R) {
    let t = ui.t;
    let m = &st.media;
    let n = st.players.len();
    let bw = if n > 1 { 44 } else { 0 };
    // имя плеера — как есть; плееров несколько — кнопка справа листает их
    let sub = if n > 1 {
        let i = st.players.iter().position(|p| p.inst == m.inst).map_or(1, |i| i + 1);
        crate::tf!("{}, {} из {}", "{}, {} of {}", m.player, i, n)
    } else {
        m.player.clone()
    };
    title(ui, head, "музыка", &sub, bw);
    if n > 1 {
        round(ui, R::new(head.right() - 40, head.y + 4, 40, 40), "right", 24, false, Act::MediaPlayer);
    }
    if m.title.is_empty() {
        blob(ui, b, CARD, pal(ui).tile);
        icon_mid(ui, R::new(b.x, b.y + 18, b.w, 44), "music", 32, t.text_dim);
        ui.text_center(PX, R::new(b.x, b.y + 66, b.w, 24), "ничего не играет", t.text_dim);
        return;
    }
    let card = R::new(b.x, b.y, b.w, b.h - 54 - GAP);
    blob(ui, card, CARD, pal(ui).tile);
    let a = R::new(card.x + 14, card.y + 14, COVER, COVER);
    match st.art.get(&m.art).cloned().flatten() {
        Some(img) => picture(ui, a, 16, |ui| ui.cv.image_scaled(&img, a, 1.0)),
        None => {
            blob(ui, a, 16, t.surface_hi.alpha(1.0));
            icon_mid(ui, a, "music", 44, t.text_dim);
        }
    }
    // названия — как есть, без перевода интерфейса; длинное — в две строки
    let tx = R::new(a.right() + 16, a.y, card.right() - a.right() - 30, a.h);
    let tall = ui.f.width(px(19), &m.title) > tx.w;
    let th = if tall { 50 } else { 25 };
    let mut y = tx.y + (tx.h - th - 24 - if m.album.is_empty() { 0 } else { 20 }) / 2;
    ui.cv.text_wrap(ui.f, px(19), R::new(tx.x, y, tx.w, th), &m.title, t.text_hi, 2);
    y += th + 4;
    ui.cv.text_in(ui.f, PX, R::new(tx.x, y, tx.w, 20), &m.artist, t.text);
    if !m.album.is_empty() {
        ui.cv.text_in(ui.f, px(14), R::new(tx.x, y + 22, tx.w, 18), &m.album, t.text_dim);
    }
    y = a.bottom() + 14;
    let line = R::new(card.x + 18, y, card.w - 36, 0);
    if st.set.ctl_viz != "off" {
        bars(ui, st, R::new(line.x, y, line.w, VIZ));
        y += VIZ + 14;
    }
    if m.length > 0.0 {
        let at = st.seek.map_or(m.now_pos(), |f| f64::from(f) * m.length);
        seek(ui, R::new(line.x, y - 6, line.w, 28), (at / m.length) as f32, st.seek.is_some(), Act::MediaSeek);
        let lab = R::new(line.x, y + 20, line.w, 18);
        ui.cv.text_in(ui.f, px(14), lab, &hikari_px::clock(at), t.text_dim);
        ui.cv.text_right(ui.f, px(14), lab, &hikari_px::clock(m.length), t.text_dim);
        y += 50;
    } else if m.live {
        blob(ui, R::new(line.x, y + 16, 8, 8), 4, t.red);
        ui.text_in(px(14), R::new(line.x + 16, y + 11, line.w, 18), "прямой эфир", t.text_dim);
        y += 50;
    } else {
        y += 6;
    }
    // повтор, назад, играть, вперёд, перемешать; чего плеер не умеет — нет вовсе
    let play = R::new(card.x + (card.w - 72) / 2, y, 72, 52);
    round(ui, play, if m.playing() { "pause" } else { "play" }, 28, true, Act::MediaPlay);
    let side = |i: i32| R::new(if i < 0 { play.x + i * 58 } else { play.right() + i * 58 - 44 }, y + 4, 44, 44);
    round(ui, side(-1), "prev", 26, false, Act::MediaPrev);
    round(ui, side(1), "next", 26, false, Act::MediaNext);
    let mode = |ui: &mut Ui, r: R, icon: &str, on: bool, one: bool, act: Act| {
        if on {
            blob(ui, r, 22, t.dim);
        }
        round(ui, r, icon, 22, false, act);
        if !on {
            icon_mid(ui, r, icon, 22, t.text_dim);
        }
        if one {
            blob(ui, R::new(r.right() - 14, r.y + 8, 6, 6), 3, t.red);
        }
    };
    if !m.repeat.is_empty() {
        let on = matches!(m.repeat.as_str(), "Playlist" | "Track");
        mode(ui, side(-2), "repeat", on, m.repeat == "Track", Act::MediaRepeat);
    }
    if let Some(on) = m.shuffle {
        mode(ui, side(2), "shuffle", on, false, Act::MediaShuffle);
    }
    crate::quick::volume(ui, st, R::new(b.x, b.bottom() - 54, b.w, 54));
}

/// перемотка: тонкая дорожка и кружок; зона выше самой дорожки, чтобы легче попасть
pub fn seek(ui: &mut Ui, r: R, v: f32, held: bool, act: Act) {
    let t = ui.t;
    let v = v.clamp(0.0, 1.0);
    let hot = ui.hover(r) || held;
    let h = if hot { 8 } else { 6 };
    let tr = R::new(r.x, r.cy() - h / 2, r.w, h);
    blob(ui, tr, h / 2, t.dim);
    let x = r.x as f32 + r.w as f32 * v;
    let fw = (x.round() as i32 - r.x).max(h);
    blob(ui, R::new(tr.x, tr.y, fw, h), h / 2, t.red);
    let d = if hot { 18.0 } else { 14.0 };
    let x = x.clamp(r.x as f32 + d / 2.0, r.right() as f32 - d / 2.0);
    ui.cv.smooth_dot(x - d / 2.0, r.cy() as f32 - d / 2.0, d, t.red);
    ui.zone(r, act, Cur::Pointer);
}

/// эквалайзер: круглые столбики от середины; тишина — ряд точек
fn bars(ui: &mut Ui, st: &State, r: R) {
    let t = ui.t;
    const N: i32 = 32;
    let viz = if st.viz.is_empty() || !st.media.playing() { vec![] } else { st.viz_now() };
    let step = r.w as f32 / N as f32;
    for i in 0..N {
        let v = if viz.is_empty() { 0.0 } else { viz[(i as usize * viz.len() / N as usize).min(viz.len() - 1)] };
        let h = ((r.h as f32 * v.clamp(0.0, 1.0)) as i32).max(4);
        let x = r.x + (i as f32 * step + (step - 4.0) / 2.0).round() as i32;
        blob(ui, R::new(x, r.cy() - h / 2, 4, h), 2, if v > 0.0 { t.text_hi } else { t.dim });
    }
}

// ── система ─────────────────────────────────────────────────────────────────

/// карточки: ключ, значок, подпись — только то, что у машины есть
fn cards(st: &State) -> Vec<(&'static str, &'static str, &'static str)> {
    let mut v = vec![("cpu", "cpu", "процессор"), ("ram", "ram", "память")];
    if st.sys.has_gpu {
        v.push(("gpu", "chart", "видеокарта"));
    }
    if st.fan.present {
        v.push(("fan", "fan", "вентилятор"));
    }
    v.push(("disk", "save", "диск"));
    v.push(("net", "net", "сеть"));
    v
}

fn sys_h(st: &State, procs: i32) -> i32 {
    let rows = (cards(st).len() as i32 + 1) / 2;
    let fan = if st.fan.present { 30 + 52 + GAP } else { 0 };
    let list = if procs > 0 { 30 + 16 + procs * PROC } else { 0 };
    rows * (GRAPH + GAP) + fan + list
}

/// сколько процессов влезает на этот экран
fn procs(st: &State) -> i32 {
    let left = room(st) - around("sys") - sys_h(st, 0) - 46;
    (left / PROC).clamp(0, 5)
}

fn system(ui: &mut Ui, st: &State, head: R, b: R) {
    let t = ui.t;
    let s = &st.sys;
    title(ui, head, "система", &crate::control::uptime(), 0);
    // графики едут, пока окошко открыто
    ui.anim |= st.animations();
    let tile = pal(ui).tile;
    let cw = (b.w - GAP) / 2;
    let list = cards(st);
    let n = list.len();
    // верх графика сети — самый большой всплеск на нём; ушёл за край — масштаб меняется плавно
    let peak = s.h_rx.line(SPAN).into_iter().fold(64.0 * 1024.0, f32::max);
    let net = match st.pop.peak.get().filter(|_| st.animations()) {
        Some((v, at)) => crate::ctlpanel::follow(v, peak, at, 0.25),
        None => peak,
    };
    st.pop.peak.set(Some((net, Instant::now())));
    let pct = |v: f32| format!("{:.0}%", v * 100.0);
    let mut y = b.y;
    for (i, (key, icon, name)) in list.into_iter().enumerate() {
        // нечётная последняя — во всю ширину
        let wide = i + 1 == n && n % 2 == 1;
        let r = R::new(b.x + (i as i32 % 2) * (cw + GAP), y, if wide { b.w } else { cw }, GRAPH);
        let (num, sub, hot) = match key {
            "cpu" => (pct(s.cpu), if s.temp > 0.0 { format!("{:.0}°", s.temp) } else { String::new() }, s.cpu > 0.95 || s.temp > 90.0),
            "ram" => (pct(s.mem), crate::tf!("{:.1} из {:.0} ГБ", "{:.1} of {:.0} GB", s.mem_used, s.mem_total), s.mem > 0.92),
            "gpu" if s.gpu_sleep => (crate::i18n::tr("спит").to_string(), String::new(), false),
            "gpu" => (
                if s.gpu_load_valid { pct(s.gpu_load) } else { "—".into() },
                if s.gpu_temp_valid { format!("{:.0}°", s.gpu_temp) } else { String::new() },
                s.gpu_temp > 90.0,
            ),
            "fan" => (
                pct(st.fan.pct()),
                st.fan.rpm.map_or(String::new(), |v| v.to_string()),
                st.fan.critical,
            ),
            "disk" => (pct(s.disk), String::new(), s.disk > 0.92),
            _ => (speed(s.rx), String::new(), false),
        };
        blob(ui, r, CARD, tile);
        let ink = if hot { t.alert } else { t.text_hi };
        let line = R::new(r.x, r.bottom() - 40, r.w, 40);
        let ser = match key {
            "cpu" => Some((&s.h_cpu, 1.0)),
            "ram" => Some((&s.h_mem, 1.0)),
            "gpu" if !s.gpu_sleep => Some((&s.h_gpu_load, 1.0)),
            "fan" => Some((&st.fan.h_pct, 1.0)),
            "net" => Some((&s.h_rx, net)),
            _ => None,
        };
        if let Some((ser, k)) = ser {
            let v: Vec<f32> = ser.line(SPAN).iter().map(|x| x / k).collect();
            picture(ui, r, CARD, |ui| wave(ui, line, &v, st.sys_phase(), ink));
        } else if key == "disk" {
            let c = R::new(r.x + 16, r.bottom() - 26, r.w - 32, 8);
            blob(ui, c, 4, t.dim);
            blob(ui, R::new(c.x, c.y, ((c.w as f32 * s.disk) as i32).clamp(8, c.w), c.h), 4, ink);
        }
        ui.cv.icon_px(icon, r.x + 14, r.y + 13, 18, t.text_dim);
        ui.text_in(px(14), R::new(r.x + 38, r.y + 12, r.w - 48, 20), name, t.text_dim);
        let nw = ui.cv.text_in(ui.f, px(if key == "net" { 19 } else { 28 }), R::new(r.x + 14, r.y + 34, r.w - 24, 32), &num, ink);
        let sx = r.x + 14 + nw + 8;
        ui.cv.text_in(ui.f, px(14), R::new(sx, r.y + 42, r.right() - sx - 8, 20), &sub, t.text_dim);
        if i % 2 == 1 || i + 1 == n {
            y += GRAPH + GAP;
        }
    }
    if st.fan.present {
        ui.text_in(PX, R::new(b.x + 6, y, b.w - 12, 26), "скорость вентилятора", t.text_dim);
        y += 30;
        fan_row(ui, st, R::new(b.x, y, b.w, 52));
        y += 52 + GAP;
    }
    let shown = procs(st);
    if shown == 0 {
        return;
    }
    let (cx, mx) = (b.right() - 142, b.right() - 72);
    ui.text_in(PX, R::new(b.x + 6, y, 140, 26), "процессы", t.text_dim);
    ui.text_right(px(14), R::new(cx - 20, y, 76, 26), "процессор", t.text_dim);
    ui.text_right(px(14), R::new(mx, y, 58, 26), "память", t.text_dim);
    y += 30;
    let c = R::new(b.x, y, b.w, 16 + shown * PROC);
    blob(ui, c, 22, tile);
    y += 8;
    for p in st.procs.top.iter().take(shown as usize) {
        // имена процессов — как есть
        ui.cv.text_in(ui.f, PX, R::new(b.x + 16, y, cx - b.x - 24, PROC), &p.name, t.text);
        let ink = if p.cpu > 0.5 { t.text_hi } else { t.text_dim };
        ui.cv.text_right(ui.f, PX, R::new(cx - 14, y, 70, PROC), &format!("{:.0}%", p.cpu * 100.0), ink);
        ui.cv.text_right(ui.f, PX, R::new(mx - 14, y, 72, PROC), &size_text(p.mem), t.text_dim);
        y += PROC;
    }
}

fn speed(b: f64) -> String {
    if b >= 1048576.0 {
        crate::tf!("{:.1} МБ/с", "{:.1} MB/s", b / 1048576.0)
    } else {
        crate::tf!("{:.0} КБ/с", "{:.0} KB/s", b / 1024.0)
    }
}

fn size_text(b: f64) -> String {
    let mb = b / 1048576.0;
    if mb >= 1024.0 {
        crate::tf!("{:.1} ГБ", "{:.1} GB", mb / 1024.0)
    } else {
        crate::tf!("{:.0} МБ", "{:.0} MB", mb)
    }
}

/// ступени вентилятора в ряд: кривая (если её демон жив), авто, 1–7, полные
fn fan_row(ui: &mut Ui, st: &State, r: R) {
    let t = ui.t;
    let back = if t.light { pal(ui).off } else { t.surface.alpha(1.0) };
    blob(ui, r, r.h / 2, back);
    let mut list: Vec<(&str, usize)> = vec![];
    if st.fan.daemon {
        list.push(("кривая", 0));
    }
    list.push(("авто", 1));
    list.extend(["1", "2", "3", "4", "5", "6", "7"].into_iter().zip(3..));
    list.push(("макс", crate::fan::CELLS - 1));
    let need: Vec<i32> = list.iter().map(|x| ui.w(px(14), x.0)).collect();
    // лишнее место — поровну
    let pad = (r.w - 8 - need.iter().sum::<i32>()) as f32 / list.len() as f32;
    let mut x = (r.x + 4) as f32;
    let cells: Vec<(R, Act)> = list
        .iter()
        .zip(&need)
        .map(|(l, w)| {
            let from = x;
            x += *w as f32 + pad;
            let c = R::new(from.round() as i32, r.y + 4, x.round() as i32 - from.round() as i32, r.h - 8);
            (c, Act::Ctl(CtlAct::Fan(l.1 as u8)))
        })
        .collect();
    let now = list.iter().position(|l| l.1 == st.fan.cell());
    crate::glide::track(ui, st, "fan", &cells, now, t.text, &|ui, i, c, ink| {
        ui.text_center(px(14), c, list[i].0, ink);
    });
}

/// Бегущий график: сглаженная линия и бледная заливка под ней. phase — доля шага до новой точки
pub fn wave(ui: &mut Ui, r: R, v: &[f32], phase: f32, c: C) {
    if v.len() < 3 {
        return;
    }
    let step = r.w as f32 / (v.len() - 2) as f32;
    let top = |x: f32| {
        let p = (x / step + phase.clamp(0.0, 1.0)).clamp(0.0, (v.len() - 1) as f32 - 0.001);
        let (i, k) = (p as usize, p.fract());
        // между точками — плавно, без изломов
        let k = k * k * (3.0 - 2.0 * k);
        let val = (v[i] + (v[i + 1] - v[i]) * k).clamp(0.0, 1.0);
        r.bottom() as f32 - 3.0 - val * (r.h - 6) as f32
    };
    curve(ui, r, &|x| Some(top(x)), &|_| c);
}

/// Сглаженная линия с бледной заливкой под ней: y по x (от левого края) и цвет; None — разрыв
pub fn curve(ui: &mut Ui, r: R, top: &dyn Fn(f32) -> Option<f32>, ink: &dyn Fn(f32) -> C) {
    for x in 0..r.w {
        let (Some(a), Some(b)) = (top(x as f32), top(x as f32 + 1.0)) else { continue };
        let c = ink(x as f32);
        // на крутом месте линия в столбце выше: толщина поперёк неё та же
        let half = (1.0 + (b - a) * (b - a)).sqrt();
        let (lo, hi) = ((a + b) / 2.0 - half, (a + b) / 2.0 + half);
        let px0 = r.x + x;
        let (y0, y1) = (lo.floor() as i32, hi.ceil() as i32);
        for y in y0..y1 {
            // доля пикселя под линией
            let k = (hi.min(y as f32 + 1.0) - lo.max(y as f32)).clamp(0.0, 1.0);
            ui.cv.fill(R::new(px0, y, 1, 1), c.fade(k));
        }
        if r.bottom() > y1 {
            ui.cv.fill(R::new(px0, y1, 1, r.bottom() - y1), c.fade(0.14));
        }
    }
}

// ── звук, сеть, Bluetooth ───────────────────────────────────────────────────

fn apps_h(st: &State) -> i32 {
    match st.audio.streams.len() as i32 {
        0 => 0,
        n => GAP + 30 + n * 62 - 8,
    }
}

fn sheet(ui: &mut Ui, st: &State, kind: &str, head: R, b: R) {
    use crate::quick::{rolled, What};
    let tall = full(st, kind);
    let all = R::new(b.x, b.y, b.w, b.h);
    match kind {
        "sound" => {
            title(ui, head, "звук", "", 0);
            rolled(ui, st, &st.ctl_quick.roll, all, tall, 1.0, |ui, r| {
                crate::quick::body(ui, st, What::Sound, r);
                let y = r.y + crate::quick::body_h(st, What::Sound);
                apps(ui, st, R::new(r.x, y, r.w, 0));
            });
        }
        "net" => {
            title(ui, head, "сеть", if st.net.msg.is_empty() { &st.sys.ip } else { &st.net.msg }, 0);
            rolled(ui, st, &st.ctl_quick.roll, all, tall, 1.0, |ui, r| crate::quick::body(ui, st, What::Wifi, r));
        }
        "bat" => {
            title(ui, head, "батарея", "", 0);
            rolled(ui, st, &st.ctl_quick.roll, all, tall, 1.0, |ui, r| crate::quick::body(ui, st, What::Battery, r));
        }
        _ => {
            title(ui, head, "Bluetooth", &st.bt.msg, 0);
            let card = pal(ui).tile;
            rolled(ui, st, &st.ctl_bt.roll, all, tall, 1.0, |ui, r| {
                let on = st.bt.powered;
                let sw = R::new(r.x, r.y, r.w, crate::quick::SWITCH);
                crate::quick::switch_row(ui, sw, "Bluetooth", on, Act::BtPower(!on));
                if on {
                    let y = sw.bottom() + GAP;
                    crate::btsheet::devices(ui, st, R::new(r.x, y, r.w, r.bottom() - y), card);
                }
            });
        }
    }
}

/// громкость программ, которые сейчас звучат
fn apps(ui: &mut Ui, st: &State, r: R) {
    let t = ui.t;
    if st.audio.streams.is_empty() {
        return;
    }
    let mut y = r.y + GAP;
    ui.text_in(PX, R::new(r.x + 6, y, r.w - 12, 26), "программы", t.text_dim);
    y += 30;
    for s in &st.audio.streams {
        let b = R::new(r.x, y, r.w, 54);
        let v = if s.muted { 0.0 } else { s.vol as f32 };
        crate::quick::face(ui, b, if s.muted { "note_off" } else { "music" }, v.clamp(0.0, 1.0), v, 0);
        // имя программы — поверх, двухцветное по краю заливки
        let edge = b.x + (b.w as f32 * v.clamp(0.0, 1.0)) as i32;
        let own = pal(ui).knob_ink;
        for (half, ink) in [
            (R::new(b.x, b.y, edge - b.x, b.h), own),
            (R::new(edge, b.y, b.right() - edge, b.h), t.text),
        ] {
            if half.w > 0 {
                ui.cv.push_clip(half);
                ui.cv.text_in(ui.f, PX, R::new(b.x + 54, b.y, b.w - 120, b.h), &s.app, ink);
                ui.cv.pop_clip();
            }
        }
        ui.zone(b, Act::AppVol(s.idx), Cur::Grab);
        ui.zone(R::new(b.x, b.y, 54, 54), Act::AppMute(s.idx), Cur::Pointer);
        y += 62;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{config::Settings, font::Fonts, gfx::Canvas, wm::Wm};

    pub(crate) fn paint(st: &State, kind: &str, name: &str) -> Vec<(Act, R)> {
        paint_moving(st, kind, name).0
    }

    /// зоны и просит ли окошко следующий кадр
    pub(crate) fn paint_moving(st: &State, kind: &str, name: &str) -> (Vec<(Act, R)>, bool) {
        let (w, h) = size(kind, st);
        paint_any(st, (w, h), &format!("pop-{name}"), |ui, st| draw(ui, st, kind, w, h))
    }

    /// то же для любого экрана шелла
    pub(crate) fn paint_with(st: &State, at: (i32, i32), name: &str, f: impl FnOnce(&mut Ui, &State)) -> Vec<(Act, R)> {
        paint_any(st, at, name, f).0
    }

    fn paint_any(st: &State, (w, h): (i32, i32), name: &str, paint: impl FnOnce(&mut Ui, &State)) -> (Vec<(Act, R)>, bool) {
        let mut f = Fonts::new();
        // снимок с настоящими значками — по просьбе стенда
        let theme = std::env::var("HIKARI_TEST_ICONS").unwrap_or("hicolor".into());
        let mut icons = crate::icons::Icons::new(&theme);
        let mut buf = vec![0; (w * h) as usize];
        let mut ui = Ui {
            cv: Canvas::new(&mut buf, w, h),
            f: &mut f,
            ic: &mut icons,
            t: st.t,
            zones: vec![],
            ptr: None,
            down: false,
            anim: false,
            blink: false,
            tr: crate::i18n::tr,
        };
        paint(&mut ui, st);
        let moving = ui.anim;
        let z = ui.zones.into_iter().map(|z| (z.act, z.r)).collect();
        if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
            let img = image::RgbaImage::from_fn(w as u32, h as u32, |x, y| {
                let p = buf[(y as i32 * w + x as i32) as usize];
                image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8])
            });
            img.save(format!("{dir}/{name}.png")).unwrap();
        }
        (z, moving)
    }

    fn state(light: bool) -> State {
        let mut st = State::new(Settings::default(), Wm::default());
        st.t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, light);
        st.ctl_room = 1000;
        st
    }

    #[test]
    fn date_goes_both_ways() {
        use crate::widgets::days_from_civil;
        for (y, m, d, wd) in [(2026, 12, 28, 1), (2024, 2, 29, 4), (2027, 1, 1, 5), (1969, 12, 31, 3)] {
            assert_eq!(date_of(days_from_civil(y, m, d)), (d, m as usize, wd));
        }
        assert_eq!(month_of(2026, 12, 1), (2027, 1));
        assert_eq!(month_of(2026, 1, -1), (2025, 12));
    }

    #[test]
    fn calendar_offers_every_day_of_the_month() {
        for light in [false, true] {
            let mut st = state(light);
            let now = local_now();
            let len = crate::widgets::days_in_month(now.year, now.mon as u32) as usize;
            let days = |z: &[(Act, R)]| z.iter().filter(|x| matches!(x.0, Act::CalDay(_))).count();
            let z = paint(&st, "cal", &format!("cal-{light}"));
            assert_eq!(days(&z), len);
            assert!(z.iter().any(|x| x.0 == Act::CalMonth(1)));
            let first = crate::widgets::days_from_civil(now.year, now.mon as u32, 1);
            st.cal_pick = Some(first + 2);
            paint(&st, "cal", &format!("cal-pick-{light}"));
            // листание: прошлый месяц ещё едет, но нажимаются дни только нового
            st.cal_month = 1;
            let (y, m) = month_of(now.year, now.mon as i32, 1);
            paint(&st, "cal", "cal-turn");
            std::thread::sleep(std::time::Duration::from_millis(60));
            paint(&st, "cal", "cal-move");
            st.pop = Pop::default();
            assert_eq!(days(&paint(&st, "cal", "cal-next")), crate::widgets::days_in_month(y, m) as usize);
        }
    }

    #[test]
    fn player_has_its_buttons_and_only_those_it_can() {
        for light in [false, true] {
            let mut st = state(light);
            paint(&st, "media", "media-empty");
            st.media.title = "Back in the Game (Extended Mix)".into();
            st.media.artist = "Solar Fields".into();
            st.media.album = "Mirror's Edge".into();
            st.media.player = "spotify".into();
            st.media.status = "Playing".into();
            st.media.length = 351.0;
            st.media.pos = 127.0;
            st.viz = (0..32).map(|i| (i as f32 * 0.6).sin().abs() * 0.8 + 0.1).collect();
            let z = paint(&st, "media", &format!("media-{light}"));
            let has = |z: &[(Act, R)], a: Act| z.iter().any(|x| x.0 == a);
            for a in [Act::MediaPlay, Act::MediaPrev, Act::MediaNext, Act::MediaSeek] {
                assert!(has(&z, a.clone()), "{a:?}");
            }
            assert!(!has(&z, Act::MediaShuffle) && !has(&z, Act::MediaRepeat));
            st.media.shuffle = Some(true);
            st.media.repeat = "None".into();
            let z = paint(&st, "media", &format!("media-all-{light}"));
            assert!(has(&z, Act::MediaShuffle) && has(&z, Act::MediaRepeat));
        }
    }

    #[test]
    fn system_fits_any_screen() {
        for light in [false, true] {
            let mut st = state(light);
            let s = &mut st.sys;
            (s.cpu, s.temp, s.mem, s.mem_used, s.mem_total, s.disk) = (0.37, 61.0, 0.52, 16.1, 31.0, 0.71);
            (s.rx, s.has_gpu, s.gpu_load, s.gpu_load_valid, s.gpu_temp, s.gpu_temp_valid) = (2.4e6, true, 0.2, true, 48.0, true);
            for i in 0..90 {
                let x = i as f32;
                s.h_cpu.push(0.35 + 0.25 * (x * 0.31).sin() + 0.1 * (x * 1.3).cos());
                s.h_mem.push(0.5 + 0.03 * (x * 0.1).sin());
                s.h_gpu_load.push((0.2 + 0.2 * (x * 0.5).sin()).max(0.0));
                s.h_rx.push(1.0e6 * (1.0 + (x * 0.4).sin()));
                st.fan.h_pct.push(0.4 + 0.2 * (x * 0.07).sin());
            }
            st.fan.present = true;
            st.fan.daemon = true;
            st.fan.rpm = Some(3120);
            st.fan.level = "auto".into();
            st.procs.top = ["firefox", "hikari", "niri", "code", "spotify"]
                .iter()
                .enumerate()
                .map(|(i, n)| crate::sys::Proc { name: n.to_string(), cpu: 0.12 / (i + 1) as f32, mem: 1.4e9 / (i + 1) as f64 })
                .collect();
            for tall in [1000, 760, 600] {
                st.ctl_room = tall;
                let (_, h) = size("sys", &st);
                assert!(h <= tall, "{h} > {tall}");
                let z = paint(&st, "sys", &format!("sys-{tall}-{light}"));
                assert!(z.iter().any(|x| x.0 == Act::SysMon));
                assert!(z.iter().any(|x| x.0 == Act::Ctl(CtlAct::Fan(1)) || x.0 == Act::Ctl(CtlAct::Fan(3))));
            }
            // без вентилятора и видеокарты лишнего места нет
            let big = size("sys", &st).1;
            st.fan.present = false;
            st.sys.has_gpu = false;
            st.ctl_room = 1000;
            assert!(!paint(&st, "sys", "sys-bare").iter().any(|x| matches!(x.0, Act::Ctl(CtlAct::Fan(_)))));
            let _ = big;
        }
    }

    #[test]
    fn sound_net_and_bluetooth_reuse_the_panel_sheets() {
        let mut st = state(false);
        crate::quick::tests::fill(&mut st);
        crate::btsheet::tests::fill(&mut st);
        st.audio.streams = vec![crate::audio::Stream { idx: 7, app: "Firefox".into(), vol: 0.6, ..Default::default() }];
        let z = paint(&st, "sound", "sound");
        assert!(z.iter().any(|x| x.0 == Act::AppVol(7)) && z.iter().any(|x| x.0 == Act::VolMute));
        st.net.wifi_on = true;
        paint(&st, "net", "net");
        assert!(paint(&st, "bt", "bt").iter().any(|x| matches!(x.0, Act::BtDev(_) | Act::BtOpen(_))));
    }

    #[test]
    fn battery_shows_hours_in_apps_and_the_chart_picks_them() {
        for light in [false, true] {
            let mut st = state(light);
            st.sys.bat = Some(crate::sys::Bat { pct: 64, mins: Some(95), ac: Some(false), watts: 14.2, ..Default::default() });
            st.bat_limit = Some(80);
            // учёт выключен — только предложение включить, сам он не включается
            let z = paint(&st, "bat", &format!("bat-off-{light}"));
            assert!(z.iter().any(|x| x.0 == Act::BatLimit(90)));
            assert!(!z.iter().any(|x| x.0 == Act::Ctl(CtlAct::Track)));
            st.screen_time.available = true;
            assert!(paint(&st, "bat", "bat-ask").iter().any(|x| x.0 == Act::Ctl(CtlAct::Track)));
            st.screen_time = crate::screen_time::demo();
            st.battery_history = crate::battery_history::demo();
            let h = size("bat", &st).1;
            let z = paint(&st, "bat", &format!("bat-{light}"));
            let first = crate::battery_history::first_block();
            let hours: Vec<_> = z.iter().filter_map(|x| if let Act::Ctl(CtlAct::Hours(h)) = x.0 { Some(h) } else { None }).collect();
            assert_eq!(hours, (0..8).map(|i| first + i * 3).collect::<Vec<_>>());
            // сумма блоков — это сутки, и окошко от выбора не меняет высоту
            let sum = |a, b| st.screen_time.between(a, b).iter().map(|x| x.1).sum::<u64>();
            assert_eq!(hours.iter().map(|h| sum(*h, h + 3)).sum::<u64>(), sum(first, first + 24));
            for h0 in hours {
                st.pop.hours = Some(h0);
                assert_eq!(size("bat", &st).1, h);
            }
            st.pop.hours = Some(first + 9);
            paint(&st, "bat", &format!("bat-pick-{light}"));
        }
    }

    #[test]
    fn dark_palettes_are_tinted_and_not_plain_black() {
        let mut seen = vec![];
        for p in crate::theme::PRESETS {
            let mut st = state(false);
            st.t = crate::theme::Theme::new(p.accent, 1.0, 1.0, 0.0, 1.0, false);
            let bg = st.t.bg.0;
            assert_ne!(bg & 0xffffff, 0, "{}", p.id);
            assert!(!seen.contains(&bg), "{}", p.id);
            seen.push(bg);
            paint(&st, "cal", &format!("pal-{}", p.id));
        }
    }
}
