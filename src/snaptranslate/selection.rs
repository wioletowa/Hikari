// В выделение попадают графемы, которые действительно видны. Ключ строки не меняется,
// если соседний перевод придёт раньше или позже; координаты нужны только для мыши.
use crate::font::{Face, Fonts};
use crate::gfx::R;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(super) struct Point {
    key: (usize, usize),
    pos: usize,
}

#[derive(Default)]
pub(super) struct Selection {
    from: Option<Point>,
    to: Option<Point>,
    pub dragging: bool,
    keys: Option<std::collections::BTreeSet<(usize, usize)>>,
}
impl Selection {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    pub fn freeze(&mut self, rows: &[Row]) {
        self.keys = Some(rows.iter().map(|r| r.key).collect());
    }
    pub fn start(&mut self, point: Option<Point>) {
        self.from = point;
        self.to = point;
        self.dragging = point.is_some();
    }
    pub fn move_to(&mut self, point: Option<Point>) {
        if self.dragging {
            self.to = point.or(self.to);
        }
    }
    pub fn has_range(&self) -> bool {
        self.ordered().is_some()
    }
    fn ordered(&self) -> Option<(Point, Point)> {
        let (a, b) = (self.from?, self.to?);
        (a != b).then_some((a.min(b), a.max(b)))
    }
    pub fn copy(&self, rows: &[Row]) -> Option<String> {
        let (a, b) = self.ordered()?;
        let mut out = String::new();
        let mut previous = None;
        for row in rows {
            if self.keys.as_ref().is_some_and(|k| !k.contains(&row.key)) { continue; }
            if let Some(range) = row.range(a, b) {
                let value = row.text.get(range)?;
                if value.is_empty() {
                    continue;
                }
                if let Some(key) = previous {
                    out.push_str(if key == row.key.0 { "\n" } else { "\n\n" });
                }
                out.push_str(value);
                previous = Some(row.key.0);
            }
        }
        (!out.is_empty()).then_some(out)
    }
    pub fn boxes(&self, rows: &[Row]) -> Vec<R> {
        let Some((a, b)) = self.ordered() else {
            return vec![];
        };
        let mut out: Vec<(usize, R)> = vec![];
        for row in rows {
            if self.keys.as_ref().is_some_and(|k| !k.contains(&row.key)) { continue; }
            let Some(range) = row.range(a, b) else {
                continue;
            };
            // В оригинале пропущенное OCR-слово нельзя подсвечивать как распознанное.
            let mut group = None;
            for c in row
                .cells
                .iter()
                .filter(|c| c.bytes.start >= range.start && c.bytes.end <= range.end)
            {
                let r = c.bounds;
                if group == Some(c.group) {
                    if let Some((_, prev)) = out.last_mut() {
                        let x = prev.x.min(r.x);
                        let y = prev.y.min(r.y);
                        *prev = R::new(
                            x,
                            y,
                            prev.right().max(r.right()) - x,
                            prev.bottom().max(r.bottom()) - y,
                        );
                    }
                } else {
                    out.push((c.group, r));
                    group = Some(c.group);
                }
            }
        }
        out.into_iter().map(|(_, r)| r).collect()
    }
}
pub(super) struct Row {
    key: (usize, usize),
    text: String,
    cells: Vec<Cell>,
}
struct Cell {
    bytes: Range<usize>,
    bounds: R,
    group: usize,
    rtl: bool,
}
impl Row {
    pub fn new(section: usize, line: usize) -> Self {
        Self {
            key: (section, line),
            text: String::new(),
            cells: vec![],
        }
    }
    pub fn shaped(section:usize,line:usize,text:&str,dest:R, boxes:&[(Range<usize>,R,bool)]) -> Self {
        let mut row = Self::new(section,line);
        row.text = text.into();
        for (i,(bytes,r,rtl)) in boxes.iter().filter(|(range,_,_)| range.end<=text.len()).enumerate() {
            row.cells.push(Cell { bytes:bytes.clone(), bounds:R::new(dest.x+r.x,dest.y+r.y,r.w,r.h), group:i, rtl:*rtl });
        }
        row
    }
    pub fn translated(
        section: usize,
        line: usize,
        text: &str,
        dest: R,
        face: Face,
        f: &mut Fonts,
    ) -> Self {
        let mut row = Self::new(section, line);
        let mut x = dest.x;
        for (i, s) in text.grapheme_indices(true) {
            let next = x + f.width(face, s);
            // Скрытый за clip хвост не считается частью выделения.
            if next > dest.right() {
                break;
            }
            row.cells.push(Cell {
                bytes: i..i + s.len(),
                bounds: R::new(x, dest.y, (next - x).max(1), dest.h),
                group: 0, rtl: false,
            });
            row.text.push_str(s);
            x = next;
        }
        row
    }
    pub fn original_word(&mut self, text: &str, bounds: R) {
        if bounds.empty() || text.is_empty() {
            return;
        }
        if !self.text.is_empty() {
            self.text.push(' ');
        }
        let start = self.text.len();
        let rtl = unicode_bidi::BidiInfo::new(text,None).paragraphs.first().is_some_and(|p| p.level.is_rtl());
        self.cells.push(Cell { bytes: start..start + text.len(), bounds, group: start, rtl });
        self.text.push_str(text);
    }
    pub fn empty(&self) -> bool {
        self.cells.is_empty()
    }
    fn range(&self, a: Point, b: Point) -> Option<Range<usize>> {
        if self.key < a.key || self.key > b.key {
            return None;
        }
        let start = if self.key == a.key { a.pos } else { 0 };
        let end = if self.key == b.key {
            b.pos
        } else {
            self.text.len()
        };
        (start < end && end <= self.text.len()).then_some(start..end)
    }
}
/// При нажатии — только по строке текста; после начала протяжки курсор может выйти
/// за её границу. Расстояние сначала вертикальное и только потом горизонтальное.
pub(super) fn hit(rows: &[Row], x: f64, y: f64, loose: bool) -> Option<Point> {
    let delta = |p: f64, a: i32, b: i32| {
        if p < f64::from(a) {
            f64::from(a) - p
        } else if p > f64::from(b) {
            p - f64::from(b)
        } else {
            0.
        }
    };
    let mut candidate: Option<((i32, i32), Point)> = None;
    for row in rows {
        for Cell { bytes, bounds, rtl, .. } in &row.cells {
            let dx = delta(x, bounds.x, bounds.right());
            let dy = delta(y, bounds.y, bounds.bottom());
            if !loose && (dx > 2. || dy > 2.) {
                continue;
            }
            let key = ((dy * 4.).round() as i32, (dx * 4.).round() as i32);
            let pos = if (x >= f64::from(bounds.x) + f64::from(bounds.w) / 2.) != *rtl {
                bytes.end
            } else {
                bytes.start
            };
            if candidate.as_ref().is_none_or(|(old, _)| key < *old) {
                candidate = Some((key, Point { key: row.key, pos }));
            }
        }
    }
    candidate.map(|(_, p)| p)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn late_middle_row_does_not_change_material_already_selected() {
        let row = |i,text| { let mut r = Row::new(i,0); r.original_word(text, R::new(5,20*i as i32,90,16)); r };
        let mut rows = vec![row(0,"first"), row(2,"last")];
        let mut s = Selection::default(); s.start(hit(&rows,6.,5.,false)); s.freeze(&rows);
        s.move_to(hit(&rows,92.,42.,false)); s.dragging=false;
        rows.insert(1,row(1,"late"));
        assert_eq!(s.copy(&rows).as_deref(),Some("first\n\nlast"));
        assert_eq!(s.boxes(&rows).len(),2);
    }
    #[test]
    fn drag_across_lines_in_reverse_preserves_graphemes_and_paragraph_order() {
        let mut row = Row::new(0, 0);
        row.original_word("A", R::new(4, 4, 10, 12));
        row.original_word("e\u{301}🙂", R::new(23, 4, 21, 12));
        let mut next = Row::new(0, 1);
        next.original_word("два слова", R::new(4, 20, 90, 12));
        let mut last = Row::new(2, 0);
        last.original_word("final", R::new(110, 40, 50, 12));
        last.original_word("other", R::new(170, 40, 50, 12));
        let rows = [row, next, last];
        let mut s = Selection::default();
        s.start(hit(&rows, 160., 45., false));
        s.move_to(hit(&rows, 24., 7., true));
        assert_eq!(
            s.copy(&rows).as_deref(),
            Some("e\u{301}🙂\nдва слова\n\nfinal")
        );
        assert_eq!(s.boxes(&rows).len(), 3);
        s.clear();
        assert_eq!(s.copy(&rows), None);
        assert!(hit(&rows, 90., 7., false).is_none());
    }
}
