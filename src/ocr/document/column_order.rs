// Стабильный пустой коридор между двумя потоками текста. Исправляем только ряды,
// уже перемешанные OCR: цельные колонки, заголовки, таблицы и короткие списки не сортируем.
use super::{cjk, letters, median, Row, Token};
use crate::gfx::R;

struct Pair {
    used: usize,
    split_at: usize,
    same_row: bool,
    left_first: bool,
    a: R,
    b: R,
    paragraph: [Line; 2],
}

fn bounds(words: &[Token]) -> Option<R> {
    words.iter().map(|t| t.bbox).reduce(super::union)
}

struct Line {
    lower_start: bool,
    unfinished: bool,
    sentence: bool,
    terminal: bool,
}
fn prose(words: &[Token]) -> Option<Line> {
    let count = words
        .iter()
        .filter(|w| w.conf >= 45.0 && letters(&w.text))
        .count();
    let cjk_chars = words
        .iter()
        .flat_map(|w| w.text.chars())
        .filter(|&c| cjk(c))
        .count();
    if count == 0 {
        return None;
    }
    let first = words
        .iter()
        .min_by_key(|t| t.ordinal)?
        .text
        .chars()
        .find(|c| c.is_alphabetic())?;
    let last = words
        .iter()
        .max_by_key(|t| t.ordinal)?
        .text
        .chars()
        .last()?;
    Some(Line {
        lower_start: !first.is_uppercase(),
        unfinished: !".!?…。！？:;".contains(last),
        sentence: (count >= 3 || cjk_chars >= 6) && ".!?…。！？".contains(last),
        terminal: ".!?…。！？".contains(last),
    })
}

fn pair(rows: &[Row], h: i32) -> Option<Pair> {
    let first = rows.first()?;
    let gap = (h * 2).max(24);
    let mut breaks = first
        .words
        .windows(2)
        .enumerate()
        .filter(|(_, ws)| ws[1].bbox.x - ws[0].bbox.right() >= gap);
    let cut = breaks.next().map(|(i, _)| i + 1);
    if breaks.next().is_some() {
        return None;
    } // многоколоночная таблица — не угадываем
    let (a, b, same_row, idx, first_left) = if let Some(i) = cut {
        let (a, b) = first.words.split_at(i);
        (
            a,
            b,
            true,
            i,
            a.iter().map(|w| w.ordinal).min()? < b.iter().map(|w| w.ordinal).min()?,
        )
    } else {
        let second = rows.get(1)?;
        let p = first.words.as_slice();
        let q = second.words.as_slice();
        if p.first()?.bbox.x <= q.first()?.bbox.x {
            (p, q, false, 0, true)
        } else {
            (q, p, false, 0, false)
        }
    };
    let (aa, bb) = (bounds(a)?, bounds(b)?);
    let overlap = aa.bottom().min(bb.bottom()) - aa.y.max(bb.y);
    if bb.x - aa.right() < gap
        || aa.w.min(bb.w) * 2 < 3 * h
        || aa.h.max(bb.h) > h * 2
        || overlap * 2 < aa.h.min(bb.h)
    {
        return None;
    }
    Some(Pair {
        used: if same_row { 1 } else { 2 },
        split_at: idx,
        same_row,
        left_first: first_left,
        a: aa,
        b: bb,
        paragraph: [prose(a)?, prose(b)?],
    })
}
fn neighboring(old: &Pair, new: &Pair, h: i32) -> bool {
    let dy = new.a.y - old.a.y;
    dy >= h / 2
        && dy <= h * 4
        && (old.a.x - new.a.x).abs() <= h
        && (old.b.x - new.b.x).abs() <= h
        && old.left_first == new.left_first
}
pub(super) fn restore(rows: Vec<Row>) -> Vec<Row> {
    if rows.len() < 3 {
        return rows;
    }
    let h = median(
        rows.iter()
            .flat_map(|r| &r.words)
            .filter(|t| t.conf >= 65. && letters(&t.text))
            .map(|w| w.bbox.h)
            .collect(),
        14,
    )
    .max(4);
    let mut bands = vec![];
    let mut i = 0;
    while i < rows.len() {
        let Some(first) = pair(&rows[i..], h) else {
            i += 1;
            continue;
        };
        let mut j = i + first.used;
        let mut ps = vec![first];
        while let Some(p) = pair(&rows[j..], h) {
            if !neighboring(ps.last().unwrap(), &p, h) {
                break;
            }
            j += p.used;
            ps.push(p);
        }
        let gutter =
            ps.iter().map(|p| p.b.x).min().unwrap() - ps.iter().map(|p| p.a.right()).max().unwrap();
        if ps.len() >= 3
            && gutter >= 2 * h
            && (0..2).all(|s| {
                // В одной колонке либо есть явный перенос внутри фразы,
                // либо несколько полноценных предложений. Одиночные названия / значения
                // в таблице не дают достаточных оснований менять порядок.
                (ps.iter().any(|p| p.paragraph[s].terminal)
                    && ps
                        .windows(2)
                        .any(|p| p[0].paragraph[s].unfinished && p[1].paragraph[s].lower_start))
                    || ps.iter().filter(|p| p.paragraph[s].sentence).count() >= 2
            })
        {
            bands.push((i, ps));
        }
        i = j;
    }
    if bands.is_empty() {
        return rows;
    }
    let mut iter = rows.into_iter();
    let mut pos = 0;
    let mut out = vec![];
    for (start, band) in bands {
        out.extend(iter.by_ref().take(start - pos));
        pos = start;
        let left_first = band[0].left_first;
        let mut left = vec![];
        let mut right = vec![];
        for p in band {
            pos += p.used;
            let mut one = iter.next().unwrap();
            let (a, b) = if p.same_row {
                let b = one.words.split_off(p.split_at);
                let block = one.block;
                (one, Row { words: b, block })
            } else {
                let two = iter.next().unwrap();
                if p.left_first {
                    (one, two)
                } else {
                    (two, one)
                }
            };
            left.push(a);
            right.push(b);
        }
        if left_first {
            out.append(&mut left);
            out.append(&mut right);
        } else {
            out.append(&mut right);
            out.append(&mut left);
        }
    }
    out.extend(iter);
    out
}
