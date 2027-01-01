// Модуль бара «система»: процессор, память, температура, видеокарта, диск и вентилятор одной кнопкой.
// Что показывать и как — вкладка «бар»; щелчок открывает одно общее окошко (barpop.rs). Прежние
// отдельные модули при первом запуске собираются в этот.

use crate::app::State;
use crate::config::Settings;
use crate::ctlpanel::blob;
use crate::font::PX;
use crate::gfx::{C, R};
use crate::ui::{Act, Cur, Ui};

/// ключ модуля в списках бара
pub const ID: &str = "load";

/// что умеет показывать, в этом же порядке: ключ (loadShow, он же прежний модуль), значок, название
pub const ITEMS: &[(&str, &str, &str)] = &[
    ("cpu", "cpu", "процессор"),
    ("ram", "ram", "память"),
    ("temp", "temp", "температура"),
    ("gpu", "chart", "видеокарта"),
    ("fan", "fan", "вентилятор"),
    ("disk", "save", "диск"),
];

/// вид: значение настройки и подпись
pub const STYLES: &[(&str, &str)] = &[("number", "число"), ("gauge", "шкала"), ("graph", "график")];

const ICON: i32 = 16;
const PAD: i32 = 10;
/// подложка свисает за края модуля: в ширину не входит, иначе она складывалась бы с зазором бара
const OVER: i32 = 8;
const BAR: i32 = 34;

struct Bit {
    key: &'static str,
    icon: &'static str,
    text: String,
    v: f32,
    hot: bool,
}

/// показатели, которые выбраны и которые у этой машины есть
fn bits(st: &State) -> Vec<Bit> {
    let s = &st.sys;
    let pct = |v: f32| format!("{:.0}%", v * 100.0);
    let one = |key: &'static str, icon: &'static str| -> Option<Bit> {
        let (text, v, hot) = match key {
            "cpu" => (pct(s.cpu), s.cpu, s.cpu > 0.95),
            "ram" => (pct(s.mem), s.mem, s.mem > 0.92),
            "temp" => (format!("{:.0}°", s.temp), s.temp / 100.0, s.temp > 85.0),
            "gpu" if !s.has_gpu => return None,
            // спящую карту не будят
            "gpu" if s.gpu_sleep => (crate::i18n::tr("спит").to_string(), 0.0, false),
            "gpu" if !s.gpu_load_valid => ("—".into(), 0.0, false),
            "gpu" => (pct(s.gpu_load), s.gpu_load, s.gpu_temp > 90.0),
            "fan" if st.fan.present => (pct(st.fan.pct()), st.fan.pct(), st.fan.critical),
            "disk" => (pct(s.disk), s.disk, s.disk > 0.92),
            _ => return None,
        };
        Some(Bit { key, icon, text, v: v.clamp(0.0, 1.0), hot })
    };
    let mut v: Vec<Bit> = ITEMS
        .iter()
        .filter(|x| st.set.load_show.iter().any(|k| k == x.0))
        .filter_map(|x| one(x.0, x.1))
        .collect();
    // показывать нечего — кнопка всё равно нужна
    if v.is_empty() {
        v.push(Bit { key: "", icon: "cpu", text: String::new(), v: 0.0, hot: false });
    }
    v
}

/// ширина числа: по самому длинному обычному, чтобы соседи не дёргались
fn num_w(ui: &mut Ui, b: &Bit) -> i32 {
    if b.text.is_empty() {
        return 0;
    }
    ui.f.width(PX, &b.text).max(ui.f.width(PX, if b.key == "temp" { "88°" } else { "88%" }))
}

/// подложка: светлеет под мышью и пока окошко открыто
fn plate(ui: &mut Ui, st: &State, r: R) {
    if ui.hover(r) || st.popup_is("sys") {
        let c = ui.t.surface_hi.alpha(1.0);
        blob(ui, r, r.w.min(r.h) / 2, c);
    }
}

/// лежачий бар высотой h; возвращает ширину
pub fn module(ui: &mut Ui, st: &State, x: i32, h: i32, measure: bool) -> i32 {
    let all = bits(st);
    let style = st.set.load_style.as_str();
    let w_of = |ui: &mut Ui, b: &Bit| {
        let n = num_w(ui, b);
        let bar = if style == "number" || b.key.is_empty() { 0 } else { BAR + 6 };
        ICON + bar + if n > 0 { 5 + n } else { 0 }
    };
    // между показателями — тот же зазор, что между модулями
    let gap = st.set.num("bar_gap").max(8);
    let w = all.iter().map(|b| w_of(ui, b) + gap).sum::<i32>() - gap;
    if measure {
        return w;
    }
    let t = ui.t;
    let r = R::new(x - OVER, 3, w + 2 * OVER, h - 7);
    plate(ui, st, r);
    let cy = r.cy();
    let mut x = x;
    for b in all {
        let bw = w_of(ui, &b);
        let ink = if b.hot { t.alert } else { t.text_hi };
        ui.cv.icon_px(b.icon, x, cy - ICON / 2, ICON, if b.hot { t.alert } else { t.text_dim });
        let mut ix = x + ICON + 5;
        if style != "number" && !b.key.is_empty() {
            let c = R::new(ix + 1, cy - 3, BAR, 6);
            let graph = style == "graph" && b.key != "disk";
            if graph {
                draw_wave(ui, st, b.key, R::new(ix + 1, cy - 9, BAR, 18), ink);
            } else {
                blob(ui, c, 3, t.dim);
                blob(ui, R::new(c.x, c.y, ((c.w as f32 * b.v).round() as i32).max(6), c.h), 3, ink);
            }
            ix += BAR + 6;
        }
        ui.cv.text_in(ui.f, PX, R::new(ix, r.y, x + bw - ix + 2, r.h), &b.text, ink);
        x += bw + gap;
    }
    ui.zone(R::new(r.x, 0, r.w, h - 1), Act::Popup("sys"), Cur::Pointer);
    w
}

fn draw_wave(ui: &mut Ui, st: &State, key: &str, r: R, ink: C) {
    let (ser, k) = match key {
        "gpu" => (&st.sys.h_gpu_load, 1.0),
        "fan" => (&st.fan.h_pct, 1.0),
        _ => st.sys.series(key),
    };
    let v: Vec<f32> = ser.line(20).iter().map(|x| x / k).collect();
    ui.cv.push_clip(r);
    // бар раз в секунду: линия сразу на новом месте
    crate::barpop::wave(ui, r, &v, 1.0, ink);
    ui.cv.pop_clip();
}

/// боковой бар: значок и под ним число; возвращает высоту
pub fn vmodule(ui: &mut Ui, st: &State, x: i32, w: i32, y: i32, measure: bool) -> i32 {
    let all = bits(st);
    let one = |b: &Bit| ICON + if b.text.is_empty() { 0 } else { 18 };
    let h = all.iter().map(|b| one(b) + 8).sum::<i32>() - 8 + 2 * PAD;
    if measure {
        return h;
    }
    let t = ui.t;
    let r = R::new(x + 2, y, w - 4, h);
    plate(ui, st, r);
    let mut iy = y + PAD;
    for b in all {
        let ink = if b.hot { t.alert } else { t.text_hi };
        ui.cv.icon_px(b.icon, x + (w - ICON) / 2, iy, ICON, if b.hot { t.alert } else { t.text_dim });
        // в узкой полосе знак процента не влезает
        let s = b.text.trim_end_matches('%');
        ui.cv.text_center(ui.f, crate::font::px(14), R::new(x, iy + ICON, w, 18), s, ink);
        iy += one(&b) + 8;
    }
    ui.zone(r, Act::Popup("sys"), Cur::Pointer);
    h
}

impl Settings {
    /// показывает ли модуль «система» этот показатель
    pub fn load_has(&self, key: &str) -> bool {
        self.on_bar(ID) && (crate::taskbar::on(self) || !self.bar_module_hidden(ID)) && self.load_show.iter().any(|k| k == key)
    }

    /// Прежние отдельные модули (процессор, память…) — в один, на место первого из них; скрытые не
    /// возвращаются. Только пока в файле нет loadShow
    pub(crate) fn merge_load(&mut self) {
        let old = |m: &str| ITEMS.iter().any(|x| x.0 == m);
        let mut show = vec![];
        let mut placed = self.in_bar(ID);
        for l in [&mut self.bar_left, &mut self.bar_center, &mut self.bar_right] {
            if !l.iter().any(|m| old(m)) {
                continue;
            }
            let mut out: Vec<String> = vec![];
            for m in l.drain(..) {
                if !old(&m) {
                    out.push(m);
                    continue;
                }
                let first = !placed && !self.bar_hidden.contains(&m);
                if first {
                    placed = true;
                    out.push(ID.into());
                } else if out.last().is_some_and(|p| crate::config::bar_module_kind(p) == "sep") {
                    // разделитель стоял перед ушедшим; тот, что после, останется
                    out.pop();
                }
                if !self.bar_hidden.contains(&m) {
                    show.push(m);
                }
            }
            *l = out;
        }
        self.bar_hidden.retain(|m| !old(m));
        if !show.is_empty() {
            self.load_show = show;
        }
        if STYLES.iter().any(|x| x.0 == self.cpu_style) {
            self.load_style = self.cpu_style.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wm::Wm;

    #[test]
    fn separate_modules_become_one_in_place_of_the_first() {
        let read = |s: &str| Settings::parse_disk(serde_json::from_str(s).unwrap());
        let s = read(r#"{"barV":1,"barCenter":[],"barLeft":["launcher"],"barRight":["tray","sep","cpu","sep","ram","sep","fan","sep","clock"]}"#);
        assert_eq!(s.bar_right[..5], ["tray", "sep", ID, "sep", "clock"]);
        assert_eq!(s.load_show, ["cpu", "ram", "fan"]);
        // скрытый не возвращается
        let s = read(r#"{"barV":1,"barRight":["cpu","temp","clock"],"barHidden":["temp"]}"#);
        assert_eq!(s.load_show, ["cpu"]);
        assert!(!s.bar_module_hidden("temp"));
        // собрано однажды: дальше решает пользователь
        let s = read(r#"{"barV":1,"loadShow":["disk"],"barRight":["clock"]}"#);
        assert!(!s.on_bar(ID));
        assert_eq!(s.load_show, ["disk"]);
        assert!(!s.load_has("disk"));
    }

    #[test]
    fn young_history_is_a_flat_line() {
        let mut s = crate::sys::Series::default();
        assert_eq!(s.line(3), [0.0; 3]);
        s.push(0.8);
        s.push(0.7);
        assert_eq!(s.line(4), [0.8, 0.8, 0.8, 0.7]);
        assert_eq!(s.line(1), [0.7]);
    }

    #[test]
    fn shows_only_what_is_chosen_and_present() {
        let mut st = State::new(Settings::default(), Wm::default());
        let keys = |st: &State| bits(st).iter().map(|b| b.key).collect::<Vec<_>>();
        st.set.load_show = vec!["ram".into(), "cpu".into(), "gpu".into(), "fan".into()];
        st.sys.has_gpu = false;
        st.fan.present = false;
        assert_eq!(keys(&st), ["cpu", "ram"]);
        st.fan.present = true;
        assert_eq!(keys(&st), ["cpu", "ram", "fan"]);
        st.set.load_show.clear();
        assert_eq!(keys(&st), [""]);
    }

    #[test]
    fn every_style_measures_what_it_draws() {
        use crate::{font::Fonts, gfx::Canvas};
        let mut st = State::new(Settings::default(), Wm::default());
        st.fan.present = true;
        st.set.load_show = ITEMS.iter().map(|x| x.0.to_string()).collect();
        (st.sys.cpu, st.sys.mem, st.sys.temp, st.sys.disk) = (0.97, 0.52, 61.0, 0.71);
        for i in 0..40 {
            st.sys.h_cpu.push(0.5 + 0.4 * (i as f32 * 0.6).sin());
            st.sys.h_mem.push(0.52);
            st.sys.h_temp.push(55.0 + i as f32 / 4.0);
        }
        let (w, h) = (700, 120);
        let mut f = Fonts::new();
        let mut ic = crate::icons::Icons::new("hicolor");
        let mut buf = vec![0xff000000; (w * h) as usize];
        let mut ui = Ui {
            cv: Canvas::new(&mut buf, w, h), f: &mut f, ic: &mut ic, t: st.t, zones: vec![],
            ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
        };
        for (i, (style, _)) in STYLES.iter().enumerate() {
            st.set.load_style = style.to_string();
            ui.cv.oy = i as i32 * 32;
            let m = module(&mut ui, &st, 4, 32, true);
            assert_eq!(module(&mut ui, &st, 4, 32, false), m);
            assert!(m < w, "{style}: {m}");
        }
        ui.cv.oy = 0;
        // подложка шире модуля: зазор до соседа она не съедает
        assert!(ui.zones.iter().all(|z| z.r.x < 4));
        assert_eq!(ui.zones.iter().filter(|z| z.act == Act::Popup("sys")).count(), 3);
        let side = vmodule(&mut ui, &st, 660, 36, 0, true);
        assert!(side > 100);
        if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
            let img = image::RgbaImage::from_fn(w as u32, h as u32, |x, y| {
                let p = buf[(y as i32 * w + x as i32) as usize];
                image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8])
            });
            img.save(format!("{dir}/load.png")).unwrap();
        }
    }
}
