use super::{FreeSize, Position, Preset, Span};
use crate::gfx::R;

// Произвольный размер обходит каталог, но между ручками остаётся полоса
// для перетаскивания, а вычеты под рамку/контролы не обнуляют поверхность.
pub const MIN_FREE_W: i32 = 36;
pub const MIN_FREE_H: i32 = 32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub bounds: R,
    pub origin: (i32, i32),
    pub cell: i32,
    pub gap: i32,
    pub cols: u8,
    pub rows: u8,
}
#[derive(Clone, Debug, Default)]
pub struct Proposal {
    pub target: Option<(Position, R)>,
    /// куда просили и с кем там столкнулись: для проверок
    #[cfg_attr(not(test), allow(dead_code))]
    pub requested: Option<R>,
    #[cfg_attr(not(test), allow(dead_code))]
    pub intersections: Vec<R>,
}

fn overlap(a: R, b: R) -> Option<R> {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let r = (i64::from(a.x) + i64::from(a.w)).min(i64::from(b.x) + i64::from(b.w));
    let bot = (i64::from(a.y) + i64::from(a.h)).min(i64::from(b.y) + i64::from(b.h));
    (r > i64::from(x) && bot > i64::from(y))
        .then(|| R::new(x, y, (r - i64::from(x)) as i32, (bot - i64::from(y)) as i32))
}
fn scale_to(v: i32, before: i32, after: i32) -> i32 {
    if before <= 0 || after <= 0 {
        return 0;
    }
    ((i64::from(v.clamp(0, before)) * i64::from(after) + i64::from(before) / 2) / i64::from(before))
        as i32
}
impl Grid {
    /// Входные размеры в логических координатах данного выхода. Панель/док уже
    /// вычтены из work, временное всплытие — нет. Пока нет настоящей геометрии, сетки нет.
    pub fn new(preset: Preset, output_size: (i32, i32), work: R) -> Option<Self> {
        let (ow, oh) = output_size;
        if ow <= 0 || oh <= 0 {
            return None;
        }
        let work = overlap(R::new(0, 0, ow, oh), work)?;
        let (long, short) = (ow.max(oh), ow.min(oh));
        let scale = (f64::from(long) / 1920.).min(f64::from(short) / 1080.);
        let m = |base: i32| (f64::from(base) * scale).round().clamp(1., 1024.) as i32;
        let (mx, my) = (
            m(52).min(work.w.saturating_sub(1) / 2),
            m(32).min(work.h.saturating_sub(1) / 2),
        );
        let bounds = R::new(work.x + mx, work.y + my, work.w - 2 * mx, work.h - 2 * my);
        let gap = m(12);
        let (mut cols, mut rows) = preset.dims();
        if ow < oh {
            std::mem::swap(&mut cols, &mut rows);
        }
        let axis = |length: i32, n: u8| (length - (i32::from(n) - 1) * gap) / i32::from(n);
        // Только на очень узких областях жертвуем колонками/рядами. Нулевые
        // клетки и мнимое место для виджета больше рабочей области не создаём.
        while cols > 1 && axis(bounds.w, cols) < 56 {
            cols -= 1;
        }
        while rows > 1 && axis(bounds.h, rows) < 56 {
            rows -= 1;
        }
        let cell = axis(bounds.w, cols).min(axis(bounds.h, rows));
        if cell < 24 {
            return None;
        }
        let full = |n: u8| i32::from(n) * cell + (i32::from(n) - 1) * gap;
        let origin = (
            bounds.x + (bounds.w - full(cols)) / 2,
            bounds.y + (bounds.h - full(rows)) / 2,
        );
        Some(Self {
            bounds,
            origin,
            cell,
            gap,
            cols,
            rows,
        })
    }
    pub fn size(&self, span: Span) -> Option<(i32, i32)> {
        if span.w == 0 || span.h == 0 || span.w > self.cols || span.h > self.rows {
            return None;
        }
        let len = |n: u8| i32::from(n) * self.cell + (i32::from(n) - 1) * self.gap;
        Some((len(span.w), len(span.h)))
    }
    pub fn rect(&self, col: u8, row: u8, span: Span) -> Option<R> {
        let (w, h) = self.size(span)?;
        if col > self.cols - span.w || row > self.rows - span.h {
            return None;
        }
        let p = self.cell + self.gap;
        Some(R::new(
            self.origin.0 + i32::from(col) * p,
            self.origin.1 + i32::from(row) * p,
            w,
            h,
        ))
    }
    /// сторона мини-виджета: четыре встают в клетку с тем же зазором, что между клетками
    pub fn half(&self) -> i32 {
        (self.cell - self.gap) / 2
    }

    pub fn quarter(&self, cell: R, q: u8) -> R {
        let s = self.half();
        let far = cell.w - s;
        R::new(cell.x + if q & 1 == 1 { far } else { 0 }, cell.y + if q & 2 == 2 { far } else { 0 }, s, s)
    }

    pub fn quarter_of(&self, col: u8, row: u8, r: R) -> Option<u8> {
        let cell = self.rect(col, row, Span::new(1, 1))?;
        (0..4).find(|&q| self.quarter(cell, q) == r)
    }

    /// Ближайшая свободная четверть клетки
    pub fn propose_mini(&self, x: i32, y: i32, occupied: &[R]) -> Proposal {
        let mut all = vec![];
        for row in 0..self.rows {
            for col in 0..self.cols {
                let cell = self.rect(col, row, Span::new(1, 1)).unwrap();
                for q in 0..4 {
                    let r = self.quarter(cell, q);
                    let d = (i64::from(r.x) - i64::from(x)).pow(2) + (i64::from(r.y) - i64::from(y)).pow(2);
                    all.push((d, self.grid_position(col, row), r));
                }
            }
        }
        all.sort_by_key(|a| a.0);
        let free = |r: &R| !occupied.iter().any(|&b| overlap(*r, b).is_some());
        Proposal {
            target: all.iter().find(|a| free(&a.2)).map(|a| (a.1, a.2)),
            requested: all.first().map(|a| a.2),
            intersections: vec![],
        }
    }

    fn grid_position(&self, col: u8, row: u8) -> Position {
        Position::Grid {
            col,
            row,
            cols: self.cols,
            rows: self.rows,
        }
    }
    fn nearest_cell(&self, x: i32, y: i32, s: Span) -> (u8, u8) {
        let axis = |a, origin, limit: u8| {
            let step = i64::from(self.cell + self.gap);
            ((i64::from(a) - i64::from(origin) + (step - 1) / 2).div_euclid(step))
                .clamp(0, i64::from(limit)) as u8
        };
        (
            axis(x, self.origin.0, self.cols - s.w),
            axis(y, self.origin.1, self.rows - s.h),
        )
    }
    /// Предпочтительная рамка при другом разрешении, до разбора столкновений.
    pub fn project(&self, position: Position, span: Span) -> Option<R> {
        match position {
            Position::Grid {
                col,
                row,
                cols,
                rows,
            } => {
                self.size(span)?;
                let c = scale_to(
                    col.into(),
                    cols.saturating_sub(span.w).into(),
                    (self.cols - span.w).into(),
                ) as u8;
                let r = scale_to(
                    row.into(),
                    rows.saturating_sub(span.h).into(),
                    (self.rows - span.h).into(),
                ) as u8;
                self.rect(c, r, span)
            }
            Position::Free {
                x,
                y,
                ref_w,
                ref_h,
                size,
            } => {
                let (w, h) = if let Some(size) = size {
                    self.free_size(
                        scale_to(size.w, size.ref_w, self.bounds.w),
                        scale_to(size.h, size.ref_h, self.bounds.h),
                    )?
                } else {
                    self.size(span)?
                };
                Some(R::new(
                    self.bounds.x + scale_to(x, ref_w, self.bounds.w - w),
                    self.bounds.y + scale_to(y, ref_h, self.bounds.h - h),
                    w,
                    h,
                ))
            }
            Position::AutoObject => None,
        }
    }
    fn free_size(&self, w: i32, h: i32) -> Option<(i32, i32)> {
        if self.bounds.w < MIN_FREE_W || self.bounds.h < MIN_FREE_H {
            return None;
        }
        Some((
            w.clamp(MIN_FREE_W, self.bounds.w),
            h.clamp(MIN_FREE_H, self.bounds.h),
        ))
    }

    fn free_rect(&self, rect: R, size: Option<FreeSize>) -> (Position, R) {
        let x = rect.x.clamp(self.bounds.x, self.bounds.right() - rect.w);
        let y = rect.y.clamp(self.bounds.y, self.bounds.bottom() - rect.h);
        (
            Position::Free {
                x: x - self.bounds.x,
                y: y - self.bounds.y,
                ref_w: self.bounds.w - rect.w,
                ref_h: self.bounds.h - rect.h,
                size,
            },
            R::new(x, y, rect.w, rect.h),
        )
    }

    /// Shift: размеры и позиция произвольны внутри безопасных границ.
    /// Пересечения показываем в предпросмотре, но они не отменяют размещение.
    pub fn propose_free_rect(&self, rect: R, occupied: &[R]) -> Proposal {
        let Some((w, h)) = self.free_size(rect.w, rect.h) else {
            return Proposal::default();
        };
        let size = FreeSize {
            w,
            h,
            ref_w: self.bounds.w,
            ref_h: self.bounds.h,
        };
        let (position, frame) = self.free_rect(R::new(rect.x, rect.y, w, h), Some(size));
        Proposal {
            target: Some((position, frame)),
            requested: Some(frame),
            intersections: occupied.iter().filter_map(|&r| overlap(frame, r)).collect(),
        }
    }

    /// Ближайшая РЕАЛЬНО свободная позиция. Прямоугольники передаёт вызывающий
    /// без самого движимого виджета. Пересечение границ без площади — не конфликт.
    pub fn propose(&self, span: Span, x: i32, y: i32, free: bool, occupied: &[R]) -> Proposal {
        let Some((w, h)) = self.size(span) else {
            return Proposal::default();
        };
        let (col, row) = self.nearest_cell(x, y, span);
        let (pos, req) = if free {
            self.free_rect(R::new(x, y, w, h), None)
        } else {
            (
                self.grid_position(col, row),
                self.rect(col, row, span).unwrap(),
            )
        };
        let intersections: Vec<R> = occupied.iter().filter_map(|&b| overlap(req, b)).collect();
        let target = if free || intersections.is_empty() {
            Some((pos, req))
        } else {
            let mut best = None;
            for rr in 0..=self.rows - span.h {
                for cc in 0..=self.cols - span.w {
                    let b = self.rect(cc, rr, span).unwrap();
                    // Равенство расстояний: сперва верхний ряд, затем левая колонка.
                    let d = (i128::from(b.x) - i128::from(x)).pow(2)
                        + (i128::from(b.y) - i128::from(y)).pow(2);
                    if best.is_none_or(|(prev, _, _)| d < prev)
                        && !occupied.iter().any(|&v| overlap(b, v).is_some())
                    {
                        best = Some((d, self.grid_position(cc, rr), b));
                    }
                }
            }
            best.map(|(_, p, r)| (p, r))
        };
        Proposal {
            target,
            requested: Some(req),
            intersections,
        }
    }
}
