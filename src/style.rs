// Образец стиля («о шелле» → «отладка» → «образец стиля»): все готовые детали нового вида в одном
// месте. Рисуется теми же функциями, что настоящие окна, поэтому не расходится с ними. Правила
// словами — docs/style.md. Нужна новая деталь — сначала появляется здесь.

use crate::app::{App, SKind, State};
use crate::ctlpanel::blob;
use crate::font::{px, Face, PX};
use crate::gfx::{C, R};
use crate::setnew::{caption, card, item, pill, row, Kind, Row};
use crate::ui::{Act, Cur, Ui};
use std::time::Instant;

/// чем управляют детали образца; на настройки не влияет
pub struct Demo {
    /// открыта страница образца, а не проверки
    pub page: bool,
    on: bool,
    v: f32,
    num: i32,
    pick: &'static str,
    run: Option<Instant>,
}

impl Default for Demo {
    fn default() -> Demo {
        Demo { page: false, on: true, v: 0.6, num: 24, pick: "a", run: None }
    }
}

/// ключ действий образца
const KEY: &str = "demo";
/// кнопки образца ничего не делают
const NOTHING: Act = Act::SPick(KEY, "");

fn set(v: &'static str) -> Act {
    Act::SPick(KEY, v)
}

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let mut y = b.y;
    for part in [text, colors, corners, buttons, rows, choices, sliders, graphs, tiles, states, motion, never] {
        y = part(ui, st, R::new(b.x, y, b.w, 0));
    }
    ui.cv.reach = ui.cv.reach.max(y);
}

/// подложка под свободный рисунок
fn plate(ui: &mut Ui, b: R, y: i32, h: i32) -> R {
    let r = R::new(b.x, y, b.w, h);
    let c = ui.t.surface;
    blob(ui, r, 26, c);
    r
}

fn text(ui: &mut Ui, _: &State, b: R) -> i32 {
    let t = ui.t;
    let y = caption(ui, b.x, b.y, b.w, "текст: размер и цвет по роли");
    let all: [(Face, i32, C, &str, &str); 5] = [
        (px(28), 44, t.text_hi, "заголовок окна", "28"),
        (px(19), 34, t.text_hi, "заголовок окошка", "19"),
        (px(17), 30, t.text_hi, "название в панели", "17"),
        (PX, 28, t.text, "название в настройках", "16"),
        (px(14), 26, t.text_dim, "пояснение под названием", "14"),
    ];
    let r = plate(ui, b, y, 24 + all.iter().map(|x| x.1).sum::<i32>());
    let mut y = r.y + 12;
    for (face, h, ink, name, size) in all {
        ui.text_in(face, R::new(r.x + 16, y, r.w - 80, h), name, ink);
        ui.text_right(PX, R::new(r.right() - 66, y, 50, h), size, t.text_faint);
        y += h;
    }
    r.bottom() + 12
}

fn colors(ui: &mut Ui, _: &State, b: R) -> i32 {
    let t = ui.t;
    let y = caption(ui, b.x, b.y, b.w, "цвета: только из палитры");
    let all = [
        (t.bg, "фон", "bg"),
        (t.surface, "карточка", "surface"),
        (t.surface_hi, "под мышью", "surface_hi"),
        (t.border, "дорожка", "border"),
        (t.dim, "черта", "dim"),
        (t.text_faint, "подсказка", "text_faint"),
        (t.text_dim, "пояснение", "text_dim"),
        (t.text, "текст", "text"),
        (t.red, "выбрано", "red"),
        (t.alert, "важное", "alert"),
        (t.ok, "готово", "ok"),
        (t.warn, "осторожно", "warn"),
    ];
    let cols = if b.w >= 560 { 6 } else { 4 };
    let rows = (all.len() as i32 + cols - 1) / cols;
    let r = plate(ui, b, y, rows * 92 + 16);
    let w = (r.w - 24) / cols;
    for (i, (c, name, code)) in all.into_iter().enumerate() {
        let i = i as i32;
        let x = r.x + 12 + i % cols * w;
        let y = r.y + 14 + i / cols * 92;
        let d = R::new(x + (w - 40) / 2, y, 40, 40);
        // тёмное на тёмном видно по кольцу
        blob(ui, R::new(d.x - 1, d.y - 1, 42, 42), 21, t.dim);
        blob(ui, d, 20, c.alpha(1.0));
        ui.text_center(px(14), R::new(x, y + 44, w, 18), name, t.text);
        ui.text_center(px(13), R::new(x, y + 61, w, 16), code, t.text_faint);
    }
    r.bottom() + 12
}

fn corners(ui: &mut Ui, _: &State, b: R) -> i32 {
    let t = ui.t;
    let y = caption(ui, b.x, b.y, b.w, "скругления: чем глубже, тем меньше");
    let all = [("панель", 38), ("окошко", 32), ("карточка", 26), ("строка", 22), ("картинка", 16)];
    let r = plate(ui, b, y, 130);
    let gap = 10;
    let w = (r.w - 32 - gap * 4) / 5;
    for (i, (name, rad)) in all.into_iter().enumerate() {
        let c = R::new(r.x + 16 + i as i32 * (w + gap), r.y + 16, w, 78);
        blob(ui, c, rad, t.surface_hi.alpha(1.0));
        ui.text_center(PX, c, &rad.to_string(), t.text_hi);
        ui.text_center(px(14), R::new(c.x - 4, c.bottom() + 6, w + 8, 18), name, t.text_dim);
    }
    r.bottom() + 12
}

/// нарисовать, будто мышь стоит в середине r; нажать на такое нельзя
fn hovered(ui: &mut Ui, r: R, body: impl FnOnce(&mut Ui)) {
    let was = ui.ptr.replace(((r.x + r.w / 2) as f64, r.cy() as f64));
    let n = ui.zones.len();
    body(ui);
    ui.zones.truncate(n);
    ui.ptr = was;
}

fn buttons(ui: &mut Ui, _: &State, b: R) -> i32 {
    let t = ui.t;
    let y = caption(ui, b.x, b.y, b.w, "кнопки: одна главная на место");
    let r = plate(ui, b, y, 124);
    let w = (r.w - 32 - 20) / 3;
    for (i, name) in ["обычная", "под мышью", "недоступна"].into_iter().enumerate() {
        let x = r.x + 16 + i as i32 * (w + 10);
        for (j, (label, main)) in [("применить", true), ("убрать", false)].into_iter().enumerate() {
            let c = R::new(x, r.y + 14 + j as i32 * 38, w, 30);
            match i {
                0 => pill(ui, c, label, main, true, NOTHING),
                1 => hovered(ui, c, |ui| pill(ui, c, label, main, true, NOTHING)),
                // недоступная главная белой не бывает
                _ => pill(ui, c, label, false, false, NOTHING),
            }
        }
        ui.text_center(px(14), R::new(x, r.y + 94, w, 18), name, t.text_dim);
    }
    r.bottom() + 12
}

fn rows(ui: &mut Ui, st: &State, b: R) -> i32 {
    let d = &st.demo;
    let y = caption(ui, b.x, b.y, b.w, "строки: название слева, управление справа");
    let y = card(ui, st, b.x, y, b.w, vec![
        row("переключатель", Kind::Toggle(d.on, Act::SBool(KEY))),
        Row {
            name: "с пояснением",
            sub: "одна короткая строка, без точки",
            kind: Kind::Toggle(!d.on, Act::SBool(KEY)),
            icon: "",
        },
        Row { name: "со значком", sub: "программа или устройство", kind: Kind::Toggle(d.on, Act::SBool(KEY)), icon: "bell" },
        row("число", Kind::Step(format!("{} px", d.num), KEY)),
        row("список", Kind::Pick("Geist".into(), NOTHING)),
        row("действия", Kind::Pills(["вернуть", "удалить"].map(|s| (crate::i18n::tr(s).to_string(), false, true, NOTHING)).into())),
        row("значение", Kind::Value("12 ГБ".into())),
        row("переход", Kind::Press(NOTHING)),
    ]);
    let y = caption(ui, b.x, y, b.w, "много переключателей подряд: сеткой");
    let names = ["лаунчер", "приватность окон", "скриншоты", "вентилятор", "цвет папок"];
    let list = names.iter().enumerate().map(|(i, n)| (*n, (i % 2 == 0) == d.on, Act::SBool(KEY))).collect();
    let y = crate::setnew::toggles(ui, b.x, y, b.w, list);
    crate::setnew::risky(ui, R::new(b.x, y, b.w, 0), "опасная функция", "красная метка — только для непроверенного", crate::barnew::RISK, false, NOTHING)
}

fn choices(ui: &mut Ui, st: &State, b: R) -> i32 {
    let now = st.demo.pick;
    let names = [("a", "снизу"), ("b", "сверху"), ("c", "слева")];
    let y = caption(ui, b.x, b.y, b.w, "выбор: перетекает, можно тащить");
    let shapes = [("a", "мягкие", "soft"), ("b", "круглые", "smooth"), ("c", "капсула", "capsule")];
    let y = card(ui, st, b.x, y, b.w, vec![
        row("до четырёх слов", Kind::Choice(names.map(|(v, n)| (n, now == v, set(v))).into())),
        row(
            "картинки: кольцо",
            Kind::Pics("dock_shape", shapes.map(|(v, n, pic)| (pic, n, now == v, set(v))).into()),
        ),
    ]);
    // слева — вкладки, справа — устройства
    let half = (b.w - 12) / 2;
    // вкладки лежат на фоне окна, устройства — в окошке
    let r = R::new(b.x, y, b.w, 236);
    plate(ui, R::new(b.x + half + 12, y, half, 0), y, 236);
    let ink = ui.t.text_dim;
    ui.text_center(px(14), R::new(r.x, r.y + 10, half, 18), "вкладки: заливка", ink);
    ui.text_center(px(14), R::new(r.x + half + 12, r.y + 10, half, 18), "устройства: галочка", ink);
    let tabs = [("a", "тема и цвет", "drop"), ("b", "анимации", "repeat"), ("c", "док", "tile")];
    let at = |i: usize| R::new(r.x, r.y + 38 + i as i32 * 42, half, 40);
    let spans = [0, 1, 2].map(|i| (at(i).y, at(i).bottom()));
    let band = crate::glide::band(ui, st, "demo-tabs", r.y, &spans, tabs.iter().position(|x| x.0 == now));
    for (i, (v, name, icon)) in tabs.into_iter().enumerate() {
        item(ui, at(i), (i == 0, i == 2), icon, name, band, set(v));
    }
    let picks = [("a", "колонки", "speaker"), ("b", "наушники", "dev_headphones"), ("c", "монитор", "screen")]
        .into_iter()
        .map(|(v, name, icon)| crate::quick::Pick {
            icon,
            name: crate::i18n::tr(name).to_string(),
            sub: if now == v { crate::i18n::tr("активно").to_string() } else { String::new() },
            on: now == v,
            act: set(v),
        })
        .collect();
    crate::quick::rows(ui, st, "demo-dev", R::new(r.x + half + 22, r.y + 38, half - 20, 0), picks);
    r.bottom() + 12
}

fn sliders(ui: &mut Ui, st: &State, b: R) -> i32 {
    let v = st.demo.v;
    let act = || Act::SSlider(KEY, 0.0, 1.0, 100);
    let y = caption(ui, b.x, b.y, b.w, "ползунки: число всегда справа");
    let y = card(ui, st, b.x, y, b.w, vec![row("в настройках", Kind::Slider(v, format!("{:.0} %", v * 100.0), act()))]);
    let r = plate(ui, b, y, 122);
    let ink = ui.t.text;
    ui.text_in(PX, R::new(r.x + 16, r.y + 10, r.w - 32, 24), "в панели управления", ink);
    let c = R::new(r.x + 16, r.y + 44, r.w - 32, 54);
    crate::quick::face(ui, c, "music", v, v, 0);
    ui.zone(c, act(), Cur::Grab);
    r.bottom() + 12
}

/// окошки бара: бегущий график, перемотка, картинка с кольцом
fn graphs(ui: &mut Ui, st: &State, b: R) -> i32 {
    let y = caption(ui, b.x, b.y, b.w, "графики, перемотка, картинка");
    let r = plate(ui, b, y, 116);
    let ink = ui.t.text_hi;
    let w = (r.w - 64) / 3;
    let v: Vec<f32> = (0..40).map(|i| 0.45 + 0.3 * (i as f32 * 0.45).sin() + 0.1 * (i as f32 * 1.7).cos()).collect();
    crate::barpop::wave(ui, R::new(r.x + 16, r.y + 22, w, 72), &v, 1.0, ink);
    let s = R::new(r.x + 32 + w, r.cy() - 14, w, 28);
    crate::barpop::seek(ui, s, st.demo.v, false, Act::SSlider(KEY, 0.0, 1.0, 100));
    let p = R::new(r.x + 48 + 2 * w, r.y + 20, w, 76);
    crate::walls::tile(ui, p, true, false, |ui, r| crate::dock_preview::picture(ui, st, r, "dock_side", "bottom"));
    r.bottom() + 12
}

fn tiles(ui: &mut Ui, st: &State, b: R) -> i32 {
    let y = caption(ui, b.x, b.y, b.w, "плитки: у широкой горит кружок, маленькая — вся");
    crate::ctlpanel::sample(ui, R::new(b.x, y, b.w, 172), st.demo.on, st.demo.v);
    y + 172 + 14
}

fn states(ui: &mut Ui, _: &State, b: R) -> i32 {
    let t = ui.t;
    let y = caption(ui, b.x, b.y, b.w, "когда нечего показать");
    let r = plate(ui, b, y, 118);
    for (i, (s, c)) in [
        ("пусто: нет устройств", t.text_dim),
        ("ждём: подключается…", t.text_dim),
        ("не вышло: причина простыми словами", t.alert),
    ]
    .into_iter()
    .enumerate()
    {
        ui.text_center(PX, R::new(r.x + 16, r.y + 14 + i as i32 * 30, r.w - 32, 28), s, c);
    }
    r.bottom() + 12
}

fn motion(ui: &mut Ui, st: &State, b: R) -> i32 {
    let t = ui.t;
    let y = caption(ui, b.x, b.y, b.w, "движение: нажми, чтобы посмотреть");
    let r = plate(ui, b, y, 142);
    let secs = st.demo.run.map_or(9.0, |a| a.elapsed().as_secs_f32()) / crate::debug::slow();
    let all: [(&str, f32, fn(f32) -> f32); 3] = [
        ("появление: 0.2 с", 0.2, |k| 1.0 - (1.0 - k).powi(3)),
        ("въезд с пружинкой: 0.46 с", 0.46, crate::notif::spring),
        ("раскрытие: 0.28 с", 0.28, |k| 1.0 - (1.0 - k).powi(3)),
    ];
    for (i, (name, dur, f)) in all.into_iter().enumerate() {
        let y = r.y + 14 + i as i32 * 38;
        let left = 230;
        ui.text_in(PX, R::new(r.x + 16, y, left - 20, 38), name, t.text);
        let line = R::new(r.x + left, y + 17, r.w - left - 20, 4);
        blob(ui, line, 2, t.border);
        let k = f((secs / dur).min(1.0));
        ui.anim |= secs < dur && st.animations();
        let x = line.x + ((line.w - 20) as f32 * k).round() as i32;
        blob(ui, R::new(x, y + 9, 20, 20), 10, t.red);
    }
    ui.zone(r, set("run"), Cur::Pointer);
    r.bottom() + 12
}

fn never(ui: &mut Ui, _: &State, b: R) -> i32 {
    let t = ui.t;
    let y = caption(ui, b.x, b.y, b.w, "так нельзя");
    let all = [
        "пиксели, ступеньки и скошенные углы",
        "цвет мимо палитры; красный — только для важного",
        "две главные кнопки рядом",
        "текст впритык к краю или обрезанный без переноса",
        "новая деталь, которой нет на этой странице",
    ];
    let face = PX;
    let w = b.w - 32 - 34;
    let hs: Vec<i32> = all.iter().map(|s| ui.f.wrap_height(face, crate::i18n::tr(s), w, 3).max(20) + 12).collect();
    let r = plate(ui, b, y, hs.iter().sum::<i32>() + 20);
    let mut y = r.y + 10;
    for (s, h) in all.into_iter().zip(hs) {
        ui.cv.icon_px("close", r.x + 16, y + 7, 18, t.alert);
        ui.wrap(face, R::new(r.x + 50, y + 6, w, h), s, t.text, 3);
        y += h;
    }
    r.bottom() + 12
}

impl App {
    /// детали образца: true — действие его, настройки не трогать
    pub(crate) fn style_click(&mut self, a: &Act) -> bool {
        let d = &mut self.st.demo;
        match a {
            Act::SBool(k) if *k == KEY => d.on = !d.on,
            Act::SNum(k, by) if *k == KEY => d.num = (d.num + by).clamp(0, 99),
            Act::SPick(k, "run") if *k == KEY => d.run = Some(Instant::now()),
            Act::SPick(k, v) if *k == KEY => {
                if !v.is_empty() {
                    d.pick = v;
                }
            }
            _ => return false,
        }
        self.dirty(&SKind::Settings);
        true
    }

    pub(crate) fn style_slide(&mut self, key: &str, v: f32) -> bool {
        if key != KEY {
            return false;
        }
        self.st.demo.v = v.clamp(0.0, 1.0);
        self.dirty(&SKind::Settings);
        true
    }
}
