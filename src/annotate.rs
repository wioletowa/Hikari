// Пометки на живом экране: только векторные линии на прозрачном слое.
// В режиме просмотра слой принимает мышь исключительно в пределах панели, клавиатуру — нигде.
use crate::app::{App, SKind};
#[cfg(target_endian = "little")]
use crate::gfx::tiny_skia as sk;
use crate::gfx::{BoxStyle, Canvas, C, R};
use crate::snap::{snap45, square, Mark, Snap, Tool};
use crate::theme::{Theme, WHITE};
use crate::ui::{Act, Tone, Ui};
use smithay_client_toolkit::{
    seat::{
        keyboard::{KeyEvent, Keysym},
        pointer::{PointerEvent, PointerEventKind},
    },
    shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer},
};
use std::time::{Duration, Instant};
use wayland_client::protocol::wl_output::WlOutput;
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape;

const LIFETIME: Duration = Duration::from_secs(30);
const HOLD: Duration = Duration::from_millis(600);

#[derive(Default)]
struct Ink {
    marks: Vec<Mark>,
    active: Option<Mark>,
    last: Option<Instant>,
}

impl Ink {
    fn begin(&mut self, p: (i32, i32), tool: Tool, color: C, size: i32) {
        let n = if tool == Tool::Count {
            self.marks
                .iter()
                .rev()
                .find(|m| m.tool == Tool::Count)
                .map_or(1, |m| m.n.saturating_add(1))
        } else {
            0
        };
        self.active = Some(Mark {
            tool,
            pts: vec![p],
            color,
            size,
            n,
            cache: Default::default(),
            plug: None,
        });
    }

    fn extend(&mut self, p: (i32, i32), shift: bool) -> bool {
        let Some(m) = self.active.as_mut() else {
            return false;
        };
        let origin = m.pts[0];
        let p = match (shift, m.tool) {
            (true, Tool::Pen | Tool::Arrow | Tool::Count) => snap45(origin, p),
            (true, Tool::Rect) => square(origin, p),
            _ => p,
        };
        // Как в скриншотилке: Shift спрямляет текущий штрих, обычное движение
        // после отпускания Shift продолжает линию с последней точки.
        if shift && m.tool == Tool::Pen {
            if m.pts.len() <= 2 && m.pts.last() == Some(&p) {
                return false;
            }
            m.pts.truncate(1);
            if p != origin {
                m.pts.push(p);
            }
            return true;
        }
        let p = if m.tool == Tool::Count {
            let r = crate::snapdraw::count_side(m.size) as f32 / 2. + 4.;
            if ((p.0 - origin.0) as f32).hypot((p.1 - origin.1) as f32) <= r {
                if m.pts.len() == 2 {
                    m.pts.truncate(1);
                    return true;
                }
                return false;
            }
            p
        } else {
            p
        };
        if m.pts.last() == Some(&p) {
            return false;
        }
        if m.tool == Tool::Pen || m.pts.len() == 1 {
            // Защита от многочасовой непрерывной протяжки. Продолжаем вести кончик линии.
            if m.pts.len() < 16384 {
                m.pts.push(p);
            } else {
                *m.pts.last_mut().unwrap() = p;
            }
        } else {
            m.pts[1] = p;
        }
        true
    }

    fn finish(&mut self, now: Instant) {
        if let Some(m) = self.active.take() {
            if self.marks.len() == 256 {
                self.marks.remove(0);
            }
            self.marks.push(m);
            self.last = Some(now);
        }
    }

    fn expire(&mut self, now: Instant) -> bool {
        if self.active.is_none()
            && self
                .last
                .is_some_and(|t| now.saturating_duration_since(t) >= LIFETIME)
        {
            *self = Self::default();
            return true;
        }
        false
    }
}

pub struct Overlay {
    pub output: WlOutput,
    pub drawing: bool,
    ink: Ink,
    tool: Tool,
    color: usize,
    size: i32,
    picker: Option<Picker>,
    pressed: Option<&'static str>,
    hover: Option<&'static str>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Picker {
    Color,
    Size,
}

fn toolbar(w: i32) -> R {
    let bw = (w - 8).clamp(1, 478);
    R::new((w - bw) / 2, 12, bw, 38)
}

impl Picker {
    fn rect(self, w: i32) -> R {
        let bar = toolbar(w);
        let width = bar.w.min(match self {
            Self::Color => 246,
            Self::Size => 160,
        });
        R::new((w - width) / 2, bar.bottom() + 4, width, 34)
    }
}

impl Overlay {
    fn color(&self, theme: &Theme) -> C {
        palette(theme)[self.color]
    }

    fn panel_at(&self, w: i32, x: f64, y: f64) -> bool {
        toolbar(w).contains(x, y) || self.picker.is_some_and(|p| p.rect(w).contains(x, y))
    }

    pub(crate) fn input(&self, w: i32) -> Option<Vec<R>> {
        input_region(self.drawing, self.picker, w)
    }
}

fn input_region(drawing: bool, picker: Option<Picker>, w: i32) -> Option<Vec<R>> {
    (!drawing).then(|| {
        let mut region = vec![toolbar(w)];
        region.extend(picker.map(|p| p.rect(w)));
        region
    })
}

const TOOLS: [(&str, &str, Tool); 4] = [
    ("pen", "pen", Tool::Pen),
    ("arrow", "arrow", Tool::Arrow),
    ("rect", "rect", Tool::Rect),
    ("count", "count", Tool::Count),
];
const ACTIONS: [(&str, &str); 10] = [
    ("pen", "pen"),
    ("arrow", "arrow"),
    ("rect", "rect"),
    ("count", "count"),
    ("color", ""),
    ("size", ""),
    ("undo", "left"),
    ("clear", "trash"),
    ("toggle", "cursor"),
    ("close", "close"),
];
const COLORS: [&str; 8] = ["c:theme", "c:0", "c:1", "c:2", "c:3", "c:4", "c:5", "c:6"];
const SIZES: [(&str, i32, &str); 3] = [("s:2", 2, "2"), ("s:4", 4, "4"), ("s:8", 8, "8")];

fn wheel_size(size: i32, direction: i32) -> i32 {
    let i = SIZES.iter().position(|&(_, px, _)| px == size).unwrap_or(1) as i32;
    // Положительная дельта — тоньше, отрицательная — толще, как у snap_wheel.
    SIZES[(i - direction.signum()).clamp(0, SIZES.len() as i32 - 1) as usize].1
}

fn palette(theme: &Theme) -> [C; 8] {
    let c = Snap::colors(theme);
    [theme.ember, c[0], c[1], c[2], c[3], c[4], c[5], c[6]]
}

fn content(r: R, slot: usize, len: usize, pad: i32) -> R {
    let w = (r.w - 2 * pad).max(0);
    let x = w * slot as i32 / len as i32;
    let end = w * (slot + 1) as i32 / len as i32;
    R::new(r.x + pad + x, r.y + 4, (end - x - 2).max(0), r.h - 8)
}

fn toolbar_buttons(w: i32) -> impl Iterator<Item = (R, &'static str, &'static str)> {
    let b = toolbar(w);
    let wide = b.w >= 444;
    let widths = [30, 30, 30, 30, 32, 40, 30, 30, b.w - 292, 30];
    let mut x = b.x + 5;
    ACTIONS
        .into_iter()
        .enumerate()
        .map(move |(i, (act, icon))| {
            let r = if wide {
                let r = R::new(x, b.y + 4, widths[i] - 2, b.h - 8);
                x += widths[i];
                r
            } else {
                content(b, i, ACTIONS.len(), 4)
            };
            (r, act, icon)
        })
}

fn swatch(ui: &mut Ui, r: R, c: C) {
    let s = (r.w - 6).clamp(1, 14);
    let chip = R::new(r.x + (r.w - s) / 2, r.y + (r.h - s) / 2, s, s);
    ui.cv.fill(chip, c);
    ui.cv.outline(chip, ui.t.border, 1);
}

fn dot(ui: &mut Ui, r: R, size: i32, col: C) {
    let d = size.min(r.w);
    ui.cv
        .fill(R::new(r.x + (r.w - d) / 2, r.y + (r.h - d) / 2, d, d), col);
}

fn draw_picker(ui: &mut Ui, a: &Overlay, picker: Picker, w: i32) {
    let p = picker.rect(w);
    ui.cv.pxbox(p, &BoxStyle::new(ui.t.panel, ui.t.border));
    match picker {
        Picker::Color => {
            for (i, (act, c)) in COLORS.into_iter().zip(palette(&ui.t)).enumerate() {
                let r = content(p, i, COLORS.len(), 4);
                ui.button(
                    r,
                    "",
                    "",
                    Tone::Ghost,
                    a.color == i,
                    true,
                    Act::SnapBtn(act),
                );
                swatch(ui, r, c);
            }
        }
        Picker::Size => {
            for (i, (act, sz, label)) in SIZES.into_iter().enumerate() {
                let r = content(p, i, SIZES.len(), 4);
                ui.button(
                    r,
                    label,
                    "",
                    Tone::Ghost,
                    a.size == sz,
                    true,
                    Act::SnapBtn(act),
                );
                if r.w >= 34 {
                    let right = R::new(r.right() - 13, r.y, 10, r.h);
                    dot(ui, right, sz, ui.t.text);
                }
            }
        }
    }
}

pub(crate) fn draw_panel(ui: &mut Ui, a: &Overlay, w: i32) {
    let b = toolbar(w);
    ui.cv.pxbox(b, &BoxStyle::new(ui.t.panel, ui.t.border));
    for (r, key, icon) in toolbar_buttons(w) {
        let size_label = if key == "size" && r.w >= 36 {
            format!("{} px", a.size)
        } else {
            String::new()
        };
        let label = if key == "toggle" && r.w >= 120 {
            if a.drawing {
                crate::i18n::select("Пропускать клики", "Pass clicks")
            } else {
                crate::i18n::select("Рисовать", "Draw")
            }
        } else {
            size_label.as_str()
        };
        let selected = match key {
            "color" => a.picker == Some(Picker::Color),
            "size" => a.picker == Some(Picker::Size),
            _ => {
                a.drawing
                    && TOOLS
                        .iter()
                        .any(|(act, _, tool)| *act == key && *tool == a.tool)
            }
        };
        let enabled = !matches!(key, "undo" | "clear") || !a.ink.marks.is_empty();
        let tone = if key == "toggle" {
            if a.drawing {
                Tone::Plain
            } else {
                Tone::Primary
            }
        } else {
            Tone::Ghost
        };
        ui.button(
            r,
            label,
            if r.w >= 14 { icon } else { "" },
            tone,
            selected,
            enabled,
            Act::SnapBtn(key),
        );
        if key == "color" {
            swatch(ui, r, a.color(&ui.t));
        } else if key == "size" && label.is_empty() {
            dot(ui, r, a.size, ui.t.text);
        } else if !icon.is_empty() && (7..14).contains(&r.w) {
            ui.cv
                .icon(icon, r.x + (r.w - 7) / 2, r.y + (r.h - 7) / 2, 1, ui.t.text);
        }
    }
    if let Some(p) = a.picker {
        draw_picker(ui, a, p, w);
    }
}

// Tiny Skia получает предумноженный RGBA; каналы краски переставлены под ARGB shm.
#[cfg(target_endian = "little")]
fn paint(c: C) -> sk::Paint<'static> {
    let v = c.0;
    let (a, r, g, b) = ((v >> 24) as u8, (v >> 16) as u8, (v >> 8) as u8, v as u8);
    let mut paint = sk::Paint::default();
    paint.set_color_rgba8(b, g, r, a);
    paint
}

#[cfg(target_endian = "little")]
fn pixmap<'a>(cv: &'a mut Canvas<'_>) -> Option<sk::PixmapMut<'a>> {
    // Без копии: по 4 готовых байта на каждый пиксель холста. Пока жив PixmapMut,
    // &mut Canvas больше нигде не используется.
    let bytes = unsafe {
        std::slice::from_raw_parts_mut(cv.buf.as_mut_ptr().cast::<u8>(), cv.buf.len() * 4)
    };
    sk::PixmapMut::from_bytes(bytes, cv.w.try_into().ok()?, cv.h.try_into().ok()?)
}

#[cfg(target_endian = "little")]
fn stroke_line(b: &mut sk::PathBuilder, a: (f32, f32), z: (f32, f32), head: f32) {
    b.move_to(a.0, a.1);
    b.line_to(z.0, z.1);
    if head > 0. {
        let v = (z.1 - a.1).atan2(z.0 - a.0);
        let tip = |d: f32| (z.0 + head * (v + d).cos(), z.1 + head * (v + d).sin());
        let (x, y) = tip(2.6);
        b.move_to(x, y);
        b.line_to(z.0, z.1);
        let (x, y) = tip(-2.6);
        b.line_to(x, y);
    }
}

#[cfg(target_endian = "little")]
fn round_stroke(width: f32) -> sk::Stroke {
    sk::Stroke {
        width,
        line_cap: sk::LineCap::Round,
        line_join: sk::LineJoin::Round,
        ..Default::default()
    }
}

#[cfg(target_endian = "little")]
fn draw_mark(cv: &mut Canvas, fonts: &mut crate::font::Fonts, m: &Mark, scale: (f32, f32)) {
    let Some(&first) = m.pts.first() else { return };
    let last = m.pts.last().copied().unwrap_or(first);
    let x = |v: i32| v as f32 + 0.5;
    let a = (x(first.0), x(first.1));
    let z = (x(last.0), x(last.1));
    let mut b = sk::PathBuilder::new();
    let width = m.size as f32;
    let tr = sk::Transform::from_scale(scale.0, scale.1);
    let color = paint(m.color);
    let Some(mut map) = pixmap(cv) else { return };
    match m.tool {
        Tool::Pen if m.pts.len() > 1 => {
            b.move_to(a.0, a.1);
            for &p in &m.pts[1..] {
                b.line_to(x(p.0), x(p.1));
            }
        }
        Tool::Rect if a.0 != z.0 && a.1 != z.1 => {
            if let Some(rect) =
                sk::Rect::from_ltrb(a.0.min(z.0), a.1.min(z.1), a.0.max(z.0), a.1.max(z.1))
            {
                b.push_rect(rect);
            }
        }
        Tool::Rect | Tool::Arrow if a != z => {
            let max_head = if m.tool == Tool::Arrow {
                width * 4. + 10.
            } else {
                0.
            };
            let head = (z.0 - a.0).hypot(z.1 - a.1).min(max_head);
            stroke_line(&mut b, a, z, head);
        }
        Tool::Count => {
            let rad = crate::snapdraw::count_side(m.size) as f32 / 2.;
            let dx = z.0 - a.0;
            let dy = z.1 - a.1;
            let len = dx.hypot(dy);
            if len > rad {
                let w: f32 = match m.size {
                    2 => 2.,
                    8 => 5.,
                    _ => 3.,
                };
                stroke_line(
                    &mut b,
                    (a.0 + dx * rad / len, a.1 + dy * rad / len),
                    z,
                    (w * 3. + 6.).min(len - rad),
                );
                if let Some(path) = b.finish() {
                    map.stroke_path(&path, &color, &round_stroke(w), tr, None);
                }
            }
            if let Some(path) = sk::PathBuilder::from_circle(a.0, a.1, rad) {
                map.fill_path(&path, &color, sk::FillRule::Winding, tr, None);
            }
            let side = ((2. * rad) * scale.1).round() as i32;
            let r = R::new(
                (a.0 * scale.0).round() as i32 - side / 2,
                (a.1 * scale.1).round() as i32 - side / 2,
                side,
                side,
            );
            let px = match m.size {
                2 => 12.,
                8 => 24.,
                _ => 16.,
            };
            let txt_color = if crate::theme::lightness(m.color) > 0.6 {
                C::hex(0x0b0909)
            } else {
                WHITE
            };
            cv.text_center(
                fonts,
                crate::font::px((px * scale.1).round() as u16),
                r,
                &m.n.to_string(),
                txt_color,
            );
            return;
        }
        Tool::Pen | Tool::Rect | Tool::Arrow => {
            if let Some(path) = sk::PathBuilder::from_circle(a.0, a.1, width / 2.) {
                map.fill_path(&path, &color, sk::FillRule::Winding, tr, None);
            }
            return;
        }
        _ => return,
    }
    if let Some(path) = b.finish() {
        map.stroke_path(&path, &color, &round_stroke(width), tr, None);
    }
}

pub(crate) fn draw_ink(
    cv: &mut Canvas,
    fonts: &mut crate::font::Fonts,
    a: &Overlay,
    scale: (f32, f32),
) {
    for mark in a.ink.marks.iter().chain(&a.ink.active) {
        #[cfg(target_endian = "little")]
        draw_mark(cv, fonts, mark, scale);
        #[cfg(target_endian = "big")]
        crate::snapdraw::paint(
            cv,
            fonts,
            mark,
            &crate::gfx::Img {
                w: 0,
                h: 0,
                px: Vec::new(),
            },
            (0, 0),
            scale.0,
            1.,
            WHITE,
        );
    }
}

pub(crate) fn draw_ink_scaled(
    cv: &mut Canvas,
    fonts: &mut crate::font::Fonts,
    a: &Overlay,
    logic: (i32, i32),
) {
    if a.ink.active.is_none() && a.ink.marks.is_empty() {
        return;
    }
    let scale = (cv.w as f32 / logic.0 as f32, cv.h as f32 / logic.1 as f32);
    let width = cv.w as usize;
    let panels: Vec<_> = std::iter::once(toolbar(logic.0))
        .chain(a.picker.map(|p| p.rect(logic.0)))
        .map(|r| {
            let (x, y) = (
                (r.x as f32 * scale.0).floor() as i32,
                (r.y as f32 * scale.1).floor() as i32,
            );
            let (right, bottom) = (
                (r.right() as f32 * scale.0).ceil() as i32,
                (r.bottom() as f32 * scale.1).ceil() as i32,
            );
            let r = R::new(x, y, right - x, bottom - y).inter(&R::new(0, 0, cv.w, cv.h));
            let mut px = Vec::with_capacity((r.w.max(0) * r.h.max(0)) as usize);
            for y in r.y..r.bottom() {
                let o = y as usize * width + r.x as usize;
                px.extend_from_slice(&cv.buf[o..o + r.w as usize]);
            }
            (r, px)
        })
        .collect();
    // Штрихи — сразу в физические пиксели; панель уже растянута обычным рендером.
    // Сохраняем только её прямоугольники, а не второй буфер размером с монитор.
    draw_ink(cv, fonts, a, scale);
    for (r, px) in panels {
        for (i, y) in (r.y..r.bottom()).enumerate() {
            let o = y as usize * width + r.x as usize;
            let w = r.w as usize;
            cv.buf[o..o + w].copy_from_slice(&px[i * w..(i + 1) * w]);
        }
    }
}

impl App {
    pub(crate) fn annotate_close(&mut self) {
        self.annotate_hold = None;
        self.st.annotate = None;
        for id in self.find(&SKind::Annotate) {
            self.destroy(id);
        }
    }

    pub(crate) fn annotate_open(&mut self, out: &str) {
        if self.st.locked || self.st.snap_wait {
            return;
        }
        let Some(output) = self.output_obj(out) else {
            return;
        };
        if let Some(a) = &self.st.annotate {
            if a.output == output {
                self.annotate_mode(true);
                return;
            }
            self.annotate_close();
        }
        self.st.annotate = Some(Overlay {
            output,
            drawing: true,
            ink: Ink::default(),
            tool: Tool::Pen,
            color: 0,
            size: 4,
            picker: None,
            pressed: None,
            hover: None,
        });
        self.mk(
            SKind::Annotate,
            out,
            Layer::Overlay,
            "hikari-annotate",
            Anchor::all(),
            (0, 0),
            (0, 0, 0, 0),
            -1,
            KeyboardInteractivity::Exclusive,
        );
    }

    pub(crate) fn annotate_mode(&mut self, drawing: bool) {
        let Some(a) = self.st.annotate.as_mut() else {
            return;
        };
        a.ink.finish(Instant::now());
        a.drawing = drawing;
        a.picker = None;
        a.pressed = None;
        a.hover = None;
        self.annotate_sync_input();
    }

    fn annotate_sync_input(&mut self) {
        let Some(a) = &self.st.annotate else { return };
        for id in self.find(&SKind::Annotate) {
            if let Some(s) = self.surfs.get_mut(&id) {
                s.layer.set_keyboard_interactivity(if a.drawing {
                    KeyboardInteractivity::Exclusive
                } else {
                    KeyboardInteractivity::None
                });
                s.input = a.input(s.w);
                s.apply_input(&self.compositor);
                s.layer.wl_surface().commit();
                s.dirty = true;
            }
        }
    }

    fn annotate_toggle(&mut self) {
        if self.st.snap_wait {
            return;
        }
        if self.st.snap.is_some() {
            self.snap_close();
        }
        if let Some(a) = &self.st.annotate {
            self.annotate_mode(!a.drawing);
        } else {
            let out = self.focus_out();
            self.annotate_open(&out);
        }
    }

    fn annotate_clear_pass(&mut self) {
        if let Some(a) = &mut self.st.annotate {
            a.ink = Ink::default();
            self.annotate_mode(false);
        }
    }

    pub(crate) fn annotate_cmd(&mut self, cmd: &str) {
        if self.st.locked {
            return;
        }
        match cmd {
            "annotate" => self.annotate_toggle(),
            "annotate clear" => self.annotate_clear_pass(),
            "annotate press" if self.annotate_hold.is_none() => {
                let t = Instant::now();
                self.annotate_hold = Some(t);
                let _ = self.handle.insert_source(
                    calloop::timer::Timer::from_duration(HOLD),
                    move |_, _, app: &mut App| {
                        if app.annotate_hold == Some(t) {
                            app.annotate_hold = None;
                            app.annotate_clear_pass();
                        }
                        calloop::timer::TimeoutAction::Drop
                    },
                );
            }
            "annotate release" => {
                if let Some(t) = self.annotate_hold.take() {
                    if t.elapsed() < HOLD {
                        self.annotate_toggle();
                    } else {
                        self.annotate_clear_pass();
                    }
                }
            }
            _ => {}
        }
    }

    pub(crate) fn annotate_expire(&mut self, now: Instant) {
        if self.st.annotate.as_mut().is_some_and(|a| a.ink.expire(now)) {
            self.dirty(&SKind::Annotate);
        }
    }

    pub(crate) fn annotate_key(&mut self, e: &KeyEvent) {
        if !self.st.annotate.as_ref().is_some_and(|a| a.drawing) {
            return;
        }
        if e.keysym == Keysym::Escape {
            self.annotate_mode(false);
        }
        if self.mods.ctrl && matches!(e.keysym, Keysym::z | Keysym::Z) {
            self.annotate_action("undo");
        }
    }

    fn annotate_action(&mut self, key: &str) {
        let Some(a) = &mut self.st.annotate else {
            return;
        };
        match key {
            "toggle" => {
                let next = !a.drawing;
                self.annotate_mode(next);
                return;
            }
            "close" => {
                self.annotate_close();
                return;
            }
            "color" | "size" => {
                let next = if key == "color" {
                    Picker::Color
                } else {
                    Picker::Size
                };
                a.picker = (a.picker != Some(next)).then_some(next);
                self.annotate_sync_input();
                return;
            }
            "clear" => a.ink = Ink::default(),
            "undo" => {
                a.ink.marks.pop();
            }
            key => {
                if let Some((_, _, tool)) = TOOLS.iter().find(|(act, _, _)| *act == key) {
                    a.tool = *tool;
                    if !a.drawing {
                        self.annotate_mode(true);
                        return;
                    }
                } else if let Some(i) = COLORS.iter().position(|k| *k == key) {
                    a.color = i;
                } else if let Some((_, size, _)) = SIZES.iter().find(|(act, _, _)| *act == key) {
                    a.size = *size;
                }
            }
        }
        a.picker = None;
        self.annotate_sync_input();
    }

    pub(crate) fn annotate_pointer(&mut self, id: u32, e: &PointerEvent) {
        let Some(s) = self.surfs.get(&id) else {
            return;
        };
        let (x, y) = e.position;
        let p = (
            (x as i32).clamp(0, s.w.saturating_sub(1).max(0)),
            (y as i32).clamp(0, s.h.saturating_sub(1).max(0)),
        );
        let w = s.w;
        let btn = self.zone_at(id, x, y).and_then(|z| {
            if let Act::SnapBtn(k) = z.act {
                Some(k)
            } else {
                None
            }
        });
        let Some(a) = self.st.annotate.as_mut() else {
            return;
        };
        let bar = a.panel_at(w, x, y);
        let mut dirty = a.hover != btn;
        a.hover = btn;
        let mut action = None;
        match e.kind {
            PointerEventKind::Leave { .. } => {
                if self.ptr.is_some_and(|p| p.0 == id) {
                    self.ptr = None;
                }
                a.hover = None;
                a.pressed = None;
                a.ink.finish(Instant::now());
                dirty = true;
            }
            _ => {
                self.ptr = Some((id, x, y));
                match e.kind {
                    PointerEventKind::Enter { serial } => {
                        self.enter_serial = serial;
                        self.cursor_now = None;
                    }
                    PointerEventKind::Press { button: 0x110, .. } => {
                        if bar {
                            a.pressed = btn;
                        } else if a.drawing {
                            a.picker = None;
                            let color = a.color(&self.st.t);
                            a.ink.begin(p, a.tool, color, a.size);
                        }
                        dirty = true;
                    }
                    PointerEventKind::Motion { .. } => dirty |= a.ink.extend(p, self.mods.shift),
                    PointerEventKind::Axis { vertical, .. } if a.drawing => {
                        let d = if vertical.value120 != 0 {
                            vertical.value120.signum()
                        } else {
                            vertical.discrete.signum()
                        };
                        if d != 0 {
                            let next = wheel_size(a.size, d);
                            dirty |= next != a.size;
                            a.size = next;
                        }
                    }
                    PointerEventKind::Release { button: 0x110, .. } => {
                        if let Some(k) = a.pressed.take().filter(|k| Some(*k) == btn) {
                            action = Some(k);
                        }
                        // Сохраняем показанную геометрию: если Shift отпущен
                        // раньше кнопки мыши без движения, прямая не ломается.
                        a.ink.finish(Instant::now());
                        dirty = true;
                    }
                    _ => {}
                }
                self.snap_cursor(if bar {
                    Shape::Pointer
                } else {
                    Shape::Crosshair
                });
            }
        }
        if let Some(k) = action {
            self.annotate_action(k);
        }
        if dirty {
            self.mark(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn passive_accepts_only_toolbar_in_logical_coordinates() {
        for w in [264, 1440, 1920] {
            let b = toolbar(w);
            assert_eq!(input_region(false, None, w), Some(vec![b]));
            assert!(!b.contains(10., 400.));
            assert_eq!(input_region(true, None, w), None);
            for p in [Picker::Color, Picker::Size] {
                let rect = p.rect(w);
                let region = input_region(false, Some(p), w).unwrap();
                assert_eq!(region, [b, rect]);
                assert!(!region
                    .iter()
                    .any(|r| r.contains(w as f64 / 2., (b.bottom() + 1) as f64)));
            }
            for (r, _, _) in toolbar_buttons(w) {
                assert_eq!(r.inter(&b), r);
            }
        }
    }
    #[test]
    fn expires_only_after_last_finished_stroke_and_never_while_dragging() {
        let mut ink = Ink::default();
        let t = Instant::now();
        let c = C::hex(0xe04848);
        ink.begin((2, 2), Tool::Pen, c, 4);
        ink.finish(t);
        ink.begin((3, 3), Tool::Arrow, c, 4);
        assert!(!ink.expire(t + LIFETIME));
        ink.finish(t + LIFETIME);
        assert!(!ink.expire(t + LIFETIME * 2 - Duration::from_millis(1)));
        assert!(ink.expire(t + LIFETIME * 2));
        assert!(ink.marks.is_empty());
    }
    #[test]
    fn numbers_survive_style_changes_reuse_undo_and_reset_after_expiration() {
        let mut ink = Ink::default();
        let t = Instant::now();
        let red = C::hex(0xd21a31);
        let blue = C::hex(0x3a9fd0);
        for (c, sz) in [(red, 2), (blue, 8)] {
            ink.begin((240, 280), Tool::Count, c, sz);
            assert!(!ink.extend((241, 281), false));
            ink.finish(t);
        }
        assert_eq!(
            (ink.marks[0].n, ink.marks[0].color, ink.marks[0].size),
            (1, red, 2)
        );
        assert_eq!(
            (ink.marks[1].n, ink.marks[1].color, ink.marks[1].size),
            (2, blue, 8)
        );
        ink.marks.pop();
        ink.begin((240, 280), Tool::Count, blue, 4);
        assert!(ink.extend((340, 380), false));
        assert!(ink.extend((244, 282), false));
        assert_eq!(ink.active.as_ref().unwrap().pts.len(), 1);
        assert_eq!(ink.active.as_ref().unwrap().n, 2);
        ink.finish(t);
        assert!(ink.expire(t + LIFETIME));
        ink.begin((240, 280), Tool::Count, blue, 4);
        assert_eq!(ink.active.as_ref().unwrap().n, 1);
    }

    #[test]
    #[cfg(target_endian = "little")]
    fn antialias_has_premultiplied_edge_pixels_and_round_cap() {
        let mut buf = vec![0; 144 * 144];
        let mut fonts = crate::font::Fonts::new();
        let mut ink = Ink::default();
        let pink = C::hex(0xf02a82);
        ink.begin((20, 20), Tool::Pen, pink, 8);
        ink.extend((75, 43), false);
        let m = ink.active.as_ref().unwrap();
        draw_mark(
            &mut Canvas::new(&mut buf, 144, 144),
            &mut fonts,
            m,
            (1.25, 1.25),
        );
        assert!(buf.iter().any(|&v| v == pink.0));
        assert!(buf.iter().any(|&v| {
            let a = v >> 24;
            (1..255).contains(&a)
                && ((v >> 16) & 255) <= a
                && ((v >> 8) & 255) <= a
                && (v & 255) <= a
        }));
        // До центра начала линии, но внутри круглого конца кисти.
        assert_ne!(buf[25 * 144 + 22], 0);
        // Вне окружности в углу квадратной оболочки.
        assert_eq!(buf[20 * 144 + 20], 0);
    }

    #[test]
    fn wheel_uses_screenshot_presets_and_does_not_wrap() {
        assert_eq!(wheel_size(4, -1), 8);
        assert_eq!(wheel_size(8, -1), 8);
        assert_eq!(wheel_size(8, 1), 4);
        assert_eq!(wheel_size(4, 1), 2);
        assert_eq!(wheel_size(2, 1), 2);
        assert_eq!(wheel_size(4, 0), 4);
    }

    #[test]
    fn shift_replaces_freehand_and_constrains_other_shapes() {
        let c = C::hex(0);
        let a = (40, 40);
        let p = (110, 63);
        for tool in [Tool::Pen, Tool::Arrow, Tool::Count, Tool::Rect] {
            let mut ink = Ink::default();
            ink.begin(a, tool, c, 4);
            ink.extend((62, 33), false);
            ink.extend((89, 49), false);
            assert!(ink.extend(p, true));
            let end = if tool == Tool::Rect {
                square(a, p)
            } else {
                snap45(a, p)
            };
            assert_eq!(ink.active.as_ref().unwrap().pts, [a, end]);
            if tool == Tool::Pen {
                assert!(ink.extend((125, 86), false));
                assert_eq!(ink.active.as_ref().unwrap().pts, [a, end, (125, 86)]);
            }
        }
    }

    #[test]
    fn shapes_keep_two_endpoints_pen_keeps_distinct_samples() {
        for tool in [Tool::Arrow, Tool::Rect, Tool::Pen] {
            let mut ink = Ink::default();
            ink.begin((3, 4), tool, C::hex(0), 4);
            assert!(ink.extend((12, 8), false));
            assert!(!ink.extend((12, 8), false));
            assert!(ink.extend((9, 9), false));
            assert_eq!(
                ink.active.unwrap().pts.len(),
                if tool == Tool::Pen { 3 } else { 2 }
            );
        }
    }
}
