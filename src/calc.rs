// Калькулятор: окошко модуля бара и окошко поверх панели управления. Как на телефоне: сверху
// выражение с ответом, под ним редкие знаки (√, π, степени, %) и крупные кнопки в четыре столбца;
// значок часов показывает на месте кнопок историю. Считает по мере набора (ответ бледный), «=» кладёт
// строку в историю; щелчок по ней — её ответ обратно в выражение. С клавиатуры — тоже: цифры, знаки,
// Enter, Backspace, Delete. Курсор ввода ставится щелчком по выражению и стрелками; набор и
// стирание — у него. История — в ~/.local/state/hikari/calc.json.

use crate::app::{App, SKind, State};
use crate::ctlpanel::{blob, icon_mid, pal};
use crate::font::{px, Face, PX};
use crate::gfx::R;
use crate::ui::{Act, Cur, Ui};
use serde::{Deserialize, Serialize};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};

/// сколько строк истории хранить
const KEEP: usize = 50;
const ROW: i32 = 58;
const GAP: i32 = 8;
const SCREEN: i32 = 100;
const SMALL: i32 = 38;
const KEY: i32 = 64;
/// высота содержимого: экран, мелкий ряд и пять рядов кнопок
pub const TALL: i32 = SCREEN + SMALL + GAP + 5 * KEY + 4 * GAP;

#[derive(Default, Serialize, Deserialize)]
pub struct Calc {
    /// выражение, как набрано
    #[serde(skip)]
    pub expr: String,
    /// курсор ввода: сколько знаков выражения за ним (0 — в конце)
    #[serde(skip)]
    pub tail: usize,
    /// только что нажали «=»: цифра начнёт новое выражение, знак — продолжит ответ
    #[serde(skip)]
    pub done: bool,
    /// пропущено строк истории (колесо)
    #[serde(skip)]
    pub scroll: usize,
    /// вместо кнопок показана история
    #[serde(skip)]
    pub past: bool,
    /// выражение и ответ, свежие — первыми; пока done, первая — на экране, а не в списке
    pub history: Vec<(String, String)>,
}

fn path() -> std::path::PathBuf {
    hikari_px::paths::state_dir().join("calc.json")
}

impl Calc {
    pub fn load() -> Calc {
        if cfg!(test) {
            return Calc::default();
        }
        std::fs::read_to_string(path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn save(&self) {
        if cfg!(test) {
            return;
        }
        if let Ok(s) = serde_json::to_string(self) {
            let _ = hikari_px::paths::write_atomic(&path(), &s);
        }
    }

    /// где в строке выражения курсор ввода (байт)
    fn cut(&self) -> usize {
        let n = self.expr.chars().count();
        self.expr
            .char_indices()
            .nth(n.saturating_sub(self.tail))
            .map_or(self.expr.len(), |(i, _)| i)
    }

    /// курсор ввода: tail знаков за ним; после «=» ответ становится выражением для правки
    pub fn set_tail(&mut self, tail: usize) {
        self.tail = tail.min(self.expr.chars().count());
        self.done = false;
    }

    /// кнопка или клавиша: "0"…"9", ".", знаки, "(", ")", "√", "π", "x²", "C", "del", "="
    pub fn press(&mut self, k: &str) {
        // правка — у курсора: всё, что за ним, отложить и вернуть после («C» и «=» — про всё)
        let tail = if matches!(k, "C" | "=") {
            String::new()
        } else {
            self.expr.split_off(self.cut())
        };
        self.press_at(k);
        self.tail = tail.chars().count();
        self.expr.push_str(&tail);
    }

    /// press на выражении до курсора
    fn press_at(&mut self, k: &str) {
        let op = matches!(k, "+" | "−" | "×" | "÷" | "^" | "%" | "x²");
        let was_done = self.done;
        if self.done && !op && !matches!(k, "del" | "=") {
            self.expr.clear();
        }
        self.done = false;
        match k {
            "C" => self.expr.clear(),
            "del" => {
                self.expr.pop();
            }
            "=" if was_done => self.done = true,
            "=" => {
                let Ok(v) = eval(&self.expr) else { return };
                let ans = fmt(v);
                if self.history.first().map(|h| (&h.0, &h.1)) != Some((&self.expr, &ans)) {
                    self.history
                        .insert(0, (std::mem::take(&mut self.expr), ans.clone()));
                    self.history.truncate(KEEP);
                    self.save();
                }
                self.expr = ans;
                self.scroll = 0;
                self.done = true;
            }
            "x²" => self.expr.push('²'),
            // два знака подряд — второй заменяет первый (минус после ×÷^ — знак числа)
            "+" | "−" | "×" | "÷" | "^" => {
                let last = self.expr.chars().last();
                let unary = k == "−" && matches!(last, Some('×' | '÷' | '^' | '('));
                if !unary && matches!(last, Some('+' | '−' | '×' | '÷' | '^')) {
                    self.expr.pop();
                }
                self.expr.push_str(k);
            }
            _ => self.expr.push_str(k),
        }
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        self.scroll = 0;
        self.save();
    }
}

// ── вычисление ──────────────────────────────────────────────────────────────
// разбор сверху вниз: сумма → произведение → знак → степень (справа налево) → %, ² → число,
// скобки, π, √. Число вплотную к скобке, π или √ — умножение: 2π, 3(1+2), 2√9

struct P<'a> {
    s: &'a [char],
    i: usize,
}

impl P<'_> {
    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        let ok = self.peek() == Some(c);
        self.i += ok as usize;
        ok
    }

    fn sum(&mut self) -> Result<f64, ()> {
        let mut v = self.product()?;
        loop {
            let sign = if self.eat('+') {
                1.0
            } else if self.eat('−') || self.eat('-') {
                -1.0
            } else {
                return Ok(v);
            };
            let from = self.i;
            let mut r = self.product()?;
            // 129−5% — пять процентов от 129, как на телефоне и в лаунчере
            if percent(&self.s[from..self.i]) {
                r *= v;
            }
            v += sign * r;
        }
    }

    fn product(&mut self) -> Result<f64, ()> {
        let mut v = self.unary()?;
        loop {
            if self.eat('×') || self.eat('*') {
                v *= self.unary()?;
            } else if self.eat('÷') || self.eat('/') {
                v /= self.unary()?;
            } else if matches!(self.peek(), Some('(' | 'π' | '√'))
                || self.peek().is_some_and(|c| c.is_ascii_digit())
            {
                v *= self.power()?;
            } else {
                return Ok(v);
            }
        }
    }

    fn unary(&mut self) -> Result<f64, ()> {
        if self.eat('−') || self.eat('-') {
            return Ok(-self.unary()?);
        }
        if self.eat('+') {
            return self.unary();
        }
        self.power()
    }

    fn power(&mut self) -> Result<f64, ()> {
        let b = self.postfix()?;
        if self.eat('^') {
            // 2^-1, 2^3^2 = 2^9
            return Ok(b.powf(self.unary()?));
        }
        Ok(b)
    }

    fn postfix(&mut self) -> Result<f64, ()> {
        let mut v = self.atom()?;
        loop {
            if self.eat('%') {
                v /= 100.0;
            } else if self.eat('²') {
                v *= v;
            } else {
                return Ok(v);
            }
        }
    }

    fn atom(&mut self) -> Result<f64, ()> {
        if self.eat('(') {
            let v = self.sum()?;
            // незакрытая скобка в конце — как закрытая: «2×(3+4» уже считается
            if !self.eat(')') && self.peek().is_some() {
                return Err(());
            }
            return Ok(v);
        }
        if self.eat('π') {
            return Ok(std::f64::consts::PI);
        }
        if self.eat('√') {
            return Ok(self.postfix()?.sqrt());
        }
        let start = self.i;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_digit() || c == '.' || c == ',')
        {
            self.i += 1;
        }
        // порядок из ответа: 1e20, 1e−7
        if self.i > start && self.eat('e') {
            let _ = self.eat('−') || self.eat('-') || self.eat('+');
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.i += 1;
            }
        }
        let num: String = self.s[start..self.i]
            .iter()
            .map(|&c| match c {
                ',' => '.',
                '−' => '-',
                c => c,
            })
            .collect();
        num.parse().map_err(|_| ())
    }
}

/// слагаемое целиком — число с процентом: «5%», но не «5%×2»
fn percent(s: &[char]) -> bool {
    matches!(s, [num @ .., '%'] if !num.is_empty() && num.iter().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',')))
}

pub fn eval(expr: &str) -> Result<f64, ()> {
    let s: Vec<char> = expr.chars().filter(|c| !c.is_whitespace()).collect();
    if s.is_empty() {
        return Err(());
    }
    let mut p = P { s: &s, i: 0 };
    let v = p.sum()?;
    if p.i < s.len() || !v.is_finite() {
        return Err(());
    }
    Ok(v)
}

/// ответ: целое — без точки, иначе до 10 значащих цифр; очень большое и малое — с порядком
pub fn fmt(v: f64) -> String {
    let v = if v == 0.0 { 0.0 } else { v };
    let a = v.abs();
    if a != 0.0 && !(1e-6..1e15).contains(&a) {
        let s = format!("{:.9e}", v);
        let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
        let m = m.trim_end_matches('0').trim_end_matches('.');
        return format!("{m}e{e}").replace('-', "−");
    }
    let digits = (9 - a.log10().floor().max(0.0) as i32).max(0) as usize;
    let s = format!("{:.*}", digits, v);
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    };
    s.replace('-', "−")
}

// ── рисование ───────────────────────────────────────────────────────────────

/// мелкий ряд над кнопками и сами кнопки, как на телефоне
const FEW: [&str; 5] = ["√", "π", "^", "x²", "%"];
const KEYS: [[&str; 4]; 5] = [
    ["C", "(", ")", "÷"],
    ["7", "8", "9", "×"],
    ["4", "5", "6", "−"],
    ["1", "2", "3", "+"],
    ["0", ".", "del", "="],
];

pub fn draw(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    screen(ui, &st.calc, R::new(b.x + 10, b.y, b.w - 20, SCREEN));
    // мелкий ряд: слева история, дальше редкие знаки
    let row = R::new(b.x, b.y + SCREEN, b.w, SMALL);
    let below = R::new(b.x, row.bottom() + GAP, b.w, TALL - SCREEN - SMALL - GAP);
    let cell = |i: i32| R::new(row.x + i * row.w / 6, row.y, row.w / 6, row.h);
    let c = cell(0);
    if ui.hover(c) || st.calc.past {
        blob(ui, c, c.h / 2, t.dim);
    }
    icon_mid(ui, c, "clock", 20, if st.calc.past { t.text_hi } else { t.text_dim });
    ui.zone(c, Act::CalcPast, Cur::Pointer);
    if st.calc.past {
        if !st.calc.history.is_empty() {
            let c = cell(5);
            if ui.hover(c) {
                blob(ui, c, c.h / 2, t.dim);
            }
            icon_mid(ui, c, "trash", 20, t.text_dim);
            ui.zone(c, Act::CalcClear, Cur::Pointer);
        }
        return history(ui, st, below);
    }
    for (i, k) in FEW.into_iter().enumerate() {
        let c = cell(i as i32 + 1);
        let hov = ui.hover(c);
        if hov {
            blob(ui, c, c.h / 2, t.dim);
        }
        ui.cv.text_center(ui.f, px(19), c, k, if hov { t.text_hi } else { t.text_dim });
        ui.zone(c, Act::CalcKey(k), Cur::Pointer);
    }
    keys(ui, below);
}

fn keys(ui: &mut Ui, b: R) {
    let t = ui.t;
    let card = if t.light { pal(ui).knob } else { t.surface_hi.alpha(1.0) };
    let left = |i: i32| b.x + i * (b.w + GAP) / 4;
    for (j, row) in KEYS.iter().enumerate() {
        for (i, &k) in row.iter().enumerate() {
            let i = i as i32;
            let r = R::new(left(i), b.y + j as i32 * (KEY + GAP), left(i + 1) - GAP - left(i), KEY);
            let hov = ui.hover(r);
            let (fill, ink) = match k {
                "=" => (if hov { t.text } else { t.red }, t.on_accent),
                "÷" | "×" | "−" | "+" | "C" | "(" | ")" => (if hov { t.dim.lerp(t.text_dim, 0.3) } else { t.dim }, t.text_hi),
                _ => (if hov { card.lerp(t.dim, 0.6) } else { card }, t.text_hi),
            };
            blob(ui, r, r.h / 2, fill);
            if k == "del" {
                icon_mid(ui, r, "left", 28, ink);
            } else {
                ui.cv.text_center(ui.f, px(28), r, k, ink);
            }
            ui.zone(r, Act::CalcKey(k), Cur::Pointer);
        }
    }
}

/// выражение крупно с курсором ввода, под ним ответ; после «=» наоборот
fn screen(ui: &mut Ui, c: &Calc, b: R) {
    let t = ui.t;
    let (line, ink) = if c.expr.is_empty() { ("0", t.text_faint) } else { (c.expr.as_str(), t.text_hi) };
    let room = b.w - if c.done { 0 } else { 4 };
    // длинное — мельче, а уж совсем длинное — хвостом
    let face: Face = [46, 28, 19].map(px).into_iter().find(|f| ui.f.width(*f, line) <= room).unwrap_or(px(19));
    // не влезает — срезать слева, а дойдя до курсора — справа: курсор всегда на виду
    let chars: Vec<char> = line.chars().collect();
    let n = chars.len();
    let at = if c.expr.is_empty() { n } else { n - c.tail.min(n) };
    let wide = |ui: &mut Ui, s: &[char]| ui.f.width(face, &s.iter().collect::<String>());
    let (mut s, mut e) = (0, n);
    while s < e && wide(ui, &chars[s..e]) > room {
        if s < at { s += 1 } else { e -= 1 }
    }
    let shown: String = chars[s..e].iter().collect();
    let lr = R::new(b.x, b.y, room, 60);
    ui.cv.text_right(ui.f, face, lr, &shown, ink);
    // левый край текста — как у text_right: правый край чернил у края строки
    let x0 = ui.f.ink(face, &shown).map_or(lr.right(), |(lo, w)| lr.right() - w - lo);
    let xs: Vec<i32> = (s..=e).map(|j| x0 + wide(ui, &chars[s..j])).collect();
    if !c.done {
        // в щели перед следующим знаком: его чернила начинаются сразу у границы
        let cx = xs[at.clamp(s, e) - s] - 1;
        ui.cv.fill(R::new(cx.clamp(b.x, b.right() - 2), lr.y + 6, 2, lr.h - 12), t.text_hi);
    }
    // щелчок между знаками ставит туда курсор: у каждой щели — полоса до середин соседних знаков
    if !c.expr.is_empty() {
        for (i, &x) in xs.iter().enumerate() {
            let l = if i == 0 { b.x } else { (xs[i - 1] + x) / 2 };
            let r = if i + 1 == xs.len() { b.right() } else { (x + xs[i + 1]) / 2 };
            ui.zone(R::new(l, lr.y, r - l, lr.h), Act::CalcCaret(n - (s + i)), Cur::Text);
        }
    }
    let sub = if c.done {
        c.history.first().map_or(String::new(), |h| h.0.clone())
    } else if c.expr.is_empty() {
        String::new()
    } else {
        eval(&c.expr).map(fmt).unwrap_or_default()
    };
    let small = if ui.f.width(px(19), &sub) <= b.w { px(19) } else { PX };
    ui.cv.text_right(ui.f, small, R::new(b.x, lr.bottom(), b.w, 28), &sub, t.text_dim);
}

/// посчитанное раньше — на месте кнопок; щелчок по строке берёт её ответ
fn history(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let c = &st.calc;
    ui.zone(b, Act::CalcList, Cur::Default);
    if c.history.is_empty() {
        ui.text_center(PX, b, "пока пусто", t.text_faint);
        return;
    }
    ui.cv.push_clip(b);
    let mut y = b.y;
    for (i, (e, a)) in c.history.iter().enumerate().skip(c.scroll.min(c.history.len() - 1)) {
        if y >= b.bottom() {
            break;
        }
        let r = R::new(b.x, y, b.w, ROW);
        let seen = r.inter(&b);
        if ui.hover(seen) {
            blob(ui, r, 22, t.dim);
        }
        ui.cv.text_right(ui.f, px(14), R::new(r.x + 14, r.y + 6, r.w - 28, 18), e, t.text_dim);
        ui.cv.text_right(ui.f, px(19), R::new(r.x + 14, r.y + 25, r.w - 28, 26), a, t.text_hi);
        ui.zone(seen, Act::CalcHist(i), Cur::Pointer);
        y += ROW;
    }
    ui.cv.pop_clip();
}

/// открыт в окошке бара или поверх панели управления
fn open(st: &State) -> bool {
    st.popup_is("calc") || st.popup_is("control") && crate::quick::calc_open(st)
}

impl App {
    pub fn calc_key(&mut self, k: &str) {
        self.st.calc.press(k);
        self.dirty(&SKind::Popup);
    }

    /// курсор ввода: tail знаков за ним (щелчок по выражению, стрелки)
    pub fn calc_caret(&mut self, tail: usize) {
        self.st.calc.set_tail(tail);
        self.dirty(&SKind::Popup);
    }

    pub fn calc_hist(&mut self, i: usize) {
        let c = &mut self.st.calc;
        if let Some((_, a)) = c.history.get(i).cloned() {
            // после знака (у курсора) — вставить, иначе заменить всё выражение
            let tail = c.expr.split_off(c.cut());
            if c.done || !c.expr.ends_with(['+', '−', '×', '÷', '^', '(']) {
                c.expr.clear();
                c.tail = 0;
            } else {
                c.tail = tail.chars().count();
            }
            c.expr.push_str(&a);
            if c.tail > 0 {
                c.expr.push_str(&tail);
            }
            (c.done, c.past) = (false, false);
        }
        self.dirty(&SKind::Popup);
    }

    pub fn calc_scroll(&mut self, up: bool) {
        let c = &mut self.st.calc;
        c.scroll = if up {
            c.scroll.saturating_sub(1)
        } else {
            (c.scroll + 1).min(c.history.len().saturating_sub(1))
        };
        self.dirty(&SKind::Popup);
    }

    /// история вместо кнопок и обратно
    pub fn calc_past(&mut self) {
        let c = &mut self.st.calc;
        (c.past, c.scroll) = (!c.past, 0);
        self.dirty(&SKind::Popup);
    }

    pub fn calc_clear(&mut self) {
        self.st.calc.clear_history();
        self.dirty(&SKind::Popup);
    }

    /// клавиатура в окошке калькулятора: true — нажатие его
    pub fn calc_key_event(&mut self, e: &KeyEvent) -> bool {
        if !open(&self.st) || self.st.field_focus.is_some() {
            return false;
        }
        // курсор ввода: стрелки, Home, End
        let n = self.st.calc.expr.chars().count();
        let tail = self.st.calc.tail;
        let to = match e.keysym {
            Keysym::Left => Some(tail + 1),
            Keysym::Right => Some(tail.saturating_sub(1)),
            Keysym::Home => Some(n),
            Keysym::End => Some(0),
            _ => None,
        };
        if let Some(to) = to {
            self.calc_caret(to);
            return true;
        }
        let k = match e.keysym {
            Keysym::Return | Keysym::KP_Enter => "=",
            Keysym::BackSpace => "del",
            Keysym::Delete => "C",
            _ => match e.utf8.as_deref() {
                Some(s) => match s {
                    "0" => "0",
                    "1" => "1",
                    "2" => "2",
                    "3" => "3",
                    "4" => "4",
                    "5" => "5",
                    "6" => "6",
                    "7" => "7",
                    "8" => "8",
                    "9" => "9",
                    "." | "," => ".",
                    "+" => "+",
                    "-" => "−",
                    "*" => "×",
                    "/" => "÷",
                    "^" => "^",
                    "%" => "%",
                    "(" => "(",
                    ")" => ")",
                    "=" => "=",
                    "p" => "π",
                    "r" => "√",
                    "c" => "C",
                    _ => return false,
                },
                None => return false,
            },
        };
        self.calc_key(k);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates() {
        let e = |s: &str| eval(s).map(fmt);
        assert_eq!(e("2+3×4").as_deref(), Ok("14"));
        assert_eq!(e("(2+3)×4").as_deref(), Ok("20"));
        assert_eq!(e("2^3^2").as_deref(), Ok("512"));
        assert_eq!(e("−2^2").as_deref(), Ok("−4"));
        assert_eq!(e("2^−1").as_deref(), Ok("0.5"));
        assert_eq!(e("3²").as_deref(), Ok("9"));
        assert_eq!(e("√16+1").as_deref(), Ok("5"));
        assert_eq!(e("2√9").as_deref(), Ok("6"));
        assert_eq!(e("50%×80").as_deref(), Ok("40"));
        assert_eq!(e("2×(3+4").as_deref(), Ok("14"));
        assert_eq!(e("1÷3").as_deref(), Ok("0.333333333"));
        assert_eq!(e("0.1+0.2").as_deref(), Ok("0.3"));
        assert_eq!(e("10^20").as_deref(), Ok("1e20"));
        assert_eq!(e("1e20×2").as_deref(), Ok("2e20"));
        assert_eq!(e("1e−7×2").as_deref(), Ok("2e−7"));
        assert!(eval("1÷0").is_err());
        assert!(eval("2+").is_err());
        assert!(eval("").is_err());
    }

    /// процент после плюса и минуса — от того, что слева; всё остальное — просто сотая доля
    #[test]
    fn percent_is_taken_from_the_left_side() {
        let e = |s: &str| eval(s).map(fmt).unwrap();
        for (s, want) in [
            ("129−5%", "122.55"), ("129+5%", "135.45"), ("200+10%−10%", "198"), ("100+50+10%", "165"), ("(100+50)−10%", "135"),
            ("2×(100−25%)", "150"), ("5%", "0.05"), ("200×5%", "10"), ("200÷5%", "4000"), ("100+10%×2", "100.2"), ("100−2×5%", "99.9"),
        ] {
            assert_eq!(e(s), want, "{s}");
        }
    }

    /// тот же пример в лаунчере и здесь — один ответ
    #[test]
    fn agrees_with_the_launcher() {
        for s in [
            "129-5%", "129+5%", "200+10%-10%", "100+50+10%", "2*(100-25%)", "200*5%", "200/5%", "100+10%*2", "2+3*4", "2^3^2",
            "(2+3)*4", "-2^2", "2^-1", "7/8", "1.5+2.25", "10-3-2", "100/10/2",
        ] {
            let other = hikari_launch::calc::compute(s).unwrap_or_else(|| panic!("{s}: лаунчер не посчитал"));
            assert!((eval(s).unwrap() - other).abs() < 1e-9, "{s}: {} и {other}", eval(s).unwrap());
        }
    }

    #[test]
    fn presses() {
        let mut c = Calc::default();
        for k in ["2", "+", "×", "3", "="] {
            c.press(k);
        }
        assert_eq!(c.expr, "6");
        c.press("+");
        c.press("1");
        assert_eq!(c.expr, "6+1");
        c.press("=");
        c.press("=");
        assert_eq!(c.history.len(), 2);
        c.press("5");
        assert_eq!(c.expr, "5");
        // правка у курсора: «12+3», курсор за «12»: стёрли — «1+3», цифра — «19+3»; «=» — про всё
        c.press("C");
        for k in ["1", "2", "+", "3"] {
            c.press(k);
        }
        c.set_tail(2);
        c.press("del");
        c.press("9");
        assert_eq!((c.expr.as_str(), c.tail), ("19+3", 2));
        c.press("×");
        assert_eq!(c.expr, "19×+3");
        c.press("=");
        assert_eq!((c.expr.as_str(), c.tail), ("57", 0));
    }

    /// в узком окошке панели и в широком окошке бара всё на месте и нажимается
    #[test]
    fn fits_both_windows() {
        use crate::{config::Settings, wm::Wm};
        for light in [false, true] {
            let mut st = State::new(Settings::default(), Wm::default());
            st.t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, light);
            crate::barpop::tests::paint(&st, "calc", &format!("calc-empty-{light}"));
            for k in ["1", "2", "0", "×", "3", "=", "C", "√", "2", "=", "C", "4", "5", "+", "6", "7", "×", "(", "8", "−", "3", ")"] {
                st.calc.press(k);
            }
            let shots = |st: &mut State, name: &str| {
                let bar = crate::barpop::tests::paint(st, "calc", &format!("{name}-{light}"));
                crate::quick::tests::opened(st, crate::quick::What::Calc);
                [bar, crate::ctlpanel::tests::paint(st, &format!("{name}-{light}"))]
            };
            for z in shots(&mut st, "calc") {
                for k in KEYS.iter().flatten().chain(&FEW) {
                    let r = z.iter().find(|x| x.0 == Act::CalcKey(k)).unwrap().1;
                    assert!(r.w >= 50 && r.h >= SMALL, "{k} {r:?}");
                }
                assert!(z.iter().any(|x| x.0 == Act::CalcPast));
            }
            st.calc.past = true;
            for z in shots(&mut st, "calc-past") {
                assert!(z.iter().any(|x| x.0 == Act::CalcHist(1)) && z.iter().any(|x| x.0 == Act::CalcClear));
                assert!(!z.iter().any(|x| matches!(x.0, Act::CalcKey(_))));
            }
        }
    }
}
