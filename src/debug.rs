// Вкладка «отладка» страницы «о шелле»: проверить вид шелла без команд. Ничего не хранит в
// настройках: после перезапуска всё выключено. Кнопки — Act::Upd("dbg_…"), как у «обновления».

use crate::app::{App, SKind, State};
use crate::font::PX;
use crate::gfx::{BoxStyle, C, R};
use crate::settings::title;
use crate::ui::{Act, Tone, Ui};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static SLOW: AtomicBool = AtomicBool::new(false);
static ZONES: AtomicBool = AtomicBool::new(false);
static TIMES: AtomicBool = AtomicBool::new(false);

/// множитель длительности анимаций
pub fn slow() -> f32 {
    if SLOW.load(Relaxed) {
        6.0
    } else {
        1.0
    }
}

/// поверх готового кадра: границы нажимаемых зон и время рисования
pub fn overlay(ui: &mut Ui, started: std::time::Instant) {
    if ZONES.load(Relaxed) {
        let zones: Vec<R> = ui.zones.iter().map(|z| z.r).collect();
        let (ox, oy) = (std::mem::take(&mut ui.cv.ox), std::mem::take(&mut ui.cv.oy));
        for r in zones {
            ui.cv.outline(r, C::hex(0xff2fd0).alpha(0.8), 1);
        }
        (ui.cv.ox, ui.cv.oy) = (ox, oy);
    }
    if TIMES.load(Relaxed) {
        let s = format!("{:.1} ms", started.elapsed().as_secs_f32() * 1000.0);
        let w = ui.f.width(PX, &s) + 10;
        let r = R::new(2, 2, w, 18);
        ui.cv.pxbox(r, &BoxStyle::new(C::hex(0xff2fd0), C(0)));
        ui.cv.text_in(ui.f, PX, R::new(r.x + 5, r.y, w, r.h), &s, C::hex(0x000000));
    }
}

const OSD: &[(&str, &str, &str)] = &[
    ("dbg_osd_volume", "звук", "music"),
    ("dbg_osd_mic", "микрофон", "mic"),
    ("dbg_osd_bright", "яркость", "sun"),
    ("dbg_osd_caps", "Caps Lock", "up"),
    ("dbg_osd_layout", "раскладка", "keys"),
];

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    // образец стиля есть только в новом окне: он про его вид
    let b = if st.set_new {
        let on = st.demo.page;
        let b = crate::setnew::top_tabs(ui, st, "debug", b, &[
            ("проверка", !on, Act::Upd("dbg_check")),
            ("образец стиля", on, Act::Upd("dbg_style")),
        ]);
        if on {
            return crate::style::tab(ui, st, b);
        }
        return checks(ui, st, b);
    } else {
        b
    };
    let half = (b.w - 12) / 2;
    let row = |ui: &mut Ui, y: i32, items: &[(&str, &str, &'static str)]| {
        let n = items.len() as i32;
        let w = (b.w - 8 * (n - 1)) / n;
        for (i, (name, icon, act)) in items.iter().enumerate() {
            ui.button(
                R::new(b.x + i as i32 * (w + 8), y, w, 30),
                name,
                icon,
                Tone::Plain,
                false,
                true,
                Act::Upd(act),
            );
        }
    };
    let mut y = title(ui, b.x, b.y, b.w, "тема");
    row(
        ui,
        y,
        &[
            ("светлая или тёмная", "shade", "dbg_light"),
            ("следующий цвет", "drop", "dbg_tone"),
        ],
    );
    y += 46;
    y = title(ui, b.x, y, b.w, "показать OSD");
    let items: Vec<_> = OSD.iter().map(|(a, n, i)| (*n, *i, *a)).collect();
    row(ui, y, &items);
    y += 46;
    y = title(ui, b.x, y, b.w, "показать уведомление");
    row(
        ui,
        y,
        &[
            ("обычное", "bell", "dbg_note"),
            ("длинное с кнопками", "text", "dbg_note_long"),
            ("срочное", "bolt", "dbg_note_crit"),
        ],
    );
    y += 46;
    y = title(ui, b.x, y, b.w, "рисование");
    for (i, (name, on, act)) in [
        ("анимации в 6 раз медленнее", &SLOW, "dbg_slow"),
        ("границы нажимаемых зон", &ZONES, "dbg_zones"),
        ("время рисования кадра", &TIMES, "dbg_times"),
    ]
    .into_iter()
    .enumerate()
    {
        ui.toggle(
            R::new(b.x, y + i as i32 * 32, b.w, 26),
            name,
            "",
            on.load(Relaxed),
            Act::Upd(act),
        );
    }
    y += 3 * 32 + 14;
    y = title(ui, b.x, y, b.w, "шелл");
    ui.button(
        R::new(b.x, y, half, 30),
        "перезапустить",
        "reboot",
        Tone::Plain,
        false,
        true,
        Act::Upd("dbg_restart"),
    );
    let info = crate::tf!(
        "сборка {} · поверхностей {}",
        "Build {} · surfaces {}",
        crate::update::COMMIT.get(..7).unwrap_or("?"),
        st.dbg_surfaces
    );
    ui.cv.text_in(
        ui.f,
        PX,
        R::new(b.x + half + 12, y + 5, half, 20),
        &info,
        ui.t.text_dim,
    );
}

/// «проверка» в новом окне: те же кнопки строками
fn checks(ui: &mut Ui, st: &State, b: R) {
    use crate::setnew::{caption, card, row, Kind, Row};
    let press = |name, icon, act| Row { name, sub: "", kind: Kind::Press(Act::Upd(act)), icon };
    let light = st.set.light;
    let flip = |on: bool| if on { Act::Block } else { Act::Upd("dbg_light") };
    let y = card(ui, st, b.x, b.y, b.w, vec![
        row("тема", Kind::Choice(vec![("тёмная", !light, flip(!light)), ("светлая", light, flip(light))])),
        row("следующий тон", Kind::Press(Act::Upd("dbg_tone"))),
    ]);
    let y = caption(ui, b.x, y, b.w, "показать OSD");
    let y = card(ui, st, b.x, y, b.w, OSD.iter().map(|(act, name, icon)| press(name, icon, act)).collect());
    let y = caption(ui, b.x, y, b.w, "показать уведомление");
    let y = card(ui, st, b.x, y, b.w, vec![
        press("обычное", "bell", "dbg_note"),
        press("длинное с кнопками", "text", "dbg_note_long"),
        press("срочное", "bolt", "dbg_note_crit"),
    ]);
    let y = caption(ui, b.x, y, b.w, "рисование");
    let flag = |name, f: &AtomicBool, act| row(name, Kind::Toggle(f.load(Relaxed), Act::Upd(act)));
    let y = card(ui, st, b.x, y, b.w, vec![
        flag("анимации в 6 раз медленнее", &SLOW, "dbg_slow"),
        flag("границы нажимаемых зон", &ZONES, "dbg_zones"),
        flag("время рисования кадра", &TIMES, "dbg_times"),
    ]);
    let y = caption(ui, b.x, y, b.w, "шелл");
    card(ui, st, b.x, y, b.w, vec![
        row("сборка", Kind::Value(crate::update::COMMIT.get(..7).unwrap_or("?").into())),
        row("поверхностей", Kind::Value(st.dbg_surfaces.to_string())),
        row("перезапустить", Kind::Press(Act::Upd("dbg_restart"))),
    ]);
}

impl App {
    /// кнопки отладки; false — не наша
    pub fn debug_click(&mut self, act: &str) -> bool {
        let flip = |f: &AtomicBool| {
            f.fetch_xor(true, Relaxed);
        };
        match act {
            "dbg_slow" => flip(&SLOW),
            "dbg_zones" => flip(&ZONES),
            "dbg_times" => flip(&TIMES),
            "dbg_light" => {
                self.st.set.light = !self.st.set.light;
                self.settings_changed();
            }
            "dbg_tone" => {
                let p = crate::theme::PRESETS;
                let i = p.iter().position(|x| x.id == self.st.set.palette).unwrap_or(0);
                self.st.set.palette = p[(i + 1) % p.len()].id.into();
                self.st.set.accent.clear();
                self.settings_changed();
            }
            "dbg_osd_volume" => self.show_osd("volume"),
            "dbg_osd_mic" => self.show_osd("mic"),
            "dbg_osd_bright" => self.show_osd("bright"),
            "dbg_osd_caps" => self.show_osd("caps"),
            "dbg_osd_layout" => self.show_osd("layout"),
            "dbg_note" => self.debug_note(1, false),
            "dbg_note_long" => self.debug_note(1, true),
            "dbg_note_crit" => self.debug_note(2, false),
            "dbg_set_old" | "dbg_set_new" => {
                self.st.set_new = act == "dbg_set_new";
                self.st.field_focus = None;
                self.st.drop = None;
                self.st.set_search.set("");
                self.st.stab_scroll.set(0);
                self.tab_probe();
            }
            "dbg_restart" => self.debug_restart(),
            "dbg_check" | "dbg_style" => {
                self.st.demo.page = act == "dbg_style";
                self.st.sscroll = (0, self.st.stab);
            }
            _ => return false,
        }
        self.dirty_where(|k| !matches!(k, SKind::Wall));
        true
    }

    fn debug_note(&mut self, urgency: u8, long: bool) {
        let s = crate::i18n::select;
        self.on_notif(crate::dbus::Incoming {
            sender: None,
            id: 8_000_000 + (self.st.started.elapsed().as_millis() % 1_000_000) as u32,
            app_key: "internal:hikari-debug".into(),
            app: "hikari".into(),
            icon: String::new(),
            summary: s("Проверка уведомления", "Test notification").into(),
            body: if long {
                s(
                    "Длинный текст в несколько строк: так видно, как карточка переносит слова, где \
                     обрезает хвост и сколько места остаётся кнопкам под ним.",
                    "A long text over several lines: it shows how the card wraps words, where it \
                     cuts the tail and how much room is left for the buttons below.",
                )
            } else {
                s("Так выглядит обычная карточка", "This is what a plain card looks like")
            }
            .into(),
            actions: if long {
                vec![
                    ("open".into(), s("Открыть", "Open").into()),
                    ("later".into(), s("Позже", "Later").into()),
                ]
            } else {
                vec![]
            },
            urgency,
            talk: false,
            image: None,
            timeout: -1,
        });
    }

    /// тот же бинарник заново, а не установленный: шелл из ./nest.sh остаётся собой
    fn debug_restart(&mut self) {
        self.restart = true;
    }
}
