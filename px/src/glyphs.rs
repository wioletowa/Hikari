// Значки шелла: подмножество Material Symbols Outlined (Apache 2.0) в fonts/hikari-icons.ttf.
// Имена прежние; рисуются сглаженными в любом размере.

use ab_glyph::{Font, FontRef, GlyphId, PxScale};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

static DATA: &[u8] = include_bytes!("../../fonts/hikari-icons.ttf");

/// имя значка — глиф U+E000 + номер в fonts/hikari-icons.ttf
const NAMES: &[&str] = &[
    "keys",
    "copy",
    "send",
    "stop",
    "plus",
    "gear",
    "close",
    "max",
    "restore",
    "min",
    "translate",
    "search",
    "down",
    "up",
    "left",
    "right",
    "check",
    "folder",
    "trash",
    "pin",
    "drop",
    "image",
    "power_plug",
    "power",
    "user",
    "bolt",
    "leaf",
    "flower",
    "gauge",
    "lock",
    "speaker",
    "mute",
    "mic",
    "micx",
    "float",
    "tile",
    "coffee",
    "moon",
    "bulb",
    "sun",
    "calc",
    "qr",
    "term",
    "reboot",
    "exit",
    "top",
    "shade",
    "sticky",
    "wifi",
    "net",
    "cloud",
    "cloudsun",
    "rain",
    "snow",
    "storm",
    "fog",
    "lan",
    "dev_mouse",
    "dev_kbd",
    "dev_headphones",
    "dev_headset",
    "dev_pad",
    "dev_tablet",
    "dev_phone",
    "dev_pc",
    "dev_speaker",
    "dev_tv",
    "dev_printer",
    "dev_camera",
    "bt",
    "play",
    "pause",
    "next",
    "prev",
    "bell",
    "bellx",
    "cpu",
    "fan",
    "temp",
    "ram",
    "clock",
    "cal",
    "grid",
    "faders",
    "puzzle",
    "drag",
    "eye",
    "eye_off",
    "repeat",
    "shuffle",
    "music",
    "vinyl",
    "about",
    "spark",
    "chart",
    "menu",
    "dots",
    "camera",
    "cursor",
    "pen",
    "rect",
    "arrow",
    "marker",
    "mosaic",
    "count",
    "text",
    "window",
    "phone",
    "screen",
    "timer",
    "rotl",
    "rotr",
    "fliph",
    "fit",
    "one",
    "full",
    "zoomin",
    "zoomout",
    "crop",
    "save",
    "slides",
    "redo",
    "bug",
    "balance",
    "shot",
    "rec",
    "undo",
    "grow",
    "shrink",
    "note_off",
    "ring",
    "cell",
];

/// покрытие значка; left/top — от левого верхнего угла его квадрата
pub(crate) struct Mask {
    pub w: i32,
    pub h: i32,
    pub left: i32,
    pub top: i32,
    pub cov: Vec<u8>,
}

/// зеркальные пары: своего глифа в шрифте у них нет
const MIRROR: [(&str, &str); 1] = [("back", "redo")];

/// Неполный уровень громкости и сигнала: (имя, полный значок, центр дуг в долях квадрата, радиус,
/// дальше которого дуги бледные). Полный уровень — сам значок.
const PARTS: [(&str, &str, (f32, f32), f32); 4] = [
    ("speaker0", "speaker", (0.52, 0.5), 0.0),
    ("speaker1", "speaker", (0.52, 0.5), 0.28),
    ("wifi0", "wifi", (0.5, 0.875), 0.27),
    ("wifi1", "wifi", (0.5, 0.875), 0.52),
];
/// правее этого места у динамика волны, левее — он сам
const SPEAKER_BODY: f32 = 0.56;
/// насколько видна дуга, до которой уровень не дошёл
const PALE: f32 = 0.3;

fn index(name: &str) -> Option<usize> {
    let own = |name: &str| NAMES.iter().position(|n| *n == name);
    own(name)
        .or_else(|| MIRROR.iter().position(|m| m.0 == name).map(|i| NAMES.len() + i))
        .or_else(|| PARTS.iter().position(|p| p.0 == name).map(|i| NAMES.len() + MIRROR.len() + i))
}

/// есть ли такой значок (меню, плагины проверяют чужие имена)
pub fn has_icon(name: &str) -> bool {
    index(name).is_some()
}

thread_local! {
    static CACHE: RefCell<HashMap<(usize, i32), Rc<Mask>>> = RefCell::new(HashMap::new());
}

/// значок в квадрате size×size px
pub(crate) fn mask(name: &str, size: i32) -> Option<Rc<Mask>> {
    let i = index(name)?;
    if size <= 0 {
        return None;
    }
    CACHE.with(|c| {
        if let Some(m) = c.borrow().get(&(i, size)) {
            return Some(m.clone());
        }
        let m = Rc::new(raster(i, size)?);
        let mut c = c.borrow_mut();
        // размеров в деле немного; при плавном увеличении (док) кэш не должен расти без конца
        if c.len() > 1024 {
            c.clear();
        }
        c.insert((i, size), m.clone());
        Some(m)
    })
}

fn raster(i: usize, size: i32) -> Option<Mask> {
    if let Some((_, of)) = i.checked_sub(NAMES.len()).and_then(|i| MIRROR.get(i)) {
        let mut m = raster(index(of)?, size)?;
        m.cov.chunks_exact_mut(m.w as usize).for_each(|row| row.reverse());
        m.left = size - m.left - m.w;
        return Some(m);
    }
    if let Some((_, of, (cx, cy), lit)) = i.checked_sub(NAMES.len() + MIRROR.len()).and_then(|i| PARTS.get(i)) {
        let mut m = raster(index(of)?, size)?;
        let s = size as f32;
        for (k, cov) in m.cov.iter_mut().enumerate() {
            let (x, y) = (k as i32 % m.w + m.left, k as i32 / m.w + m.top);
            let (x, y) = ((x as f32 + 0.5) / s, (y as f32 + 0.5) / s);
            let body = *of == "speaker" && x < SPEAKER_BODY;
            if !body && (x - cx).hypot(y - cy) > *lit {
                *cov = (f32::from(*cov) * PALE) as u8;
            }
        }
        return Some(m);
    }
    let font = FontRef::try_from_slice(DATA).ok()?;
    let gid: GlyphId = font.glyph_id(char::from_u32(0xE000 + i as u32)?);
    // высота шрифта равна кеглю: квадрат 960×960 ложится ровно в size
    let g = gid.with_scale_and_position(
        PxScale::from(size as f32),
        ab_glyph::point(0.0, size as f32),
    );
    let og = font.outline_glyph(g)?;
    let b = og.px_bounds();
    let (w, h) = (b.width().ceil() as i32, b.height().ceil() as i32);
    let mut cov = vec![0u8; (w * h).max(0) as usize];
    og.draw(|x, y, c| {
        if let Some(p) = cov.get_mut((y as i32 * w + x as i32) as usize) {
            *p = (c.clamp(0.0, 1.0) * 255.0) as u8;
        }
    });
    Some(Mask {
        w,
        h,
        left: b.min.x as i32,
        top: b.min.y as i32,
        cov,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_draws_inside_its_square() {
        for n in NAMES.iter().copied().chain(MIRROR.map(|m| m.0)) {
            for size in [14, 24, 48] {
                let m = mask(n, size).unwrap_or_else(|| panic!("{n}: нет глифа"));
                assert!(m.cov.iter().any(|&c| c > 100), "{n} {size}: пусто");
                assert!(m.left >= -1 && m.top >= -1, "{n}");
                assert!(m.left + m.w <= size + 1 && m.top + m.h <= size + 1, "{n}");
            }
        }
        assert!(!has_icon("no-such-icon"));
    }

    /// Чем выше уровень, тем больше ярких дуг; форма и место значка не меняются.
    #[test]
    fn a_higher_level_lights_more_of_the_icon() {
        for name in ["speaker", "wifi"] {
            for size in [14, 16, 24, 48] {
                let ink = |n: &str| {
                    let m = mask(n, size).unwrap();
                    ((m.w, m.h, m.left, m.top), m.cov.iter().map(|&c| u32::from(c)).sum::<u32>())
                };
                let [a, b, c] = [ink(&format!("{name}0")), ink(&format!("{name}1")), ink(name)];
                assert!(a.0 == b.0 && b.0 == c.0, "{name} {size}");
                assert!(a.1 * 108 < b.1 * 100 && b.1 * 108 < c.1 * 100, "{name} {size}: {} {} {}", a.1, b.1, c.1);
            }
        }
    }
}
