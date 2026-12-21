// Превью «эффектов обоев» в настройках: обои пользователя размером с кадр, а поверх — тот же
// снегопад (snow.rs) и та же атмосфера (atmo.rs), что на столе, только своим экземпляром. Открыта
// подвкладка погоды — в кадре она, что бы ни шло на столе; «общее» — то, что идёт на самом деле.
// Кадры — своим таймером, пока окно настроек открыто на этой вкладке и превью не на паузе;
// готовый кадр — картинкой в State, вкладка (wallfx.rs) только выводит её.

use crate::app::{App, SKind, State};
use crate::fxset::View;
use crate::gfx::Img;
use calloop::timer::{TimeoutAction, Timer};
use std::cell::Cell;
use std::time::{Duration, Instant};

/// кадров в секунду превью — не больше
const FPS_MAX: u32 = 30;

#[derive(Default)]
pub struct Prev {
    snow: crate::snow::Snow,
    /// обои в размере кадра: от каких обоев и какого размера
    bg: Option<(String, u64, i32, i32, Img)>,
    /// готовый кадр
    pub img: Option<Img>,
    /// размер кадра — его задаёт вкладка при отрисовке
    pub size: Cell<(i32, i32)>,
    pub paused: bool,
    /// «без эффекта»: исходные обои
    pub compare: bool,
    /// найденный объект поверх кадра: 0 — нет, 1 — объект (фон притушен, кайма), 2 — глубина
    pub view: u8,
    /// «ещё настройки» на панели раскрыты
    pub more: bool,
    t: f32,
    at: Option<Instant>,
    timer: Option<calloop::RegistrationToken>,
    /// что показывал прошлый кадр: сменилось — снег с нуля
    shown: Option<&'static str>,
}

/// какую подвкладку показывает превью: None — что идёт на самом деле («общее»)
pub fn force(tab: &'static str) -> Option<&'static str> {
    (tab != "general").then_some(tab)
}

/// Общие эффекты показываем на основных обоях, отдельные — на выбранном выходе.
pub fn output(st: &State) -> &str {
    if st.fx_edit_out.is_empty() {
        &st.wall_main_out
    } else {
        &st.fx_edit_out
    }
}

pub fn shared(st: &State) -> bool {
    crate::wall::shared_image(st, output(st))
}

/// обои «как обложка» в w×h: каждый пиксель — среднее 2×2 точек исходника
fn cover(src: &Img, w: i32, h: i32) -> Img {
    let (iw, ih) = (src.w as f32, src.h as f32);
    let k = (w as f32 / iw).max(h as f32 / ih);
    let (ox, oy) = ((iw * k - w as f32) / 2.0, (ih * k - h as f32) / 2.0);
    let mut px = Vec::with_capacity((w * h) as usize);
    let at = |x: f32, y: f32| {
        let xi = (x as i32).clamp(0, src.w - 1);
        let yi = (y as i32).clamp(0, src.h - 1);
        src.px[(yi * src.w + xi) as usize]
    };
    for y in 0..h {
        for x in 0..w {
            let mut s = [0u32; 3];
            for (dx, dy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                let c = at((x as f32 + dx + ox) / k, (y as f32 + dy + oy) / k);
                s[0] += (c >> 16) & 255;
                s[1] += (c >> 8) & 255;
                s[2] += c & 255;
            }
            px.push(0xff00_0000 | (s[0] / 4) << 16 | (s[1] / 4) << 8 | s[2] / 4);
        }
    }
    Img { w, h, px }
}

/// поверх непрозрачного d — c с умноженной альфой
fn over(d: u32, c: u32) -> u32 {
    let a = c >> 24;
    if a == 0 {
        return d;
    }
    let na = 255 - a;
    let m = |s: u32| ((((d >> s) & 255) * na / 255 + ((c >> s) & 255)).min(255)) << s;
    0xff00_0000 | m(16) | m(8) | m(0)
}

impl App {
    /// нужно ли превью сейчас
    fn fxprev_wanted(&self) -> bool {
        self.fxprev_visible()
            && ((!self.st.fxprev.paused && self.fxprev_moving()) || self.fxprev_stale())
    }

    /// готового кадра нет или он другого размера (окно открыли, растянули): нужен ещё один
    fn fxprev_stale(&self) -> bool {
        let p = &self.st.fxprev;
        let size = p.size.get();
        // размер ещё не известен (вкладка не рисовалась) — тоже ждать кадр
        !p.img.as_ref().is_some_and(|i| (i.w, i.h) == size)
    }

    /// превью на экране: окно настроек открыто на этой вкладке
    fn fxprev_visible(&self) -> bool {
        crate::features::WEATHER && self.st.settings_shown && self.st.stab == "wallfx"
    }

    /// в кадре что-то движется: осадки или клочья тумана. «Без эффекта», свет, туман без
    /// клочьев, ничего не идёт — кадр неподвижен, таймер не нужен
    fn fxprev_moving(&self) -> bool {
        if self.st.fxprev.compare {
            return false;
        }
        let fx = View::preview(&self.st);
        crate::snow::kind(&fx).is_some() || crate::atmo::animated(&fx)
    }

    /// запустить кадры превью, если оно видно; остановится таймер сам
    pub fn fxprev_sync(&mut self) {
        if !self.fxprev_wanted() {
            return;
        }
        if self.st.fxprev.timer.is_none() {
            self.st.fxprev.at = None;
            let t = self
                .handle
                .insert_source(Timer::immediate(), |_, _, app: &mut App| {
                    match app.fxprev_frame() {
                        Some(d) => TimeoutAction::ToDuration(d),
                        None => {
                            app.st.fxprev.timer = None;
                            TimeoutAction::Drop
                        }
                    }
                })
                .ok();
            self.st.fxprev.timer = t;
        }
    }

    pub fn set_fx_target(&mut self, out: String) {
        if !out.is_empty() && !self.st.wall_output_names.contains(&out) {
            return;
        }
        self.st.fx_edit_out = out;
        self.st.fx_hex.wipe();
        self.st.field_focus = None;
        self.st.fxprev.view = 0;
        self.st.fxprev.bg = None;
        self.st.fxprev.snow = Default::default();
        if self.fxprev_visible() {
            self.fxprev_draw(0.0);
        }
        self.fxprev_sync();
        self.dirty(&SKind::Settings);
    }

    pub fn inherit_fx(&mut self) {
        if self.st.fx_edit_out.is_empty() {
            return;
        }
        self.st.set.fx_outputs.remove(&self.st.fx_edit_out);
        self.st.fx_hex.wipe();
        self.st.field_focus = None;
        self.st.fxprev.snow = Default::default();
        self.settings_changed();
    }

    /// сменились настройки или подвкладка: таймер — если превью теперь видно; на паузе — новый
    /// кадр с теми же частицами
    pub fn fxprev_changed(&mut self) {
        // неподвижный кадр (пауза, «без эффекта», нечему двигаться) — один раз здесь
        if self.fxprev_visible() && !self.fxprev_wanted() {
            self.fxprev_draw(0.0);
        }
        self.fxprev_sync();
    }

    /// на паузе кадр не обновляется сам: размер окна сменился — перерисовать под новый
    pub fn fxprev_fit(&mut self) {
        // окно закрыто или вкладка другая: кадр, обои под кадр и свой снегопад — прочь
        if !(self.st.settings_shown && self.st.stab == "wallfx") {
            self.fxprev_release();
            return;
        }
        if self.fxprev_wanted() {
            return;
        }
        let p = &self.st.fxprev;
        let size = p.size.get();
        if p.img.as_ref().is_some_and(|i| (i.w, i.h) == size) {
            return;
        }
        self.fxprev_draw(0.0);
        self.dirty_where(|k| matches!(k, SKind::Settings));
    }

    /// кнопки под превью: «без эффекта», «пауза»
    pub fn fxprev_toggle(&mut self, what: &str) {
        let p = &mut self.st.fxprev;
        match what {
            "compare" => p.compare = !p.compare,
            "view" => p.view = (p.view + 1) % 3,
            "more" => {
                p.more = !p.more;
                self.dirty_where(|k| matches!(k, SKind::Settings));
                return;
            }
            _ => p.paused = !p.paused,
        }
        // кадр с новым видом — сразу, даже на паузе
        self.fxprev_draw(0.0);
        self.fxprev_sync();
        let _ = self.conn.flush();
        self.dirty_where(|k| matches!(k, SKind::Settings));
    }

    /// высота экрана, под которую подобраны скорости снега
    fn fxprev_screen_h(&self) -> f32 {
        self.output_size(output(&self.st)).1.max(1) as f32
    }

    /// шаг на dt секунд и кадр в self.st.fxprev.img
    fn fxprev_draw(&mut self, dt: f32) {
        let (w, h) = self.st.fxprev.size.get();
        if w <= 0 || h <= 0 {
            return;
        }
        let stamp = self.st.wall_preview_stamp;
        let out = output(&self.st).to_string();
        let shared = shared(&self.st);
        let fresh_bg = !matches!(&self.st.fxprev.bg,
            Some((o, s, bw, bh, _)) if *o == out && *s == stamp && *bw == w && *bh == h);
        if fresh_bg {
            let img = match crate::wall::image_on(&self.st, &out) {
                Some(src) if src.w > 0 && src.h > 0 => cover(src, w, h),
                _ => Img {
                    w,
                    h,
                    px: vec![0xff00_0000 | (self.st.t.bg.0 & 0xff_ffff); (w * h) as usize],
                },
            };
            self.st.fxprev.bg = Some((out, stamp, w, h, img));
        }
        let mut px = match &self.st.fxprev.bg {
            Some((.., img)) => img.px.clone(),
            None => return,
        };
        if !self.st.fxprev.compare {
            let force = force(self.st.fx_tab);
            if self.st.fxprev.shown != force {
                self.st.fxprev.shown = force;
                self.st.fxprev.snow = Default::default();
            }
            // скорости снега — для экрана; в маленьком кадре время идёт медленнее, иначе всё
            // пролетает кадр за долю секунды
            let k = (h as f32 / self.fxprev_screen_h()).clamp(0.1, 1.0).sqrt();
            self.st.fxprev.t += dt;
            let mut sn = std::mem::take(&mut self.st.fxprev.snow);
            let fx = View::preview(&self.st);
            if let Some((bw, bh, a)) = crate::atmo::preview(&fx, w, h, self.st.fxprev.t, shared) {
                let q = crate::atmo::CELL;
                for y in 0..h {
                    let row = ((y / q).min(bh - 1) * bw) as usize;
                    for x in 0..w {
                        let i = (y * w + x) as usize;
                        px[i] = over(px[i], a[row + (x / q).min(bw - 1) as usize]);
                    }
                }
            }
            // осадков нет — ни буфера частиц, ни прохода по пикселям
            if crate::snow::kind(&fx).is_some() {
                let mut pixels = vec![0u32; (w * h) as usize];
                crate::snow::preview(&mut sn, &fx, w, h, dt * k, &mut pixels, shared);
                for (d, c) in px.iter_mut().zip(pixels) {
                    *d = over(*d, c);
                }
            }
            self.st.fxprev.snow = sn;
        }
        if !shared {
            self.st.fxprev.view = 0;
        } else if self.st.fxprev.view > 0 {
            self.fxprev_object(w, h, &mut px);
        }
        self.st.fxprev.img = Some(Img { w, h, px });
    }

    /// найденный объект поверх кадра: фон притушен, кайма акцентом; или глубина серым
    fn fxprev_object(&self, w: i32, h: i32, px: &mut [u32]) {
        let st = &self.st;
        let Some(c) = st.cut.data.as_ref().or(st.cut.held.as_ref()) else {
            return;
        };
        let Some(map) = crate::cutout::ScreenMap::with(st, c, w, h) else {
            return;
        };
        let acc = st.t.red.0 & 0xff_ffff;
        let (ar, ag, ab) = ((acc >> 16) & 255, (acc >> 8) & 255, acc & 255);
        let mut mask = vec![0u8; (w * h) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize;
                let Some((u, v)) = map.uv(x as f32 + 0.5, y as f32 + 0.5) else {
                    continue;
                };
                if st.fxprev.view == 2 {
                    let (ui, vi) = ((u as i32).min(c.w - 1), (v as i32).min(c.h - 1));
                    let d = c.depth.get((vi * c.w + ui) as usize).copied().unwrap_or(0) as u32;
                    px[i] = 0xff00_0000 | d << 16 | d << 8 | d;
                    continue;
                }
                let m = crate::cutout::mask_at(c, u, v);
                mask[i] = m;
                let m = m as u32;
                let p = px[i];
                let lit = |s: u32, a: u32| {
                    let v = (p >> s) & 255;
                    let dim = v * 30 / 100 + a * 15 / 100;
                    ((dim * (255 - m) + v * m) / 255) << s
                };
                px[i] = 0xff00_0000 | lit(16, ar) | lit(8, ag) | lit(0, ab);
            }
        }
        if st.fxprev.view == 1 {
            // кайма: граница маски
            let wu = w as usize;
            for y in 1..(h - 1) as usize {
                for x in 1..wu - 1 {
                    let i = y * wu + x;
                    if mask[i] > 127 && [i - 1, i + 1, i - wu, i + wu].iter().any(|&j| mask[j] <= 127) {
                        px[i] = 0xff00_0000 | acc;
                    }
                }
            }
        }
    }

    /// всё, что держит превью: кадр, обои под его размер, частицы
    fn fxprev_release(&mut self) {
        let p = &mut self.st.fxprev;
        if p.img.is_none() && p.bg.is_none() && p.timer.is_none() {
            return;
        }
        if let Some(t) = p.timer.take() {
            self.handle.remove(t);
        }
        let p = &mut self.st.fxprev;
        p.img = None;
        p.bg = None;
        p.snow = Default::default();
        p.shown = None;
        p.at = None;
        p.size.set((0, 0));
    }

    /// кадр превью по таймеру; None — превью больше не нужно
    fn fxprev_frame(&mut self) -> Option<Duration> {
        if !self.fxprev_wanted() {
            self.st.fxprev.at = None;
            if !(self.st.settings_shown && self.st.stab == "wallfx") {
                let p = &mut self.st.fxprev;
                p.img = None;
                p.bg = None;
                p.snow = Default::default();
                p.shown = None;
            }
            return None;
        }
        let now = Instant::now();
        let dt = self
            .st
            .fxprev
            .at
            .map_or(0.0, |a| now.duration_since(a).as_secs_f32())
            .min(0.1);
        self.st.fxprev.at = Some(now);
        self.fxprev_draw(dt);
        self.dirty_where(|k| matches!(k, SKind::Settings));
        let fps = match self.st.set.fx_for(&self.st.fx_edit_out).snow_fps {
            0 => FPS_MAX,
            f => f.clamp(5, FPS_MAX),
        };
        Some(Duration::from_micros(1_000_000 / fps as u64))
    }
}
