// Уверенное слово иногда получает рамку от соседнего слова (особенно в
// связной арабской строке и японском тексте). Соседи и порядок TSV дают
// верхнюю границу такой рамки без изменений распознанных букв.
use super::{cjk, letters, median, Token};

pub(super) fn arabic(t: &Token) -> bool {
    t.text.chars().any(|c| matches!(c as u32,0x0600..=0x06ff|0x0750..=0x077f|0x08a0..=0x08ff|0xfb50..=0xfdff|0xfe70..=0xfefc)&&c.is_alphabetic())
}
fn east(t: &Token) -> bool {
    t.text.chars().any(cjk)
}
fn strong(t: &Token, f: fn(&Token) -> bool) -> bool {
    t.conf >= 80. && f(t)
}

pub(super) fn repair(words: &mut [Token]) {
    if words.len() < 4 {
        return;
    }
    let n = words
        .iter()
        .filter(|w| letters(&w.text) && w.conf >= 65.)
        .count();
    let ar = words.iter().filter(|w| strong(w, arabic)).count();
    let ja = words.iter().filter(|w| strong(w, east)).count();
    let script: fn(&Token) -> bool = if ar >= 4 && ar * 4 >= n * 3 {
        arabic
    } else if ja >= 4 && ja * 4 >= n * 3 {
        east
    } else {
        return;
    };
    let mut ids: Vec<_> = (0..words.len()).collect();
    ids.sort_by_key(|&i| words[i].ordinal);
    let lh = median(
        words
            .iter()
            .filter(|w| strong(w, script))
            .map(|w| w.bbox.h)
            .collect(),
        0,
    )
    .max(4);
    for ids in ids.windows(3) {
        let [before, i, after] = [ids[0], ids[1], ids[2]];
        let (lo, hi) = if ar >= 4 && ar * 4 >= n * 3 {
            (after, before)
        } else {
            (before, after)
        };
        let (a, t, b) = (&words[lo], &words[i], &words[hi]);
        if ![a, t, b].into_iter().all(|w| strong(w, script)) || a.bbox.right() > b.bbox.x {
            continue;
        }
        let start = t.bbox.x.max(a.bbox.right());
        let end = t.bbox.right().min(b.bbox.x);
        let width = end - start;
        if width * 4 >= lh
            && width * 3 <= t.bbox.w * 2
            && width <= lh * t.text.chars().count() as i32 * 2
            && t.bbox.w - width >= lh
            && a.bbox.y < t.bbox.bottom()
            && b.bbox.y < t.bbox.bottom()
            && a.bbox.bottom() > t.bbox.y
            && b.bbox.bottom() > t.bbox.y
        {
            words[i].bbox.x = start;
            words[i].bbox.w = width;
        }
    }
}

pub(super) fn ordered_arabic(words: &[Token]) -> bool {
    let count = words.iter().filter(|w| arabic(w) && w.conf >= 65.).count();
    count >= 2 && count * 2 >= words.len()
}
