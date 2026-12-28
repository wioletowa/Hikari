// Тема в духе Nothing OS: тёмный или светлый фон в тон палитры, плитки с лёгким тоном, включённое —
// белым (в светлой — чёрным), красный только для важного. Тон (seed) — один цвет.
// Набор цветов уходит в ~/.local/state/hikari/palette.json — по нему tools/theme.py
// перекрашивает Qt, KDE, GTK, kitty, fastfetch, рамки niri и рисует обои.

use crate::gfx::C;

pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub accent: u32,
}

/// цвета тона; первый — без тона. Оттенки сняты с Nothing OS
pub const PRESETS: &[Preset] = &[
    Preset {
        id: "mono",
        name: "монохром",
        accent: 0xffffff,
    },
    Preset {
        id: "rose",
        name: "роза",
        accent: 0xf9b6ae,
    },
    Preset {
        id: "peach",
        name: "персик",
        accent: 0xf5b994,
    },
    Preset {
        id: "sand",
        name: "песок",
        accent: 0xdec487,
    },
    Preset {
        id: "sage",
        name: "шалфей",
        accent: 0xa8d0ad,
    },
    Preset {
        id: "sky",
        name: "небо",
        accent: 0x9ecedc,
    },
    Preset {
        id: "lilac",
        name: "сирень",
        accent: 0xc4c3ed,
    },
];

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub bg: C,
    pub panel: C,
    pub surface: C,
    pub surface_hi: C,
    pub code_bg: C,
    pub border: C,
    pub dim: C,
    /// цвет тона, из которого выведены плитки: образцы палитры, перекраска программ
    pub seed: C,
    /// «включено» и главное на экране: белый в тёмной теме, почти чёрный в светлой
    pub red: C,
    /// настоящий красный: запись, ошибки, опасные кнопки, выходной день. От тона не зависит
    pub alert: C,
    /// второй акцент: вторые линии графиков (отдача сети, уровень вентилятора). Свой — из
    /// обоев (with_accent2), иначе — напротив акцента по кругу оттенков
    pub accent2: C,
    pub blood: C,
    pub glow: C,
    pub ember: C,
    pub selection: C,
    pub text: C,
    pub text_dim: C,
    pub text_faint: C,
    pub on_accent: C,
    /// самый контрастный текст (наведение, выбранное): белый в тёмной теме, почти чёрный в светлой
    pub text_hi: C,
    /// мягкая тень под панелями
    pub shade: C,
    pub ok: C,
    pub warn: C,
    pub glass: f32,
    pub light: bool,
}

pub const WHITE: C = C(0xffffffff);
pub const CLEAR: C = C(0);

fn hsv(c: C) -> (f32, f32, f32) {
    let (r, g, b) = c.rgbf();
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    let s = if max == 0.0 { 0.0 } else { d / max };
    (h, s, max)
}

fn from_hsv(h: f32, s: f32, v: f32) -> C {
    let i = (h * 6.0).floor();
    let f = h * 6.0 - i;
    let p = v * (1.0 - s);
    let q = v * (1.0 - f * s);
    let t = v * (1.0 - (1.0 - f) * s);
    let (r, g, b) = match (i as i32).rem_euclid(6) {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    C::from_f(r, g, b)
}

/// Qt.lighter / Qt.darker: яркость в HSV, лишнее — из насыщенности
pub fn scale_v(c: C, k: f32) -> C {
    let (h, mut s, mut v) = hsv(c);
    v *= k;
    if v > 1.0 {
        s = (s - (v - 1.0)).max(0.0);
        v = 1.0;
    }
    from_hsv(h, s, v)
}

/// тот же цвет напротив по кругу оттенков
pub fn opposite(c: C) -> C {
    let (h, s, v) = hsv(c);
    from_hsv((h + 0.5).fract(), s, v)
}

/// темнее, пока не читается на светлом фоне (как акцент светлой темы)
fn readable_on_light(mut c: C) -> C {
    for _ in 0..12 {
        if lightness(c) <= 0.46 {
            break;
        }
        c = scale_v(c, 0.9);
    }
    c
}

pub fn lightness(c: C) -> f32 {
    let (r, g, b) = c.rgbf();
    (r.max(g).max(b) + r.min(g).min(b)) / 2.0
}

pub fn parse_hex(s: &str) -> Option<u32> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    u32::from_str_radix(h, 16).ok()
}

/// Нейтральный цвет яркости level, чуть сдвинутый к тону seed: так Nothing OS красит плитки.
/// k — сила сдвига; у очень ярких тонов она ограничена, иначе плитки станут цветными.
fn tone(level: f32, seed: C, k: f32) -> C {
    let (r, g, b) = seed.rgbf();
    let mean = (r + g + b) / 3.0;
    let chroma = r.max(g).max(b) - r.min(g).min(b);
    let k = if chroma > 0.32 { k * 0.32 / chroma } else { k };
    let ch = |v: f32| (level / 255.0 + (v - mean) * k).clamp(0.0, 1.0);
    C::from_f(ch(r), ch(g), ch(b))
}

impl Theme {
    /// seed — тон фона и плиток, tint — его сила (0 — чисто серая), lift — насколько поднять
    /// яркость плиток, inner — плотность карточек внутри панелей, light — светлая тема
    pub fn new(seed: u32, tint: f32, glass: f32, lift: f32, inner: f32, light: bool) -> Theme {
        let seed = C::hex(seed);
        let tint = tint.clamp(0.0, 1.0);
        let lift = lift.clamp(0.0, 1.0);
        let inner = inner.clamp(0.2, 1.0);
        if light {
            return Theme::light(seed, tint, glass, lift, inner);
        }
        let n = |level: f32| tone(level + lift * 22.0, seed, 0.17 * tint);
        let ink = |level: f32| tone(level, seed, 0.10 * tint);
        // фон — самый тёмный оттенок того же тона, а не чёрный: иначе все палитры на одно лицо, и в
        // перекрашенных программах тоже
        let bg = tone(15.0 + lift * 12.0, seed, 0.17 * tint);
        Theme {
            bg,
            panel: bg,
            surface: n(32.0).alpha(inner),
            surface_hi: n(53.0).alpha(inner.max(0.5)),
            code_bg: n(23.0).alpha(inner),
            border: n(53.0),
            dim: n(75.0),
            seed,
            red: C::hex(0xf2f2f2),
            alert: C::hex(0xe0242c),
            blood: n(70.0),
            glow: ink(214.0),
            ember: WHITE,
            selection: n(58.0),
            text: ink(240.0),
            text_dim: ink(166.0),
            text_faint: ink(122.0),
            on_accent: C::hex(0x0c0d0b),
            text_hi: WHITE,
            shade: C(0x59000000),
            ok: C::hex(0x2fb866),
            warn: C::hex(0xf0a63a),
            glass,
            light: false,
            accent2: ink(140.0),
        }
    }

    fn light(seed: C, tint: f32, glass: f32, lift: f32, inner: f32) -> Theme {
        let n = |level: f32| tone(level - lift * 14.0, seed, 0.2 * tint);
        let ink = |level: f32| tone(level, seed, 0.08 * tint);
        Theme {
            bg: n(226.0),
            panel: n(226.0),
            surface: n(241.0).alpha(inner),
            surface_hi: n(208.0).alpha(inner.max(0.5)),
            code_bg: n(250.0).alpha(inner),
            border: n(208.0),
            dim: n(182.0),
            seed: readable_on_light(seed),
            red: C::hex(0x1c1c1c),
            alert: C::hex(0xc4141c),
            blood: n(74.0),
            glow: ink(60.0),
            ember: C::hex(0x000000),
            selection: n(196.0),
            text: ink(28.0),
            text_dim: ink(92.0),
            text_faint: ink(130.0),
            on_accent: WHITE,
            text_hi: C::hex(0x000000),
            shade: C(0x26000000),
            ok: C::hex(0x1d8a48),
            warn: C::hex(0xa86200),
            glass,
            light: true,
            accent2: ink(120.0),
        }
    }

    /// свой второй акцент (из обоев); None — напротив основного
    pub fn with_accent2(mut self, c: Option<u32>) -> Theme {
        if let Some(c) = c {
            self.accent2 = if self.light {
                readable_on_light(C::hex(c))
            } else {
                C::hex(c)
            };
        }
        self
    }

    /// сделать тему текущей для процесса: то, что холсты берут сами (тень)
    pub fn apply(&self) -> Theme {
        crate::gfx::set_shade(self.shade);
        *self
    }

    /// фон панелей с матовостью
    pub fn glass_bg(&self) -> C {
        self.bg.alpha(self.glass)
    }
    pub fn glass_panel(&self) -> C {
        self.panel.alpha((self.glass + 0.08).min(1.0))
    }

    /// тона для пиксельных значков программ: обводка, затем от тёмного к светлому
    pub fn icon_ramp(&self) -> [u32; 5] {
        // значки одинаковы в обеих темах: тёмная обводка, светлый блик
        if self.light {
            [
                self.text.0 | 0xff000000,
                self.blood.0,
                self.red.0,
                scale_v(self.red, 1.3).0,
                self.code_bg.0 | 0xff000000,
            ]
        } else {
            [
                self.code_bg.0,
                self.blood.0,
                self.red.0,
                self.ember.0,
                self.text.0,
            ]
        }
    }

    pub fn palette_json(&self) -> String {
        let pairs = [
            ("bg", self.bg),
            ("panel", self.panel),
            ("surface", self.surface),
            ("surfaceHi", self.surface_hi),
            ("codeBg", self.code_bg),
            ("border", self.border),
            ("dim", self.dim),
            ("accent", self.seed),
            ("deep", self.blood),
            ("glow", self.glow),
            ("bright", self.ember),
            ("selection", self.selection),
            ("text", self.text),
            ("textDim", self.text_dim),
            ("textFaint", self.text_faint),
            ("onAccent", self.on_accent),
            ("textHi", self.text_hi),
            ("ok", self.ok),
            ("warn", self.warn),
        ];
        let mut body: Vec<String> = pairs
            .iter()
            .map(|(k, c)| format!("  \"{k}\": \"{}\"", c.hex_str()))
            .collect();
        body.push(format!(
            "  \"mode\": \"{}\"",
            if self.light { "light" } else { "dark" }
        ));
        format!("{{\n{}\n}}\n", body.join(",\n"))
    }
}
