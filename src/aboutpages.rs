// Вкладки «о шелле» в новом окне: обновление, что нового, конфигурация с копиями. Собраны из деталей
// образца (style.rs). Прежние рисунки в update.rs, news.rs, config_ui.rs и backups.rs нужны только
// старому окну и уйдут вместе с ним.

use crate::app::State;
use crate::config_plan::ConfigPlan;
use crate::ctlpanel::blob;
use crate::font::{px, PX};
use crate::gfx::{C, R};
use crate::news::{self, Kind as Sort, Release};
use crate::setnew::{caption, card, pill, row, Kind, Row, RAD};
use crate::ui::{Act, Cur, Ui};
use crate::update as upd;

const PILL: i32 = 30;
/// поля карточки
const PAD: i32 = 16;

fn plate(ui: &mut Ui, x: i32, y: i32, w: i32, h: i32) {
    let c = ui.t.surface;
    blob(ui, R::new(x, y, w, h), RAD.min(h / 2), c);
}

fn pill_w(ui: &mut Ui, s: &str) -> i32 {
    ui.w(PX, s) + 28
}

/// кнопка капсулой: подпись, главная ли, доступна ли, действие
pub(crate) type Btn = (String, bool, bool, Act);

pub(crate) fn btn(s: &str, main: bool, live: bool, act: Act) -> Btn {
    (s.to_string(), main && live, live, act)
}

/// кнопки рядом от x, с переносом; возвращает низ
pub(crate) fn pills(ui: &mut Ui, b: R, y: i32, list: Vec<Btn>) -> i32 {
    let (mut x, mut y) = (b.x, y);
    for (s, main, live, act) in list {
        let w = pill_w(ui, &s).min(b.w);
        if x + w > b.right() && x > b.x {
            (x, y) = (b.x, y + PILL + 8);
        }
        pill(ui, R::new(x, y, w, PILL), &s, main, live, act);
        x += w + 8;
    }
    y + PILL
}

/// Карточка «что сейчас»: слова, под ними кнопки. Текст переносится; возвращает y следующей
fn state_card(ui: &mut Ui, b: R, text: &str, ink: C, list: Vec<Btn>) -> i32 {
    let w = b.w - 2 * PAD;
    let h = ui.f.wrap_height(PX, text, w, 6);
    // высота кнопок известна только после раскладки: сначала вхолостую
    let n = ui.zones.len();
    ui.cv.push_clip(R::new(0, 0, 0, 0));
    let inner = R::new(b.x + PAD, 0, w, 0);
    let low = if list.is_empty() { 0 } else { pills(ui, inner, 0, list.clone()) + 12 };
    ui.cv.pop_clip();
    ui.zones.truncate(n);
    let all = h + low + 2 * 14;
    plate(ui, b.x, b.y, b.w, all);
    ui.wrap(PX, R::new(b.x + PAD, b.y + 14, w, h), text, ink, 6);
    if !list.is_empty() {
        pills(ui, inner, b.y + 14 + h + 12, list);
    }
    b.y + all + 12
}

fn tr(s: &str) -> String {
    crate::i18n::tr(s).to_string()
}

// ── обновление ──────────────────────────────────────────────────────────────

pub fn update(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let u = &st.upd;
    let t = ui.t;
    let busy = u.building();
    let main = s.upd_channel == "main";
    let local = s.upd_channel == "local";
    let dir = if local { upd::local_dir(s) } else { None };

    // что происходит и что с этим сделать
    let (text, ink, list) = if busy {
        (upd::progress(u), t.text, vec![btn("остановить", false, true, Act::Upd("stop"))])
    } else if let Some(left) = u.restart_at.map(|at| at.saturating_duration_since(std::time::Instant::now()).as_secs() + 1) {
        (
            crate::tf!("{} · перезапуск через {} с", "{} · restarting in {} s", upd::progress(u), left),
            t.text,
            vec![
                btn("перезапустить сейчас", true, true, Act::Upd("restart")),
                btn("отмена", false, true, Act::Upd("cancel_restart")),
            ],
        )
    } else if matches!(u.result, Some(Ok(_))) {
        (upd::progress(u), t.text, vec![btn("перезапустить", true, true, Act::Upd("restart"))])
    } else {
        let failed = matches!(u.result, Some(Err(_)));
        let text = if failed {
            upd::progress(u)
        } else if local && dir.is_none() {
            tr("папка не найдена: задай updDir в settings.json")
        } else if u.checking() {
            tr("проверяю…")
        } else if u.status.is_empty() {
            tr(if local { "сборка из своей папки" } else { "ещё не проверяли" })
        } else {
            u.status.clone()
        };
        let list = if local {
            vec![btn("собрать и поставить", true, dir.is_some(), Act::Upd("install"))]
        } else {
            let mut v = vec![];
            if let Some(a) = &u.avail {
                v.push(btn(&crate::tf!("установить {}", "Install {}", a), true, true, Act::Upd("install")));
            }
            v.push(btn("проверить обновление", u.avail.is_none(), !u.checking(), Act::Upd("check")));
            v
        };
        (text, if failed || local && dir.is_none() { t.alert } else { t.text }, list)
    };
    let mut y = state_card(ui, b, &text, ink, list);
    if u.started.is_some() {
        y = upd::log_box(ui, st, b, y) + 4;
    }

    // пока собирается, менять сборку нельзя
    let act = |a: Act| if busy { Act::Block } else { a };
    let mut rows = vec![row(
        "откуда обновлять",
        Kind::Choice(vec![
            ("релизы", !main && !local, act(Act::Upd("ch_release"))),
            ("main", main, act(Act::Upd("ch_main"))),
            ("папка", local, act(Act::Upd("ch_local"))),
        ]),
    )];
    let path = dir.map(|d| d.display().to_string()).unwrap_or_default();
    if local {
        if !path.is_empty() {
            rows.push(Row { name: "папка", sub: &path, kind: Kind::Value(String::new()), icon: "" });
        }
        rows.push(Row {
            name: "быстрая сборка",
            sub: "собрать быстрее, работает медленнее",
            kind: Kind::Toggle(s.upd_fast, act(Act::Upd("fast"))),
            icon: "",
        });
    } else {
        let day = s.upd_check == "day";
        rows.push(row(
            "проверять",
            Kind::Choice(vec![
                ("раз в день", day, Act::Upd("auto_day")),
                ("только по кнопке", !day, Act::Upd("auto_off")),
            ]),
        ));
    }
    rows.push(Row {
        name: "перезапустить после установки",
        sub: "через 10 секунд, если не отменить",
        kind: Kind::Toggle(s.upd_restart, Act::Upd("restart_toggle")),
        icon: "",
    });
    y = card(ui, st, b.x, y, b.w, rows);

    y = caption(ui, b.x, y, b.w, "сборка");
    let wms = upd::WMS.iter().map(|(id, name)| (*name, u.wm == *id, act(Act::UpdWm(id)))).collect();
    let mut rows = vec![
        row("компоновщик", Kind::Choice(wms)),
        row(
            "потоки сборки",
            Kind::Slider(
                (s.upd_threads.clamp(1, 3) - 1) as f32 / 2.0,
                upd::threads(s.upd_threads).to_string(),
                // ввод квантуется вверх: каждой трети ползунка своё значение
                Act::SSlider("upd_threads", 0.0, 3.0, 3),
            ),
        ),
    ];
    if !local && !busy {
        rows.push(row("пересобрать текущую версию", Kind::Press(Act::Upd("rebuild"))));
    }
    if upd::can_rollback() && !busy {
        rows.push(row("вернуть прошлую версию", Kind::Press(Act::Upd("rollback"))));
    }
    y = card(ui, st, b.x, y, b.w, rows);

    y = caption(ui, b.x, y, b.w, "модули");
    let all = upd::in_all().all(|m| u.mods.contains(&m));
    let bar = R::new(b.x, y, b.w, 0);
    y = pills(ui, bar, y, vec![
        btn("все", all, !busy, Act::Upd("all")),
        btn("как сейчас", false, !busy, Act::Upd("as_built")),
    ]) + 10;
    let mods = upd::MODS
        .iter()
        .map(|(id, name)| (*name, u.mods.contains(id), act(Act::UpdMod(id))))
        .collect();
    y = crate::setnew::toggles(ui, b.x, y, b.w, mods);
    let commit = upd::COMMIT.get(..7).unwrap_or("");
    let now = format!("{} · {} · {}", upd::VERSION, upd::built_wm(), commit);
    card(ui, st, b.x, y, b.w, vec![row("сейчас стоит", Kind::Value(now))]);
}

// ── что нового ──────────────────────────────────────────────────────────────

/// Что показать одним рядом: номера версий и сколько спрятано. Выбранная старая встаёт последней
fn one_row(widths: &[i32], room: i32, more: i32, pick: usize) -> (Vec<usize>, usize) {
    const GAP: i32 = 8;
    let fits = |n: usize, tail: i32| widths[..n].iter().map(|w| w + GAP).sum::<i32>() - GAP + tail <= room;
    let all = widths.len();
    if fits(all, 0) {
        return ((0..all).collect(), 0);
    }
    let mut n = (1..=all).rev().find(|n| fits(*n, more + GAP)).unwrap_or(1);
    let mut v: Vec<usize> = (0..n).collect();
    if pick >= n {
        // старая может быть шире той, что уступает место
        while n > 1 && !fits(n - 1, widths[pick] + GAP + more + GAP) {
            n -= 1;
        }
        v.truncate(n - 1);
        v.push(pick);
    }
    let left = all - v.len();
    (v, left)
}

fn versions(ui: &mut Ui, st: &State, b: R, all: &[Release], pick: usize) -> i32 {
    let widths: Vec<i32> = all.iter().map(|r| ui.f.width(PX, r.version()) + 26).collect();
    let more = |n: usize| crate::tf!("ещё {}", "{} more", n);
    let tail = pill_w(ui, &more(all.len()));
    let (shown, left) = one_row(&widths, b.w, tail, pick);
    let ver = |i: usize| (all[i].version().to_string(), i == pick, true, Act::NewsPick(i));
    let mut list: Vec<Btn>;
    if left == 0 {
        list = shown.into_iter().map(ver).collect();
    } else if st.news_all {
        list = (0..all.len()).map(ver).collect();
        list.push(btn("свернуть", false, true, Act::NewsAll));
    } else {
        list = shown.into_iter().map(ver).collect();
        list.push((more(left), false, true, Act::NewsAll));
    }
    let (mut x, mut y) = (b.x, b.y);
    let mut at: Vec<(R, String, bool)> = vec![];
    for (s, main, live, act) in list {
        let w = match &act {
            Act::NewsPick(i) => widths[*i],
            _ => pill_w(ui, &s),
        };
        if x + w > b.right() && x > b.x {
            (x, y) = (b.x, y + PILL + 8);
        }
        let r = R::new(x, y, w, PILL);
        pill(ui, r, &s, false, live, act);
        at.push((r, s, main));
        x += w + 8;
    }
    // выбранная — заливкой поверх; в одном ряду она перетекает к новой
    if let Some(r) = at.iter().find(|v| v.2).map(|v| v.0) {
        let line: Vec<_> = at.iter().filter(|v| v.0.y == r.y).collect();
        let spans: Vec<(i32, i32)> = line.iter().map(|v| (v.0.x, v.0.right())).collect();
        let key = format!("versions{}", (r.y - b.y) / PILL);
        if let Some((lo, hi)) = crate::glide::band(ui, st, &key, b.x, &spans, line.iter().position(|v| v.2)) {
            let t = ui.t;
            let p = R::new(lo, r.y, hi - lo, PILL);
            blob(ui, p, PILL / 2, t.red);
            ui.cv.push_clip(p);
            for v in line {
                ui.cv.text_center(ui.f, PX, v.0, &v.1, t.on_accent);
            }
            ui.cv.pop_clip();
        }
    }
    y + PILL + 14
}

pub fn whats_new(ui: &mut Ui, st: &State, b: R) {
    let en = crate::i18n::en();
    let all = news::log();
    let pick = st.news_pick.min(all.len().saturating_sub(1));
    let Some(rel) = all.get(pick) else {
        let c = ui.t.text_dim;
        ui.text_center(PX, R::new(b.x, b.y, b.w, 40), "журнал пуст", c);
        return;
    };
    let mut y = versions(ui, st, b, all, pick);
    // версия с датой и отбор по виду
    let name = match rel.head.split_once('—') {
        Some((_, date)) => format!("{} · {}", rel.version(), date.trim()),
        None => rel.version().to_string(),
    };
    let sorts: Vec<(Sort, String)> = Sort::ALL
        .into_iter()
        .filter(|k| rel.count(*k) > 0)
        .map(|k| (k, format!("{} {}", crate::i18n::tr(k.label()), rel.count(k))))
        .collect();
    let mut opts = vec![("всё", st.news_kind.is_none(), st.news_kind.map_or(Act::Block, Act::NewsKind))];
    opts.extend(sorts.iter().map(|(k, s)| {
        let on = st.news_kind == Some(*k);
        (s.as_str(), on, if on { Act::Block } else { Act::NewsKind(*k) })
    }));
    y = card(ui, st, b.x, y, b.w, vec![row(&name, Kind::Choice(opts))]);
    let mut tip = None;
    for (k, _) in &sorts {
        if st.news_kind.is_some_and(|f| f != *k) {
            continue;
        }
        y = caption(ui, b.x, y, b.w, k.label());
        let inner = R::new(b.x + 8, y, b.w - 8 - PAD, 0);
        let paint = |ui: &mut Ui, tip: &mut _| {
            let mut y = y + 14;
            for it in rel.items.iter().filter(|i| i.kind == *k) {
                y = news::item(ui, inner, y, *k, if en { &it.en } else { &it.ru }, tip);
            }
            y
        };
        // подложка под текстом, а её высота видна только после раскладки
        let n = ui.zones.len();
        ui.cv.push_clip(R::new(0, 0, 0, 0));
        let low = paint(ui, &mut None);
        ui.cv.pop_clip();
        ui.zones.truncate(n);
        plate(ui, b.x, y, b.w, low - y + 2);
        paint(ui, &mut tip);
        y = low + 14;
    }
    ui.cv.reach = ui.cv.reach.max(y);
    if let Some((tg, r)) = tip.filter(|_| st.news_ask.is_none()) {
        let s = if en { tg.en } else { tg.ru };
        let w = ui.f.width(PX, s) + 28;
        let c = R::new(r.x.min(b.right() - w).max(b.x), r.bottom() + 6, w, 28);
        let (fill, ink) = (ui.t.dim, ui.t.text_hi);
        blob(ui, c, 14, fill);
        ui.text_in(PX, R::new(c.x + 14, c.y, w, c.h), s, ink);
    }
    if let Some(addr) = st.news_ask {
        ask(ui, st, b, addr);
    }
}

/// «модуля нет в баре — добавить?»
fn ask(ui: &mut Ui, st: &State, b: R, addr: &'static str) {
    let Some(tg) = news::target(addr) else { return };
    let t = ui.t;
    let y = b.y + crate::settings::scroll_of(st);
    let veil = R::new(b.x - 4, y - 60, b.w + 8, b.h + 120);
    ui.cv.fill(veil, C::hex(0x000000).alpha(0.6));
    ui.zone(veil, Act::NewsAsk(false), Cur::Default);
    let name = tr(crate::bartab::mod_name(tg.module.unwrap_or("")));
    let q = crate::tf!("Модуля «{}» нет в баре — добавить?", "«{}» is not on the bar — add it?", name);
    let w = 360.min(b.w - 40);
    let h = ui.f.wrap_height(px(17), &q, w - 48, 4);
    let d = R::new(b.x + (b.w - w) / 2, y + 60, w, h + 102);
    blob(ui, d, 32, t.surface.alpha(1.0));
    ui.zone(d, Act::Block, Cur::Default);
    ui.cv.text_wrap(ui.f, px(17), R::new(d.x + 24, d.y + 24, w - 48, h), &q, t.text_hi, 4);
    let bw = (w - 48 - 8) / 2;
    pill(ui, R::new(d.x + 24, d.bottom() - 54, bw, PILL), "добавить", true, true, Act::NewsAsk(true));
    pill(ui, R::new(d.x + 32 + bw, d.bottom() - 54, bw, PILL), "отмена", false, true, Act::NewsAsk(false));
}

// ── конфигурация ────────────────────────────────────────────────────────────

pub fn config(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let cfg = |a: &'static str| Act::Config(a);
    let mut b = b;
    if !st.config_message.is_empty() {
        b.y = state_card(ui, b, &st.config_message, t.text, vec![]);
    }
    if let Some(test) = &st.config_test {
        let s = format!(
            "{} {}",
            crate::i18n::tr("временная конфигурация активна. Настройки на диске не изменены."),
            crate::i18n::tr("пять минут, можно продлить до 15 минут. Панель теста остаётся видна даже после закрытия настроек."),
        );
        let y = state_card(ui, b, &s, t.text, vec![
            btn("оставить конфиг", true, true, cfg("keep")),
            btn("завершить тест", false, true, cfg("end")),
            btn("на рабочий стол", false, true, cfg("desktop")),
        ]);
        plan(ui, st, &test.plan, b, y);
        return;
    }
    if let Some(save) = st.config_path_mode {
        let (what, hint) = if save {
            ("экспорт", "укажите абсолютный путь к новому файлу JSON. Существующие файлы не перезаписываются.")
        } else {
            ("импорт", "укажите абсолютный путь к файлу JSON.")
        };
        let y = caption(ui, b.x, b.y, b.w, what);
        let w = b.w - 2 * PAD;
        let hint = tr(hint);
        let h = ui.f.wrap_height(PX, &hint, w, 4);
        plate(ui, b.x, y, b.w, h + 124);
        ui.wrap(PX, R::new(b.x + PAD, y + 14, w, h), &hint, t.text_dim, 4);
        let f = R::new(b.x + PAD, y + 26 + h, w, 34);
        ui.field(f, &st.config_path, "/path/to/config.json", st.field_focus == Some("config_path"), false, cfg("path-focus"));
        let end = pills(ui, f, f.bottom() + 12, vec![
            btn(what, true, !st.config_path.text.is_empty(), cfg("path-submit")),
            btn("отменить", false, true, cfg("path-cancel")),
        ]);
        ui.cv.reach = ui.cv.reach.max(end + 20);
        return;
    }
    let free = !st.config_picker_busy;
    if let Some(p) = &st.config_plan {
        let s = format!("{} · {}", p.filename, crate::i18n::tr("файл ещё не применён"));
        let ok = p.can_apply() && free;
        let y = state_card(ui, b, &s, t.text, vec![
            btn("импорт", true, ok, cfg("apply")),
            btn("тест конфигурации", false, ok, cfg("test")),
            btn("сменить файл…", false, free, cfg("import")),
            btn("отменить", false, true, cfg("cancel")),
        ]);
        plan(ui, st, p, b, y);
        return;
    }
    let act = |a| if free { cfg(a) } else { Act::Block };
    let y = card(ui, st, b.x, b.y, b.w, vec![
        Row {
            name: if free { "импорт конфигурации…" } else { "выбор файла…" },
            sub: "сначала проверит файл, потом даст примерить",
            kind: Kind::Press(act("import")),
            icon: "",
        },
        Row {
            name: "экспорт конфигурации…",
            sub: "без личных путей, секретов и команд",
            kind: Kind::Press(act("export")),
            icon: "",
        },
        Row {
            name: "открыть в редакторе",
            sub: "settings.json",
            kind: Kind::Press(Act::SCycle("open_config")),
            icon: "",
        },
    ]);
    backups(ui, st, b, y);
}

fn backups(ui: &mut Ui, st: &State, b: R, y: i32) {
    let s = &st.set;
    let live = !st.bak_busy;
    let y = caption(ui, b.x, y, b.w, "копии настроек");
    let y = card(ui, st, b.x, y, b.w, vec![
        row("копия раз в сутки", Kind::Toggle(s.backup_daily, Act::SBool("backup_daily"))),
        row(
            "хранить копий",
            Kind::Pills(vec![btn(&s.backup_keep.to_string(), false, true, Act::SCycle("bak_keep"))]),
        ),
        Row {
            name: "сохранить сейчас",
            sub: &st.bak_msg,
            kind: Kind::Press(if live { Act::SCycle("bak_make") } else { Act::Block }),
            icon: "",
        },
    ]);
    let y = caption(ui, b.x, y, b.w, "сохранённые");
    if st.backups.is_empty() {
        state_card(ui, R::new(b.x, y, b.w, 0), &tr("пока ни одной"), ui.t.text_dim, vec![]);
        return;
    }
    let subs: Vec<String> = st
        .backups
        .iter()
        .map(|e| format!("{} · {}", crate::i18n::tr(crate::backups::kind_label(&e.kind)), crate::backups::human(e.size)))
        .collect();
    let rows = st
        .backups
        .iter()
        .zip(&subs)
        .take(40)
        .map(|(e, sub)| Row {
            name: &e.when,
            sub,
            kind: Kind::Pills(vec![
                btn("вернуть", false, live, Act::BakRestore(e.name.clone())),
                btn("удалить", false, live, Act::BakDel(e.name.clone())),
            ]),
            icon: "",
        })
        .collect();
    let y = card(ui, st, b.x, y, b.w, rows);
    let c = ui.t.text_dim;
    let h = ui.wrap(
        PX,
        R::new(b.x + PAD, y, b.w - 2 * PAD, 80),
        "копия — вся папка ~/.config/hikari. «вернуть» сперва сохраняет то, что сейчас, так что возврат можно отменить",
        c,
        4,
    );
    ui.cv.reach = ui.cv.reach.max(y + h);
}

/// что изменит файл: ошибки, предупреждения и каждый параметр «было — стало» целиком
fn plan(ui: &mut Ui, st: &State, p: &ConfigPlan, b: R, mut y: i32) {
    let t = ui.t;
    let w = b.w - 2 * PAD;
    for (list, name, ink) in [(&p.errors, "ошибки", t.alert), (&p.warnings, "предупреждения", t.warn)] {
        if list.is_empty() {
            continue;
        }
        y = caption(ui, b.x, y, b.w, name);
        for s in list {
            let h = ui.f.wrap_height(PX, s, w, usize::MAX);
            plate(ui, b.x, y, b.w, h + 24);
            ui.cv.text_wrap(ui.f, PX, R::new(b.x + PAD, y + 12, w, h), s, ink, usize::MAX);
            y += h + 26;
        }
        y += 10;
    }
    y = caption(ui, b.x, y, b.w, "изменения");
    if p.changes.is_empty() {
        y = state_card(ui, R::new(b.x, y, b.w, 0), &tr("нет допустимых изменений"), t.text_dim, vec![]);
    } else {
        let count = p.changes.len().to_string();
        let sub = if p.errors.is_empty() { "доступны для временного теста" } else { "заблокированы ошибками" };
        y = card(ui, st, b.x, y, b.w, vec![Row { name: "всего", sub, kind: Kind::Value(count), icon: "" }]);
    }
    let en = crate::i18n::en();
    let label = ui.w(PX, "стало") + 14;
    let n = p.changes.len();
    for (i, c) in p.changes.iter().enumerate() {
        // длинное значение переносится целиком: многоточие могло бы спрятать изменение
        let vals = [("было", &c.old, t.text_dim), ("стало", &c.new, t.text)]
            .map(|(k, v, ink)| (k, crate::config_ui::display_value(&c.key, v, en), ink));
        let hs = vals.each_ref().map(|v| ui.f.wrap_height(PX, &v.1, w - label, usize::MAX).max(20));
        let kh = ui.f.wrap_height(PX, &c.key, w, usize::MAX).max(20);
        let r = R::new(b.x, y, b.w, kh + hs[0] + hs[1] + 32);
        crate::setnew::plate(ui, r, i == 0, i + 1 == n, t.surface);
        ui.cv.text_wrap(ui.f, PX, R::new(b.x + PAD, y + 10, w, kh), &c.key, t.text_hi, usize::MAX);
        let mut vy = y + 14 + kh;
        for ((k, v, ink), h) in vals.into_iter().zip(hs) {
            ui.text_in(PX, R::new(b.x + PAD, vy, label, 20), k, t.text_faint);
            ui.cv.text_wrap(ui.f, PX, R::new(b.x + PAD + label, vy, w - label, h), &v, ink, usize::MAX);
            vy += h + 4;
        }
        y = r.bottom() + 2;
    }
    ui.cv.reach = ui.cv.reach.max(y + 8);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_take_one_row_and_count_the_rest() {
        let w = vec![50; 33];
        // 58 на версию, хвост 70 и зазор: влезает девять
        let (v, left) = one_row(&w, 600, 70, 0);
        assert_eq!((v.len(), left), (9, 24));
        assert_eq!(v, (0..9).collect::<Vec<_>>());
        // выбранная из спрятанных видна, счёт тот же
        let (v, left) = one_row(&w, 600, 70, 20);
        assert_eq!((v.len(), left, v[8]), (9, 24, 20));
        // всё влезло — хвоста нет
        assert_eq!(one_row(&w[..3], 600, 70, 1), (vec![0, 1, 2], 0));
        // совсем узко — хотя бы выбранная
        assert_eq!(one_row(&w, 60, 70, 5).0, [5]);
    }
}
