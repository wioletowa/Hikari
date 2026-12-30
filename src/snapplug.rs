// Инструменты и кнопки плагинов в скриншотилке. Инструмент: пользователь протянул область —
// плагин получает её координаты и файл с этим куском снимка (метки под ним уже нарисованы: что
// замазано мозаикой, плагин не увидит) и отвечает, что нарисовать: простые фигуры и/или картинку.
// Кнопка: плагин получает готовый снимок целиком. Без действия пользователя снимки не уходят.
//
// Файлы лежат в своей папке 0700 в XDG_RUNTIME_DIR и стираются сами.

use crate::app::{App, Msg, SKind, State};
use crate::gfx::{Canvas, Img, C, R};
use crate::plugins::{Plugin, ShotPart};
use crate::snap::{Mark, Tool};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// столько ждём ответа плагина на метку
const ANSWER: Duration = Duration::from_secs(15);
const MARK_FILE: Duration = Duration::from_secs(60);
const SHOT_FILE: Duration = Duration::from_secs(600);
const MAX_OPS: usize = 2000;
/// дальше этого фигуры не уводим: линия рисуется по точкам
const FAR: f32 = 16384.0;

/// «t:plugin:папка:id» или «x:plugin:папка:id» работающего плагина
pub fn part<'a>(st: &'a State, act: &str) -> Option<(&'a Plugin, &'a ShotPart)> {
    let (kind, rest) = act.split_once(':')?;
    let (pid, id) = crate::plugins::split(rest)?;
    let p = st.plug.list.iter().find(|p| p.id == pid && p.running())?;
    let list = match kind {
        "t" => &p.man.shot_tool,
        "x" => &p.man.shot_action,
        _ => return None,
    };
    Some((p, list.iter().find(|x| x.id == id && !x.id.is_empty())?))
}

/// всё, что предлагают работающие плагины
pub fn all(st: &State) -> Vec<String> {
    let mut v = vec![];
    for p in st.plug.list.iter().filter(|p| p.running()) {
        v.extend(p.man.shot_tool.iter().map(|x| format!("t:plugin:{}:{}", p.id, x.id)));
        v.extend(p.man.shot_action.iter().map(|x| format!("x:plugin:{}:{}", p.id, x.id)));
    }
    v
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Rect,
    Line,
    Point,
}

pub fn shape(p: &ShotPart) -> Shape {
    match p.drag.as_str() {
        "line" => Shape::Line,
        "point" => Shape::Point,
        _ => Shape::Rect,
    }
}

#[derive(Clone, Debug)]
pub struct PlugMark {
    pub shape: Shape,
    /// номер вопроса; 0 — ещё тянут
    pub req: u32,
    pub asked: Option<Instant>,
    pub reply: Option<Arc<Reply>>,
}

impl PlugMark {
    pub fn new(shape: Shape) -> Self {
        Self { shape, req: 0, asked: None, reply: None }
    }
    pub fn waiting(&self) -> bool {
        self.reply.is_none()
    }
}

/// ответ плагина; координаты — в пикселях снимка от левого верхнего угла области
#[derive(Default)]
pub struct Reply {
    ops: Vec<Op>,
    img: Option<Img>,
}

impl std::fmt::Debug for Reply {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Reply({} ops, image: {})", self.ops.len(), self.img.is_some())
    }
}

#[derive(Debug, PartialEq)]
enum Op {
    Fill([f32; 4], C),
    Frame([f32; 4], C, f32),
    Line([f32; 4], C, f32),
    Text([f32; 2], String, C, f32),
}

fn nums<const N: usize>(v: &Value) -> Option<[f32; N]> {
    let a = v.as_array().filter(|a| a.len() == N)?;
    let mut out = [0f32; N];
    for (o, x) in out.iter_mut().zip(a) {
        let f = x.as_f64()? as f32;
        *o = if f.is_finite() { f.clamp(-FAR, FAR) } else { return None };
    }
    Some(out)
}

/// цвет: имена темы, #rrggbb и #rrggbbaa; не понятый — цвет метки
fn color(t: &crate::theme::Theme, v: &Value, own: C) -> C {
    match v.as_str() {
        Some(s) if s.len() == 9 && s.starts_with('#') => {
            u32::from_str_radix(&s[1..], 16).map_or(own, |x| C(x >> 8 | (x & 255) << 24))
        }
        Some(s) if s.starts_with('#') && s.len() != 7 => own,
        Some(s) if !s.is_empty() => crate::plugins::color_of(t, s),
        _ => own,
    }
}

/// одна фигура: {"fill":[x,y,w,h]} {"frame":[x,y,w,h]} {"line":[x0,y0,x1,y1]} {"text":"…","at":[x,y]}
fn op(t: &crate::theme::Theme, v: &Value, own: C, size: i32) -> Option<Op> {
    let c = color(t, &v["color"], own);
    let s = v["size"].as_f64().map(|s| s as f32).filter(|s| s.is_finite());
    let line = s.unwrap_or(size as f32).clamp(1.0, 512.0);
    if let Some(r) = nums(&v["fill"]) {
        return Some(Op::Fill(r, c));
    }
    if let Some(r) = nums(&v["frame"]) {
        return Some(Op::Frame(r, c, line));
    }
    if let Some(r) = nums(&v["line"]) {
        return Some(Op::Line(r, c, line));
    }
    let text: String = v["text"].as_str()?.chars().filter(|c| !c.is_control()).take(300).collect();
    Some(Op::Text(nums(&v["at"])?, text, c, s.unwrap_or(16.0).clamp(8.0, 256.0)))
}

pub(crate) fn load(p: &Path) -> Result<Img, String> {
    let size = std::fs::metadata(p).map_err(|e| e.to_string())?.len();
    if size > 64 << 20 {
        return Err("image is too big".into());
    }
    let open = || image::ImageReader::open(p)?.with_guessed_format();
    let (w, h) = open().map_err(|e| e.to_string())?.into_dimensions().map_err(|e| e.to_string())?;
    if w == 0 || h == 0 || w as u64 * h as u64 > 64_000_000 {
        return Err("image is too big".into());
    }
    let img = open().map_err(|e| e.to_string())?.decode().map_err(|e| e.to_string())?;
    Ok(crate::icons::fit_in(img.into_rgba8(), w as i32, h as i32))
}

/// область метки на экране (точки)
fn region(m: &Mark) -> R {
    let (a, b) = (m.pts[0], *m.pts.last().unwrap_or(&m.pts[0]));
    match m.plug.as_ref().map(|p| p.shape) {
        Some(Shape::Point) => R::new(a.0, a.1, 0, 0),
        _ => crate::snap::norm(a.0, a.1, b.0, b.1),
    }
}

/// ответ плагина — на экран и в файл: буфер = (экран − o)·k, пиксель снимка = экран·sb
pub fn paint(cv: &mut Canvas, fonts: &mut crate::font::Fonts, m: &Mark, o: (i32, i32), k: f32, sb: f32) {
    let Some(rep) = m.plug.as_ref().and_then(|p| p.reply.clone()) else { return };
    let r = region(m);
    let f = k / sb.max(0.01);
    let (ox, oy) = ((r.x - o.0) as f32 * k, (r.y - o.1) as f32 * k);
    let x = |v: f32| (ox + v * f).round() as i32;
    let y = |v: f32| (oy + v * f).round() as i32;
    let thick = |s: f32| ((s * f).round() as i32).max(1);
    // от края до края, а не «ширина отдельно»: соседние прямоугольники не разойдутся на пиксель
    let rect = |a: &[f32; 4]| {
        let (x0, y0) = (x(a[0]), y(a[1]));
        R::new(x0, y0, x(a[0] + a[2]) - x0, y(a[1] + a[3]) - y0)
    };
    if let Some(img) = &rep.img {
        let (iw, ih) = ((img.w as f32 * f).round() as i32, (img.h as f32 * f).round() as i32);
        let to = if m.plug.as_ref().is_some_and(|p| p.shape == Shape::Point) {
            R::new(ox as i32 - iw / 2, oy as i32 - ih / 2, iw.max(1), ih.max(1))
        } else {
            R::new(ox.round() as i32, oy.round() as i32, (r.w as f32 * k).round() as i32, (r.h as f32 * k).round() as i32)
        };
        cv.image_scaled(img, to, 1.0);
    }
    for op in &rep.ops {
        match op {
            Op::Fill(a, c) => cv.fill(rect(a), *c),
            Op::Frame(a, c, s) => cv.outline(rect(a), *c, thick(*s)),
            Op::Line(a, c, s) => {
                crate::snapdraw::line(cv, (x(a[0]), y(a[1])), (x(a[2]), y(a[3])), thick(*s), *c)
            }
            Op::Text(p, s, c, px) => {
                let face = crate::font::px((px * f).round().clamp(6.0, 512.0) as u16);
                cv.text(fonts, face, x(p[0]), y(p[1]), s, *c);
            }
        }
    }
}

/// пока тянут и пока плагин думает: контур области
pub fn preview(cv: &mut Canvas, m: &Mark, phase: i32) {
    let Some(p) = &m.plug else { return };
    match p.shape {
        Shape::Rect => cv.ants(region(m), m.color, 4, phase),
        Shape::Line => {
            let (a, b) = (m.pts[0], *m.pts.last().unwrap_or(&m.pts[0]));
            crate::snapdraw::line(cv, a, b, 2, m.color);
        }
        Shape::Point => cv.ants(R::new(m.pts[0].0 - 10, m.pts[0].1 - 10, 21, 21), m.color, 4, phase),
    }
}

fn png(px: &image::RgbaImage, to: &Path) -> Result<(), String> {
    use image::ImageEncoder as _;
    use std::os::unix::fs::OpenOptionsExt;
    let f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(to)
        .map_err(|e| e.to_string())?;
    image::codecs::png::PngEncoder::new(std::io::BufWriter::new(f))
        .write_image(px, px.width(), px.height(), image::ExtendedColorType::Rgba8)
        .map_err(|e| e.to_string())
}

impl App {
    /// новый файл для плагина; старые сотрёт plug_shots_clean
    fn plug_shot_file(&mut self, pid: &str, live: Duration) -> Option<(u32, PathBuf)> {
        let share = self.plug_share(pid)?;
        let hub = &mut self.st.plug;
        hub.req = hub.req.wrapping_add(1).max(1);
        let p = share.join(format!("{}.png", hub.req));
        hub.files.push((p.clone(), Instant::now() + live));
        Some((hub.req, p))
    }

    pub(crate) fn plug_shots_clean(&mut self) {
        let now = Instant::now();
        self.st.plug.files.retain(|(p, until)| {
            if *until > now {
                return true;
            }
            // и то, что плагин положил рядом: «7.png» и «7.png.что-угодно»
            let own = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            for e in p.parent().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten() {
                if e.file_name().to_string_lossy().starts_with(&own) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
            false
        });
    }

    /// метка плагина дорисована мышью: спросить его, что здесь показать
    pub(crate) fn snap_plug_ask(&mut self) {
        let Some(sn) = &self.st.snap else { return };
        let Some((m, (out, _))) = sn.marks.last().zip(sn.sel.clone()) else { return };
        let (Tool::Plug(act), Some(pm)) = (m.tool, &m.plug) else { return };
        let (r, at) = (region(m), sn.marks.len() - 1);
        let (a, b) = (m.pts[0], *m.pts.last().unwrap_or(&m.pts[0]));
        let (hex, size, shape) = (format!("#{:06x}", m.color.0 & 0xffffff), m.size, pm.shape);
        let k = sn.imgs.get(&out).map_or(1.0, |i| i.w as f32 / self.snap_out_size(&out).0.max(1) as f32);
        let Some((pid, tool, tx)) =
            part(&self.st, act).and_then(|(p, x)| Some((p.id.clone(), x.id.clone(), p.tx()?)))
        else {
            // плагин выключили, пока оверлей открыт
            return self.snap_plug_drop(at, None);
        };
        let px = if shape == Shape::Point { None } else { self.snap_area(&out, r, at) };
        let Some((req, file)) = self.plug_shot_file(&pid, MARK_FILE) else {
            return self.snap_plug_drop(at, None);
        };
        if let Some(p) = self.st.snap.as_mut().and_then(|s| s.marks[at].plug.as_mut()) {
            (p.req, p.asked) = (req, Some(Instant::now()));
        }
        let to_px = |p: (i32, i32)| {
            [((p.0 - r.x) as f32 * k).round() as i32, ((p.1 - r.y) as f32 * k).round() as i32]
        };
        let mut ev = json!({
            "event": "shot", "shot": req, "tool": tool, "from": to_px(a), "to": to_px(b),
            "w": 0, "h": 0, "color": hex, "size": size, "scale": k,
        });
        let main = self.tx.clone();
        std::thread::spawn(move || {
            let sent = match px {
                Some(px) => png(&px, &file).map(|_| {
                    ev["image"] = json!(file);
                    ev["w"] = json!(px.width());
                    ev["h"] = json!(px.height());
                }),
                None => Ok(()),
            };
            let sent = sent.and_then(|_| tx.try_send(ev.to_string()).map_err(|_| String::new()));
            if let Err(e) = sent {
                let _ = main.send(Msg::SnapPlug(pid, req, Err(e)));
            }
        });
    }

    /// {"shot":N,…} из stdout плагина
    pub(crate) fn snap_plug_reply(&mut self, pid: &str, v: &Value) {
        let Some(req) = v["shot"].as_u64().map(|n| n as u32) else { return };
        let Some(m) = self.snap_plug_mark(pid, req) else { return };
        let (own, size) = (m.color, m.size);
        if let Some(e) = v["error"].as_str() {
            return self.on_snap_plug(pid.into(), req, Err(e.into()));
        }
        let ops = v["draw"].as_array().map_or(vec![], |a| {
            a.iter().take(MAX_OPS).filter_map(|x| op(&self.st.t, x, own, size)).collect()
        });
        let Some(file) = v["image"].as_str() else {
            return self.on_snap_plug(pid.into(), req, Ok(Reply { ops, img: None }));
        };
        let Some(dir) = self.st.plug.list.iter().find(|p| p.id == pid).map(|p| p.dir.clone()) else {
            return;
        };
        let (data, share) = (crate::plugbox::data_of(pid), self.plug_share(pid));
        let roots: Vec<&Path> = [Some(dir.as_path()), Some(data.as_path()), share.as_deref()].into_iter().flatten().collect();
        let Some(path) = crate::plugbox::own_file(&roots, file) else {
            return self.on_snap_plug(pid.into(), req, Err("the image is not in the plugin folders".into()));
        };
        let (pid, tx) = (pid.to_string(), self.tx.clone());
        std::thread::spawn(move || {
            let r = load(&path).map(|img| Reply { ops, img: Some(img) });
            let _ = tx.send(Msg::SnapPlug(pid, req, r));
        });
    }

    fn snap_plug_mark(&mut self, pid: &str, req: u32) -> Option<&mut Mark> {
        let sn = self.st.snap.as_mut()?;
        sn.marks.iter_mut().chain(sn.redo.iter_mut()).find(|m| {
            m.plug.as_ref().is_some_and(|p| p.req == req)
                && matches!(m.tool, Tool::Plug(a)
                    if a.strip_prefix("t:").and_then(crate::plugins::split).is_some_and(|x| x.0 == pid))
        })
    }

    pub(crate) fn on_snap_plug(&mut self, pid: String, req: u32, r: Result<Reply, String>) {
        let Some(m) = self.snap_plug_mark(&pid, req) else { return };
        match r {
            Ok(rep) => {
                if let Some(p) = &mut m.plug {
                    p.reply = Some(Arc::new(rep));
                }
                self.dirty(&SKind::Snap);
            }
            Err(e) => {
                hikari_px::logln!("plugin {pid}: shot {req}: {e}");
                let has = |m: &Mark| m.plug.as_ref().is_some_and(|p| p.req == req);
                if let Some(sn) = &mut self.st.snap {
                    sn.redo.retain(|m| !has(m));
                    if let Some(i) = sn.marks.iter().position(has) {
                        self.snap_plug_drop(i, Some(e).filter(|e| !e.is_empty()));
                    }
                }
            }
        }
    }

    /// метки не будет: убрать и сказать почему
    fn snap_plug_drop(&mut self, i: usize, why: Option<String>) {
        if let Some(sn) = &mut self.st.snap {
            if i < sn.marks.len() {
                sn.marks.remove(i);
            }
            let why = why.unwrap_or_else(|| {
                crate::i18n::select("плагин не ответил", "the plugin did not answer").into()
            });
            sn.hint = Some((why.chars().take(120).collect(), Instant::now()));
        }
        self.dirty(&SKind::Snap);
    }

    /// раз в тик: плагин молчит слишком долго — метку убрать
    pub(crate) fn snap_plug_tick(&mut self) {
        let late = self.st.snap.as_ref().and_then(|s| {
            s.marks.iter().position(|m| {
                m.plug.as_ref().is_some_and(|p| p.waiting() && p.asked.is_some_and(|t| t.elapsed() > ANSWER))
            })
        });
        if let Some(i) = late {
            self.snap_plug_drop(i, None);
        }
    }

    /// плагин ещё рисует: снимок без его метки был бы сюрпризом — подождать
    pub(crate) fn snap_plug_busy(&mut self) -> bool {
        let Some(sn) = &mut self.st.snap else { return false };
        if !sn.marks.iter().any(|m| m.plug.as_ref().is_some_and(|p| p.waiting())) {
            return false;
        }
        let s = crate::i18n::select("плагин ещё рисует…", "the plugin is still drawing…");
        sn.hint = Some((s.into(), Instant::now()));
        self.dirty(&SKind::Snap);
        true
    }

    /// кнопка плагина: готовый снимок — ему, оверлей закрывается
    pub(crate) fn snap_plug_action(&mut self, act: &str) {
        if self.st.snap.as_ref().is_none_or(|s| s.busy || s.flash.is_some()) || self.snap_plug_busy() {
            return;
        }
        let Some((pid, id, tx)) =
            part(&self.st, act).and_then(|(p, x)| Some((p.id.clone(), x.id.clone(), p.tx()?)))
        else {
            return;
        };
        let Some(px) = self.snap_pixels() else { return };
        let Some((_, file)) = self.plug_shot_file(&pid, SHOT_FILE) else { return };
        self.snap_close();
        std::thread::spawn(move || {
            if let Err(e) = png(&px, &file) {
                hikari_px::logln!("plugin {pid}: {e}");
                return;
            }
            let ev = json!({
                "event": "shot_action", "action": id, "image": file, "w": px.width(), "h": px.height(),
            });
            let _ = tx.try_send(ev.to_string());
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme() -> crate::theme::Theme {
        crate::theme::Theme::new(0xc4161c, 1.0, 1.0, 0.0, 1.0, false)
    }
    fn mark(shape: Shape, pts: Vec<(i32, i32)>, ops: Value) -> Mark {
        let own = C::hex(0x112233);
        let ops = ops.as_array().unwrap().iter().filter_map(|x| op(&theme(), x, own, 4)).collect();
        Mark {
            tool: Tool::Plug("t:plugin:a:b"),
            pts,
            color: own,
            size: 4,
            n: 0,
            cache: Default::default(),
            plug: Some(PlugMark { reply: Some(Arc::new(Reply { ops, img: None })), ..PlugMark::new(shape) }),
        }
    }

    #[test]
    fn bad_shapes_are_skipped_and_sizes_are_bounded() {
        let (t, own) = (theme(), C::hex(0xabcdef));
        let one = |v: Value| op(&t, &v, own, 4);
        assert_eq!(one(json!({"fill": [1, 2, 3]})), None);
        assert_eq!(one(json!({"fill": ["1", 2, 3, 4]})), None);
        assert_eq!(one(json!({"text": "x"})), None);
        assert_eq!(one(json!("fill")), None);
        assert_eq!(one(json!({"fill": [0, 0, 1e30, 2]})), Some(Op::Fill([0.0, 0.0, FAR, 2.0], own)));
        assert_eq!(
            one(json!({"line": [0, 0, 5, 5], "size": 1e9, "color": "#01020380"})),
            Some(Op::Line([0.0, 0.0, 5.0, 5.0], C(0x80010203), 512.0))
        );
        // не цвет — цвет метки, а не паника на срезе
        assert_eq!(one(json!({"fill": [0, 0, 1, 1], "color": "#яяяя"})), Some(Op::Fill([0.0, 0.0, 1.0, 1.0], own)));
    }

    #[test]
    fn same_place_on_screen_and_in_a_file_at_fractional_scale() {
        // экран 100×80 точек, снимок 150×120: область с точки (20,10)
        let m = mark(Shape::Rect, vec![(59, 39), (20, 10)], json!([{"fill": [15, 0, 15, 30], "color": "#ff0000"}]));
        let mut fonts = crate::font::Fonts::new();
        let count = |buf: &[u32], w: i32, r: R| {
            let hit = |i: usize| r.contains((i as i32 % w) as f64, (i as i32 / w) as f64);
            assert!(buf.iter().enumerate().all(|(i, p)| (*p == 0xffff0000) == hit(i)), "{r:?}");
        };
        let mut scr = vec![0u32; 100 * 80];
        paint(&mut Canvas::new(&mut scr, 100, 80), &mut fonts, &m, (0, 0), 1.0, 1.5);
        count(&scr, 100, R::new(30, 10, 10, 20));
        let mut file = vec![0u32; 150 * 120];
        paint(&mut Canvas::new(&mut file, 150, 120), &mut fonts, &m, (0, 0), 1.5, 1.5);
        count(&file, 150, R::new(45, 15, 15, 30));
    }

    #[test]
    fn nothing_is_drawn_until_the_plugin_answers() {
        let mut m = mark(Shape::Point, vec![(5, 5)], json!([{"fill": [0, 0, 3, 3]}]));
        m.plug = Some(PlugMark::new(Shape::Point));
        let mut buf = vec![0u32; 100];
        paint(&mut Canvas::new(&mut buf, 10, 10), &mut crate::font::Fonts::new(), &m, (0, 0), 1.0, 1.0);
        assert!(buf.iter().all(|p| *p == 0));
    }
}
