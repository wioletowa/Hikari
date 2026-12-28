//! Плиточные часы: квадрат часов, круг минут и необязательный ромб секунд.
use crate::gfx::{Canvas, C, R};
use crate::theme::{self, Theme};
use crate::ui::Ui;
use serde::{ser::SerializeStruct, Deserialize, Serialize};

pub(crate) const AUTO: &str = "auto";
const PALETTE_VERSION: u32 = 1;
const LEGACY_COLORS: [u32; 3] = [0x202022, 0xe3161b, 0xd9d8d1];

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(from = "SavedTileClock")]
pub struct TileClock {
    pub vertical: bool,
    pub show_seconds: bool,
    pub hour_color: String,
    pub minute_color: String,
    pub second_color: String,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SavedTileClock {
    palette_version: u32,
    vertical: bool,
    show_seconds: bool,
    hour_color: String,
    minute_color: String,
    second_color: String,
}

impl From<SavedTileClock> for TileClock {
    fn from(saved: SavedTileClock) -> Self {
        // Раньше дефолтные hex записывались в том числе при смене ориентации
        // или секунд. Другие цвета переносим как пользовательские.
        let legacy = saved.palette_version < PALETTE_VERSION;
        let color = |s: &str, old| match theme::parse_hex(s) {
            Some(rgb) if !legacy || rgb != old => C::hex(rgb).hex_str(),
            _ => AUTO.into(),
        };
        Self {
            vertical: saved.vertical,
            show_seconds: saved.show_seconds,
            hour_color: color(&saved.hour_color, LEGACY_COLORS[0]),
            minute_color: color(&saved.minute_color, LEGACY_COLORS[1]),
            second_color: color(&saved.second_color, LEGACY_COLORS[2]),
        }
    }
}

impl Serialize for TileClock {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut s = serializer.serialize_struct("TileClock", 6)?;
        // Явный цвет новой версии может намеренно совпадать со старым дефолтом.
        s.serialize_field("paletteVersion", &PALETTE_VERSION)?;
        s.serialize_field("vertical", &self.vertical)?;
        s.serialize_field("showSeconds", &self.show_seconds)?;
        s.serialize_field("hourColor", &self.hour_color)?;
        s.serialize_field("minuteColor", &self.minute_color)?;
        s.serialize_field("secondColor", &self.second_color)?;
        s.end()
    }
}

impl Default for TileClock {
    fn default() -> Self {
        Self {
            vertical: false,
            show_seconds: false,
            hour_color: AUTO.into(),
            minute_color: AUTO.into(),
            second_color: AUTO.into(),
        }
    }
}

impl TileClock {
    pub fn sanitize(&mut self) {
        for value in [
            &mut self.hour_color,
            &mut self.minute_color,
            &mut self.second_color,
        ] {
            *value =
                theme::parse_hex(value).map_or_else(|| AUTO.into(), |rgb| C::hex(rgb).hex_str());
        }
    }

    pub(crate) fn colors(&self, theme: &Theme) -> [C; 3] {
        let automatic = automatic_colors(theme);
        let custom = [&self.hour_color, &self.minute_color, &self.second_color];
        std::array::from_fn(|i| {
            theme::parse_hex(custom[i])
                .map(C::hex)
                .unwrap_or(automatic[i])
        })
    }
}

fn color_distance(a: C, b: C) -> f32 {
    let (r, g, blue) = a.rgbf();
    let (rr, gg, bb) = b.rgbf();
    (r - rr).abs().max((g - gg).abs()).max((blue - bb).abs())
}

fn automatic_colors(t: &Theme) -> [C; 3] {
    // Графит светлой темы берём с тёмной стороны той же палитры.
    let neutral = if t.light { t.bg } else { t.text_hi };
    let hour = if t.light {
        t.surface_hi.lerp(t.text, 0.90)
    } else {
        t.surface_hi
    };
    let minute = if color_distance(hour, t.red) < 0.24 {
        t.red.lerp(neutral, 0.48)
    } else {
        t.red
    };
    let separation = |c| color_distance(c, hour).min(color_distance(c, minute));
    let choices = [
        t.accent2,
        t.ember,
        t.accent2.lerp(neutral, 0.57),
        t.accent2.lerp(hour, 0.52),
        hour.lerp(neutral, 0.50),
        neutral,
    ];
    // Второй акцент иногда совпадает с первым (например, из обоев).
    let second = choices
        .into_iter()
        .find(|&c| separation(c) >= 0.23)
        .or_else(|| {
            choices
                .into_iter()
                .max_by(|&a, &b| separation(a).total_cmp(&separation(b)))
        })
        .unwrap_or(t.accent2);
    [hour, minute, second].map(|c| c.alpha(1.0))
}

/// Матрица 4×7. У «1» есть диагональный заход, у «7» — длинная сходящаяся ножка.
const DIGITS: [[u8; 7]; 10] = [
    [0b0110, 0b1001, 0b1001, 0b1001, 0b1001, 0b1001, 0b0110],
    [0b0010, 0b0110, 0b1010, 0b0010, 0b0010, 0b0010, 0b0111],
    [0b0110, 0b1001, 0b0001, 0b0010, 0b0100, 0b1000, 0b1111],
    [0b1110, 0b0001, 0b0001, 0b0110, 0b0001, 0b0001, 0b1110],
    [0b0010, 0b0110, 0b1010, 0b1010, 0b1111, 0b0010, 0b0010],
    [0b1111, 0b1000, 0b1000, 0b1110, 0b0001, 0b0001, 0b1110],
    [0b0110, 0b1000, 0b1000, 0b1110, 0b1001, 0b1001, 0b0110],
    [0b1111, 0b0001, 0b0010, 0b0010, 0b0100, 0b0100, 0b1000],
    [0b0110, 0b1001, 0b1001, 0b0110, 0b1001, 0b1001, 0b0110],
    [0b0110, 0b1001, 0b1001, 0b0111, 0b0001, 0b0001, 0b0110],
];

#[derive(Clone, Copy)]
enum Plate {
    Square,
    Circle,
    Diamond,
}

impl Plate {
    fn half_width(self, radius: f32, y: f32) -> f32 {
        // Рисуем строками: размываем лишь узкие края, не всю площадь.
        let circle = |r: f32, y: f32| (r * r - y * y).max(0.0).sqrt();
        let y = y.abs();
        if y >= radius {
            return 0.0;
        }
        match self {
            Self::Square => {
                let corner = radius * 0.39;
                let flat = radius - corner;
                flat + circle(corner, (y - flat).max(0.0))
            }
            Self::Circle => circle(radius, y),
            Self::Diamond => {
                // Ромб со скруглениями: прямые стороны между четырьмя дугами.
                let corner = radius * 0.16;
                let flat = radius - corner;
                let arc = corner * std::f32::consts::FRAC_1_SQRT_2;
                if y < arc {
                    flat + circle(corner, y)
                } else if y > flat + arc {
                    circle(corner, y - flat)
                } else {
                    flat + corner * std::f32::consts::SQRT_2 - y
                }
            }
        }
    }
}

fn frames(rect: R, vertical: bool, count: i32) -> Option<[R; 3]> {
    if rect.empty() {
        return None;
    }
    let short = rect.w.min(rect.h);
    let pad = (short / 40).min(8);
    let r = rect.inset(pad);
    let (main, cross) = if vertical { (r.h, r.w) } else { (r.w, r.h) };
    let max_side = (main / count).min(cross);
    let gap = max_side / 28;
    let side = ((main - gap * (count - 1)) / count).min(cross);
    if side <= 0 {
        return None;
    }
    let used = side * count + gap * (count - 1);
    let start = (main - used) / 2;
    let center = (cross - side) / 2;
    let frame = |i| {
        let offset = start + i * (side + gap);
        if vertical {
            R::new(r.x + center, r.y + offset, side, side)
        } else {
            R::new(r.x + offset, r.y + center, side, side)
        }
    };
    Some([
        frame(0),
        frame(1),
        if count == 3 {
            frame(2)
        } else {
            R::new(0, 0, 0, 0)
        },
    ])
}

fn paint(cv: &mut Canvas, shape: Plate, cx: f32, cy: f32, radius: f32, color: C) {
    for iy in (cy - radius).floor() as i32..(cy + radius).ceil() as i32 {
        let extents =
            [0.125, 0.375, 0.625, 0.875].map(|p| shape.half_width(radius, iy as f32 + p - cy));
        let near = extents.iter().copied().fold(f32::INFINITY, f32::min);
        let far = extents.iter().copied().fold(0.0, f32::max);
        if far <= 0.0 {
            continue;
        }
        let first = (cx - far).floor() as i32;
        let last = (cx + far).ceil() as i32;
        let solid_l = (cx - near).ceil() as i32;
        let solid_r = (cx + near).floor() as i32;
        let edge = |cv: &mut Canvas, x: i32| {
            let x0 = x as f32;
            let cov = extents
                .iter()
                .map(|v| ((cx + v).min(x0 + 1.0) - (cx - v).max(x0)).max(0.0))
                .sum::<f32>()
                * 0.25;
            if cov > 0.0 {
                cv.fill(R::new(x, iy, 1, 1), color.fade(cov));
            }
        };
        if solid_l < solid_r {
            cv.fill(R::new(solid_l, iy, solid_r - solid_l, 1), color);
            (first..solid_l)
                .chain(solid_r..last)
                .for_each(|x| edge(cv, x));
        } else {
            (first..last).for_each(|x| edge(cv, x));
        }
    }
}

fn luminance(c: C) -> f32 {
    let (r, g, b) = c.rgbf();
    let linear = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

fn foreground(c: C) -> C {
    let l = luminance(c) + 0.05;
    // Отношения контраста к чёрному и белому.
    if l / 0.05 >= 1.05 / l {
        C::hex(0x000000)
    } else {
        C::hex(0xffffff)
    }
}

const DOT_RADIUS: f32 = 0.46;

fn dot_points(value: u32) -> impl Iterator<Item = (f32, f32)> {
    [(value / 10) % 10, value % 10]
        .into_iter()
        .enumerate()
        .flat_map(|(i, n)| {
            DIGITS[n as usize]
                .iter()
                .enumerate()
                .flat_map(move |(row, &bits)| {
                    (0..4).filter_map(move |col| {
                        (bits & (1 << (3 - col)) != 0)
                            .then_some((i as f32 * 4.85 + col as f32, row as f32))
                    })
                })
        })
}

fn dot_layout(value: u32, shape: Plate, side: f32) -> ((f32, f32), f32) {
    // Только занятые точки. По краям добавляется одинаковый радиус, поэтому
    // центр всего рисунка совпадает с центром прямоугольника самих точек.
    let [l, t, r, b] = dot_points(value).fold(
        [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ],
        |[l, t, r, b], (x, y)| [l.min(x), t.min(y), r.max(x), b.max(y)],
    );
    let (cx, cy) = ((l + r) / 2.0, (t + b) / 2.0);
    let extent = dot_points(value)
        .map(|(x, y)| {
            let (dx, dy) = ((x - cx).abs(), (y - cy).abs());
            match shape {
                Plate::Diamond => dx + dy + DOT_RADIUS * std::f32::consts::SQRT_2,
                _ => dx.hypot(dy) + DOT_RADIUS,
            }
        })
        .fold(0.0, f32::max);
    let preferred: f32 = if side < 30.0 {
        0.076
    } else if matches!(shape, Plate::Diamond) {
        0.045
    } else {
        0.0605
    };
    // По меньшей мере 6% стороны до края вписанного круга или ромба.
    ((cx, cy), side * preferred.min(0.44 / extent))
}

fn draw_time(cv: &mut Canvas, rect: R, clock: &TileClock, theme: &Theme, values: [u32; 3]) {
    let Some(tiles) = frames(rect, clock.vertical, if clock.show_seconds { 3 } else { 2 }) else {
        return;
    };
    cv.push_clip(rect);
    let shapes = [Plate::Square, Plate::Circle, Plate::Diamond];
    for (i, (tile, fill)) in tiles.into_iter().zip(clock.colors(theme)).enumerate() {
        if tile.empty() {
            continue;
        }
        let side = tile.w as f32;
        let cx = tile.x as f32 + side / 2.0;
        let cy = tile.y as f32 + side / 2.0;
        let shape = shapes[i];
        paint(cv, shape, cx, cy, side / 2.0, fill);
        let ink = foreground(fill);
        let ((mx, my), pitch) = dot_layout(values[i], shape, side);
        for (x, y) in dot_points(values[i]) {
            paint(
                cv,
                Plate::Circle,
                cx + (x - mx) * pitch,
                cy + (y - my) * pitch,
                pitch * DOT_RADIUS,
                ink,
            );
        }
    }
    cv.pop_clip();
}

pub(crate) fn draw(ui: &mut Ui, rect: R, clock: &TileClock) {
    let tm = hikari_px::time::local_now();
    let values = [hikari_px::time::hour(&tm), tm.min, tm.sec];
    draw_time(&mut ui.cv, rect, clock, &ui.t, values);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_layout_centers_separate_squares_even_in_tiny_shift_frames() {
        for vertical in [false, true] {
            for count in [2, 3] {
                for (w, h) in [(93, 93), (194, 93), (93, 194), (36, 32), (700, 500)] {
                    let parent = R::new(5, 6, w, h);
                    let tiles = frames(parent, vertical, count).unwrap();
                    for (i, tile) in tiles[..count as usize].iter().enumerate() {
                        assert_eq!(tile.w, tile.h);
                        assert_eq!(tile.inter(&parent), *tile);
                        assert!(tiles[..i].iter().all(|other| tile.inter(other).empty()));
                        if i > 0 {
                            assert!(if vertical {
                                tile.y >= tiles[i - 1].bottom()
                            } else {
                                tile.x >= tiles[i - 1].right()
                            });
                        }
                    }
                    assert_eq!(tiles[2].empty(), count == 2);
                }
            }
        }
    }

    fn themed(accent: u32, accent2: u32, light: bool) -> Theme {
        Theme::new(accent, 0.8, 0.6, 0.3, 0.8, light).with_accent2(Some(accent2))
    }

    #[test]
    fn legacy_defaults_migrate_per_field_and_keep_custom_hex() {
        let all: TileClock = serde_json::from_str(
            r##"{"vertical":true,"showSeconds":true,"hourColor":"#202022","minuteColor":"E3161B","secondColor":"#d9d8d1"}"##,
        )
        .unwrap();
        assert!(all.vertical && all.show_seconds);
        assert_eq!(
            [
                all.hour_color.as_str(),
                all.minute_color.as_str(),
                all.second_color.as_str()
            ],
            [AUTO; 3]
        );

        let mut partial: TileClock = serde_json::from_str(
            r##"{"hourColor":"00AA99","minuteColor":"broken","secondColor":"#E3161B"}"##,
        )
        .unwrap();
        partial.sanitize();
        assert_eq!(partial.hour_color, "#00aa99");
        assert_eq!(partial.minute_color, AUTO);
        // Старый дефолт минут, явно указанный для секунд — это свой цвет.
        assert_eq!(partial.second_color, "#e3161b");
    }

    #[test]
    fn new_explicit_legacy_hex_survives_sanitize_and_reload() {
        let mut config = TileClock {
            vertical: true,
            hour_color: "#202022".into(),
            minute_color: "#E3161B".into(),
            second_color: "#d9d8d1".into(),
            ..TileClock::default()
        };
        config.sanitize();
        let data = serde_json::to_value(&config).unwrap();
        assert_eq!(data["paletteVersion"], PALETTE_VERSION);
        assert_eq!(data["minuteColor"], "#e3161b");
        assert_eq!(serde_json::from_value::<TileClock>(data).unwrap(), config);
    }

    #[test]
    fn auto_roles_follow_live_theme_and_keep_manual_override() {
        let a = themed(0xc4161c, 0x37b9b1, false);
        let b = themed(0xf4e29a, 0x4ea0f2, false);
        let config = TileClock::default();
        for t in [a, b] {
            let [hour, minute, seconds] = config.colors(&t);
            assert_eq!(hour, t.surface_hi.alpha(1.0));
            assert_eq!(minute, t.red);
            assert_eq!(seconds, t.accent2);
        }
        let ca = config.colors(&a);
        let cb = config.colors(&b);
        // часы и секунды следуют тону; минуты — «включённым» белым, он один на все тона
        assert!(ca[0] != cb[0] && ca[2] != cb[2]);
        assert_eq!(ca[1], cb[1]);
        let manual = TileClock {
            minute_color: "#e3161b".into(),
            ..config
        };
        assert_eq!(manual.colors(&a)[1], C::hex(0xe3161b));
        assert_eq!(manual.colors(&b)[1], C::hex(0xe3161b));
        assert_eq!(manual.colors(&b)[0], cb[0]);

        // Даже совпадающие или почти чёрные акценты дают три разные роли.
        for light in [false, true] {
            for color in [0x000000, 0xffffff, 0x17213e, 0x3a9fd0, 0xdcc25f] {
                let [hour, minute, second] =
                    TileClock::default().colors(&themed(color, color, light));
                assert!(luminance(hour) < 0.07);
                assert!(color_distance(hour, minute) > 0.21);
                assert!(color_distance(hour, second) > 0.20);
                assert!(color_distance(second, minute) > 0.20);
                assert_eq!([hour.a(), minute.a(), second.a()], [255; 3]);
            }
        }
    }

    #[test]
    fn ink_uses_linear_light_to_choose_black_or_white() {
        assert_eq!(foreground(C::hex(0xf4e29a)), C::hex(0));
        assert_eq!(foreground(C::hex(0x747474)), theme::WHITE);
        assert_eq!(foreground(C::hex(0x777777)), C::hex(0));
        assert_eq!(foreground(C::hex(0x0000ff)), theme::WHITE);
    }

    #[test]
    fn actual_dot_bounds_center_asymmetric_numbers_and_fit_the_diamond() {
        for value in [11, 12, 88] {
            for side in [12.0, 93.0, 180.0] {
                let ((mx, my), pitch) = dot_layout(value, Plate::Diamond, side);
                let mut bounds = [
                    f32::INFINITY,
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                    f32::NEG_INFINITY,
                ];
                let radius = pitch * DOT_RADIUS;
                for (u, v) in dot_points(value) {
                    let (x, y) = ((u - mx) * pitch, (v - my) * pitch);
                    bounds = [
                        bounds[0].min(x - radius),
                        bounds[1].min(y - radius),
                        bounds[2].max(x + radius),
                        bounds[3].max(y + radius),
                    ];
                    assert!(x.abs() + y.abs() + radius * std::f32::consts::SQRT_2 <= side * 0.441);
                }
                assert!((bounds[0] + bounds[2]).abs() < 0.001);
                assert!((bounds[1] + bounds[3]).abs() < 0.001);
            }
        }
    }

    #[test]
    fn raster_has_shape_specific_corners_round_dots_and_keeps_parent_clip() {
        let mut pixels = vec![0; 320 * 140];
        let r = R::new(9, 12, 300, 112);
        let mut cv = Canvas::new(&mut pixels, 320, 140);
        let config = TileClock {
            show_seconds: true,
            ..TileClock::default()
        };
        let theme = themed(0xf4e29a, 0x4ea0f2, false);
        let colors = config.colors(&theme);
        assert_eq!(foreground(colors[0]), crate::theme::WHITE);
        assert_eq!(foreground(colors[1]), C::hex(0));
        draw_time(&mut cv, r, &config, &theme, [11, 12, 88]);
        let tiles = frames(r, false, 3).unwrap();
        let pixel = |x: i32, y: i32| pixels[(y * 320 + x) as usize];
        for (i, tile) in tiles.into_iter().enumerate() {
            assert_eq!(pixel(tile.x, tile.y), 0);
            let mut plate = 0;
            let mut ink = 0;
            let mut min = (tile.right(), tile.bottom());
            let mut max = (tile.x, tile.y);
            let mut edge = 0;
            for y in tile.y..tile.bottom() {
                for x in tile.x..tile.right() {
                    let p = pixel(x, y);
                    plate += usize::from(p == colors[i].0);
                    if p == foreground(colors[i]).0 {
                        ink += 1;
                        min = (min.0.min(x), min.1.min(y));
                        max = (max.0.max(x), max.1.max(y));
                    }
                    edge += usize::from(p >> 24 > 0 && p >> 24 < 255);
                }
            }
            assert!(
                plate > 800 && ink > 60 && edge > 30,
                "{i}: {plate}, {ink}, {edge}"
            );
            // Центр реальных отпечатков ±1 px. Подпись ниже нарушила бы этот инвариант.
            assert!((min.0 + max.0 + 1 - (2 * tile.x + tile.w)).abs() <= 2);
            assert!((min.1 + max.1 + 1 - (2 * tile.y + tile.h)).abs() <= 2);
        }
        assert!(pixels
            .iter()
            .enumerate()
            .all(|(i, &v)| { v == 0 || r.contains((i % 320) as f64, (i / 320) as f64) }));
        let a = Plate::Square.half_width(40.0, 30.0);
        let b = Plate::Circle.half_width(40.0, 30.0);
        let c = Plate::Diamond.half_width(40.0, 30.0);
        assert!(a > b && b > c);
    }
}
