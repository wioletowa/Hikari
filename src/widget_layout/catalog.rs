use super::{Grid, Span};
use crate::config::Widget;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpanSpec {
    pub allowed: Vec<Span>,
    pub default: Span,
    min_size: (i32, i32),
    square_min: Option<i32>,
    one_cell_min: Option<(i32, i32)>,
}
impl SpanSpec {
    fn new(default: (u8, u8), list: &[(u8, u8)], min_size: (i32, i32)) -> Self {
        Self {
            allowed: list.iter().map(|&(w, h)| Span::new(w, h)).collect(),
            default: Span::new(default.0, default.1),
            min_size,
            square_min: None,
            one_cell_min: None,
        }
    }

    fn with_square_min(mut self, side: i32) -> Self {
        self.square_min = Some(side);
        self
    }

    fn with_one_cell_min(mut self, width: i32, height: i32) -> Self {
        self.one_cell_min = Some((width, height));
        self
    }

    /// Метаданные плагина необязательны: битые размеры не отключают сам плагин.
    pub fn plugin(allowed: &[[u8; 2]], default: Option<[u8; 2]>) -> Self {
        // Рамка, заголовок, основная строка и индикатор. Длинные списки
        // уже ограничивает область рисования плагина.
        let fallback = Self::new((2, 1), &[(2, 1), (3, 1), (2, 2), (3, 2)], (72, 84));
        let mut spans = Vec::new();
        for &[w, h] in allowed.iter().take(32) {
            let span = Span::new(w, h);
            if (1..=4).contains(&w) && (1..=3).contains(&h) && !spans.contains(&span) {
                spans.push(span);
            }
        }
        if spans.is_empty() {
            return fallback;
        }
        let default = default
            .map(|[w, h]| Span::new(w, h))
            .filter(|s| spans.contains(s))
            .unwrap_or(spans[0]);
        Self {
            allowed: spans,
            default,
            ..fallback
        }
    }

    /// Можно ли рисовать полное содержимое в данной рамке, включая режим Shift.
    pub fn content_fits(&self, width: i32, height: i32) -> bool {
        let (min_w, min_h) = if width == height {
            self.square_min.map_or(self.min_size, |s| (s, s))
        } else {
            self.min_size
        };
        width >= min_w && height >= min_h
    }

    fn fit_size(&self, grid: &Grid, span: Span) -> Option<(i32, i32)> {
        let (w, h) = grid.size(span)?;
        let fits = self.one_cell_min
            .filter(|_| span == Span::new(1, 1))
            .map_or_else(|| self.content_fits(w, h), |(mw, mh)| w >= mw && h >= mh);
        fits.then_some((w, h))
    }

    /// Форма из каталога, в которую влезает содержимое на данном выходе.
    pub fn fits(&self, grid: &Grid, span: Span) -> bool {
        self.allowed.contains(&span) && self.fit_size(grid, span).is_some()
    }

    /// Форма ближе всего к видимой рамке; при равенстве — порядок каталога.
    pub fn closest(&self, grid: &Grid, width: i32, height: i32) -> Option<Span> {
        self.closest_where(grid, width, height, |_| true)
    }

    /// Старые размеры в пикселях обозначали обычный виджет, не компактный новый режим.
    pub(crate) fn closest_legacy(&self, grid: &Grid, width: i32, height: i32) -> Option<Span> {
        self.closest_where(grid, width, height, |s| {
            self.one_cell_min.is_none() || s != Span::new(1, 1)
        })
    }

    fn closest_where(
        &self, grid: &Grid, width: i32, height: i32, allowed: impl Fn(Span) -> bool,
    ) -> Option<Span> {
        self.allowed
            .iter()
            .copied()
            .filter(|&s| allowed(s))
            .filter_map(|s| {
                let (w, h) = self.fit_size(grid, s)?;
                let dist = (i128::from(w) - i128::from(width)).pow(2)
                    + (i128::from(h) - i128::from(height)).pow(2);
                Some((dist, s))
            })
            .min_by_key(|(d, _)| *d)
            .map(|(_, s)| s)
    }
}

/// Единственная таблица размеров в клетках, общая для первой раскладки, кнопок и ручек.
pub fn catalog(widget: &Widget) -> SpanSpec {
    use SpanSpec as S;
    match (widget.kind.as_str(), widget.style.as_str()) {
        ("tileclock", _) => match (widget.tile_clock.vertical, widget.tile_clock.show_seconds) {
            (false, false) => S::new((2, 1), &[(2, 1), (4, 2), (6, 3)], (100, 48)),
            (false, true) => S::new((3, 1), &[(3, 1), (6, 2)], (144, 48)),
            (true, false) => S::new((1, 2), &[(1, 2), (2, 4), (3, 6)], (48, 100)),
            (true, true) => S::new((1, 3), &[(1, 3), (2, 6)], (48, 144)),
        },
        ("btbattery", _) => S::new((1, 1), &[(1, 1)], (36, 32)),
        ("clock", "stack") => S::new((1, 2), &[(1, 2), (2, 2), (2, 3)], (72, 92)),
        ("clock", "arc" | "analog" | "wave") => S::new((1, 1), &[(1, 1), (2, 2), (3, 3)], (76, 76)),
        ("clock", "day" | "tonal") => S::new((3, 2), &[(2, 2), (3, 2), (4, 2)], (138, 120)),
        // Терминал сохраняет все прежние размеры Matrix, в том числе старые 2×1.
        ("clock", "matrix" | "terminal") => S::new((2, 1), &[(2, 1), (3, 1), (3, 2), (4, 2)], (124, 76)),
        ("clock" | "wallclock", "monoblock" | "standby") =>
            S::new((3, 1), &[(3, 1), (4, 2)], (135, 62)),
        ("clock" | "wallclock", "expressive") =>
            S::new((2, 3), &[(2, 2), (2, 3)], (100, 110)),
        ("clock", _) => S::new((2, 1), &[(2, 1), (3, 1), (3, 2)], (96, 82)),
        ("wallclock", "stack") => S::new((2, 3), &[(2, 2), (2, 3), (3, 3)], (72, 92)),
        ("wallclock", "arc" | "analog" | "wave") => S::new((2, 2), &[(2, 2), (3, 3)], (76, 76)),
        ("wallclock", "matrix" | "terminal") =>
            S::new((3, 2), &[(2, 2), (3, 1), (3, 2), (4, 2), (5, 2)], (124, 76)),
        ("wallclock", style) => S::new(
            (3, 2),
            &[(2, 2), (3, 2), (4, 2), (5, 2)],
            match style {
                "day" | "tonal" => (138, 120),
                _ => (96, 82),
            },
        ),
        ("graph", _) => S::new((2, 1), &[(2, 1), (3, 1), (3, 2), (4, 2)], (100, 56)),
        ("net", _) => S::new((2, 1), &[(2, 1), (3, 1), (3, 2)], (100, 56)),
        ("photo", _) => S::new((2,2), &[(1,1),(2,2),(3,2),(2,3),(3,3)], (48,48)),
        (crate::screen_time_ui::KIND, _) => S::new((1, 1), &[(1, 1), (2, 1), (2, 2)], (68, 50)),
        ("media", _) if widget.look == "cover" => {
            S::new((2, 1), &[(2, 1), (3, 1), (4, 2), (6, 3)], (108, 48))
        }
        ("media", _) if widget.look == "dot" => S::new((1, 1), &[(1, 1), (2, 2)], (48, 48)),
        ("media", _) if widget.look == "card" => {
            S::new((3, 2), &[(3, 1), (3, 2), (4, 2)], (156, 82))
        }
        ("media", _) => S::new(
            if widget.size == "sq" { (2, 2) } else { (2, 1) },
            &[(2, 1), (3, 1), (3, 2), (2, 2), (3, 3)],
            (156, 82),
        )
        .with_square_min(148),
        // Одна клетка — плитка дня; покрупнее — прежний месячный вид.
        ("cal", _) => S::new((2, 2), &[(1, 1), (2, 2), (3, 2), (3, 3)], (152, 168))
            .with_one_cell_min(60, 60),
        ("timer", _) => S::new((2, 2), &[(1, 1), (2, 2), (3, 3)], (80, 64)),
        ("notes", _) => S::new((3, 2), &[(2, 2), (3, 2), (3, 3), (4, 3)], (125, 110)),
        ("plugin", _) => S::plugin(&[], None),
        _ => S::new((1, 1), &[(1, 1)], (1, 1)),
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::R;
    use crate::widget_layout::Preset;

    #[test]
    fn approved_faces_fit_dense_720p_and_matrix_keeps_all_old_spans() {
        let g = Grid::new(Preset::Dense, (1280,720), R::new(0,32,1280,648)).unwrap();
        for kind in ["clock", "wallclock"] {
            let mut w = Widget::new(1, kind);
            for style in ["matrix", "monoblock", "standby", "expressive"] {
                w.style = style.into();
                let spec = catalog(&w);
                assert!(spec.fits(&g, spec.default), "{kind}/{style}");
            }
            for alias in ["matrix", "terminal"] {
                w.style = alias.into();
                let old: &[(u8,u8)] = if kind == "wallclock" {
                    &[(2,2),(3,2),(4,2),(5,2)]
                } else {
                    &[(2,1),(3,1),(3,2)]
                };
                for &(x,y) in old {
                    assert!(catalog(&w).fits(&g, Span::new(x,y)), "{kind}/{alias}/{x}×{y}");
                }
            }
        }
    }

    #[test]
    fn new_shapes_use_actual_720p_compact_cell() {
        let grid = Grid::new(Preset::Dense, (1280,720), R::new(0,32,1280,648)).unwrap();
        let clock = &mut Widget::new(1, "tileclock");
        for (vertical, seconds, expected) in [(false,false,(2,1)),(true,false,(1,2)),(false,true,(3,1)),(true,true,(1,3))] {
            clock.tile_clock.vertical = vertical;
            clock.tile_clock.show_seconds = seconds;
            let spans = catalog(clock);
            let default = Span::new(expected.0, expected.1);
            assert_eq!(spans.default, default);
            assert!(spans.fits(&grid, default));
            assert!(spans.allowed.iter().all(|s| u16::from(s.w) * u16::from(default.h) == u16::from(s.h) * u16::from(default.w)));
        }
        let mut media = Widget::new(2, "media");
        for (look, span, options) in [("dot", (1,1), 2),("cover", (2,1), 4),("eq",(2,1),5),("card",(3,2),3)] {
            media.look = look.into();
            let spans = catalog(&media);
            assert_eq!(spans.default, Span::new(span.0, span.1));
            assert!(spans.fits(&grid, spans.default));
            assert_eq!(spans.allowed.len(), options);
        }
    }

    #[test]
    fn calendar_one_cell_fits_720p_without_lowering_month_minimum() {
        let grid = Grid::new(Preset::Dense, (1280, 720), R::new(0, 32, 1280, 648)).unwrap();
        let spec = catalog(&Widget::new(1, "cal"));
        let one = Span::new(1, 1);
        let full = Span::new(2, 2);
        let (w, h) = grid.size(one).unwrap();
        assert_eq!(spec.default, full);
        assert!(spec.fits(&grid, one) && spec.fits(&grid, full));
        assert_eq!(spec.closest(&grid, w, h), Some(one));
        assert_eq!(spec.closest_legacy(&grid, w, h), Some(full));
        assert!(!spec.content_fits(w, h));
        assert!(spec.content_fits(152, 168));
    }

    #[test]
    fn bluetooth_offers_only_one_cell_in_grid() {
        let w = Widget::new(1, "btbattery");
        let s = catalog(&w);
        let grid = Grid::new(Preset::Dense, (1280,720), R::new(0,32,1280,648)).unwrap();
        assert_eq!(s.allowed, vec![Span::new(1,1)]);
        assert!(s.fits(&grid, Span::new(1,1)));
        assert!(!s.fits(&grid, Span::new(2,1)));
    }
}
