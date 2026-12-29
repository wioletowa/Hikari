// Большой просмотр в окне обоев: правая кнопка по картинке разворачивает её из своей клетки на всё
// окно. Обоями она не ставится; любая клавиша или щелчок — обратно в клетку. У Wallhaven большую
// картинку не качаем: показываем её превью с сайта.

use crate::app::{App, Modal, Msg, SKind, State};
use crate::btsheet::ease;
use crate::ctlpanel::blob;
use crate::gfx::{Img, R};
use crate::motion::{key, CALM};
use crate::ui::{Act, Cur, Ui};
use std::os::unix::fs::MetadataExt;
use std::rc::Rc;
use std::time::Instant;

const PLACE: u64 = key(4, 0);
const SHOW: f32 = 0.28;
const HIDE: f32 = 0.2;
/// поле вокруг картинки
const EDGE: i32 = 18;

pub struct Big {
    /// клетка, из которой вышла
    from: R,
    /// миниатюра: на ней стоим, пока готовится большая
    small: Option<Rc<Img>>,
    img: Option<(Rc<Img>, Instant)>,
    /// настоящий размер картинки
    res: String,
    /// он же номер просмотра: ответ прошлого — мимо
    born: Instant,
    gone: Option<Instant>,
}

impl Big {
    fn part(&self, st: &State) -> f32 {
        match (st.animations(), self.gone) {
            (false, gone) => if gone.is_some() { 0.0 } else { 1.0 },
            (_, Some(t)) => 1.0 - ease(t, HIDE),
            _ => ease(self.born, SHOW),
        }
    }
}

pub fn is_open(st: &State) -> bool {
    st.walls.big.as_ref().is_some_and(|b| b.gone.is_none())
}

/// наибольший прямоугольник с пропорциями w:h посреди окна fr
fn fit(fr: R, (w, h): (i32, i32)) -> R {
    let room = fr.inset(EDGE);
    let k = (room.w as f32 / w.max(1) as f32).min(room.h as f32 / h.max(1) as f32);
    let (w, h) = ((w as f32 * k).round() as i32, (h as f32 * k).round() as i32);
    R::new(room.x + (room.w - w) / 2, room.y + (room.h - h) / 2, w, h)
}

pub fn draw(ui: &mut Ui, st: &State, fr: R) {
    let Some(b) = &st.walls.big else { return };
    let k = b.part(st);
    if b.gone.is_some() && k <= 0.0 {
        return;
    }
    ui.anim |= k < 1.0;
    let t = ui.t;
    blob(ui, fr, 38, t.bg.alpha(0.88 * k));
    // пропорции настоящей узнаются вместе с ней: до того — как у клетки
    let shape = b.img.as_ref().map_or((b.from.w, b.from.h), |i| (i.0.w, i.0.h));
    let g = fit(fr, shape);
    let goal = [g.x, g.y, g.w, g.h].map(|v| v as f32);
    let at = st.pop.note.rect(ui, st, PLACE, goal, goal, CALM);
    let from = [b.from.x, b.from.y, b.from.w, b.from.h].map(|v| v as f32);
    let v: [f32; 4] = std::array::from_fn(|i| from[i] + (at[i] - from[i]) * k);
    let r = R::new(v[0].round() as i32, v[1].round() as i32, v[2].round() as i32, v[3].round() as i32);
    crate::barpop::picture(ui, r, 16 + (6.0 * k) as i32, |ui| {
        ui.cv.fill(r, t.surface.alpha(1.0));
        let seen = b.img.as_ref().map_or(0.0, |i| if st.animations() { ease(i.1, 0.2) } else { 1.0 });
        if let Some(s) = b.small.as_ref().filter(|_| seen < 1.0) {
            cover(ui, s, r, 1.0);
        }
        if let Some((img, _)) = &b.img {
            ui.anim |= seen < 1.0;
            cover(ui, img, r, seen);
        }
    });
    if !b.res.is_empty() {
        let was = ui.cv.opacity;
        ui.cv.opacity = was * k;
        crate::walls::label(ui, r, &b.res);
        ui.cv.opacity = was;
    }
    if b.gone.is_none() {
        ui.zone(fr, Act::WallBigClose, Cur::Default);
    }
}

/// картинка на весь r: лишнее обрезано, а не сплющено
fn cover(ui: &mut Ui, img: &Img, r: R, k: f32) {
    if (img.w, img.h) == (r.w, r.h) {
        return ui.cv.image(img, r.x, r.y, k);
    }
    let z = (r.w as f32 / img.w.max(1) as f32).max(r.h as f32 / img.h.max(1) as f32);
    let (w, h) = (img.w as f32 * z, img.h as f32 * z);
    ui.cv.image_quick(img, r.x as f32 + (r.w as f32 - w) / 2.0, r.y as f32 + (r.h as f32 - h) / 2.0, w, h, k);
}

/// картинка ровно под своё место в окне
fn ready(src: &image::RgbaImage) -> Img {
    let (w, h) = crate::walls::SIZE;
    let g = fit(R::new(0, 0, w, h), (src.width() as i32, src.height() as i32));
    let small = image::imageops::resize(src, g.w.max(1) as u32, g.h.max(1) as u32, image::imageops::FilterType::Triangle);
    crate::icons::from_rgba(&small)
}

impl App {
    fn big_open(&mut self, from: R, small: Option<Rc<Img>>, res: String, load: impl FnOnce() -> Option<(Img, String)> + Send + 'static) {
        let born = Instant::now();
        self.st.pop.note.forget(PLACE);
        self.st.field_focus = None;
        self.st.walls.big = Some(Big { from, small, img: None, res, born, gone: None });
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::WallBig(born, load()));
            hikari_px::trim_heap();
        });
        self.dirty(&SKind::Modal);
    }

    /// своя картинка (0 — рисунок из палитры); папку смотреть нечем
    pub fn walls_big(&mut self, i: usize, from: R) {
        let wl = &self.st.walls;
        if (1..=wl.dirs).contains(&i) {
            return;
        }
        let Some(path) = wl.tiles.get(i).cloned() else { return };
        let small = wl.thumbs.get(&i).cloned().flatten();
        let t = self.st.t;
        self.big_open(from, small, String::new(), move || {
            if i == 0 {
                return Some((ready(&crate::wall::generate(t.bg, t.red, t.border, t.light)), String::new()));
            }
            let mtime = std::fs::metadata(&path).ok()?.mtime();
            let (w, h) = image::ImageReader::open(&path).ok()?.with_guessed_format().ok()?.into_dimensions().ok()?;
            Some((ready(&crate::icons::thumb(&path, mtime, 960)?), format!("{w}×{h}")))
        });
    }

    /// найденная на Wallhaven: её превью с сайта, сама картинка не качается
    pub fn wh_big(&mut self, id: &str, from: R) {
        let wh = &self.st.wh;
        let Some(it) = wh.items.iter().find(|i| i.id == id).cloned() else { return };
        let small = wh.thumbs.get(id).cloned().flatten();
        let res = it.res.replace('x', "×");
        self.big_open(from, small, res.clone(), move || Some((ready(&crate::wallhaven::preview(&it)?), res)));
    }

    pub fn wall_big_ready(&mut self, born: Instant, got: Option<(Img, String)>) {
        let Some(b) = self.st.walls.big.as_mut().filter(|b| b.born == born) else { return };
        // не вышло — остаётся миниатюра
        let Some((img, res)) = got else { return };
        b.img = Some((Rc::new(img), Instant::now()));
        b.res = res;
        self.dirty(&SKind::Modal);
    }

    /// свернуть просмотр; true — он был открыт
    pub fn wall_big_close(&mut self) -> bool {
        if self.st.modal != Some(Modal::Walls) || !is_open(&self.st) {
            return false;
        }
        if let Some(b) = self.st.walls.big.as_mut() {
            b.gone = Some(Instant::now());
        }
        self.dirty(&SKind::Modal);
        true
    }
}

#[cfg(test)]
pub(crate) fn demo(from: R, small: Rc<Img>, img: Option<Rc<Img>>) -> Big {
    let past = Instant::now() - std::time::Duration::from_secs(5);
    Big { from, small: Some(small), img: img.map(|i| (i, past)), res: "3840×2160".into(), born: past, gone: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_shape_fits_the_window_and_keeps_its_proportions() {
        let fr = R::new(0, 0, 704, 512);
        for (w, h) in [(3840, 2160), (1080, 1920), (300, 200), (5120, 1440), (1, 1)] {
            let g = fit(fr, (w, h));
            assert_eq!(g.inter(&fr.inset(EDGE)), g, "{w}×{h}");
            assert!(g.w == fr.w - 2 * EDGE || g.h == fr.h - 2 * EDGE, "{w}×{h}");
            assert!((g.w as f32 / g.h as f32 - w as f32 / h as f32).abs() < 0.03, "{w}×{h}");
        }
    }
}
