// У графики и у шрифта разные сетки. Оставляем логический
// кадр для хеша и анимации закрытия, а контурные буквы растрируем ещё
// раз на сетке монитора. Метрики, зоны ввода и переносы не меняются.
use super::{over, scale_premul, upscale, Face, Fonts, R};

struct Letter {
    bounds: R,
    origin: (i32, i32),
    key: (Face, char),
    color: u32,
    start: usize,
}

#[derive(Default)]
pub struct TextLayer {
    pub enabled: bool,
    letters: Vec<Letter>,
    // До и после буквы. Сохраняем только её область, без копии экрана.
    pixels: Vec<(u32, u32)>,
}

impl TextLayer {
    pub(super) fn begin(
        &mut self,
        buf: &[u32],
        w: i32,
        bounds: R,
        origin: (i32, i32),
        key: (Face, char),
        color: u32,
    ) -> bool {
        let start = self.pixels.len();
        // На очень длинном тексте ограничиваем временную память кадра.
        // Остальные символы остаются в обычном логическом буфере.
        if start + (bounds.w * bounds.h) as usize > 262_144 || self.letters.len() >= 4096 {
            return false;
        }
        self.letters.push(Letter {
            bounds,
            origin,
            key,
            color,
            start,
        });
        for y in bounds.y..bounds.bottom() {
            for x in bounds.x..bounds.right() {
                self.pixels.push((buf[(y * w + x) as usize], 0));
            }
        }
        true
    }

    pub(super) fn end(&mut self, buf: &[u32], w: i32) {
        let Some(last) = self.letters.last() else {
            return;
        };
        let r = last.bounds;
        let mut i = last.start;
        for y in r.y..r.bottom() {
            for x in r.x..r.right() {
                self.pixels[i].1 = buf[(y * w + x) as usize];
                i += 1;
            }
        }
    }

    pub fn render(
        mut self,
        fonts: &mut Fonts,
        src: &mut [u32],
        logical: (i32, i32),
        dst: &mut [u32],
        physical: (i32, i32),
    ) {
        let (w, h) = logical;
        let (pw, ph) = physical;
        // Снимаем буквы в обратном порядке (важно для теней и пересечений).
        // Если позже этот пиксель перекрыли, оставляем его как есть.
        for l in self.letters.iter().rev() {
            let r = l.bounds;
            let mut i = l.start;
            for y in r.y..r.bottom() {
                for x in r.x..r.right() {
                    let p = &mut src[(y * w + x) as usize];
                    let (before, after) = &mut self.pixels[i];
                    let visible = *p == *after;
                    if visible {
                        *p = *before;
                    }
                    *after = u32::from(visible);
                    i += 1;
                }
            }
        }
        upscale(src, w, h, dst, pw, ph);
        let sx = pw as f32 / w as f32;
        let sy = ph as f32 / h as f32;
        let scale = (sx * 120.0).round() as u16;
        for l in self.letters {
            let r = l.bounds;
            let Some(g) = fonts.glyph_at(l.key.0, l.key.1, scale) else {
                continue;
            };
            if !g.smooth {
                continue;
            }
            let x0 = (l.origin.0 as f32 * sx).round() as i32 + g.left;
            let y0 = (l.origin.1 as f32 * sy).round() as i32 + g.top;
            for y in y0.max(0)..(y0 + g.h).min(ph) {
                let row = y * h / ph - r.y;
                if !(0..r.h).contains(&row) {
                    continue;
                }
                for x in x0.max(0)..(x0 + g.w).min(pw) {
                    let col = x * w / pw - r.x;
                    if !(0..r.w).contains(&col)
                        || self.pixels[l.start + (row * r.w + col) as usize].1 == 0
                    {
                        continue;
                    }
                    let a = g.cov[((y - y0) * g.w + x - x0) as usize];
                    if a != 0 {
                        let p = &mut dst[(y * pw + x) as usize];
                        *p = over(*p, scale_premul(l.color, a as f32 / 255.0));
                    }
                }
            }
        }
    }
}
