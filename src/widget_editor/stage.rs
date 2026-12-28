//! Экран нового редактора виджетов: размытые обои, уменьшенный стол, полоса со всеми виджетами.
//! Здесь только геометрия и рисунок; жесты и сохранение — в mod.rs.
use crate::app::State;
use crate::config::Widget;
use crate::ctlpanel::{blob, icon_mid};
use crate::font::px;
use crate::gfx::{Canvas, Img, C, R};
use crate::theme::CLEAR;
use crate::ui::{Act, Cur, Ui};
use crate::widget_layout::{Grid, Preset, Span};

/// высота полосы и её отступ от краёв экрана
const STRIP: i32 = 148;
const EDGE: i32 = 16;
/// карточка виджета на полосе и место под его картинку
const CARD_W: i32 = 136;
const PIC: (i32, i32) = (116, 88);
/// на сколько клеток вокруг виджета видна сетка
const REACH: f32 = 3.0;

/// Где на экране стоит уменьшенный стол
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stage {
    pub desk: R,
    pub strip: R,
    pub k: f32,
}

impl Stage {
    pub fn new(w: i32, h: i32) -> Stage {
        let strip = R::new(EDGE, h - EDGE - STRIP, w - 2 * EDGE, STRIP);
        let room = (strip.y - 2 * EDGE - 12).max(1);
        let k = room as f32 / h as f32;
        let dw = (w as f32 * k).round() as i32;
        Stage { desk: R::new((w - dw) / 2, EDGE + 12, dw, room), strip, k }
    }

    /// с настоящего стола на уменьшенный
    pub fn put(&self, r: R) -> R {
        let l = |v: i32| (v as f32 * self.k).round() as i32;
        let (x, y) = (l(r.x), l(r.y));
        R::new(self.desk.x + x, self.desk.y + y, l(r.right()) - x, l(r.bottom()) - y)
    }

    fn rad(&self, v: f32) -> f32 {
        v * self.k
    }
}

/// Обои, размытые в мелкой картинке: при растягивании переходы остаются мягкими
pub fn backdrop(wall: &Img, w: i32, h: i32) -> Img {
    let (sw, sh) = ((w / 12).max(8), (h / 12).max(8));
    let mut buf = vec![0u32; (sw * sh) as usize];
    Canvas::new(&mut buf, sw, sh).image_smooth(wall, R::new(0, 0, sw, sh), 1.0);
    for _ in 0..3 {
        buf = soften(&buf, sw as usize, sh as usize, 5);
        // второй проход идёт по повёрнутой картинке, то есть по столбцам
        buf = soften(&buf, sh as usize, sw as usize, 5);
    }
    Img { w: sw, h: sh, px: buf }
}

/// среднее по строке; на выходе картинка повёрнута: строки стали столбцами
fn soften(src: &[u32], w: usize, h: usize, rad: usize) -> Vec<u32> {
    let mut out = vec![0u32; src.len()];
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        for x in 0..w {
            let mut sum = [0u32; 4];
            for i in 0..=2 * rad {
                let p = row[(x + i).saturating_sub(rad).min(w - 1)];
                for (s, sh) in sum.iter_mut().zip([24, 16, 8, 0]) {
                    *s += p >> sh & 255;
                }
            }
            let n = 2 * rad as u32 + 1;
            out[x * h + y] = sum.iter().zip([24, 16, 8, 0]).fold(0, |a, (s, sh)| a | (s / n) << sh);
        }
    }
    out
}

/// Рисунок виджета в его настоящую величину, без зон нажатия
pub fn picture(ui: &mut Ui, st: &State, w: &Widget, size: (i32, i32)) -> Img {
    let (pw, ph) = (size.0 + 4, size.1 + 4);
    let mut buf = vec![0u32; (pw * ph) as usize];
    let mut own = Ui {
        cv: Canvas::new(&mut buf, pw, ph),
        f: ui.f,
        ic: ui.ic,
        t: ui.t,
        zones: vec![],
        ptr: None,
        down: false,
        anim: false,
        blink: false,
        tr: ui.tr,
    };
    crate::widgets::draw_alone(&mut own, st, w, pw, ph);
    drop(own);
    Img { w: pw, h: ph, px: buf }
}

/// виджет, который ведут мышью: рамка на столе и место, куда он встанет
pub struct Held {
    pub at: R,
    pub target: Option<R>,
}

pub struct Tile<'a> {
    pub id: u32,
    pub at: R,
    pub img: &'a Img,
    pub hidden: bool,
}

pub fn back(ui: &mut Ui, blurred: &Img, w: i32, h: i32) {
    ui.cv.image_smooth(blurred, R::new(0, 0, w, h), 1.0);
    let veil = ui.t.bg.alpha(0.42);
    ui.cv.fill(R::new(0, 0, w, h), veil);
    ui.zone(R::new(0, 0, w, h), Act::EditDone, Cur::Default);
}

pub fn desk(ui: &mut Ui, s: &Stage, wall: Option<&Img>, grid: &Grid, tiles: &[Tile], held: Option<&Held>) {
    let t = ui.t;
    let d = s.desk;
    for grow in (1..=18).step_by(2) {
        let a = 0.022;
        let r = R::new(d.x - grow, d.y - grow + 4, d.w + 2 * grow, d.h + 2 * grow);
        ui.cv.smooth_rect(r, 32.0 + grow as f32, C(0xff000000).alpha(a), CLEAR, 0.0);
    }
    crate::barpop::picture(ui, d, 32, |ui| match wall {
        Some(img) => ui.cv.image_smooth(img, d, 1.0),
        None => ui.cv.fill(d, t.bg),
    });
    ui.cv.smooth_rect(d, 32.0, CLEAR, C(0xffffffff).alpha(0.28), 1.5);
    ui.zone(d, Act::Block, Cur::Default);
    if let Some(h) = held {
        near_grid(ui, s, grid, h);
    }
    for w in tiles {
        tile(ui, s, w);
    }
}

fn tile(ui: &mut Ui, s: &Stage, w: &Tile) {
    let t = ui.t;
    let r = s.put(w.at);
    let full = s.put(R::new(w.at.x, w.at.y, w.img.w, w.img.h));
    ui.cv.image_smooth(w.img, full, if w.hidden { 0.35 } else { 1.0 });
    ui.zone(r, Act::WDrag(w.id), Cur::Grab);
    if w.hidden {
        icon_mid(ui, r, "eye_off", 24, t.text_hi);
    }
    gear(ui, r, Act::WMenu(w.id));
}

/// шестерёнка в правом верхнем углу
pub fn gear(ui: &mut Ui, r: R, act: Act) {
    let t = ui.t;
    let d = if r.w.min(r.h) < 80 { 22 } else { 28 };
    let b = R::new(r.right() - d + 6, r.y - 6, d, d);
    let c = if ui.hover(b) { t.dim } else { t.bg };
    blob(ui, R::new(b.x - 1, b.y - 1, d + 2, d + 2), d / 2 + 1, t.dim);
    blob(ui, b, d / 2, c.alpha(1.0));
    icon_mid(ui, b, "gear", d * 4 / 7, t.text_hi);
    ui.zone(b, act, Cur::Pointer);
}

/// клетки вокруг виджета: чем дальше, тем бледнее; место посадки — рамкой
fn near_grid(ui: &mut Ui, s: &Stage, g: &Grid, h: &Held) {
    let ink = C(0xffffffff);
    let step = (g.cell + g.gap) as f32;
    for row in 0..g.rows {
        for col in 0..g.cols {
            let Some(c) = g.rect(col, row, Span::new(1, 1)) else { continue };
            let k = 1.0 - away(c, h.at) / step / REACH;
            if k > 0.0 {
                ui.cv.smooth_rect(s.put(c), s.rad(26.0), ink.alpha(0.05 * k), ink.alpha(0.42 * k), 1.5);
            }
        }
    }
    if let Some(r) = h.target {
        ui.cv.smooth_rect(s.put(r), s.rad(26.0), ink.alpha(0.20), ink.alpha(0.95), 2.5);
    }
}

/// расстояние между рамками, 0 — касаются или пересекаются
fn away(a: R, b: R) -> f32 {
    let gap = |a0: i32, a1: i32, b0: i32, b1: i32| (b0 - a1).max(a0 - b1).max(0) as f32;
    gap(a.x, a.right(), b.x, b.right()).hypot(gap(a.y, a.bottom(), b.y, b.bottom()))
}

/// поднятый виджет — поверх всего, чуть крупнее; над полосой — маленький, чтобы не закрыть корзину
pub fn lifted(ui: &mut Ui, s: &Stage, at: R, img: &Img, over: bool) {
    if over {
        let c = s.put(at);
        let k = (PIC.0 as f32 / img.w as f32).min(PIC.1 as f32 / img.h as f32).min(s.k);
        let (w, h) = (img.w as f32 * k, img.h as f32 * k);
        let (x, y) = (c.x as f32 + (c.w as f32 - w) / 2.0, c.y as f32 + (c.h as f32 - h) / 2.0);
        return ui.cv.image_smooth_at(img, x, y, w, h, 0.9);
    }
    let r = s.put(R::new(at.x, at.y, img.w, img.h));
    let (gx, gy) = (r.w / 40, r.h / 40);
    ui.cv.image_smooth(img, R::new(r.x - gx, r.y - gy, r.w + 2 * gx, r.h + 2 * gy), 0.96);
}

pub struct Card<'a> {
    pub name: &'a str,
    /// None — показать нечего (нет устройств, заметок): вместо картинки значок
    pub img: Option<&'a Img>,
    pub icon: &'static str,
    pub act: Act,
}

/// Полоса со всеми виджетами. drop — над ней держат виджет со стола: отпустить значит удалить
pub fn strip(ui: &mut Ui, st: &State, s: &Stage, cards: &[Card], scroll: i32, preset: Preset, drop: Option<bool>) {
    let t = ui.t;
    let b = s.strip;
    blob(ui, b, 38, t.bg.alpha(0.90));
    ui.zone(b, Act::Block, Cur::Default);
    if let Some(over) = drop {
        let ink = if over { t.alert } else { t.text_dim };
        if over {
            ui.cv.smooth_rect(b, 38.0, t.alert.alpha(0.16), t.alert, 2.0);
        }
        icon_mid(ui, R::new(b.x, b.y + 34, b.w, 44), "trash", 32, ink);
        ui.text_center(px(17), R::new(b.x, b.y + 84, b.w, 26), "удалить", ink);
        return;
    }
    // справа — плотность сетки и галочка
    let ok = R::new(b.right() - 20 - 48, b.cy() - 24, 48, 48);
    let c = if ui.hover(ok) { t.text } else { t.red };
    blob(ui, ok, 24, c);
    icon_mid(ui, ok, "check", 24, t.on_accent);
    ui.zone(ok, Act::EditDone, Cur::Pointer);
    let all = [(Preset::Large, "8×4"), (Preset::Medium, "10×5"), (Preset::Dense, "12×6")];
    let tr = R::new(ok.x - 16 - 200, b.cy() - 22, 200, 44);
    blob(ui, tr, 22, t.surface_hi.alpha(1.0));
    let cells: Vec<_> = all
        .iter()
        .enumerate()
        .map(|(i, p)| (R::new(tr.x + 4 + i as i32 * 64, tr.y + 4, 64, 36), Act::WidgetGridPreset(p.0)))
        .collect();
    let now = all.iter().position(|p| p.0 == preset);
    crate::glide::track(ui, st, "edit-grid", &cells, now, t.text, &|ui, i, r, c| {
        ui.text_center(px(16), r, all[i].1, c);
    });
    let room = R::new(b.x + 16, b.y, tr.x - 16 - b.x - 16, b.h);
    ui.cv.push_clip(room);
    for (i, card) in cards.iter().enumerate() {
        let r = R::new(room.x + i as i32 * CARD_W - scroll, b.y + 10, CARD_W, b.h - 20);
        let seen = r.inter(&room);
        if seen.empty() {
            continue;
        }
        if ui.hover(seen) {
            blob(ui, R::new(r.x + 2, r.y, r.w - 4, r.h), 22, t.surface_hi);
        }
        if let Some(img) = card.img {
            let k = (PIC.0 as f32 / img.w as f32).min(PIC.1 as f32 / img.h as f32).min(1.0);
            let (w, h) = (img.w as f32 * k, img.h as f32 * k);
            let (x, y) = (r.x as f32 + (r.w as f32 - w) / 2.0, r.y as f32 + 8.0 + (PIC.1 as f32 - h) / 2.0);
            ui.cv.image_smooth_at(img, x, y, w, h, 1.0);
        } else {
            let p = R::new(r.x + (r.w - PIC.1) / 2, r.y + 8, PIC.1, PIC.1);
            blob(ui, p, 22, t.surface.alpha(1.0));
            icon_mid(ui, p, card.icon, 32, t.text_dim);
        }
        ui.text_center(px(14), R::new(r.x + 4, r.bottom() - 26, r.w - 8, 20), card.name, t.text);
        ui.zone(seen, card.act.clone(), Cur::Grab);
    }
    ui.cv.pop_clip();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widget_folder::{self as folder, Folder};

    #[test]
    fn stage_keeps_the_screen_shape_and_leaves_room_for_the_strip() {
        for (w, h) in [(1920, 1080), (1280, 720), (2560, 1440), (1080, 1920)] {
            let s = Stage::new(w, h);
            assert!(s.desk.bottom() < s.strip.y && s.desk.x >= 0);
            assert_eq!(s.put(R::new(0, 0, w, h)), s.desk);
        }
    }

    #[test]
    fn grid_distance_is_zero_inside_and_grows_outside() {
        let r = R::new(100, 100, 50, 50);
        assert_eq!(away(R::new(120, 120, 10, 10), r), 0.0);
        assert_eq!(away(R::new(180, 100, 10, 10), r), 30.0);
    }

    fn wall() -> Img {
        let (w, h) = (1920, 1080);
        let px = (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f32 / w as f32, (i / w) as f32 / h as f32);
                let hill = 0.62 + 0.10 * (x * 7.0).sin() + 0.04 * (x * 19.0).cos();
                let c = if y > hill { C::hex(0x1d3040) } else { C::hex(0x2c4f7c).lerp(C::hex(0xd99a7c), y / hill) };
                c.0 | 0xff00_0000
            })
            .collect();
        Img { w, h, px }
    }

    /// снимки: покой, перенос по столу, удаление, раскрытая папка; обе темы
    #[test]
    fn stage_looks() {
        let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") else { return };
        let (w, h) = (1920, 1080);
        let grid = Grid::new(Preset::Medium, (w, h), R::new(0, 0, w, h)).unwrap();
        let mut st = State::new(crate::config::Settings::default(), crate::wm::Wm::default());
        (st.media.title, st.media.artist, st.media.length) = ("Resonance".into(), "HOME".into(), 212.0);
        st.seek = Some(0.4);
        for i in 0..90 {
            st.sys.h_cpu.push(0.4 + 0.3 * (i as f32 * 0.4).sin());
        }
        let wall = wall();
        let blurred = backdrop(&wall, w, h);
        let apps: Vec<String> = [
            "org.gnome.Nautilus", "org.gnome.Settings", "firefox", "org.gnome.Calculator", "org.gnome.Calendar",
            "org.gnome.TextEditor", "org.gnome.Loupe", "org.gnome.Console", "org.gnome.Software", "org.gnome.Maps",
        ]
        .map(String::from)
        .into();
        let mini = (grid.cell - grid.gap) / 2;
        let mut f = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("Adwaita");
        for light in [false, true] {
            st.set.light = light;
            st.t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, light);
            for shot in ["still", "drag", "drop", "folder"] {
                let mut buf = vec![0u32; (w * h) as usize];
                let mut ui = Ui {
                    cv: Canvas::new(&mut buf, w, h), f: &mut f, ic: &mut icons, t: st.t, zones: vec![],
                    ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
                };
                if shot == "folder" {
                    // одна и та же папка: закрыта, на полпути, раскрыта; у края экрана
                    ui.cv.image_smooth(&wall, R::new(0, 0, w, h), 1.0);
                    let f = Folder { name: "Папка", style: "", cover: "", apps: &apps[..7] };
                    for (col, row, k) in [(1, 1, 0.0), (3, 1, 0.4), (6, 1, 1.0), (9, 4, 1.0)] {
                        let r = grid.rect(col, row, Span::new(1, 1)).unwrap();
                        folder::draw_open(&mut ui, &f, r, (w, h), k);
                    }
                } else {
                    let s = Stage::new(w, h);
                    back(&mut ui, &blurred, w, h);
                    let mut made: Vec<(R, Img)> = vec![];
                    for (kind, col, row, sw, sh) in [("clock", 0, 0, 2, 2), ("cal", 2, 0, 2, 2), ("media", 7, 0, 3, 2), ("graph", 0, 3, 2, 1), ("notes", 7, 3, 3, 2)] {
                        let mut x = Widget::new(0, kind);
                        x.text = "купить хлеб\nпозвонить".into();
                        let r = grid.rect(col, row, Span::new(sw, sh)).unwrap();
                        made.push((r, picture(&mut ui, &st, &x, (r.w, r.h))));
                    }
                    let mut put = |ui: &mut Ui, r: R, style: &str, cover: &str, n: usize| {
                        let mut px = vec![0u32; (r.w * r.h) as usize];
                        let mut own = Ui {
                            cv: Canvas::new(&mut px, r.w, r.h), f: ui.f, ic: ui.ic, t: st.t, zones: vec![],
                            ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
                        };
                        folder::draw(&mut own, &Folder { name: "", style, cover, apps: &apps[..n] }, R::new(0, 0, r.w, r.h));
                        drop(own);
                        made.push((r, Img { w: r.w, h: r.h, px }));
                    };
                    for (i, (style, n)) in [("", 10), ("grid", 10), ("ring", 6), ("cover", 4)].into_iter().enumerate() {
                        put(&mut ui, grid.rect(3 + i as u8, 3, Span::new(1, 1)).unwrap(), style, "leaf", n);
                    }
                    let c = grid.rect(4, 1, Span::new(1, 1)).unwrap();
                    for (i, (style, icon, n)) in [("", "", 4), ("", "", 2), ("cover", "dev_pad", 4), ("cover", "music", 4)].into_iter().enumerate() {
                        let i = i as i32;
                        let r = R::new(c.x + i % 2 * (mini + grid.gap), c.y + i / 2 * (mini + grid.gap), mini, mini);
                        put(&mut ui, r, style, icon, n);
                    }
                    let skip = if shot == "still" { usize::MAX } else { 1 };
                    let tiles: Vec<Tile> = made
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| *i != skip)
                        .map(|(i, (r, img))| Tile { id: i as u32 + 1, at: *r, img, hidden: i == 3 })
                        .collect();
                    let to = grid.rect(5, 1, Span::new(2, 2)).unwrap();
                    let held = Held { at: R::new(to.x + 46, to.y - 38, to.w, to.h), target: Some(to) };
                    desk(&mut ui, &s, Some(&wall), &grid, &tiles, (shot == "drag").then_some(&held));
                    let list: Vec<(&str, Img)> = crate::widgets::KINDS
                        .iter()
                        .filter(|k| !["wallclock", "plugin"].contains(&k.0))
                        .map(|(kind, name)| {
                            let x = Widget::new(0, kind);
                            let size = grid.size(crate::widget_layout::catalog(&x).default).unwrap();
                            (*name, picture(&mut ui, &st, &x, size))
                        })
                        .collect();
                    let side = grid.cell;
                    let mut px = vec![0u32; (side * side) as usize];
                    let mut own = Ui {
                        cv: Canvas::new(&mut px, side, side), f: ui.f, ic: ui.ic, t: st.t, zones: vec![],
                        ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
                    };
                    folder::draw(&mut own, &Folder { name: "", style: "", cover: "", apps: &apps }, R::new(0, 0, side, side));
                    drop(own);
                    let pic = Img { w: side, h: side, px };
                    let mut cards = vec![Card { name: "папка", img: Some(&pic), icon: "folder", act: Act::EditAdd }];
                    cards.extend(list.iter().map(|(name, img)| {
                        let kind = crate::widgets::KINDS.iter().find(|k| k.1 == *name).unwrap().0;
                        let img = (!["btbattery", "notes"].contains(&kind)).then_some(img);
                        Card { name, img, icon: crate::widgets::kind_icon(kind), act: Act::EditAdd }
                    }));
                    strip(&mut ui, &st, &s, &cards, 0, Preset::Medium, (shot == "drop").then_some(true));
                    match shot {
                        "drag" => lifted(&mut ui, &s, held.at, &made[1].1, false),
                        "drop" => lifted(&mut ui, &s, R::new(1100, 1040, to.w, to.h), &made[1].1, true),
                        _ => {}
                    }
                }
                drop(ui);
                let rgb = buf.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
                let img = image::RgbImage::from_raw(w as u32, h as u32, rgb).unwrap();
                img.save(format!("{dir}/editor-{shot}-{}.png", if light { "light" } else { "dark" })).unwrap();
            }
        }
    }
}
