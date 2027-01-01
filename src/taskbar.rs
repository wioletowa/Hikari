// Панель задач (настройки → бар → «панель»): полоса во всю ширину снизу, как в Windows 10. Слева
// «Пуск» и поле поиска (оба — лаунчер, растянутый вверх от угла) и программы, справа трей, панель
// управления и часы в две строки. Программы — как в доке: закреплённые, за ними открытые, окна одной
// программы под одной кнопкой. Полоска снизу — программа открыта, второй кусочек рядом другого
// цвета — окон несколько. Щелчок: нет окон — запустить, одно — показать или свернуть, несколько —
// карточки окон (taskview.rs; они же всплывают под курсором); ПКМ — меню, СКМ — новое окно. Пока она включена, дока нет.

use crate::app::{App, State, BAR_H, Modal};
use crate::config::Settings;
use crate::dock::Item;
use crate::font::{px, PX};
use crate::gfx::R;
use crate::menu::MenuState;
use crate::ui::{Act, Cur, Ui};

/// ширина кнопки программы и «Пуска»
const BTN: i32 = 48;
/// тесно — кнопки уже, но не меньше
const MIN_BTN: i32 = 34;
const SEARCH: i32 = 280;
const ICON: i32 = 26;
/// просвет между частями справа
const GAP: i32 = 16;

pub fn on(s: &Settings) -> bool {
    s.bar_taskbar
}

/// программы панели на мониторе: окна со всех столов или только с открытого на нём
pub fn items(st: &State, out: &str) -> Vec<Item> {
    let now = st.wm.active_ws(out).map(|w| w.id);
    let all = st.set.taskbar_wins != "current";
    crate::dock::items_with(st, true, &|w| {
        // свёрнутое umbriel оставляет на своём столе, остальные прячут его на запасной
        all || w.ws == now || (!crate::features::UMBRIEL || w.ws.is_none()) && st.wm.is_min(w)
    })
}

pub fn draw(ui: &mut Ui, st: &State, out: &str, w: i32) {
    let t = ui.t;
    let th = crate::bar::thick(&st.set);
    let all = R::new(0, 0, w, th);
    ui.cv.blur_rect(all, 0);
    ui.cv.fill(all, t.glass_panel());
    ui.zone(all, Act::BarBg, Cur::Default);

    // справа налево: часы, панель управления, трей, запись экрана
    let mut right = clock(ui, st, w, th);
    let by = ui.cv.oy;
    let ptr = ui.ptr;
    let first = ui.zones.len();
    // модули бара живут в своей полосе посередине, а мышь ловят на всю высоту
    ui.cv.oy = by + (th - BAR_H) / 2;
    if let Some((x, y)) = ui.ptr {
        if y >= by as f64 && y < (by + th) as f64 {
            ui.ptr = Some((x, (by + th / 2) as f64));
        }
    }
    for m in [crate::status::ID, "tray"] {
        let mw = crate::bar::module(ui, st, out, m, 0, true);
        if mw > 0 {
            right -= mw;
            crate::bar::module(ui, st, out, m, right, false);
            right -= GAP;
        }
    }
    if let Some(label) = st.record_bar_label() {
        let rw = crate::record::bar_button_width(ui, &label);
        right -= rw;
        crate::record::stop_button(ui, R::new(right, 0, rw, BAR_H - 1), &label);
        right -= GAP;
    }
    (ui.cv.oy, ui.ptr) = (by, ptr);
    for z in &mut ui.zones[first..] {
        (z.r.y, z.r.h) = (by, th);
    }

    let mut x = 0;
    if crate::features::LAUNCHER {
        let r = R::new(0, 0, BTN, th);
        let open = st.modal == Some(Modal::Launcher) && st.launch.docked.as_ref().is_some_and(|d| d.out == out);
        let hot = ui.hover(r) || open;
        if hot {
            ui.cv.fill(r, t.surface_hi.alpha(1.0));
        }
        // четыре квадрата
        let c = if hot { t.text_hi } else { t.text };
        for (dx, dy) in [(0, 0), (10, 0), (0, 10), (10, 10)] {
            ui.cv.fill(R::new(r.x + BTN / 2 - 9 + dx, r.cy() - 9 + dy, 8, 8), c);
        }
        ui.zone(r, Act::TaskStart, Cur::Pointer);
        x = r.right();
    }
    if crate::features::LAUNCHER || !st.set.launcher_cmd.trim().is_empty() {
        // на узком экране от поля остаётся лупа
        let wide = right - x > 3 * SEARCH;
        let r = R::new(x, 0, if wide { SEARCH } else { BTN }, th);
        let hot = ui.hover(r);
        if wide || hot {
            ui.cv.fill(r, if hot { t.surface_hi.alpha(1.0) } else { t.surface.alpha(1.0) });
        }
        let c = if hot { t.text_hi } else { t.text_dim };
        ui.cv.icon_px("search", r.x + 14, r.cy() - 10, 20, c);
        if wide {
            ui.text_in(PX, R::new(r.x + 46, 0, r.w - 56, th), "поиск", c);
        }
        // то же, что «Пуск»; без встроенного лаунчера — своя команда
        ui.zone(r, if crate::features::LAUNCHER { Act::TaskStart } else { Act::Launcher }, Cur::Pointer);
        x = r.right() + 4;
    }
    apps(ui, st, out, R::new(x, 0, (right - x).max(0), th));
}

/// время и под ним дата; возвращает, где кончается место левее
fn clock(ui: &mut Ui, st: &State, w: i32, th: i32) -> i32 {
    let t = ui.t;
    let tm = crate::clock::local_now();
    let time = hikari_px::time::hm(&tm, st.set.clock_seconds);
    let date = format!("{:02}.{:02}.{}", tm.day, tm.mon, tm.year);
    let face = px(14);
    let tw = ui.w(face, "00.00.0000").max(ui.w(face, &date)).max(ui.w(face, &time));
    let r = R::new(w - tw - 28, 0, tw + 28, th);
    let hot = ui.hover(r) || st.popup_is("cal");
    if hot {
        ui.cv.fill(r, t.surface_hi.alpha(1.0));
    }
    let lh = ui.f.line(face);
    let y = (th - 2 * lh) / 2;
    ui.text_center(face, R::new(r.x, y, r.w, lh), &time, if hot { t.text_hi } else { t.text });
    ui.text_center(face, R::new(r.x, y + lh, r.w, lh), &date, if hot { t.text } else { t.text_dim });
    // непрочитанное
    if st.notifs.unread() && !st.popup_is("cal") {
        let c = if st.quiet() { t.text_faint } else { t.alert };
        crate::ctlpanel::blob(ui, R::new(r.right() - 11, 8, 6, 6), 3, c);
    }
    ui.zone(r, Act::Popup("cal"), Cur::Pointer);
    r.x - GAP / 2
}

fn apps(ui: &mut Ui, st: &State, out: &str, area: R) {
    let t = ui.t;
    let list = items(st, out);
    if list.is_empty() {
        return;
    }
    let bw = (area.w / list.len() as i32).clamp(MIN_BTN, BTN);
    for (i, it) in list.iter().enumerate() {
        let r = R::new(area.x + i as i32 * bw, 0, bw, area.h);
        if r.right() > area.right() {
            break;
        }
        let (focus, hot) = (it.focused(), ui.hover(r) || st.task_view.on(out, &it.id));
        let urgent = !focus && it.wins.iter().any(|w| w.urgent);
        if focus || hot {
            ui.cv.fill(r, if focus { t.surface_hi.alpha(1.0) } else { t.surface.alpha(1.0) });
        }
        let hidden = !it.wins.is_empty() && it.wins.iter().all(|w| st.wm.is_min(w));
        ui.app_icon(&it.icon, r.x + (r.w - ICON) / 2, r.cy() - ICON / 2 - 1, ICON, if hidden && !hot { 0.55 } else { 1.0 });
        if !it.wins.is_empty() {
            let side = if focus { 0 } else { 4 };
            let line = R::new(r.x + side, r.bottom() - 3, r.w - 2 * side, 3);
            let c = if urgent { t.alert } else { t.red };
            if it.wins.len() > 1 {
                ui.cv.fill(R::new(line.x, line.y, line.w - 10, 3), c);
                ui.cv.fill(R::new(line.right() - 8, line.y, 8, 3), t.text_faint);
            } else {
                ui.cv.fill(line, c);
            }
        }
        ui.zone(r, Act::TaskApp(it.id.clone()), Cur::Pointer);
    }
}

impl App {
    /// щелчок по программе; ax — середина её кнопки на мониторе
    pub fn taskbar_click(&mut self, id: &str, button: u32, out: &str, ax: i32) {
        let Some(it) = items(&self.st, out).into_iter().find(|i| i.id == id) else {
            return;
        };
        match (button, it.wins.as_slice()) {
            (crate::click::RMB, _) => {}
            (crate::click::MMB, _) | (_, []) => {
                self.task_view_mute(id);
                return self.dock_launch(&it);
            }
            (_, [w]) => {
                self.task_view_mute(id);
                return self.st.wm.toggle_minimize(w.id);
            }
            _ => return self.task_view_show(out, id, ax),
        }
        self.task_view_close();
        let rows = self.app_rows(&it);
        self.close_popup();
        let mut m = MenuState::new(out, 0, 0, &it.name, rows);
        let (mw, _) = crate::menu::size(&m, &mut self.res.fonts);
        // ниже экрана — open_menu сам поставит вплотную над панелью
        (m.x, m.y) = (ax - mw / 2, self.output_size(out).1);
        self.open_menu(m);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wm::{Win, Wm, Ws};
    use crate::{font::Fonts, gfx::Canvas, icons::Icons};

    fn state() -> State {
        let mut set = Settings::default();
        set.bar_taskbar = true;
        // прежний вид бара панели не мешает
        (set.bar_island, set.bar_split, set.bar_float, set.bar_pos) = (true, true, true, "left".into());
        set.dock_pins = vec![];
        let mut st = State::new(set, Wm::default());
        for id in 1..=2 {
            st.wm.ws.push(Ws { id, idx: id as u32, output: "t".into(), active: id == 1, focused: id == 1, ..Default::default() });
        }
        for (id, ws, app) in [(1, 1, "firefox"), (2, 1, "kitty"), (3, 2, "kitty"), (4, 2, "org.telegram.desktop")] {
            st.wm.wins.push(Win { id, ws: Some(ws), app_id: app.into(), title: app.into(), focused: id == 1, ..Default::default() });
        }
        (st.sys.online, st.sys.wifi) = (true, true);
        st
    }

    #[test]
    fn taskbar_groups_windows_and_picks_workspaces() {
        let mut st = state();
        let list = items(&st, "t");
        assert_eq!(list.len(), 3);
        assert_eq!(list.iter().map(|i| i.wins.len()).collect::<Vec<_>>(), [1, 2, 1]);
        st.set.taskbar_wins = "current".into();
        assert_eq!(items(&st, "t").iter().map(|i| i.wins.len()).collect::<Vec<_>>(), [1, 1]);
    }

    #[test]
    fn taskbar_look() {
        for (light, w, tall) in [(false, 1920, 44), (true, 1920, 44), (false, 900, 40), (false, 1920, 56)] {
            let mut st = state();
            st.set.light = light;
            st.set.taskbar_h = tall;
            st.t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, light);
            assert_eq!(crate::bar::geo(&st.set, w), (0, 0, tall));
            assert!(crate::bar::low(&st.set) && !crate::bar::vert(&st.set) && !crate::island::on(&st.set));
            let mut buf = vec![0u32; (w * tall) as usize];
            let (mut f, mut ic) = (Fonts::new(), Icons::new(&std::env::var("HIKARI_TEST_ICONS").unwrap_or("hicolor".into())));
            let mut ui = Ui {
                cv: Canvas::new(&mut buf, w, tall), f: &mut f, ic: &mut ic, t: st.t, zones: vec![],
                ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
            };
            crate::bar::draw(&mut ui, &st, "t", w, tall);
            for a in [Act::TaskStart, Act::Popup("control"), Act::Popup("cal"), Act::TaskApp("kitty".into())] {
                assert!(ui.zones.iter().any(|z| z.act == a), "{a:?}");
            }
            assert_eq!(ui.zones.iter().filter(|z| z.act == Act::TaskStart).count(), 2);
            // ничего не наезжает друг на друга
            let mut z: Vec<R> = ui.zones.iter().filter(|z| z.act != Act::BarBg && z.act != Act::Popup("cal")).map(|z| z.r).collect();
            z.sort_by_key(|r| r.x);
            assert!(z.windows(2).all(|p| p[0].right() <= p[1].x), "{z:?}");
            if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
                let img = image::RgbaImage::from_fn(w as u32, tall as u32, |x, y| {
                    let p = buf[(y as i32 * w + x as i32) as usize];
                    image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8])
                });
                img.save(format!("{dir}/taskbar-{w}-{tall}-{light}.png")).unwrap();
            }
        }
    }
}
