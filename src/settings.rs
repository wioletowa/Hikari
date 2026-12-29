// Настройки: обычное окно niri (app-id hikari-settings) — группы вкладок слева, содержимое
// справа. Всё применяется сразу и пишется в ~/.config/hikari/settings.json (его можно править
// и руками — шелл подхватит).
//
// Вкладка — строка в GROUPS: ключ, имя, значок, функция рисования и слова для поиска (каждая в
// своём модуле). Содержимое листается колесом: сколько его, узнаём по зонам, которые вкладка
// нарисовала (Canvas::reach), так что новая строка настроек сама удлиняет прокрутку.

use crate::app::{App, SKind, State};
pub use crate::bartab::BarEd;
use crate::font::PX;
use crate::gfx::{BoxStyle, C, R};
use crate::settabs::{
    tab_anim, tab_color, tab_dock, tab_look, tab_media, tab_notif,
    tab_place, tab_svc, tab_system,
};
use crate::setsearch;
use crate::ui::{Act, Cur, Ui};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};

/// наименьший размер окна: под него свёрстаны вкладки
pub const SIZE: (i32, i32) = (800, 600);
const SIDE_W: i32 = 184;
const ROW_H: i32 = 26;
const HEAD_H: i32 = 22;
/// шаг колеса, пикселей
const WHEEL: i32 = 48;

/// Umbriel не уменьшает окно ниже заявленного минимума. Оставить место под рамку и
/// зазоры, а на невысоком экране пользоваться штатной прокруткой вкладок и списка.
fn umbriel_window_size((w, h): (i32, i32), (side, bars): (i32, i32)) -> (i32, i32) {
    (
        w.saturating_sub(side).saturating_sub(32).clamp(600, SIZE.0),
        h.saturating_sub(bars).saturating_sub(48).clamp(240, SIZE.1),
    )
}

pub struct Tab {
    pub id: &'static str,
    pub name: &'static str,
    pub icon: &'static str,
    pub draw: fn(&mut Ui, &State, R),
    /// у вкладки свой список с прокруткой: общую не включать
    pub own_scroll: bool,
    /// что на вкладке, через запятую: по этим словам её находит поиск
    pub keys: &'static str,
}

pub(crate) const fn tab(
    id: &'static str,
    name: &'static str,
    icon: &'static str,
    draw: fn(&mut Ui, &State, R),
    keys: &'static str,
) -> Tab {
    Tab {
        id,
        name,
        icon,
        draw,
        own_scroll: false,
        keys,
    }
}

// Вкладка стола общая, но эти слова относятся только к модулю значков файлов.
const DESKTOP_KEYS: &[&str] = &["значки файлов", "скрытые файлы", "миниатюры", "строк в подписи"];

/// группы по смыслу: как выглядит, что на экране, звук, отдельные инструменты, система, сам шелл
pub const GROUPS: &[(&str, &[Tab])] = &[
    (
        "внешний вид",
        &[
            tab("color", "тема и цвет", "drop", tab_color, "палитра, акцент, свой цвет, светлая тема, тёмная тема, оттенки, насыщенность фона, плотность панелей, без прозрачности, прозрачность, размытие, программы в цветах палитры, свои шаблоны, Ghostty, Hyprland, рамки окон, палитра из обоев"),
            tab("look", "шрифты и значки", "eye", tab_look, "шрифт шелла, размер шрифта, значки в цвет палитры, стиль значков, плитки, стекло, кольцо, курсор, размер курсора"),
            tab("anim", "анимации", "reboot", tab_anim, "анимации, анимация закрытия, скорость анимаций, появление, размер клеток, размытие под панелями, строки развёртки"),
            tab("wall", "обои", "image", crate::wall::tab, "обои, монитор, общие обои, картинка, папка обоев, подгонка, окраска, затемнение, пиксельные клетки, смена обоев, wallhaven, ключ"),
            tab("wallfx", "эффекты обоев", "snow", crate::wallfx::tab, "монитор, общие эффекты, осадки, снег, дождь, гроза, листья, сакура, туман, свет, объекты на обоях, вырезка, глубина, ореол, кадров в секунду"),
        ],
    ),
    (
        "экран",
        &[
            tab("bar", "бар", "menu", crate::bartab::tab_bar, "бар, модули бара, телефон в баре, gpu, видеокарта, видеопамять, островок, форма бара, ширина, отступ, скругление, край экрана, карта экрана, бар слева, бар справа, бар сбоку, боковой бар, вертикальный бар, автоскрытие, поверх полноэкранного, полка, файлы, конвертер, конвертация, картинки из браузера, снятое"),
            tab("control", "панель управления", "faders", crate::ctltab::tab_control, "панель управления, правый щелчок по бару, плитки, перетаскивание, страницы, лента, ползунки, звук, яркость, микрофон, секунды, дата, uptime, кофеин, шестерёнка"),
            tab("dock", "док", "tile", tab_dock, "док, закреплённые, открытые программы, прыжок при запуске, подписи, кнопка лаунчера, корзина, прятать, при наведении, размер значков"),
            tab("desk", "рабочий стол", "screen", crate::desk::tab, "рабочий стол, виджеты, плотность сетки, редактор виджетов, часы, график, сеть, музыка, календарь, таймер, заметки, часы за объектом, подложка, расставить, шрифт виджетов"),
            tab("notif", "уведомления", "bell", tab_notif, "уведомления, не беспокоить, тихо при демонстрации, время на экране, пауза под курсором, срочные, история, карточки, место, картинки, osd, громкость, микрофон, яркость, подсветка клавиш, kbd, раскладка, caps lock, num lock, тачпад, touchpad, отступ"),
        ],
    ),
    (
        "звук и музыка",
        &[
            tab("sound", "звук", "speaker", crate::soundtab::tab, "звук, громкость программ, выход программы, микшер, pavucontrol, устройства, колонки, наушники, разъём, режим карты, HDMI, микрофон, уровень микрофона, слышать себя, запрет менять громкость микрофона, автоусиление, эквалайзер, басы, пресет, перезапустить звук, PipeWire, WirePlumber, перезапустить bluetooth"),
            tab("media", "плееры", "play", tab_media, "плеер в обзоре, перемотка, громкость, выбор плеера, на пустом столе, ширина плашки, обложки из сети, умная пауза, плееры, микшер, музыка, картинка в картинке, pip"),
        ],
    ),
    (
        "инструменты",
        &[
            tab("launcher", "лаунчер", "search", crate::launchset::tab, "лаунчер, приложения, калькулятор, курсы, единицы, перевод, питание, выполнить команду, ширина окна, терминал"),
            tab("clipboard", "буфер обмена", "copy", crate::clipboard::tab, "буфер обмена, история буфера, сколько хранить, приват режим, звёздочки, очистить историю"),
            tab("snap", "скриншоты", "camera", crate::snap::tab, "скриншоты, снимок, куда сохранять, папка, шаблон имени, лупа у курсора, курсор на снимке, уведомление, тулбар, панель инструментов, порядок инструментов"),
            tab("flow", "автоматизация", "faders", crate::flow_ui::tab, "Flow, автоматизация, правила, Automation, Rules, условия, расписание, Schedule, запуск программы"),
            tab("plugins", "плагины", "puzzle", crate::plugins::tab, "плагины, расширения, скрипты, модули бара, команды лаунчера, виджеты плагинов, папка плагинов"),
        ],
    ),
    (
        "система",
        &[
            tab("bt", "bluetooth", "bt", crate::bttab::tab, "bluetooth, блютуз, наушники, колонки, мышь, клавиатура, сопряжение, подключить, забыть, заряд"),
            #[cfg(feature = "connect-preview")]
            tab("connect", "телефон", "phone", crate::connect_ui::tab, "Hikari Connect, KDE Connect, Android, phone, телефон, сопряжение"),
            tab("system", "блокировка", "lock", tab_system, "заблокировать через, погасить экран, простой, блокировка, процессы, экранное время, screen time, учёт, приватность"),
            tab("place", "место и погода", "snow", tab_place, "ночной свет, wlsunset, температура, координаты, закат, восход, погода, город, единицы"),
            tab("games", "игры", "play", crate::games::tab, "игры, не беспокоить в играх, steam, gamescope, app-id"),
            tab("svc", "язык и службы", "gear", tab_svc, "язык, english, русский, сервер уведомлений, трей, mako, dunst, перечитать"),
        ],
    ),
];

/// все вкладки групп подряд (страница «о шелле» — отдельно, about::TABS)
pub fn tabs() -> impl Iterator<Item = &'static Tab> {
    GROUPS
        .iter()
        .flat_map(|g| g.1.iter())
        .filter(|t| tab_on(t.id))
}

/// вкладка модуля, что не собран (features.rs), — не показывать
pub fn tab_on(id: &str) -> bool {
    // плитки, страницы и ползунки прежней панели управления: её больше нет
    (id != "control" || crate::control::OLD_PAGES)
        && (id != "launcher" || crate::features::LAUNCHER)
        && (id != "clipboard" || crate::features::CLIPBOARD)
        && (id != "snap" || crate::features::SNAP)
        && (id != "wallfx" || crate::features::WEATHER)
}

/// подходит ли вкладка под поиск: Some(что нашлось — слово с вкладки или "" по имени)
pub fn search_hit(t: &Tab, q: &str) -> Option<&'static str> {
    if q.is_empty() {
        return Some("");
    }
    if t.name.to_lowercase().contains(q) || crate::i18n::tr(t.name).to_lowercase().contains(q) {
        return Some("");
    }
    let keys = t.keys.split(", ");
    let file_keys = DESKTOP_KEYS
        .iter()
        .copied()
        .filter(|_| t.id == "desk" && crate::features::DESKTOP);
    keys.chain(file_keys)
        .find(|k| k.to_lowercase().contains(q) || crate::i18n::tr(k).to_lowercase().contains(q))
}

/// вкладки, что видны в сайдбаре сейчас (с учётом поиска)
pub fn visible(st: &State) -> Vec<&'static Tab> {
    let q = st.set_search.text.trim().to_lowercase();
    if st.set_new {
        return crate::setnew::all()
            .filter(|t| search_hit(t, &q).is_some())
            .collect();
    }
    tabs()
        .chain(crate::about::TABS)
        .filter(|t| search_hit(t, &q).is_some())
        .collect()
}

/// вкладка по ключу (из IPC)
pub fn find(id: &str) -> Option<&'static Tab> {
    // вкладки, что влились в другие: старые имена из биндов и скриптов работают
    let id = match id {
        "ovm" => "media",
        "osd" => "notif",
        "backups" => "config",
        _ => id,
    };
    tabs().chain(crate::about::TABS).find(|t| t.id == id)
}

/// где рисовать содержимое (видимая часть) — общее для рисования и колеса
fn body_rect(w: i32, h: i32, stab: &str) -> R {
    // над вкладками «о шелле» — полоса корешков, она не листается
    let top = if crate::about::has(stab) { crate::about::STRIP_H } else { 0 };
    R::new(1 + SIDE_W + 20, 48 + top, w - SIDE_W - 1 - 48, h - 64 - top)
}

fn side_rect(h: i32) -> R {
    R::new(1, 31, SIDE_W, h - 32)
}

/// поле поиска над списком вкладок
const SEARCH_H: i32 = 42;

/// кнопка «о шелле» под списком
const NEWS_H: i32 = 38;

/// список вкладок под полем поиска (листается)
fn list_rect(h: i32) -> R {
    let s = side_rect(h);
    R::new(s.x, s.y + SEARCH_H, s.w, s.h - SEARCH_H - NEWS_H)
}

/// прокрутка открытой вкладки (сдвиг запомнен для неё; другая вкладка начинается сверху)
pub fn scroll_of(st: &State) -> i32 {
    // только что долистали к подсвеченной строке (news.rs) — App ещё не перенёс в sscroll
    if let Some(o) = st.flash_off.get() {
        return o;
    }
    if st.sscroll.1 == st.stab {
        st.sscroll.0
    } else {
        0
    }
}

/// полоса прокрутки: клетки дорожки и бегунок
pub(crate) fn scrollbar(ui: &mut Ui, r: R, view: i32, full: i32, at: i32) {
    let t = ui.t;
    if full <= view {
        return;
    }
    ui.cv
        .fill(R::new(r.x + 1, r.y, 2, r.h), t.border.alpha(0.5));
    let th = (r.h * view / full).max(18);
    let ty = r.y + (r.h - th) * at / (full - view).max(1);
    ui.cv.fill(R::new(r.x, ty, 4, th), t.red);
}

/// вкладки с красным значком «эксперимент»
pub(crate) const EXPERIMENTAL: &[&str] = &["flow", "config", "plugins", "sound"];
/// красный значка и подсказки: свой, а не темы — t.red это акцент, он бывает любым
const ALERT: C = C(0xffd21a31);
const WHITE: C = C(0xffffffff);

pub(crate) fn experimental(ui: &mut Ui, m: R) {
    ui.cv.pxbox(m, &BoxStyle::new(ALERT, crate::theme::CLEAR));
    ui.cv.fill(R::new(m.x + 6, m.y + 3, 2, 5), WHITE);
    ui.cv.fill(R::new(m.x + 6, m.y + 9, 2, 2), WHITE);
}

pub fn draw(ui: &mut Ui, st: &State, w: i32, h: i32) {
    let t = ui.t;
    let fr = R::new(0, 0, w, h);
    // окно, а не панель: без тени, на всю поверхность; размытие под всем окном (у панелей его
    // просит тень pxbox, у окна тени нет)
    if t.glass_bg().a() < 255 {
        ui.cv.blur_rect(fr, 0);
    }
    ui.cv.fill(fr, t.glass_bg());
    ui.zone(fr, Act::Block, Cur::Default);
    let sub = crate::tf!(
        "hikari {} · {:.0} МБ",
        "hikari {} · {:.0} MB",
        env!("CARGO_PKG_VERSION"),
        st.rss
    );
    ui.header(R::new(1, 1, fr.w - 2, 30), "gear", "настройки", &sub);
    // за заголовок окно двигает niri (крестик зарегистрирован позже — он сверху)
    ui.zone(R::new(1, 1, fr.w - 2, 30), Act::MDrag, Cur::Default);
    ui.ghost(R::new(fr.right() - 28, 5, 24, 22), "close", Act::Settings);
    let back = crate::i18n::tr("новые настройки");
    let bw = ui.w(PX, back) + 24;
    ui.button(
        R::new(fr.right() - 36 - bw, 5, bw, 22),
        back,
        "",
        crate::ui::Tone::Plain,
        false,
        true,
        Act::Upd("dbg_set_new"),
    );
    // вкладки группами; список длиннее окна — листается колесом. Сверху поиск: оставляет
    // вкладки, где есть такое слово, и пишет под именем, что нашлось
    let side = side_rect(h);
    ui.cv.fill(side, t.panel.alpha(0.5));
    ui.cv
        .fill(R::new(side.right(), side.y, 1, side.h), t.border);
    ui.zone(side, Act::SSideScroll, Cur::Default);
    let focused = st.field_focus == Some("set_search");
    ui.field(
        R::new(side.x + 8, side.y + 8, side.w - 16, 26),
        &st.set_search,
        "поиск настроек",
        focused,
        false,
        Act::SField("set_search"),
    );
    let list = list_rect(h);
    let q = st.set_search.text.trim().to_lowercase();
    ui.cv.push_clip(list);
    let mut y = list.y + 2 - st.stab_scroll.get();
    let mut any = false;
    let mut alert = None;
    let hits = setsearch::hits(st, &q);
    let mut index = 0;
    if !hits.is_empty() {
        any = true;
        ui.text_in(PX, R::new(side.x + 14, y, side.w - 24, HEAD_H), crate::i18n::select("настройки", "settings"), t.text_faint);
        y += HEAD_H;
        for id in hits {
            let e = setsearch::ENTRIES[id];
            let Some(tab) = find(e.tab) else { continue };
            let r = R::new(side.x + 8, y, side.w - 16, 40);
            let active = (focused && st.search_pos == index)
                || st.search_focus.and_then(|f| f.entry(st).map(|_| f.id)) == Some(id);
            if active || ui.hover(r) {
                ui.cv.pxbox(r, &BoxStyle::new(t.selection.alpha(if active { 1.0 } else { 0.45 }), crate::theme::CLEAR));
            }
            ui.cv.icon(tab.icon, r.x + 5, r.y + 5, 2, t.red);
            let label = ui.f.elide(PX, e.label(), r.w - 27);
            ui.cv.text_in(ui.f, PX, R::new(r.x + 24, r.y + 1, r.w - 26, 22), &label, t.text);
            ui.text_in(PX, R::new(r.x + 24, r.y + 22, r.w - 26, 16), tab.name, t.text_faint);
            ui.zone(r, Act::SSearchHit(id), Cur::Pointer);
            y += 42;
            index += 1;
        }
        y += 8;
    }
    // «о шелле» стоит под списком своей кнопкой, но поиск находит и её вкладки
    let found = [("о шелле", crate::about::TABS)];
    let extra = if q.is_empty() { &[][..] } else { &found[..] };
    for (gname, tabs) in GROUPS.iter().chain(extra) {
        let hits: Vec<(&Tab, &str)> = tabs
            .iter()
            .filter(|t| tab_on(t.id))
            .filter_map(|t| search_hit(t, &q).map(|k| (t, k)))
            .collect();
        if hits.is_empty() {
            continue;
        }
        any = true;
        ui.text_in(
            PX,
            R::new(side.x + 14, y, side.w - 22, HEAD_H - 4),
            gname,
            t.text_faint,
        );
        y += HEAD_H;
        for (tb, key) in hits {
            let rh = if key.is_empty() {
                ROW_H - 2
            } else {
                ROW_H + 14
            };
            let r = R::new(side.x + 8, y, side.w - 16, rh);
            let sel = if focused && !q.is_empty() { st.search_pos == index } else { st.stab == tb.id };
            index += 1;
            let hov = ui.hover(r);
            if sel {
                ui.cv.pxbox(r, &BoxStyle::new(t.red, crate::theme::CLEAR));
            } else if hov {
                ui.cv.pxbox(r, &BoxStyle::new(t.surface, crate::theme::CLEAR));
            }
            let fg = if sel {
                t.on_accent
            } else if hov {
                t.text
            } else {
                t.text_dim
            };
            ui.cv.icon(
                tb.icon,
                r.x + 8,
                r.y + (ROW_H - 2 - 14) / 2,
                2,
                fg,
            );
            ui.text_in(PX, R::new(r.x + 30, r.y, r.w - 34, ROW_H - 2), tb.name, fg);
            if !key.is_empty() {
                ui.text_in(
                    PX,
                    R::new(r.x + 30, r.y + ROW_H - 6, r.w - 34, 16),
                    key,
                    t.text_faint,
                );
            }
            ui.zone(r, Act::STab(tb.id), Cur::Pointer);
            if EXPERIMENTAL.contains(&tb.id) {
                let m = R::new(r.right() - 20, r.y + (ROW_H - 2 - 14) / 2, 14, 14);
                experimental(ui, m);
                // своя зона: наведение перерисовывает окно, щелчок открывает ту же вкладку
                ui.zone(m, Act::STab(tb.id), Cur::Pointer);
                if ui.hover(m) && ui.hover(list) {
                    alert = Some(m);
                }
            }
            y += rh + 2;
        }
        y += 8;
    }
    if !any {
        ui.text_in(
            PX,
            R::new(side.x + 14, y, side.w - 22, 20),
            "ничего не нашлось",
            t.text_faint,
        );
        y += 24;
    }
    let side_full = y + st.stab_scroll.get() - list.y;
    st.stab_h.set(side_full);
    ui.cv.pop_clip();
    scrollbar(
        ui,
        R::new(list.right() - 5, list.y + 2, 4, list.h - 4),
        list.h,
        side_full,
        st.stab_scroll.get(),
    );
    // «о шелле» — под списком, отделена чертой
    let nb = R::new(side.x, list.bottom(), side.w, NEWS_H);
    ui.cv.fill(R::new(nb.x, nb.y, nb.w, 1), t.border);
    crate::about::side_button(ui, st, R::new(nb.x + 8, nb.y + 6, nb.w - 16, ROW_H));
    // содержимое: фон-зона для колеса, вкладка со сдвигом, полоса прокрутки справа
    let body = body_rect(w, h, st.stab);
    let tb = find(st.stab).unwrap_or(&GROUPS[0].1[0]);
    let flash = st.flash.filter(|_| crate::news::flashing(st)).map(|f| f.0);
    let focus = st.search_focus.and_then(|f| f.entry(st).map(|e| (f, e)));
    let seek = st.search_seek.replace(false);
    let news_seek = st.flash_seek.replace(false);
    // Пробный проход без рисования только по выбранной вкладке, один раз на переход.
    // После сворачивания палитры прежний сдвиг иногда указывает за конец Flow.
    // Меряем изменившуюся страницу только один раз, до рисования и регистрации зон.
    let reflow = st.stab == "flow" && st.flow_ui.take_scroll_reflow() && scroll_of(st) > 0;
    if !tb.own_scroll && ((seek && focus.is_some()) || (news_seek && flash.is_some()) || reflow) {
        let (n0, bl) = (ui.zones.len(), ui.cv.blur.len());
        let anim = ui.anim;
        ui.cv.probe = true;
        ui.cv.reach = i32::MIN;
        ui.cv.push_clip(R::new(0, 0, 0, 0));
        (tb.draw)(ui, st, body);
        ui.cv.pop_clip();
        ui.cv.probe = false;
        let full = if ui.cv.reach == i32::MIN { body.h } else { (ui.cv.reach + 12 - body.y).max(body.h) };
        let zones = &ui.zones[n0..];
        let r = if seek { focus.and_then(|(_, e)| e.rect(zones)) } else if news_seek && flash.is_some() {
            zones.iter().find(|z| crate::news::act_key(&z.act) == flash).map(|z| z.r)
        } else { None };
        ui.zones.truncate(n0);
        ui.cv.blur.truncate(bl);
        ui.anim = anim;
        if let Some(r) = r {
            st.flash_off.set(Some((r.y - ui.cv.oy - body.y - body.h / 3).clamp(0, full - body.h)));
        } else if reflow && scroll_of(st) > full - body.h {
            st.flash_off.set(Some(full - body.h));
        }
    }
    let off = if tb.own_scroll { 0 } else { scroll_of(st) };
    ui.zone(
        R::new(
            side.right() + 1,
            31,
            fr.right() - side.right() - 2,
            fr.h - 32,
        ),
        Act::SScroll,
        Cur::Default,
    );
    if crate::about::has(st.stab) {
        alert = alert.or(crate::about::strip(ui, st, R::new(body.x, 42, body.w, 0)));
    }
    ui.cv
        .push_clip(R::new(body.x - 4, body.y - 4, body.w + 8, body.h + 8));
    ui.cv.reach = i32::MIN;
    let n0 = ui.zones.len();
    (tb.draw)(ui, st, R::new(body.x, body.y - off, body.w, body.h));
    // рамка акцентом вокруг строки, к которой привела ссылка, — мигает пару секунд
    if let Some(key) = flash {
        let hit = ui.zones[n0..]
            .iter()
            .find(|z| crate::news::act_key(&z.act) == Some(key))
            .map(|z| z.r);
        if let (Some(z), true) = (hit, crate::news::flash_on(st)) {
            let r = R::new(z.x - ui.cv.ox - 4, z.y - ui.cv.oy - 4, z.w + 8, z.h + 8);
            for q in [
                R::new(r.x, r.y, r.w, 2),
                R::new(r.x, r.bottom() - 2, r.w, 2),
                R::new(r.x, r.y, 2, r.h),
                R::new(r.right() - 2, r.y, 2, r.h),
            ] {
                ui.cv.fill(q, t.red);
            }
        }
    }
    // вкладка ничего не нарисовала (reach не сдвинулся с MIN) — высота окна, без переполнения
    let full = if tb.own_scroll || ui.cv.reach == i32::MIN {
        body.h
    } else {
        (ui.cv.reach + off + 12 - body.y).max(body.h)
    };
    st.sscroll_h.set(full);
    ui.cv.pop_clip();
    if let Some((f, e)) = focus {
        if let Some(r) = e.rect(&ui.zones[n0..]) {
            setsearch::glow(ui, st, f, r, body);
        }
    }
    scrollbar(
        ui,
        R::new(body.right() + 18, body.y, 4, body.h),
        body.h,
        full,
        off,
    );
    crate::dropdown::draw(ui, st, &SKind::Settings, w, h);
    // подсказка красного значка — справа от него, поверх вкладки
    if let Some(m) = alert {
        let s = crate::i18n::select(
            "Экспериментальная функция. Об ошибках сообщать на GitHub",
            "Experimental feature. Report bugs on GitHub",
        );
        // справа от значка; у вкладок «о шелле» места там нет — под ним
        let tw = ui.f.width(PX, s) + 18;
        let r = if m.right() + 8 + tw <= w {
            R::new(m.right() + 8, m.cy() - 12, tw, 24)
        } else {
            R::new((w - tw - 8).max(0), m.bottom() + 8, tw, 24)
        };
        ui.cv.pxbox(r, &BoxStyle::new(ALERT, ALERT.lerp(WHITE, 0.3)).shadow(3));
        ui.cv.text_in(ui.f, PX, R::new(r.x + 9, r.y + 1, r.w - 10, 22), s, WHITE);
    }
}

impl App {
    /// окно настроек сейчас: размер от niri (не открыто — наименьший)
    fn settings_size(&self) -> (i32, i32) {
        self.surfs
            .values()
            .find(|s| s.kind == SKind::Settings)
            .map_or(SIZE, |s| (s.w, s.h))
    }

    /// открыть окно настроек (открыто — закрыть)
    pub fn toggle_settings(&mut self) {
        if self.st.settings_shown {
            self.close_settings();
        } else {
            self.open_settings();
        }
    }

    pub fn open_settings(&mut self) {
        if self.st.locked || self.st.settings_shown {
            return;
        }
        self.close_popup();
        self.close_menu();
        // железо — заранее: пока дойдут до «о шелле», оно уже прочитано
        self.about_load();
        self.tab_probe();
        self.st.hex.set(&self.st.set.accent.clone());
        if self.st.sel_widget == 0 {
            self.st.sel_widget = self.st.set.widgets.first().map(|w| w.id).unwrap_or(0);
        }
        let size = if crate::features::UMBRIEL {
            let out = self.focus_out();
            let (bt, br, bb, bl) = self.bar_reserve(&out);
            let mut reserved = (bl + br, bt + bb);
            if self.st.set.dock_hide == "never" {
                if let Some(dock) = self.find_on(&SKind::Dock, &out).and_then(|id| self.surfs.get(&id)) {
                    let panel = crate::dock::panel(&self.st, dock.w, dock.h);
                    let margin = self.st.set.dock_margin;
                    if matches!(self.st.set.dock_side.as_str(), "left" | "right") {
                        reserved.0 += panel.w + margin;
                    } else {
                        reserved.1 += panel.h + margin;
                    }
                }
            }
            umbriel_window_size(self.output_size(&out), reserved)
        } else {
            let out = self.focus_out();
            let (bt, br, bb, bl) = self.bar_reserve(&out);
            let (ow, oh) = self.output_size(&out);
            if self.st.set_new {
                crate::setnew::window_size((ow - bl - br, oh - bt - bb))
            } else {
                SIZE
            }
        };
        let min = if self.st.set_new {
            (size.0.min(crate::setnew::MIN.0), size.1.min(crate::setnew::MIN.1))
        } else {
            size
        };
        self.st.settings_shown = self
            .mk_window(SKind::Settings, "hikari-settings", "настройки", size, min)
            .is_some();
        self.sound_sync();
        self.dirty(&SKind::Bar);
        self.fxprev_changed();
    }

    pub fn close_settings(&mut self) {
        #[cfg(all(feature = "connect-preview", target_os = "linux"))]
        self.connect_discovery_reset();
        self.st.flow_ui.leave_page();
        self.hot_stop();
        self.dismiss_notif_test();
        for id in self.find(&SKind::Settings) {
            self.destroy(id);
        }
        self.st.settings_shown = false;
        // прежнее окно открывают на раз: в следующий раз снова новое
        self.st.set_new = true;
        self.sound_sync();
        self.st.screen_time.clear_pending = false;
        self.st.search_focus = None;
        self.st.search_seek.set(false);
        if self.st.config_path_mode.is_some() {
            self.config_path_cancel();
        }
        self.st.field_focus = None;
        self.st.drop = None;
        // окошки поверх вкладки закрываются вместе с окном; вкладка, зона и прокрутка остаются
        self.st.bar_ed.gear = None;
        self.st.bar_ed.add = None;
        self.st.isl_ed.gear = None;
        self.st.isl_ed.add = false;
        self.st.isl_ed.slot_add = None;
        // код настроек велик, а нужен изредка: через полминуты — из памяти
        self.shed_at = Some(std::time::Instant::now() + std::time::Duration::from_secs(30));
        self.dirty(&SKind::Bar);
    }

    /// колесо над вкладкой: листать, если есть куда (true — пролистали)
    pub fn settings_scroll(&mut self, d: i32) -> bool {
        self.drop_close();
        let (w, h) = self.settings_size();
        let view = if self.st.set_new {
            crate::setnew::body_rect(w, h).h
        } else {
            body_rect(w, h, self.st.stab).h
        };
        let max = (self.st.sscroll_h.get() - view).max(0);
        if max == 0 || !self.st.set_new && find(self.st.stab).is_some_and(|t| t.own_scroll) {
            return false;
        }
        let at = (scroll_of(&self.st) + d * WHEEL).clamp(0, max);
        self.st.flash_off.set(None);
        self.st.sscroll = (at, self.st.stab);
        self.dirty_panels();
        true
    }

    /// При навигации с клавиатуры не оставлять выбранную строку за краем списка.
    fn show_search_result(&mut self, q: &str, first: usize) {
        if self.st.set_new {
            return;
        }
        let list = list_rect(self.settings_size().1);
        let pos = self.st.search_pos;
        let mut y = 2;
        let item = if pos < first {
            Some((y + HEAD_H + pos as i32 * 42, 42))
        } else {
            if first > 0 { y += HEAD_H + first as i32 * 42 + 8; }
            let mut i = first;
            let mut target = None;
            'groups: for (_, tabs) in GROUPS {
                let hits: Vec<&str> = tabs.iter().filter(|t| tab_on(t.id)).filter_map(|t| search_hit(t, q)).collect();
                if hits.is_empty() { continue; }
                y += HEAD_H;
                for hit in hits {
                    let h = if hit.is_empty() { ROW_H } else { ROW_H + 16 };
                    if i == pos { target = Some((y, h)); break 'groups; }
                    i += 1;
                    y += h;
                }
                y += 8;
            }
            target
        };
        if let Some((y, h)) = item {
            self.st.stab_scroll.set(self.st.stab_scroll.get().clamp((y + h - list.h).max(0), y));
        }
    }

    /// колесо над списком вкладок
    pub fn settings_side_scroll(&mut self, d: i32) {
        let (w, h) = self.settings_size();
        let list = if self.st.set_new { crate::setnew::list_rect(w, h) } else { list_rect(h) };
        let max = (self.st.stab_h.get() - list.h).max(0);
        self.st.stab_scroll.set((self.st.stab_scroll.get() + d * WHEEL).clamp(0, max));
        self.dirty_panels();
    }
}

pub fn title(ui: &mut Ui, x: i32, y: i32, w: i32, s: &str) -> i32 {
    let t = ui.t;
    ui.text_in(PX, R::new(x, y + 6, w, 20), s, t.text_dim);
    y + 34
}

/// число в пикселях: ‹ значение › — щелчок по стрелке или колесо меняют на шаг
pub fn num_btn(ui: &mut Ui, r: R, label: &str, v: i32, key: &'static str) {
    let t = ui.t;
    let hov = ui.hover(r);
    ui.cv.pxbox(
        r,
        &BoxStyle::new(
            if hov { t.surface_hi } else { t.surface },
            if hov { t.red } else { t.border },
        )
        .bevel(true),
    );
    ui.text_in(PX, R::new(r.x + 8, r.y, r.w - 80, r.h), label, t.text_dim);
    ui.zone(r, Act::SNum(key, 1), Cur::Pointer);
    let (l, rr) = (
        R::new(r.right() - 72, r.y + 2, 16, r.h - 4),
        R::new(r.right() - 18, r.y + 2, 16, r.h - 4),
    );
    for (b, icon) in [(l, "left"), (rr, "right")] {
        ui.cv.icon(
            icon,
            b.x + 1,
            b.cy() - 7,
            2,
            if ui.hover(b) { t.ember } else { t.red },
        );
    }
    ui.zone(l, Act::SNum(key, -1), Cur::Pointer);
    ui.zone(rr, Act::SNum(key, 1), Cur::Pointer);
    ui.cv.text_center(
        ui.f,
        PX,
        R::new(l.right(), r.y, rr.x - l.right(), r.h),
        &format!("{v}"),
        t.text,
    );
}

/// кнопка выбора: подпись слева, значение справа; подписи — всё место, что значение не заняло
pub fn opt_btn(ui: &mut Ui, r: R, label: &str, val: &str, act: Act) {
    let t = ui.t;
    let hov = ui.hover(r);
    ui.cv.pxbox(
        r,
        &BoxStyle::new(
            if hov { t.surface_hi } else { t.surface },
            if hov { t.red } else { t.border },
        )
        .bevel(true),
    );
    // значение не наезжает на подпись: длинное — с многоточием, подписи — не меньше трети
    let lw = ui.f.width(PX, (ui.tr)(label)).min(r.w / 3);
    let room = r.w - 32 - lw - 12;
    let tv = (ui.tr)(val).to_string();
    let v = if ui.f.width(PX, &tv) > room {
        ui.f.elide(PX, &tv, room)
    } else {
        tv
    };
    let vw = ui.f.width(PX, &v);
    ui.text_in(
        PX,
        R::new(r.x + 8, r.y, r.w - 32 - vw - 12, r.h),
        label,
        t.text_dim,
    );
    ui.cv
        .text_right(ui.f, PX, R::new(r.x, r.y, r.w - 24, r.h), &v, t.text);
    // список — стрелка вниз, переход (шрифты) — вправо
    ui.cv.icon(
        if matches!(act, Act::Drop(k) if !crate::dropdown::pair(k))
            || matches!(act, Act::Sound(crate::soundtab::SndAct::Pick(_)))
        {
            "down"
        } else {
            "right"
        },
        r.right() - 18,
        r.cy() - 7,
        2,
        t.red,
    );
    ui.zone(r, act, Cur::Pointer);
}


impl App {
    /// при открытии вкладки: что ей нужно, читается с диска
    pub fn tab_probe(&mut self) {
        if self.st.stab != "flow" { self.st.flow_ui.leave_page(); }
        self.sound_sync();
        self.shelf_demo_sync();
        self.hot_stop();
        self.hot_refresh();
        if self.st.stab == "config" {
            self.bak_refresh();
        }
        if self.st.stab == "about" {
            self.about_opened();
        }
        if self.st.stab == "games" {
            self.st.game_field.set(&self.st.set.game_apps);
        }
    }

    pub fn settings_key(&mut self, e: &KeyEvent) {
        if self.hot_key(e) || self.flow_key(e) { return; }
        if self.st.drop.is_some() && e.keysym == Keysym::Escape {
            return self.drop_close();
        }
        if let Some(f) = self.st.field_focus {
            match e.keysym {
                Keysym::Escape => {
                    // поиск: Esc сначала стирает, потом уходит из поля
                    if f == "config_path" {
                        self.config_path_cancel();
                    } else if f == "set_search" && !self.st.set_search.text.is_empty() {
                        self.st.set_search.set("");
                        self.st.stab_scroll.set(0);
                        self.st.search_pos = 0;
                    } else {
                        self.st.field_focus = None;
                    }
                }
                Keysym::Return | Keysym::KP_Enter if f == "set_search" => {
                    let q = self.st.set_search.text.trim().to_lowercase();
                    let hits = setsearch::hits(&self.st, &q);
                    let pos = self.st.search_pos;
                    if let Some(&id) = hits.get(pos) {
                        self.search_go(id);
                    } else if let Some(t) = visible(&self.st).get(pos.saturating_sub(hits.len())) {
                        self.settings_click(&Act::STab(t.id));
                    }
                    self.st.field_focus = None;
                }
                Keysym::Down | Keysym::Up if f == "set_search" && !self.st.set_search.text.trim().is_empty() => {
                    let q = self.st.set_search.text.trim().to_lowercase();
                    let n_hits = setsearch::hits(&self.st, &q).len();
                    let n = n_hits + visible(&self.st).len();
                    if n > 0 {
                        let p = self.st.search_pos.min(n - 1);
                        self.st.search_pos = (p + if e.keysym == Keysym::Down { 1 } else { n - 1 }) % n;
                        self.show_search_result(&q, n_hits);
                    }
                }
                Keysym::Down | Keysym::Up | Keysym::Tab | Keysym::ISO_Left_Tab
                    if f == "set_search" =>
                {
                    self.st.field_focus = None;
                    return self.settings_key(e);
                }
                Keysym::Return | Keysym::KP_Enter => {
                    if f == "config_path" {
                        self.config_path_submit();
                    } else if f == "hex" {
                        self.apply_hex();
                    } else if f == "fx_hex" {
                        self.settings_click(&Act::SCycle("fx_hex_apply"));
                    } else if f == "game_search" {
                        self.st.field_focus = None;
                    } else if f == "game_apps" {
                        self.settings_click(&Act::SCycle("game_apply"));
                    } else if f == "night_geo" {
                        self.settings_click(&Act::SCycle("geo_apply"));
                    } else if f == "weather_city" {
                        self.settings_click(&Act::SCycle("weather_apply"));
                    } else if f == "wh_key" {
                        self.settings_click(&Act::SCycle("wh_key_apply"));
                    } else if f == "shelf_dir" {
                        self.st.field_focus = None;
                    } else if f == "wh_dir" {
                        self.settings_click(&Act::SCycle("wh_dir_apply"));
                    } else if f == "shot_path" {
                        self.settings_click(&Act::SCycle("shot_path_apply"));
                    } else if f == "font_search" {
                        self.font_first();
                    } else if f.starts_with("launcher.") {
                        self.launch_field_apply(f);
                    } else if f == "plugin_param" {
                        self.plug_field_apply();
                    } else if f == "launcher_cmd" {
                        self.settings_click(&Act::SCycle("launcher_apply"));
                    } else {
                        self.settings_click(&Act::SCycle("wall_apply"));
                    }
                }
                _ => {
                    let mods = self.mods;
                    let field = match f {
                        "hex" => &mut self.st.hex,
                        "fx_hex" => &mut self.st.fx_hex,
                        "game_apps" => &mut self.st.game_field,
                        "game_search" => &mut self.st.game.search,
                        "night_geo" => &mut self.st.geo_field,
                        "weather_city" => &mut self.st.weather_field,
                        "launcher_cmd" => &mut self.st.launcher_field,
                        "plugin_param" => &mut self.st.plug_field,
                        f if f.starts_with("launcher.") => &mut self.st.lset.edit,
                        "font_search" => &mut self.st.font_search,
                        "set_search" => &mut self.st.set_search,
                        "wh_key" => &mut self.st.wh_key_field,
                        "wh_dir" => &mut self.st.wh_dir_field,
                        "shot_path" => &mut self.st.shot_path_field,
                        "shelf_dir" => &mut self.st.shelf_dir_field,
                        "config_path" => &mut self.st.config_path,
                        _ => &mut self.st.wall_field,
                    };
                    App::edit_field(field, e, &mods);
                    // кнопки «применить» у этой строки нет: набранное действует сразу
                    if f == "shelf_dir" {
                        self.st.set.shelf_dir = self.st.shelf_dir_field.text.trim().into();
                    }
                    // поиск сменился — список с начала
                    if f == "game_search" {
                        self.st.sscroll = (0, "games");
                    }
                    if f == "font_search" {
                        self.st.font_scroll = 0;
                    }
                    if f == "set_search" {
                        self.st.stab_scroll.set(0);
                        self.st.search_pos = 0;
                    }
                }
            }
            self.dirty_panels();
            return;
        }
        if self.st.stab == "notif" && self.st.drop.is_none() && !self.mods.ctrl && !self.mods.alt {
            let f = self.st.notif_settings_focus;
            match e.keysym {
                Keysym::Tab | Keysym::ISO_Left_Tab => {
                    let back = self.mods.shift || e.keysym == Keysym::ISO_Left_Tab;
                    if f == 2 && !back {
                        self.st.notif_settings_focus = 0; // дальше — штатная навигация вкладок
                    } else if f > 0 || !back {
                        self.st.notif_settings_focus = if back { f.saturating_sub(1) } else { f + 1 };
                        self.st.sscroll = (0, "notif");
                        self.dirty(&SKind::Settings);
                        return;
                    }
                }
                Keysym::Escape if f != 0 => {
                    self.st.notif_settings_focus = 0;
                    self.dirty(&SKind::Settings);
                    return;
                }
                _ => {
                    if let Some(act) = crate::notif_settings::key_action(&self.st.set, f, e.keysym) {
                        self.settings_click(&act);
                        return;
                    }
                }
            }
        }
        match e.keysym {
            Keysym::Escape if self.st.stab == "config" && self.st.config_path_mode.is_some() => {
                self.config_path_cancel();
            }
            Keysym::Escape
                if self.st.stab == "config"
                    && self.st.config_plan.is_some()
                    && self.st.config_test.is_none()
                    && !self.st.config_picker_busy =>
            {
                self.config_cancel_review();
            }
            Keysym::Escape => self.close_settings(),
            // поиск: «/» или Ctrl+F
            Keysym::slash | Keysym::f | Keysym::F
                if e.keysym == Keysym::slash || self.mods.ctrl =>
            {
                self.st.field_focus = Some("set_search");
            }
            Keysym::Tab | Keysym::ISO_Left_Tab | Keysym::Down | Keysym::Up => {
                let back =
                    e.keysym == Keysym::ISO_Left_Tab || e.keysym == Keysym::Up || self.mods.shift;
                // по видимым: при поиске — только по найденным
                let ids: Vec<&'static str> = visible(&self.st).iter().map(|t| t.id).collect();
                if ids.is_empty() {
                    return;
                }
                let n = ids.len();
                let i = ids.iter().position(|x| *x == self.st.stab).unwrap_or(0);
                self.settings_click(&Act::STab(ids[if back { (i + n - 1) % n } else { (i + 1) % n }]));
            }
            // листать вкладку: страница, начало, конец
            Keysym::Page_Down | Keysym::Page_Up => {
                let (w, h) = self.settings_size();
                let page = (body_rect(w, h, self.st.stab).h - 40) / WHEEL;
                self.settings_scroll(if e.keysym == Keysym::Page_Down {
                    page
                } else {
                    -page
                });
            }
            Keysym::Home => {
                self.settings_scroll(-1000);
            }
            Keysym::End => {
                self.settings_scroll(1000);
            }
            _ => {}
        }
        if self.st.settings_shown {
            self.dirty_panels();
        }
    }
}

#[cfg(test)]
mod umbriel_window_tests {
    use super::*;

    #[test]
    fn settings_fit_small_umbriel_outputs_and_keep_both_scroll_areas() {
        // 1280×720 в масштабе 150% — 853×480 логических точек.
        for (output, reserved, expected) in [
            ((853, 480), (0, 32), (800, 400)),
            ((800, 500), (0, 32), (768, 420)),
            ((800, 500), (70, 32), (698, 420)),
            ((853, 480), (0, 96), (800, 336)),
        ] {
            let (w, h) = umbriel_window_size(output, reserved);
            assert_eq!((w, h), expected);
            assert!(w < output.0 - reserved.0 && h < output.1 - reserved.1);
            assert!(body_rect(w, h, "news").h > WHEEL && list_rect(h).h > WHEEL);
        }
        assert_eq!(umbriel_window_size((1920, 1080), (0, 32)), SIZE);
    }
}

#[cfg(test)]
mod merged_tab_tests {
    use super::*;

    #[test]
    fn about_page_tabs_open_by_name_and_are_not_in_the_list() {
        for id in ["about", "update", "news", "config"] {
            assert_eq!(find(id).map(|t| t.id), Some(id));
            assert!(tabs().all(|t| t.id != id));
        }
        assert!(crate::about::TABS.iter().any(|t| search_hit(t, "бэкап").is_some()));
    }

    #[test]
    fn old_names_open_the_tab_they_moved_to() {
        for (old, new, word) in [
            ("ovm", "media", "плеер в обзоре"),
            ("osd", "notif", "caps lock"),
            ("backups", "config", "бэкап"),
        ] {
            assert_eq!(find(old).map(|t| t.id), Some(new));
            assert!(tabs().all(|t| t.id != old));
            assert!(tabs().chain(crate::about::TABS).any(|t| t.id == new && search_hit(t, word).is_some()), "{word}");
        }
    }
}
