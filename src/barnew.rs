// Вкладка «бар» нового окна: край и прятание, модули по сторонам (их тащат), что показывает кнопка
// панели, отступы. Перетаскивание — bartab.rs: bar_drag, bar_drop.

use crate::app::State;
use crate::bartab::{has_opts, mod_name};
use crate::config::{bar_module_kind, ALL_MODULES};
use crate::ctlpanel::{blob, icon_mid, CtlAct};
use crate::font::{px, PX};
use crate::gfx::R;
use crate::setnew::{caption, card, flag, pixels, plate, row, toggles, top_tabs, Kind, Row, LINE};
use crate::ui::{Act, Cur, Ui};

/// вид бара: значение для картинки и настройки
pub(crate) fn shape(s: &crate::config::Settings) -> &'static str {
    if s.bar_island {
        "island"
    } else if s.bar_split {
        "split"
    } else if s.bar_float || s.num("bar_width_pc") < 100 {
        "float"
    } else {
        "strip"
    }
}

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    // панель задач ещё проверяется: её вкладка — в режиме отладки и у тех, кто её уже включил
    let task = st.about.debug || crate::taskbar::on(s);
    let mut b = b;
    if task {
        b = top_tabs(ui, st, "bar-page", b, &[
            ("бар", st.bar_page == 0, Act::SCycle("bar_page_bar")),
            ("панель", st.bar_page == 1, Act::SCycle("bar_page_task")),
        ]);
    }
    if task && st.bar_page == 1 {
        return taskbar(ui, st, b);
    }
    if crate::taskbar::on(s) {
        let y = crate::setnew::hint(ui, b, "сейчас вместо бара панель задач");
        b = R::new(b.x, y, b.w, b.h - (y - b.y));
    }
    let now = shape(s);
    // островок бывает только у верхнего и нижнего края
    let side = matches!(s.bar_pos.as_str(), "left" | "right");
    let shapes = [("strip", "полоса"), ("float", "плашка"), ("split", "части"), ("island", "островок")]
        .into_iter()
        .filter(|x| x.0 != "island" || !side || s.bar_island)
        .map(|(v, n)| (v, n, now == v, Act::SPick("bar_shape", v)))
        .collect();
    let mut y = card(ui, st, b.x, b.y, b.w, vec![row("вид", Kind::Pics("bar_shape", shapes))]);
    if s.bar_island {
        y = crate::islnew::tab(ui, st, b, y);
        card(ui, st, b.x, y, b.w, vec![shelf_row()]);
        return;
    }

    y = caption(ui, b.x, y, b.w, "размер");
    let mut rows = vec![row(if side { "ширина" } else { "высота" }, pixels(crate::bar::thick(s), if side { 32 } else { 28 }, 56, 2, "bar_h"))];
    if now != "strip" {
        if now == "float" {
            let pc = s.num("bar_width_pc");
            rows.push(row(
                "длина",
                Kind::Slider((pc - 30) as f32 / 70.0, format!("{pc}%"), Act::SSlider("bar_width_pc", 30.0, 100.0, 14)),
            ));
        }
        rows.push(row("отступ от края", pixels(s.num("bar_margin"), 0, 32, 2, "bar_margin")));
        let round = s.num("bar_radius");
        let list = [("0", "капсула"), ("4", "круглые"), ("2", "мягкие"), ("1", "прямые")];
        rows.push(row(
            "углы",
            Kind::Choice(list.iter().map(|(v, n)| (*n, round.to_string() == *v, Act::SPick("bar_round", v))).collect()),
        ));
    }
    y = card(ui, st, b.x, y, b.w, rows);

    y = caption(ui, b.x, y, b.w, "расположение");
    let pics = |key: &'static str, set: &'static str, cur: &str, list: &[(&'static str, &'static str)]| {
        Kind::Pics(key, list.iter().map(|(v, n)| (*v, *n, cur == *v, Act::SPick(set, v))).collect())
    };
    let edges = [("bottom", "снизу"), ("top", "сверху"), ("left", "слева"), ("right", "справа")];
    let hides = [("never", "никогда"), ("smart", "умно"), ("always", "всегда")];
    y = card(ui, st, b.x, y, b.w, vec![
        row("край экрана", pics("dock_side", "bar_pos", crate::bar::edge(s), &edges)),
        row("прятать", pics("dock_hide", "bar_hide", &s.bar_hide, &hides)),
        Row {
            name: "поверх полноэкранного",
            sub: "секунду подержать мышь у края",
            kind: Kind::Toggle(s.bar_peek, Act::SBool("bar_peek")),
            icon: "",
        },
    ]);

    y = caption(ui, b.x, y, b.w, "модули: строку можно тащить");
    y = modules(ui, st, R::new(b.x, y, b.w, b.h));

    // без этой кнопки шторку мышью не открыть
    let on = [&s.bar_left, &s.bar_center, &s.bar_right].iter().any(|l| l.iter().any(|m| m == crate::status::ID));
    if !on {
        y = card(ui, st, b.x, y, b.w, vec![Row {
            name: "добавить кнопку в бар",
            sub: "без неё шторку открывает только сочетание клавиш",
            kind: Kind::Press(Act::SModNew(crate::status::ID.into())),
            icon: "",
        }]);
    }

    y = caption(ui, b.x, y, b.w, "отступы");
    card(ui, st, b.x, y, b.w, vec![
        row("между модулями", pixels(s.bar_gap, 0, 32, 2, "bar_gap")),
        row("вокруг середины", pixels(s.num("bar_mid"), 0, 64, 2, "bar_mid")),
        row(
            "по центру экрана",
            Kind::Choice(
                [("center", "вся середина"), ("clock", "часы")]
                    .into_iter()
                    .map(|(v, n)| (n, s.bar_center_align == v, Act::SPick("bar_center_align", v)))
                    .collect(),
            ),
        ),
        row("край в начале", pixels(s.num("bar_pad_l"), 12, 64, 2, "bar_pad_l")),
        row("край в конце", pixels(s.num("bar_pad_r"), 12, 64, 2, "bar_pad_r")),
        shelf_row(),
    ]);
}

/// панель задач вместо бара
fn taskbar(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let mut rows = vec![Row {
        name: "панель задач",
        sub: "внизу экрана, вместо бара и дока",
        kind: Kind::Toggle(s.bar_taskbar, Act::SBool("bar_taskbar")),
        icon: "",
    }];
    if !s.bar_taskbar {
        card(ui, st, b.x, b.y, b.w, rows);
        return;
    }
    let choice = |key: &'static str, now: &str, list: &[(&'static str, &'static str)]| {
        Kind::Choice(list.iter().map(|(v, n)| (*n, now == *v, Act::SPick(key, v))).collect())
    };
    let pics = |pic: &'static str, key: &'static str, now: &str, list: &[(&'static str, &'static str)]| {
        Kind::Pics(pic, list.iter().map(|(v, n)| (*v, *n, now == *v, Act::SPick(key, v))).collect())
    };
    rows.push(row("высота", pixels(s.num("taskbar_h"), 40, 56, 2, "taskbar_h")));
    rows.push(row("прятать", pics("dock_hide", "bar_hide", &s.bar_hide, &[("never", "никогда"), ("smart", "умно"), ("always", "всегда")])));
    let mut y = card(ui, st, b.x, b.y, b.w, rows);

    y = caption(ui, b.x, y, b.w, "модули: строку можно тащить");
    y = task_modules(ui, st, R::new(b.x, y, b.w, b.h));

    y = caption(ui, b.x, y, b.w, "пуск");
    y = card(ui, st, b.x, y, b.w, vec![
        flag("кнопка", s.taskbar_start, "taskbar_start"),
        row("вид", pics("task_view", "taskbar_start_view", &s.taskbar_start_view, &[("same", "как лаунчер"), ("list", "список"), ("grid", "сетка")])),
        row("высота", pics("task_start", "taskbar_start_h", &s.taskbar_start_h, &[("half", "треть"), ("most", "половина"), ("full", "три четверти")])),
    ]);

    y = caption(ui, b.x, y, b.w, "поиск");
    let mut rows = vec![row("вид", pics("task_search", "taskbar_search", &s.taskbar_search, &[("field", "поле"), ("icon", "значок"), ("off", "нет")]))];
    if s.taskbar_search == "field" {
        rows.push(row("ширина", pixels(s.num("taskbar_search_w"), 160, 480, 20, "taskbar_search_w")));
    }
    if s.taskbar_search != "off" {
        rows.push(row("открывает", choice("taskbar_search_open", &s.taskbar_search_open, &[("start", "пуск"), ("launcher", "лаунчер")])));
    }
    rows.push(Row {
        name: "где искать",
        sub: "программы, калькулятор, перевод и другое",
        kind: Kind::Press(Act::Ctl(CtlAct::Tab("launcher"))),
        icon: "",
    });
    y = card(ui, st, b.x, y, b.w, rows);

    y = caption(ui, b.x, y, b.w, "программы");
    card(ui, st, b.x, y, b.w, vec![
        row("место", pics("task_align", "taskbar_align", &s.taskbar_align, &[("left", "слева"), ("center", "в середине")])),
        row("окна", choice("taskbar_wins", &s.taskbar_wins, &[("all", "со всех столов"), ("current", "с текущего")])),
        row("размер значков", pixels(s.num("taskbar_icon"), 16, 36, 2, "taskbar_icon")),
        flag("названия окон", s.taskbar_labels, "taskbar_labels"),
        flag("предпросмотр под курсором", s.taskbar_preview, "taskbar_preview"),
        row("размер предпросмотра", pics("task_thumb", "taskbar_preview_size", &s.taskbar_preview_size, &[("small", "мелкий"), ("medium", "средний"), ("large", "крупный")])),
    ]);
}

fn shelf_row() -> Row<'static> {
    Row {
        name: "карман",
        sub: "карты с файлами в углу экрана",
        kind: Kind::Press(Act::Ctl(CtlAct::Tab("shelf"))),
        icon: "",
    }
}

/// чья это строка: разделителей бывает много, их различает место
pub fn row_id(m: &str, zone: usize, i: usize) -> String {
    let id = bar_module_kind(m);
    if id == "sep" { format!("sep@{zone}:{i}") } else { id.to_string() }
}

/// есть ли у модуля настройки: раскрываются под его строкой
pub(crate) fn tunable(m: &str) -> bool {
    m == crate::status::ID || m == crate::loadmod::ID || has_opts(m)
}

/// строки настроек остальных модулей
fn rows_of(st: &State, m: &str) -> Vec<Row<'static>> {
    let s = &st.set;
    // длинный выбор — списком; что выбрано, знает сам список
    let pick = |name, key: &'static str| {
        let now = crate::dropdown::spec(st, key).and_then(|(l, cur)| l.into_iter().find(|o| o.0 == cur)).map_or(String::new(), |o| o.1);
        row(name, Kind::Pick(now, Act::Drop(key)))
    };
    let choice = |name, key: &'static str, cur: &str, l: &[(&'static str, &'static str)]| {
        row(name, Kind::Choice(l.iter().map(|(v, n)| (*n, cur == *v, Act::SPick(key, v))).collect()))
    };
    let num = |name, key: &'static str| row(name, Kind::Step(format!("{} px", s.num(key)), key));
    match m {
        "workspaces" => vec![choice("вид", "ws_style", &s.ws_style, &[("boxes", "номера"), ("dots", "точки")])],
        "clock" => vec![
            flag("секунды", s.clock_seconds, "clock_seconds"),
            flag("дата", s.clock_date, "clock_date"),
            flag("12 часов (AM/PM)", s.clock_12h, "clock_12h"),
        ],
        "tray" => vec![Row {
            name: "значки программ",
            sub: if s.tray_mode == "hybrid" { "закрепить: правый щелчок по значку" } else { "" },
            kind: Kind::Choice(
                [("icons", "в баре"), ("hybrid", "часть"), ("arrow", "под стрелкой")]
                    .into_iter()
                    .map(|(v, n)| (n, s.tray_mode == v, Act::SPick("tray_mode", v)))
                    .collect(),
            ),
            icon: "",
        }],
        "media" => vec![pick("эквалайзер", "media_viz")],
        "bat" => vec![
            flag("прятать полную батарею", s.bat_hide_full, "bat_hide_full"),
            flag("время вместо процентов", s.bat_time, "bat_time"),
        ],
        "tasks" => vec![num("ширина кнопки", "task_width"), num("зазор между окнами", "bar_task_gap")],
        "sep" => vec![
            pick("вид", "bar_sep"),
            choice("цвет", "bar_sep_color", &s.bar_sep_color, &[("border", "рамка"), ("accent", "акцент"), ("dim", "тусклый")]),
            num("ширина", "bar_sep_w"),
        ],
        "notif" => vec![flag("не беспокоить", s.dnd, "dnd"), flag("тихо при демонстрации", s.cast_dnd, "cast_dnd")],
        "night" => vec![flag("ночной свет", s.night, "night")],
        "jobs" => vec![
            pick("процент", "jobs_pct"),
            pick("подпись", "jobs_label"),
            pick("без задач", "jobs_idle"),
            pick("скорость", "jobs_speed"),
            pick("цвет", "jobs_color"),
            flag("уведомлять, когда готово", s.jobs_notify, "jobs_notify"),
            flag("пакетники (pacman, paru, flatpak)", s.jobs_pkg, "jobs_pkg"),
            flag("сборки (cargo, make, npm)", s.jobs_build, "jobs_build"),
            flag("загрузки браузера", s.jobs_dl, "jobs_dl"),
            flag("curl, wget, git", s.jobs_fetch, "jobs_fetch"),
            flag("таймеры", s.jobs_timers, "jobs_timers"),
        ],
        // отдельные датчики остались только в чужих темах: новые живут в «системе»
        "gpu" => vec![
            pick("вид", "gpu_style"),
            flag("загрузка GPU", s.gpu_show_load, "gpu_show_load"),
            flag("температура", s.gpu_show_temp, "gpu_show_temp"),
            pick("видеопамять", "gpu_vram"),
            flag("значок вместо подписи", s.gpu_icon, "gpu_icon"),
        ],
        "cpu" | "ram" | "disk" => vec![pick("вид", "cpu_style")],
        "temp" => vec![pick("вид", "temp_style")],
        "fan" => vec![pick("вид", "fan_style")],
        _ => vec![],
    }
}

/// что показывает модуль и как; возвращает низ
pub(crate) fn options(ui: &mut Ui, st: &State, b: R, m: &str) -> i32 {
    let s = &st.set;
    if m == crate::loadmod::ID {
        // чего у машины нет, того и не предлагать
        let items = crate::loadmod::ITEMS
            .iter()
            .filter(|x| match x.0 {
                "gpu" => st.sys.has_gpu,
                "fan" => crate::features::FAN && st.fan.present,
                _ => true,
            })
            .map(|x| (x.2, s.load_show.iter().any(|k| k == x.0), Act::Ctl(CtlAct::Load(x.0))))
            .collect();
        let y = toggles(ui, b.x, b.y, b.w, items);
        let styles = crate::loadmod::STYLES
            .iter()
            .map(|(k, name)| (*name, s.load_style == *k, Act::SPick("load_style", k)))
            .collect();
        return card(ui, st, b.x, y, b.w, vec![row("показывать", Kind::Choice(styles))]);
    }
    if m == "launcher" {
        // пусто — встроенный лаунчер (если собран)
        let hint = if !s.launcher_cmd.is_empty() {
            s.launcher_cmd.as_str()
        } else if crate::features::LAUNCHER {
            "команда; пусто — встроенный лаунчер"
        } else {
            "fuzzel, rofi -show drun, …"
        };
        let r = R::new(b.x, b.y, b.w, crate::wallnew::FIELD);
        plate(ui, r, true, true, ui.t.surface);
        let on = st.field_focus == Some("launcher_cmd");
        crate::wallnew::line(ui, r, (&st.launcher_field, hint, on, false), Act::SField("launcher_cmd"), "применить", true, "launcher_apply");
        return r.bottom() + 12;
    }
    if m != crate::status::ID {
        return card(ui, st, b.x, b.y, b.w, rows_of(st, m));
    }
    let items = crate::status::ITEMS
        .iter()
        .map(|(k, name)| (*name, s.shade_show.iter().any(|x| x == k), Act::Ctl(CtlAct::Show(k))))
        .collect();
    let y = toggles(ui, b.x, b.y, b.w, items);
    card(ui, st, b.x, y, b.w, vec![
        flag("проценты батареи", s.shade_bat_pct, "shade_bat_pct"),
        flag("проценты громкости", s.shade_vol_pct, "shade_vol_pct"),
        Row {
            name: "режимы только включённые",
            sub: "кофеин, ночной свет и другие, пока выключены, не видны",
            kind: Kind::Toggle(s.shade_active, Act::SBool("shade_active")),
            icon: "",
        },
    ])
}

/// строки модулей одной стороны (3 — панель задач), их можно тащить; возвращает низ
fn lines(ui: &mut Ui, st: &State, b: R, zone: usize, list: &[String]) -> i32 {
    let (t, s, ed) = (ui.t, &st.set, &st.bar_ed);
    let drag = ed.drag.as_ref();
    let items: Vec<(usize, &String)> = list
        .iter()
        .enumerate()
        .filter(|(i, _)| drag.and_then(|d| d.from) != Some((zone, *i)))
        .collect();
    let gap = drag.and_then(|d| d.target).filter(|t| t.0 == zone).map(|t| t.1.min(items.len()));
    let n = items.len() + usize::from(gap.is_some());
    let mut y = b.y;
    let mut hit = vec![];
    let mut left = items.into_iter();
    for j in 0..n {
        let r = R::new(b.x, y, b.w, LINE);
        if Some(j) == gap {
            // сюда встанет
            blob(ui, R::new(r.x + 3, r.y + 3, r.w - 6, r.h - 6), 14, t.dim.fade(0.6));
        } else if let Some((i, m)) = left.next() {
            let id = bar_module_kind(m);
            let mut btns = vec![("close", Act::SModDel(zone, i))];
            // на панели задач скрытость своя
            btns.push(if zone == 3 {
                (if s.taskbar_hidden.contains(m) { "eye_off" } else { "eye" }, Act::STaskHide(m.clone()))
            } else {
                (
                    if s.bar_module_hidden(m) { "eye_off" } else { "eye" },
                    if id == "sep" { Act::SBarSepToggle(zone, i) } else { Act::SModHide(id.to_string()) },
                )
            });
            if tunable(id) {
                btns.push(("gear", Act::SModGear(id.to_string(), i)));
            }
            let open = ed.open == Some(row_id(m, zone, i));
            module_line(ui, st, r, (j == 0, j + 1 == n), m, Act::SModDrag(zone, i), btns, open);
            hit.push((zone, hit.len(), r));
            if drag.is_none() && tunable(id) && open {
                let o = R::new(r.x + 20, r.bottom() + 8, r.w - 20, 0);
                y = if zone == 3 && id == "clock" {
                    // дата у часов панели своя: второй строкой
                    card(ui, st, o.x, o.y, o.w, vec![
                        flag("дата", s.taskbar_date, "taskbar_date"),
                        flag("секунды", s.clock_seconds, "clock_seconds"),
                        flag("12 часов (AM/PM)", s.clock_12h, "clock_12h"),
                    ])
                } else {
                    options(ui, st, o, id)
                };
                continue;
            }
        }
        y += LINE + 2;
    }
    if n == 0 {
        plate(ui, R::new(b.x, y, b.w, LINE), true, true, t.surface);
        ui.text_center(PX, R::new(b.x, y, b.w, LINE), if zone < 3 { "пусто: добавь модуль или перетащи с другой стороны" } else { "пусто: добавь модуль" }, t.text_dim);
        y += LINE + 2;
    }
    *ed.rects.borrow_mut() = hit;
    y
}

/// модули панели задач: строки и что добавить; возвращает низ
fn task_modules(ui: &mut Ui, st: &State, b: R) -> i32 {
    let ed = &st.bar_ed;
    let mut y = lines(ui, st, b, 3, &st.set.taskbar_mods);
    ed.areas.set([R::default(), R::default(), R::default(), R::new(b.x, b.y - 6, b.w, y - b.y + 6)]);
    y += 8;
    let add = ed.add == Some(3);
    y = crate::aboutpages::pills(ui, R::new(b.x, y, b.w, 0), y, vec![
        crate::aboutpages::btn(if add { "готово" } else { "добавить модуль" }, !add, true, Act::SBarAdd(3)),
    ]) + 12;
    if add {
        let free = crate::taskbar::free(st);
        let list = free.iter().map(|(n, m)| crate::aboutpages::btn(n, false, true, Act::SModNew(m.clone()))).collect();
        y = crate::aboutpages::pills(ui, R::new(b.x, y, b.w, 0), y, list) + 14;
    }
    if let Some(d) = ed.drag.as_ref() {
        held(ui, d.x - d.off.0, d.y - d.off.1, b.w, &crate::plugins::bar_name(st, &d.name));
    }
    y
}

/// стороны бара вкладками, под ними модули открытой стороны; возвращает низ
fn modules(ui: &mut Ui, st: &State, b: R) -> i32 {
    let s = &st.set;
    let ed = &st.bar_ed;
    let zone = ed.zone.min(2);
    let sides = [&s.bar_left, &s.bar_center, &s.bar_right];
    let v = crate::bar::vert(s);
    let names = if v { ["сверху", "в середине", "снизу"] } else { ["слева", "в середине", "справа"] };
    let tabs: Vec<(&str, bool, Act)> = (0..3).map(|i| (names[i], i == zone, Act::SBarZone(i))).collect();
    let rest = top_tabs(ui, st, "bar-side", b, &tabs);
    // на чужую вкладку модуль можно бросить: уедет в конец той стороны
    let w = b.w / 3;
    let tab = |i| R::new(b.x + i * w, b.y, w, 44);
    let mut areas = [tab(0), tab(1), tab(2), R::default()];
    let mut y = lines(ui, st, R::new(b.x, rest.y, b.w, 0), zone, sides[zone]);
    areas[zone] = R::new(b.x, rest.y - 6, b.w, y - rest.y + 6);
    ed.areas.set(areas);
    y += 8;
    let add = ed.add == Some(zone);
    y = crate::aboutpages::pills(ui, R::new(b.x, y, b.w, 0), y, vec![
        crate::aboutpages::btn(if add { "готово" } else { "добавить модуль" }, !add, true, Act::SBarAdd(zone)),
        crate::aboutpages::btn("сбросить сторону", false, true, Act::SBarReset(zone)),
    ]) + 12;
    if add {
        let used = |id: &str| sides.iter().any(|l| l.iter().any(|m| m == id));
        let free = ALL_MODULES
            .iter()
            // отдельные процессор, память и прочие — внутри модуля «система»
            .filter(|m| !crate::loadmod::ITEMS.iter().any(|x| x.0 == m.0))
            .filter(|m| crate::features::module_on(m.0) && (m.0 == "sep" || !used(m.0)))
            .map(|m| crate::aboutpages::btn(m.1, false, true, Act::SModNew(m.0.into())))
            .collect();
        y = crate::aboutpages::pills(ui, R::new(b.x, y, b.w, 0), y, free) + 14;
    }
    // строка в руке — поверх всего
    if let Some(d) = ed.drag.as_ref() {
        held(ui, d.x - d.off.0, d.y - d.off.1, b.w, &crate::plugins::bar_name(st, &d.name));
    }
    y
}

/// строка модуля в руке: x, y — её левый верх
pub(crate) fn held(ui: &mut Ui, x: i32, y: i32, w: i32, m: &str) {
    let r = R::new(x, y - 2, w.min(300), LINE);
    blob(ui, R::new(r.x - 4, r.y + 2, r.w + 8, r.h + 6), 24, crate::gfx::C::hex(0x000000).alpha(0.3));
    blob(ui, r, LINE / 2, ui.t.surface_hi.alpha(1.0));
    grip(ui, r);
    ui.text_in(PX, R::new(r.x + 42, r.y, r.w - 56, r.h), mod_name(m), ui.t.text_hi);
}

/// за эти точки строку берут
fn grip(ui: &mut Ui, r: R) {
    let c = ui.t.text_faint;
    for i in 0..6 {
        blob(ui, R::new(r.x + 17 + i % 2 * 6, r.cy() - 8 + i / 2 * 6, 3, 3), 1, c);
    }
}

/// строка модуля: точки, имя, кнопки справа; open — раскрыта ли шестерёнка
#[allow(clippy::too_many_arguments)]
pub(crate) fn module_line(
    ui: &mut Ui,
    st: &State,
    r: R,
    ends: (bool, bool),
    m: &str,
    drag: Act,
    btns: Vec<(&'static str, Act)>,
    open: bool,
) {
    let t = ui.t;
    let hidden = if matches!(drag, Act::SModDrag(3, _)) { st.set.taskbar_hidden.iter().any(|x| x == m) } else { st.set.bar_module_hidden(m) };
    let id = bar_module_kind(m);
    let name = crate::plugins::bar_name(st, m);
    let hov = ui.hover(r);
    plate(ui, r, ends.0, ends.1, if hov { t.surface_hi } else { t.surface });
    grip(ui, r);
    let room = 34 * btns.len() as i32 + 8;
    ui.text_in(
        PX,
        R::new(r.x + 42, r.y, r.w - 48 - room, r.h),
        &name,
        if hidden { t.text_faint } else { t.text },
    );
    if id == crate::taskbar::DESK_ID {
        let w = ui.w(PX, &name);
        ui.text_in(px(14), R::new(r.x + 42 + w + 10, r.y, r.w - 52 - w - room, r.h), "всегда у края", t.text_dim);
    } else if id == crate::status::ID {
        let w = ui.w(PX, mod_name(m));
        let c = t.text_dim;
        ui.text_in(px(14), R::new(r.x + 42 + w + 10, r.y, r.w - 52 - w - room, r.h), "открывает шторку", c);
    } else if id == crate::loadmod::ID {
        let what: Vec<&str> = crate::loadmod::ITEMS
            .iter()
            .filter(|x| st.set.load_show.iter().any(|k| k == x.0))
            .map(|x| crate::i18n::tr(x.2))
            .collect();
        let w = ui.w(PX, mod_name(m));
        ui.cv.text_in(ui.f, px(14), R::new(r.x + 42 + w + 10, r.y, r.w - 52 - w - room, r.h), &crate::i18n::cap(&what.join(", ")), t.text_dim);
    }
    ui.zone(R::new(r.x, r.y, r.w - room, r.h), drag, Cur::Grab);
    let mut x = r.right() - 40;
    for (icon, act) in btns {
        let c = R::new(x, r.cy() - 16, 32, 32);
        let on = icon == "gear" && open;
        if on {
            blob(ui, c, 16, t.red);
        } else if ui.hover(c) {
            blob(ui, c, 16, t.dim);
        }
        let ink = if on { t.on_accent } else if hidden { t.text_faint } else { t.text_dim };
        icon_mid(ui, c, icon, 18, ink);
        ui.zone(c, act, Cur::Pointer);
        x -= 34;
    }
}
