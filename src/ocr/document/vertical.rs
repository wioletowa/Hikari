// Сохраняем вертикальную геометрию, только когда OCR дал достаточно текста
// и есть независимые признаки направления; по одиночному знаку не угадываем.
use super::{cjk, cjk_mark, letters, median, union, Row, Token};
use std::cmp::Reverse;

fn xmid(t: &Token) -> i32 {
    t.bbox.x + t.bbox.w / 2
}
fn kana(c: char) -> bool {
    matches!(c as u32, 0x3041..=0x3096 | 0x30a1..=0x30fa)
}
fn han(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0x20000..=0x2fa1f)
}

fn glyph(t: &Token) -> bool {
    let mut chars = t.text.chars();
    t.conf >= 65.
        && chars
            .next()
            .is_some_and(|c| cjk(c) || "。、！？".contains(c))
        && chars.next().is_none()
}
fn japanese(ws: &[&Token]) -> bool {
    let mut ks = 0;
    let mut hs = 0;
    for w in ws {
        ks += w.text.chars().filter(|&c| kana(c)).count();
        hs += w.text.chars().filter(|&c| han(c)).count();
    }
    ks >= 2 && hs >= 1 && (ks + hs) >= 6 && 2 * (ks + hs) >= ws.len()
}
fn stacked(ws: &[&Token], h: i32) -> bool {
    if ws.len() < 6 || !japanese(ws) {
        return false;
    }
    let anchor = median(ws.iter().map(|w| xmid(w)).collect(), 0);
    if ws.iter().any(|w| {
        let c = w.text.chars().next().unwrap();
        let mark = !cjk(c) && cjk_mark(c);
        !glyph(w)
            || w.bbox.h * 2 > 3 * h
            || w.bbox.w * 2 > 3 * h
            || (!mark && (xmid(w) - anchor).abs() * 5 > 2 * h)
            || (mark && (xmid(w) - anchor).abs() * 4 > 3 * h)
    }) {
        return false;
    }
    // Примерно одинаковый шаг, а не случайные знаки друг под другом или
    // длинный вертикальный столбец отдельных пунктов.
    let step = |a: &Token, b: &Token| b.bbox.y + b.bbox.h / 2 - (a.bbox.y + a.bbox.h / 2);
    let deltas: Vec<_> = ws.windows(2).map(|p| step(p[0], p[1])).collect();
    let pitch = median(deltas.clone(), h);
    pitch * 2 >= h && pitch <= h * 2 && deltas.iter().all(|&d| d * 2 >= pitch && d * 2 <= 3 * pitch)
}

/// Горизонтальные слова, уже прочитанные OCR в повёрнутой строчке, оставляем
/// в порядке TSV. Он устанавливает направление снизу вверх или сверху вниз.
fn rotated(ws: &[&Token]) -> bool {
    if ws.len() < 2
        || ws.iter().any(|w| {
            w.conf < 72.
                || w.bbox.h < w.bbox.w * 2
                || w.text.chars().filter(|c| c.is_alphabetic()).count() < 3
                || super::link(&w.text)
        })
    {
        return false;
    }
    let width = median(ws.iter().map(|w| w.bbox.w).collect(), 0);
    let span = ws.iter().map(|w| w.bbox).reduce(union).unwrap();
    let descending = ws[0].bbox.y > ws[1].bbox.y;
    span.h >= 4 * span.w
        && width >= 4
        && ws
            .iter()
            .all(|w| (xmid(w) - xmid(ws[0])).abs() * 2 <= width)
        && ws.windows(2).all(|p| {
            let (a, b) = if descending {
                (p[1], p[0])
            } else {
                (p[0], p[1])
            };
            let gap = b.bbox.y - a.bbox.bottom();
            gap >= -width / 5 && gap <= width * 2
        })
}

pub(super) fn words(row: &Row) -> Option<(Vec<&Token>, bool)> {
    if row.words.len() < 2 {
        return None;
    }
    if row.words.iter().all(|w| w.bbox.h >= w.bbox.w * 2) {
        let mut order: Vec<_> = row.words.iter().collect();
        order.sort_by_key(|w| w.ordinal);
        if rotated(&order) {
            return Some((order, false));
        }
    }
    if row.words.len() < 6 || !row.words.iter().all(glyph) {
        return None;
    }
    let mut order: Vec<_> = row.words.iter().collect();
    order.sort_by_key(|w| w.bbox.y);
    if stacked(
        &order,
        median(
            order
                .iter()
                .filter(|w| letters(&w.text))
                .map(|w| w.bbox.h)
                .collect(),
            0,
        ),
    ) {
        return Some((order, true));
    }
    None
}

#[derive(Clone, Copy)]
struct Hit {
    row: usize,
    word: usize,
    x: i32,
}
struct Run {
    glyphs: Vec<Hit>,
    x: i32,
    y: i32,
    bottom: i32,
}

/// Если OCR прочёл японские реплики построчно, восстанавливаем каждую
/// физическую колонку по нескольким подходящим друг к другу знакам.
/// Отдельная колонка без второй параллельной — неоднозначна; не меняем её TSV.
pub(super) fn restore(rows: Vec<Row>) -> Vec<Row> {
    let mut hits = vec![];
    let mut heights = vec![];
    for (i, r) in rows.iter().enumerate() {
        for (j, w) in r.words.iter().enumerate() {
            if glyph(w) {
                if letters(&w.text) {
                    heights.push(w.bbox.h);
                }
                hits.push(Hit {
                    row: i,
                    word: j,
                    x: xmid(w),
                });
                if hits.len() > 2048 {
                    return rows;
                }
            }
        }
    }
    if hits.len() < 12 {
        return rows;
    }
    let h = median(heights, 0).max(4);
    let token = |p: Hit| &rows[p.row].words[p.word];
    // Не забираем знаки из строки обычных горизонтальных слов.
    let isolated = |p: &Hit| {
        let t = token(*p);
        let same_row = &rows[p.row].words;
        let paired = |v: &Token| {
            letters(&v.text) && (t.bbox.x - v.bbox.right()).max(v.bbox.x - t.bbox.right()) < h
        };
        !p.word
            .checked_sub(1)
            .and_then(|j| same_row.get(j))
            .is_some_and(paired)
            && !same_row.get(p.word + 1).is_some_and(paired)
    };
    hits.retain(isolated);
    hits.sort_by_key(|p| p.x);
    let mut runs = vec![];
    let mut start = 0;
    while start < hits.len() {
        let end = start + hits[start..].partition_point(|p| p.x - hits[start].x <= h);
        let group = &mut hits[start..end];
        group.sort_by_key(|&p| token(p).bbox.y);
        let chain = |p: &[Hit]| {
            let a = token(p[0]);
            let b = token(p[1]);
            let dy = b.bbox.y - a.bbox.y;
            dy >= h / 4 && dy <= 2 * h
        };
        let mut i = 0;
        while i < group.len() {
            let mut j = i + 1;
            while j < group.len() && chain(&group[j - 1..=j]) {
                j += 1;
            }
            let tokens: Vec<_> = group[i..j].iter().map(|&p| token(p)).collect();
            if stacked(&tokens, h) {
                let b = tokens.iter().map(|t| t.bbox).reduce(union).unwrap();
                runs.push(Run {
                    glyphs: group[i..j].to_vec(),
                    x: b.x + b.w / 2,
                    y: b.y,
                    bottom: b.bottom(),
                });
            }
            i = j;
        }
        start = end;
    }
    let same_band = |a: &Run, b: &Run| {
        (a.x - b.x).abs() >= 2 * h
            && a.bottom.min(b.bottom) - a.y.max(b.y) >= 4 * h
            && (a.y - b.y).abs() <= 2 * h
    };
    let mut bands: Vec<Vec<Run>> = vec![];
    runs.sort_by_key(|r| (r.y, Reverse(r.x)));
    for run in runs {
        if let Some(b) = bands
            .iter_mut()
            .find(|b| b.iter().all(|r| same_band(r, &run)))
        {
            b.push(run);
        } else {
            bands.push(vec![run]);
        }
    }
    // Числа или слова, соседствующие с колонками в тех же рядах, часто означают
    // таблицу. Не переставляем такие записи и не переносим числа в другие строки.
    let mixed = |band: &[Run]| {
        band.iter().flat_map(|r| &r.glyphs).any(|p| {
            rows[p.row].words.iter().any(|w| {
                w.conf >= 65.
                    && (w.text.chars().any(|c| c.is_numeric())
                        || w.text.chars().filter(|c| c.is_alphabetic()).count() >= 2)
            })
        })
    };
    let bands: Vec<_> = bands
        .into_iter()
        .filter(|b| b.len() >= 2 && !mixed(b))
        .collect();
    if bands.is_empty() {
        return rows;
    }
    let mut insert: Vec<Vec<Row>> = (0..rows.len()).map(|_| vec![]).collect();
    let mut consumed: Vec<_> = rows.iter().map(|r| vec![false; r.words.len()]).collect();
    for mut band in bands {
        let first = band
            .iter()
            .flat_map(|r| &r.glyphs)
            .map(|p| p.row)
            .min()
            .unwrap();
        band.sort_by_key(|r| Reverse(r.x));
        for col in band {
            let mut words = vec![];
            for (i, p) in col.glyphs.into_iter().enumerate() {
                let mut t = token(p).clone();
                t.ordinal = i;
                words.push(t);
                consumed[p.row][p.word] = true;
            }
            insert[first].push(Row {
                words,
                block: rows[first].block,
            });
        }
    }
    let mut out = vec![];
    for ((mut row, mut add), take) in rows.into_iter().zip(insert).zip(consumed) {
        out.append(&mut add);
        row.words = row
            .words
            .into_iter()
            .zip(take)
            .filter_map(|(w, t)| (!t).then_some(w))
            .collect();
        if !row.words.is_empty() {
            out.push(row);
        }
    }
    out
}
