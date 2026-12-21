// Цветные надписи на ровной подложке могут исчезать при переводе в яркость.
use super::{prepare, GrayImage, Luma};

/// На однотонной подложке цветная надпись может иметь почти ту же яркость,
/// что и фон: перевод в серое стирает целые строки. Нужен отдельный канал
/// расстояния до цвета фона, но не для фотографий и не вместо обычных прогонов.
pub(super) fn background(img: &image::DynamicImage) -> Option<[u8; 3]> {
    use image::GenericImageView;
    let (w, h) = img.dimensions();
    let n = u64::from(w) * u64::from(h);
    if n == 0 || n > 1_000_000 {
        return None;
    }
    // Ограничиваем число замеров на обычном снимке, где второй канал не нужен.
    let stride = ((n as f64 / 16384.0).sqrt().ceil() as usize).max(1);
    let sample = || {
        (0..h).step_by(stride).flat_map(move |y| {
            (0..w)
                .step_by(stride)
                .map(move |x| (x, y, img.get_pixel(x, y).0))
        })
    };
    let mut bg = [0; 3];
    let mut balance = 0u32;
    for (_, _, [r, g, b, a]) in sample() {
        if a != 255 {
            return None;
        }
        let rgb = [r, g, b];
        if balance == 0 {
            bg = rgb;
        }
        if rgb == bg {
            balance += 1;
        } else {
            balance -= 1;
        }
    }
    let luminance = |[r, g, b]: [u8; 3]| {
        (2126 * i32::from(r) + 7152 * i32::from(g) + 722 * i32::from(b)) / 10000
    };
    let base = luminance(bg);
    let (mut count, mut same, mut lost) = (0u32, 0u32, 0u32);
    for (x, y, [r, g, b, _]) in sample() {
        let rgb = [r, g, b];
        count += 1;
        same += u32::from(rgb == bg);
        let d = chroma_distance(rgb, bg);
        if d >= 32 && (luminance(rgb) - base).abs() * 5 <= i32::from(d) {
            // У толстых цветных панелей тоже может совпасть яркость с фоном.
            // Нужны узкие штрихи: фон близко по обе стороны хотя бы по одной оси.
            let is_bg = |x, y| {
                let [r, g, b, _] = img.get_pixel(x, y).0;
                chroma_distance([r, g, b], bg) <= 8
            };
            if (x >= 3 && x + 3 < w && is_bg(x - 3, y) && is_bg(x + 3, y))
                || (y >= 3 && y + 3 < h && is_bg(x, y - 3) && is_bg(x, y + 3))
            {
                lost += 1;
            }
        }
    }
    (same * 4 >= count * 3 && lost >= 8 && lost * 2000 >= count).then_some(bg)
}

fn chroma_distance([r, g, b]: [u8; 3], bg: [u8; 3]) -> u8 {
    r.abs_diff(bg[0])
        .max(g.abs_diff(bg[1]))
        .max(b.abs_diff(bg[2]))
}

pub(super) fn prepare_chroma(img: &image::DynamicImage, bg: [u8; 3], up: u32) -> GrayImage {
    use image::GenericImageView;
    let gray = GrayImage::from_fn(img.width(), img.height(), |x, y| {
        let [r, g, b, _] = img.get_pixel(x, y).0;
        Luma([255 - chroma_distance([r, g, b], bg).saturating_mul(2)])
    });
    prepare(&image::DynamicImage::ImageLuma8(gray), up)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, Rgb, RgbImage};

    fn panel() -> RgbImage {
        RgbImage::from_pixel(120, 80, Rgb([39, 74, 130]))
    }

    #[test]
    fn only_narrow_strokes_lost_in_luma_enable_fallback() {
        let mut img = panel();
        let ink = Rgb([145, 51, 59]);
        for x in 20..60 {
            for y in 20..40 {
                img.put_pixel(x, y, ink);
            }
        }
        assert_eq!(background(&DynamicImage::ImageRgb8(img)), None);
        let mut img = panel();
        for x in (20..100).step_by(7) {
            for y in 20..32 {
                img.put_pixel(x, y, ink);
            }
        }
        assert_eq!(
            background(&DynamicImage::ImageRgb8(img)),
            Some([39, 74, 130])
        );
    }

    #[test]
    fn ordinary_and_transparent_images_keep_original_passes() {
        let mut img = panel();
        for x in 20..60 {
            img.put_pixel(x, 20, Rgb([230; 3]));
        }
        assert_eq!(background(&DynamicImage::ImageRgb8(img)), None);
        let transparent = image::RgbaImage::from_pixel(18, 12, image::Rgba([39, 74, 130, 0]));
        assert_eq!(background(&DynamicImage::ImageRgba8(transparent)), None);
    }
}
