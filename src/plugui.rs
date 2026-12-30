// Кирпичики интерфейса плагинов: одни и те же в окошке у бара и в виджете стола. Плагин присылает
// список элементов ("ui"), рисует их шелл — в своём стиле, поэтому чужой плагин выглядит своим.
// Нажатое и введённое уходит плагину событием "action".

use crate::app::{App, Msg, SKind, State};
use crate::ctlpanel::{blob, icon_mid, pal};
use crate::font::{px, PX};
use crate::gfx::{Img, R};
use crate::plugins::{clip, color_of};
use crate::ui::{Act, Cur, Ui};
use serde_json::{json, Value};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// больше элементов в одном списке не бывает
const MOST: usize = 40;
pub const GAP: i32 = 8;

#[derive(Clone, Debug, PartialEq)]
pub struct Btn {
    pub id: String,
    pub text: String,
    pub icon: String,
    pub main: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum El {
    /// size: 0 мелко и бледно, 1 обычно, 2 крупно
    Text { text: String, size: u8, color: String },
    Row { id: String, title: String, sub: String, icon: String, value: String, color: String },
    Buttons(Vec<Btn>),
    Toggle { id: String, text: String, on: bool },
    Slider { id: String, text: String, v: f32, label: String },
    Input { id: String, hint: String, value: String },
    Bar { text: String, v: f32, color: String },
    Rings(Vec<(f32, String, String, String)>),
    Chart { values: Vec<f32>, color: String },
    Image { path: PathBuf, h: i32 },
    Space,
}

/// что нажали: значение для события
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Press,
    On(bool),
}

/// Разобрать "ui". find — файл плагина по имени: чужие пути отбрасываются (plugbox::own_file)
pub fn parse(v: &Value, find: &dyn Fn(&str) -> Option<PathBuf>) -> Vec<El> {
    let Some(list) = v.as_array() else { return vec![] };
    list.iter().take(MOST).filter_map(|e| one(e, find)).collect()
}

fn one(e: &Value, find: &dyn Fn(&str) -> Option<PathBuf>) -> Option<El> {
    let s = |k: &str| match &e[k] {
        Value::String(s) => clip(s.clone(), 200),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    };
    let f = |v: &Value| v.as_f64().map(|x| x as f32).filter(|x| x.is_finite()).unwrap_or(0.0).clamp(0.0, 1.0);
    let btn = |b: &Value| {
        let s = |k: &str| clip(b[k].as_str().unwrap_or("").to_string(), 60);
        Btn { id: s("id"), text: s("text"), icon: s("icon"), main: b["primary"].as_bool().unwrap_or(false) }
    };
    Some(match e["type"].as_str()? {
        "text" => El::Text { text: s("text"), size: match e["size"].as_str() { Some("small") => 0, Some("big") => 2, _ => 1 }, color: s("color") },
        "row" => El::Row { id: s("id"), title: s("title"), sub: s("sub"), icon: s("icon"), value: s("value"), color: s("color") },
        "button" => El::Buttons(vec![btn(e)]),
        "buttons" => El::Buttons(e["items"].as_array()?.iter().take(4).map(btn).collect::<Vec<_>>()).filled()?,
        "toggle" => El::Toggle { id: s("id"), text: s("text"), on: e["on"].as_bool().unwrap_or(false) },
        "slider" => El::Slider { id: s("id"), text: s("text"), v: f(&e["value"]), label: s("label") },
        "input" => El::Input { id: s("id"), hint: s("hint"), value: s("value") },
        "progress" => El::Bar { text: s("text"), v: f(&e["value"]), color: s("color") },
        "rings" => {
            let ring = |r: &Value| {
                let s = |k: &str| clip(r[k].as_str().unwrap_or("").to_string(), 24);
                (f(&r["value"]), s("text"), s("label"), s("color"))
            };
            El::Rings(e["items"].as_array()?.iter().take(4).map(ring).collect::<Vec<_>>()).filled()?
        }
        "chart" => El::Chart { values: e["values"].as_array()?.iter().take(200).map(f).collect(), color: s("color") },
        "image" => El::Image { path: find(e["path"].as_str()?)?, h: e["height"].as_i64().unwrap_or(160).clamp(32, 400) as i32 },
        "space" => El::Space,
        _ => return None,
    })
}

impl El {
    /// пустой ряд рисовать нечем
    fn filled(self) -> Option<El> {
        match &self {
            El::Buttons(v) if v.is_empty() => None,
            El::Rings(v) if v.is_empty() => None,
            _ => Some(self),
        }
    }

    pub fn high(&self) -> i32 {
        match self {
            El::Text { size, .. } => [18, 22, 40][*size as usize],
            El::Row { sub, .. } => if sub.is_empty() { 44 } else { 56 },
            El::Buttons(_) | El::Toggle { .. } | El::Slider { .. } | El::Input { .. } => 44,
            El::Bar { text, .. } => if text.is_empty() { 8 } else { 30 },
            El::Rings(_) => 100,
            El::Chart { .. } => 72,
            El::Image { h, .. } => *h,
            El::Space => 6,
        }
    }
}

pub fn height(list: &[El]) -> i32 {
    list.iter().map(|e| e.high() + GAP).sum::<i32>() - if list.is_empty() { 0 } else { GAP }
}

/// Нарисовать столбиком в r; что целиком не влезло — не показывается. who — чьё это: «p:плагин:часть» (окошко) или
/// «w:плагин:часть» (виджет)
pub fn draw(ui: &mut Ui, st: &State, who: &str, r: R, list: &[El]) {
    ui.cv.push_clip(r);
    let mut y = r.y;
    for (i, e) in list.iter().enumerate() {
        let h = e.high();
        // половина кольца или строки хуже, чем ничего
        if y + h > r.bottom() + 2 {
            break;
        }
        element(ui, st, who, i, R::new(r.x, y, r.w, h), e);
        y += h + GAP;
    }
    ui.cv.pop_clip();
}

fn element(ui: &mut Ui, st: &State, who: &str, i: usize, r: R, e: &El) {
    let t = ui.t;
    let p = pal(ui);
    let press = |id: &str, v: Val| Act::PlugUi(who.to_string(), id.to_string(), v);
    // слова плагина — как есть, без перевода
    match e {
        El::Text { text, size, color } => {
            let (face, ink) = match size {
                0 => (px(14), t.text_dim),
                2 => (px(28), t.text_hi),
                _ => (PX, t.text),
            };
            ui.cv.text_in(ui.f, face, r, text, if color.is_empty() { ink } else { color_of(&t, color) });
        }
        El::Row { id, title, sub, icon, value, color } => {
            let hot = !id.is_empty() && ui.hover(r);
            blob(ui, r, 22, if hot { t.surface_hi.alpha(1.0) } else { p.tile });
            let mut x = r.x + 16;
            if hikari_px::glyphs::has_icon(icon) {
                icon_mid(ui, R::new(r.x + 10, r.y, 32, r.h), icon, 20, if color.is_empty() { t.text_hi } else { color_of(&t, color) });
                x = r.x + 48;
            }
            let vw = if value.is_empty() { 0 } else { ui.f.width(PX, value).min(r.w / 2) + 2 };
            let w = r.right() - 16 - x - if vw > 0 { vw + 10 } else { 0 };
            if sub.is_empty() {
                ui.cv.text_in(ui.f, PX, R::new(x, r.y, w, r.h), title, t.text);
            } else {
                ui.cv.text_in(ui.f, PX, R::new(x, r.y + 8, w, 22), title, t.text);
                ui.cv.text_in(ui.f, px(14), R::new(x, r.y + 30, w, 18), sub, t.text_dim);
            }
            if vw > 0 {
                ui.cv.text_in(ui.f, PX, R::new(r.right() - 16 - vw, r.y, vw, r.h), value, t.text_dim);
            }
            if !id.is_empty() {
                ui.zone(r, press(id, Val::Press), Cur::Pointer);
            }
        }
        El::Buttons(v) => {
            let n = v.len() as i32;
            let w = (r.w - GAP * (n - 1)) / n;
            for (i, b) in v.iter().enumerate() {
                let c = R::new(r.x + i as i32 * (w + GAP), r.y, w, r.h);
                let hot = ui.hover(c);
                let (fill, ink) = match (b.main, hot) {
                    (true, false) => (t.red, t.on_accent),
                    (true, true) => (t.text, t.on_accent),
                    (_, true) => (t.surface_hi.alpha(1.0), t.text_hi),
                    _ => (p.tile, t.text_hi),
                };
                blob(ui, c, c.h / 2, fill);
                let icon = hikari_px::glyphs::has_icon(&b.icon);
                let tw = ui.f.width(PX, &b.text).min(w - 28 - if icon { 26 } else { 0 });
                let all = tw + if icon { 20 + if tw > 0 { 6 } else { 0 } } else { 0 };
                let mut x = c.x + (c.w - all) / 2;
                if icon {
                    icon_mid(ui, R::new(x, c.y, 20, c.h), &b.icon, 20, ink);
                    x += 26;
                }
                ui.cv.text_in(ui.f, PX, R::new(x, c.y, tw + 2, c.h), &b.text, ink);
                ui.zone(c, press(&b.id, Val::Press), Cur::Pointer);
            }
        }
        El::Toggle { id, text, on } => {
            blob(ui, r, 22, if ui.hover(r) { t.surface_hi.alpha(1.0) } else { p.tile });
            ui.cv.text_in(ui.f, PX, R::new(r.x + 16, r.y, r.w - 80, r.h), text, t.text);
            crate::setnew::switch(ui, R::new(r.right() - 54, r.cy() - 12, 40, 24), *on);
            ui.zone(r, press(id, Val::On(!on)), Cur::Pointer);
        }
        El::Slider { id, text, v, label } => {
            let k = st.pop.note.one(ui, st, crate::motion::key(0x9106, hash(who, i)), *v, *v, crate::motion::QUICK).clamp(0.0, 1.0);
            blob(ui, r, r.h / 2, p.tile);
            let edge = r.x + (r.w as f32 * k).round() as i32;
            let lw = ui.f.width(PX, label);
            // текст двухцветный: край заливки может пройти через него
            for (half, ink, full) in [(R::new(r.x, r.y, edge - r.x, r.h), t.on_accent, true), (R::new(edge, r.y, r.right() - edge, r.h), t.text, false)] {
                if half.w <= 0 {
                    continue;
                }
                ui.cv.push_clip(half);
                if full {
                    blob(ui, r, r.h / 2, t.red);
                }
                ui.cv.text_in(ui.f, PX, R::new(r.x + 18, r.y, r.w - 46 - lw, r.h), text, ink);
                ui.cv.text_in(ui.f, PX, R::new(r.right() - 18 - lw, r.y, lw + 2, r.h), label, ink);
                ui.cv.pop_clip();
            }
            ui.zone(r, Act::PlugSlide(who.to_string(), id.clone()), Cur::Pointer);
        }
        El::Input { id, hint, value } => {
            // на столе клавиатуры у виджета нет: поле — только в окошке
            if !who.starts_with("p:") {
                return;
            }
            let on = st.field_focus == Some("plugin_ui") && st.plug_edit.as_ref().is_some_and(|x| x.0 == who && x.1 == *id);
            let mut now = crate::ui::Field::default();
            now.set(value);
            ui.field(r, if on { &st.plug_field } else { &now }, hint, on, false, Act::PlugInput(who.to_string(), id.clone()));
        }
        El::Bar { text, v, color } => {
            if !text.is_empty() {
                ui.cv.text_in(ui.f, px(14), R::new(r.x, r.y, r.w, 18), text, t.text_dim);
            }
            let k = st.pop.note.one(ui, st, crate::motion::key(0x9107, hash(who, i)), *v, *v, crate::motion::QUICK).clamp(0.0, 1.0);
            let b = R::new(r.x, r.bottom() - 8, r.w, 8);
            blob(ui, b, 4, t.surface_hi.alpha(1.0));
            let w = (b.w as f32 * k).round() as i32;
            if w > 0 {
                blob(ui, R::new(b.x, b.y, w.max(8), 8), 4, if color.is_empty() { t.red } else { color_of(&t, color) });
            }
        }
        El::Rings(v) => {
            let w = r.w / v.len() as i32;
            for (j, (v, text, label, color)) in v.iter().enumerate() {
                let c = R::new(r.x + j as i32 * w, r.y, w, r.h);
                let rad = 34.0f32.min(w as f32 / 2.0 - 6.0);
                let mid = (c.x as f32 + w as f32 / 2.0, c.y as f32 + 38.0);
                let k = st.pop.note.one(ui, st, crate::motion::key(0x9108 + j as u32, hash(who, i)), 0.0, *v, crate::motion::CALM).clamp(0.0, 1.0);
                crate::smooth::arc(ui, mid, rad, 7.0, 0.0, 360.0, t.surface_hi.alpha(1.0));
                crate::smooth::arc(ui, mid, rad, 7.0, 0.0, 360.0 * k, if color.is_empty() { t.red } else { color_of(&t, color) });
                ui.cv.text_center(ui.f, PX, R::new(c.x, mid.1 as i32 - 12, w, 24), text, t.text_hi);
                ui.cv.text_center(ui.f, px(14), R::new(c.x, c.bottom() - 20, w, 18), label, t.text_dim);
            }
        }
        El::Chart { values, color } => {
            let ink = if color.is_empty() { t.red } else { color_of(&t, color) };
            // последняя точка — у правого края
            let v: Vec<f32> = values.iter().copied().chain(values.last().copied()).collect();
            crate::barpop::wave(ui, r, &v, 0.0, ink);
        }
        El::Image { path, h: _ } => {
            let img = st.plug.imgs.get(path).and_then(|i| i.1.clone());
            crate::barpop::picture(ui, r, 16, |ui| {
                ui.cv.fill(r, t.surface.alpha(1.0));
                if let Some(img) = &img {
                    let k = (r.w as f32 / img.w.max(1) as f32).max(r.h as f32 / img.h.max(1) as f32);
                    let (w, h) = ((img.w as f32 * k).ceil() as i32, (img.h as f32 * k).ceil() as i32);
                    ui.cv.image_scaled(img, R::new(r.x + (r.w - w) / 2, r.y + (r.h - h) / 2, w, h), 1.0);
                }
            });
        }
        El::Space => {}
    }
}

fn hash(who: &str, i: usize) -> u32 {
    let h = hikari_px::fnv(hikari_px::FNV0, who.as_bytes());
    ((h ^ (h >> 32)) as u32).wrapping_add(i as u32)
}

/// «p:плагин:часть» → (окошко ли, плагин, часть)
pub fn whose(who: &str) -> Option<(bool, &str, &str)> {
    let (kind, rest) = who.split_once(':')?;
    let (pid, part) = rest.split_once(':')?;
    Some((kind == "p", pid, part))
}

impl App {
    fn plug_ui_send(&mut self, who: &str, id: &str, value: Value) {
        let Some((popup, pid, part)) = whose(who) else { return };
        let mut ev = json!({"event": "action", "id": id, "value": value});
        ev[if popup { "popup" } else { "widget" }] = json!(part);
        if let Some(p) = self.st.plug.list.iter().find(|p| p.id == pid) {
            p.send(ev);
        }
    }

    /// элементы этого окошка или виджета
    fn plug_ui_list(&mut self, who: &str) -> Option<&mut Vec<El>> {
        let (popup, pid, part) = whose(who)?;
        let p = self.st.plug.list.iter_mut().find(|p| p.id == pid)?;
        Some(&mut if popup { &mut p.popups } else { &mut p.widgets }.get_mut(part)?.ui)
    }

    pub fn plug_ui_press(&mut self, who: &str, id: &str, v: &Val) {
        let value = match v {
            Val::Press => Value::Null,
            // переключатель отвечает сразу, не дожидаясь плагина
            Val::On(b) => {
                for e in self.plug_ui_list(who).into_iter().flatten() {
                    if let El::Toggle { id: x, on, .. } = e {
                        if x == id {
                            *on = *b;
                        }
                    }
                }
                json!(b)
            }
        };
        self.plug_ui_send(who, id, value);
        self.dirty_where(|k| matches!(k, SKind::Popup | SKind::Widget(_)));
    }

    /// ползунок ведут; плагину — только заметные шаги
    pub fn plug_ui_slide(&mut self, who: &str, id: &str, f: f32) {
        let f = (f.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        let mut moved = false;
        for e in self.plug_ui_list(who).into_iter().flatten() {
            if let El::Slider { id: x, v, .. } = e {
                if x == id && *v != f {
                    (*v, moved) = (f, true);
                }
            }
        }
        if moved {
            self.plug_ui_send(who, id, json!(f));
            self.dirty_where(|k| matches!(k, SKind::Popup | SKind::Widget(_)));
        }
    }

    pub fn plug_ui_edit(&mut self, who: &str, id: &str) {
        let now = self.plug_ui_list(who).and_then(|l| l.iter().find_map(|e| match e {
            El::Input { id: x, value, .. } if x == id => Some(value.clone()),
            _ => None,
        }));
        self.st.plug_field.set(&now.unwrap_or_default());
        self.st.plug_edit = Some((who.into(), id.into()));
        self.st.field_focus = Some("plugin_ui");
        self.dirty(&SKind::Popup);
    }

    /// клавиши поля в окошке; false — поле не в фокусе
    pub fn plug_ui_key(&mut self, e: &KeyEvent) -> bool {
        if self.st.field_focus != Some("plugin_ui") {
            return false;
        }
        match e.keysym {
            Keysym::Escape => (self.st.field_focus, self.st.plug_edit) = (None, None),
            Keysym::Return | Keysym::KP_Enter => {
                self.st.field_focus = None;
                if let Some((who, id)) = self.st.plug_edit.take() {
                    let text = self.st.plug_field.text.clone();
                    for e in self.plug_ui_list(&who).into_iter().flatten() {
                        if let El::Input { id: x, value, .. } = e {
                            if *x == id {
                                *value = text.clone();
                            }
                        }
                    }
                    self.plug_ui_send(&who, &id, json!(text));
                }
            }
            _ => {
                let mods = self.mods;
                App::edit_field(&mut self.st.plug_field, e, &mods);
            }
        }
        self.dirty(&SKind::Popup);
        true
    }

    /// картинки этих элементов — в память (в своей нити); изменившийся файл читается заново
    pub fn plug_ui_images(&mut self, list: &[El]) {
        for e in list {
            let El::Image { path, .. } = e else { continue };
            let stamp = std::fs::metadata(path).and_then(|m| m.modified()).ok();
            if self.st.plug.imgs.get(path).is_some_and(|i| i.0 == stamp) {
                continue;
            }
            // пока читается новая, видна прежняя
            let old = self.st.plug.imgs.remove(path).and_then(|i| i.1);
            if self.st.plug.imgs.len() > 60 {
                self.st.plug.imgs.clear();
            }
            self.st.plug.imgs.insert(path.clone(), (stamp, old));
            let (path, tx) = (path.clone(), self.tx.clone());
            std::thread::spawn(move || {
                let img = small(&path);
                let _ = tx.send(Msg::PlugImg(path, img));
            });
        }
    }

    pub fn plug_img(&mut self, path: PathBuf, img: Option<Img>) {
        if let (Some(i), Some(img)) = (self.st.plug.imgs.get_mut(&path), img) {
            i.1 = Some(Rc::new(img));
            self.dirty_where(|k| matches!(k, SKind::Popup | SKind::Widget(_)));
        }
    }
}

/// крупнее окошка картинке быть незачем
fn small(p: &Path) -> Option<Img> {
    let img = crate::snapplug::load(p).ok()?;
    if img.w <= 800 && img.h <= 800 {
        return Some(img);
    }
    let k = 800.0 / img.w.max(img.h) as f32;
    let (w, h) = (((img.w as f32 * k) as i32).max(1), ((img.h as f32 * k) as i32).max(1));
    let mut px = vec![0u32; (w * h) as usize];
    crate::gfx::Canvas::new(&mut px, w, h).image_smooth(&img, R::new(0, 0, w, h), 1.0);
    Some(Img { w, h, px })
}

#[cfg(test)]
pub(crate) const DEMO: &str = r##"[
 {"type":"text","text":"Москва","size":"small"},
 {"type":"text","text":"−3°","size":"big"},
 {"type":"rings","items":[{"value":0.62,"text":"62%","label":"влажность"},{"value":0.3,"text":"4 м/с","label":"ветер","color":"ok"},{"value":0.85,"text":"748","label":"давление","color":"warn"}]},
 {"type":"chart","values":[0.2,0.3,0.25,0.5,0.7,0.65,0.8,0.6,0.4,0.45]},
 {"type":"row","id":"d1","title":"Завтра","sub":"снег, −6°","icon":"snow","value":"−1°"},
 {"type":"toggle","id":"feels","text":"Ощущается как","on":true},
 {"type":"slider","id":"hours","text":"Часов вперёд","value":0.4,"label":"10"},
 {"type":"input","id":"city","hint":"город"},
 {"type":"progress","text":"до заката","value":0.7},
 {"type":"buttons","items":[{"id":"map","text":"Карта"},{"id":"go","text":"Обновить","icon":"redo","primary":true}]}
]"##;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bricks_in_a_popup() {
        let none = |_: &str| None;
        for light in [false, true] {
            let mut st = State::new(Default::default(), Default::default());
            st.set.light = light;
            st.t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, light);
            let mut p = crate::plugins::sample("w", "name = \"Погода\"\nexec = \"x\"\n[[bar]]\nid = \"t\"\npopup = true");
            let ui = parse(&serde_json::from_str(DEMO).unwrap(), &none);
            p.popups.insert("t".into(), crate::plugins::Out { title: "Москва".into(), text: "по данным open-meteo.com".into(), ui, ..Default::default() });
            st.plug.list = vec![p];
            st.plug.popup = Some(("w".into(), "t".into()));
            let z = crate::barpop::tests::paint(&st, "plug", &format!("plugin-{light}"));
            let who = || "p:w:t".to_string();
            for a in [Act::PlugUi(who(), "go".into(), Val::Press), Act::PlugUi(who(), "feels".into(), Val::On(false)), Act::PlugSlide(who(), "hours".into()), Act::PlugInput(who(), "city".into()), Act::PlugUi(who(), "d1".into(), Val::Press)] {
                assert!(z.iter().any(|x| x.0 == a), "{a:?}");
            }
        }
    }

    #[test]
    fn a_broken_list_never_breaks_the_shell() {
        let none = |_: &str| None;
        let demo = parse(&serde_json::from_str(DEMO).unwrap(), &none);
        assert_eq!(demo.len(), 10);
        assert_eq!(height(&demo), demo.iter().map(|e| e.high() + GAP).sum::<i32>() - GAP);
        for bad in [json!(null), json!("x"), json!([1, null, {"type": "нет"}, {"type": "buttons", "items": []}, {"type": "rings"}, {"type": "image", "path": "/etc/passwd"}])] {
            assert!(parse(&bad, &none).is_empty(), "{bad}");
        }
        // числа вне границ и длинные строки
        let v = parse(&json!([{"type": "slider", "value": 1e40}, {"type": "text", "text": "а\nб".repeat(500)}]), &none);
        assert!(matches!(v[0], El::Slider { v: 1.0 | 0.0, .. }));
        assert!(matches!(&v[1], El::Text { text, .. } if text.chars().count() == 200 && !text.contains('\n')));
        assert_eq!(parse(&json!(vec![json!({"type": "space"}); 500]), &none).len(), MOST);
        assert_eq!(whose("p:weather:temp"), Some((true, "weather", "temp")));
        assert_eq!(whose("w:a:b:c"), Some((false, "a", "b:c")));
    }
}
