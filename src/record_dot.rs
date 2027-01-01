// Точка записи поверх экрана, пока идёт запись: под курсором раскрывается в капсулу — время и кнопки
// звука, нажатие на саму точку в открытой капсуле запись заканчивает. Правил в компоновщике не просим, поэтому точка
// стоит вне записываемой зоны, если есть где; при записи всего экрана её видно и на видео.
use crate::app::{App, SKind, State};
use crate::ctlpanel::blob;
use crate::font::PX;
use crate::gfx::R;
use crate::ui::{Act, Cur, Ui};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};

/// поверхность целиком: капсула в самом широком виде
const W: i32 = 210;
const H: i32 = 44;
/// от края экрана
const EDGE: i32 = 10;
/// точка; курсор ловит квадрат со стороной H вокруг неё
const DOT: i32 = 12;
const KEY: i32 = 36;
const PAD: i32 = 16;

const PLACES: [(&str, Anchor); 4] = [
    ("top-right", Anchor::TOP.union(Anchor::RIGHT)),
    ("bottom-right", Anchor::BOTTOM.union(Anchor::RIGHT)),
    ("top-left", Anchor::TOP.union(Anchor::LEFT)),
    ("bottom-left", Anchor::BOTTOM.union(Anchor::LEFT)),
];

/// Первый угол, где капсула не задевает зону записи; нет такого — сверху справа. pad — сколько у
/// краёв занял бар: сверху, справа, снизу, слева
fn place((w, h): (i32, i32), area: R, pad: [i32; 4]) -> (&'static str, Anchor) {
    let free = |name: &str| {
        let x = if name.ends_with("right") { w - pad[1] - EDGE - W } else { pad[3] + EDGE };
        let y = if name.starts_with("bottom") { h - pad[2] - EDGE - H } else { pad[0] + EDGE };
        R::new(x, y, W, H).inter(&area).empty()
    };
    PLACES.into_iter().find(|p| free(p.0)).unwrap_or(PLACES[0])
}

/// рисует точку или капсулу и отдаёт место, которое ловит курсор
pub fn draw(ui: &mut Ui, st: &State, side: &str, w: i32, h: i32) -> Vec<R> {
    let Some((rec, label)) = st.record.as_ref().zip(st.record_label()) else { return vec![] };
    let right = !side.contains("left");
    const KEYS: i32 = 2 * KEY + 4;
    // точка · время · кнопки; у правого края время слева, а точка справа: она стоит под курсором
    let tw = crate::record::time_width(ui, &label);
    let full = (H + tw + 10 + KEYS + if right { PAD - 10 + 8 } else { 4 }).min(w);
    let full = R::new(if right { w - full } else { 0 }, 0, full, h);
    let catch = R::new(if right { w - H } else { 0 }, 0, H, h);
    let open = ui.hover(if rec.dot_open.get() { full } else { catch });
    rec.dot_open.set(open);
    let k = rec.motion.one(ui, st, 0, 0.0, f32::from(u8::from(open)), crate::motion::CALM);
    let mix = |a: i32, b: i32| (a as f32 + (b - a) as f32 * k).round() as i32;
    let dot = R::new(catch.x + (H - DOT) / 2, catch.cy() - DOT / 2, DOT, DOT);
    // капсула вырастает из точки
    let (l, t) = (mix(dot.x, full.x), mix(dot.y, full.y));
    let shell = R::new(l, t, mix(dot.right(), full.right()) - l, mix(dot.bottom(), full.bottom()) - t);
    if k > 0.0 {
        crate::soft::float(ui, shell, shell.h / 2);
        // начинка проступает, когда ей уже есть место: кнопки вырастают вместе с капсулой
        let late = (k * 2.0 - 1.0).clamp(0.0, 1.0);
        let keys = if right { catch.x - KEYS } else { shell.right() - 4 - KEYS };
        let (time, end) = if right { (shell.x + PAD, keys) } else { (catch.right() - 6, keys) };
        ui.cv.push_clip(R::new(time, shell.y, (end - time).max(0), shell.h));
        let ink = ui.t.text_hi.fade(late);
        ui.text_in(PX, R::new(time, shell.y, full.w, shell.h), &label, ink);
        ui.cv.pop_clip();
        let d = (KEY.min(shell.h - 8) as f32 * late).round() as i32;
        for (i, mic) in [false, true].into_iter().enumerate() {
            if d < 10 {
                break;
            }
            let on = rec.sound.on(mic);
            let icon = match (mic, on) {
                (false, true) => "speaker",
                (false, false) => "mute",
                (true, true) => "mic",
                (true, false) => "micx",
            };
            let x = keys + i as i32 * (KEY + 4) + (KEY - d) / 2;
            let live = rec.sound.live(mic);
            crate::soft::key(ui, R::new(x, shell.cy() - d / 2, d, d), icon, on && live, live && open, Act::RecordSound(mic));
        }
    }
    let red = crate::record::RED;
    // случайный щелчок по закрытой точке запись не оборвёт: только когда капсула раскрылась
    let ready = open && k > 0.98;
    let c = if ready && ui.hover(catch) { red.lerp(crate::theme::WHITE, 0.15) } else { red };
    blob(ui, dot, DOT / 2, c.fade(0.55 + 0.45 * k));
    if ready {
        ui.zone(catch, Act::RecordStop, Cur::Pointer);
    }
    vec![if open { full } else { catch }]
}

impl App {
    /// сколько у краёв монитора занял видимый бар: сверху, справа, снизу, слева
    fn bar_pad(&self, out: &str, (w, h): (i32, i32)) -> [i32; 4] {
        let set = &self.st.set;
        let under = self.covered().as_deref() == Some(out) || self.st.peek.on;
        // островок стоит посередине края и углам не мешает
        if under || crate::island::on(set) || !self.surfs.values().any(|s| s.kind == SKind::Bar && s.output == out && !s.closing) {
            return [0; 4];
        }
        let deep = crate::bar::geo_on(set, w, h).0 + crate::bar::thick(set);
        ["top", "right", "bottom", "left"].map(|e| if e == crate::bar::edge(set) { deep } else { 0 })
    }

    /// точка есть всю запись, с открытия портала до остановки
    pub(crate) fn record_dot_sync(&mut self) {
        let want = self.st.record_label().and(self.st.record.as_ref()).map(|s| {
            let (out, size, area) = s.place();
            let pad = self.bar_pad(out, size);
            let (side, anchor) = place(size, area, pad);
            (out.to_string(), anchor, pad, format!("{side} {pad:?}"))
        });
        let have = self.find(&SKind::RecordDot);
        if let Some((out, _, _, key)) = &want {
            if have.iter().any(|id| self.surfs.get(id).is_some_and(|s| s.output == *out && s.anchor_side == *key)) {
                return;
            }
        }
        for id in have {
            self.destroy(id);
        }
        let Some((out, anchor, pad, key)) = want else { return };
        if let Some(s) = &self.st.record {
            s.motion.forget(0);
            s.dot_open.set(false);
        }
        let [top, right, bottom, left] = pad.map(|p| p + EDGE);
        let id = self.mk(
            SKind::RecordDot,
            &out,
            Layer::Overlay,
            "hikari-record-dot",
            anchor,
            (W, H),
            (top, right, bottom, left),
            -1,
            KeyboardInteractivity::None,
        );
        if let Some(s) = self.surfs.get_mut(&id) {
            s.anchor_side = key;
        }
    }

    /// звук системы или микрофон — на ходу; запомнится до следующей записи
    pub(crate) fn record_sound(&mut self, mic: bool) {
        let p = &mut self.st.set.record_settings;
        let now = if mic { &mut p.sound_mic } else { &mut p.sound_system };
        let on = match &self.st.record {
            Some(s) => !s.sound.on(mic),
            None => !*now,
        };
        *now = on;
        if let Some(s) = &self.st.record {
            s.sound.set(mic, on);
        }
        self.settings_changed();
        self.dirty(&SKind::RecordDot);
        self.dirty(&SKind::Popup);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dot_keeps_out_of_the_recorded_area_when_it_can() {
        let screen = (1280, 720);
        let at = |r| place(screen, r, [0; 4]).0;
        assert_eq!(at(R::new(0, 0, 600, 720)), "top-right");
        assert_eq!(at(R::new(600, 0, 680, 500)), "bottom-right");
        assert_eq!(at(R::new(600, 0, 680, 720)), "top-left");
        assert_eq!(at(R::new(0, 0, 1280, 600)), "bottom-right");
        assert_eq!(at(R::new(0, 0, 1280, 720)), "top-right", "весь экран");
        // под баром сверху углу не хватает места над зоной
        let low = R::new(0, 60, 1280, 560);
        assert_eq!(at(low), "top-right");
        assert_eq!(place(screen, low, [32, 0, 0, 0]).0, "bottom-right");
    }

    #[test]
    fn opens_under_the_pointer_and_shows_both_switches() {
        use crate::{config::Settings, font::Fonts, gfx::Canvas, wm::Wm};
        let (mut f, mut ic) = (Fonts::new(), crate::icons::Icons::new("hicolor"));
        let mut sheets = vec![];
        for light in [false, true] {
            let mut st = State::new(Settings::default(), Wm::default());
            st.set.animations = true;
            st.t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, light);
            st.record = Some(crate::record::Session::sample(3725));
            let mut paint = |st: &State, side: &str, ptr: Option<(f64, f64)>| {
                let back = if light { 0xffd8d8d8 } else { 0xff303038 };
                let mut buf = vec![back; (W * H) as usize];
                let mut ui = Ui {
                    cv: Canvas::new(&mut buf, W, H), f: &mut f, ic: &mut ic, t: st.t, zones: vec![],
                    ptr, down: false, anim: false, blink: false, tr: crate::i18n::tr,
                };
                let input = draw(&mut ui, st, side, W, H);
                let (moving, acts) = (ui.anim, ui.zones.iter().map(|z| z.act.clone()).collect::<Vec<_>>());
                (buf, input, moving, acts)
            };
            for side in ["top-right", "bottom-left"] {
                let right = side.ends_with("right");
                let on_dot = (if right { W - 22 } else { 22 } as f64, 22.0);
                st.record = Some(crate::record::Session::sample(3725));
                let (shot, input, moving, acts) = paint(&st, side, None);
                sheets.push((light, shot));
                // закрытая ловит мышь только у самой точки
                assert!(input == [R::new(if right { W - H } else { 0 }, 0, H, H)] && !moving && acts.is_empty());
                let (_, input, moving, acts) = paint(&st, side, Some(on_dot));
                assert!(!acts.contains(&Act::RecordStop), "ещё раскрывается");
                assert!(moving && input[0].w > 150, "{input:?}");
                for i in 0..200 {
                    let (shot, _, moving, _) = paint(&st, side, Some(on_dot));
                    if [10, 18, 26].contains(&i) {
                        sheets.push((light, shot));
                    }
                    if !moving {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(8));
                }
                // курсор дошёл до дальнего края капсулы — она не закрывается
                let (shot, input, moving, acts) = paint(&st, side, Some((if right { W - input[0].w + 4 } else { input[0].w - 4 } as f64, 20.0)));
                assert!(!moving && input[0].w > 150 && input[0].w <= W);
                assert_eq!(acts, [Act::RecordSound(false), Act::RecordSound(true), Act::RecordStop]);
                sheets.push((light, shot));
                st.record.as_ref().unwrap().sound.set(true, false);
                sheets.push((light, paint(&st, side, Some(on_dot)).0));
                assert!(paint(&st, side, None).2, "закрывается тоже плавно");
            }
        }
        if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
            let z = 2;
            let img = image::RgbImage::from_fn((W * z * 2) as u32, (H * z * sheets.len() as i32 / 2) as u32, |x, y| {
                let (x, y) = (x as i32 / z, y as i32 / z);
                let half = sheets.len() / 2;
                let p = sheets[(x / W) as usize * half + (y / H) as usize].1[(y % H * W + x % W) as usize];
                image::Rgb([(p >> 16) as u8, (p >> 8) as u8, p as u8])
            });
            img.save(format!("{dir}/record-dot.png")).unwrap();
        }
    }
}
