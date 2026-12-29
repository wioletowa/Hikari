// Вкладка «эффекты обоев» нового окна: живой кадр, под ним — общее и по странице на погоду, туман и
// свет. Сами настройки — fxset.rs и atmo.rs, кадр — fxprev.rs, объекты на обоях — cutout.rs.

use crate::app::State;
use crate::font::{px, PX};
use crate::gfx::{BoxStyle, R};
use crate::setnew::{caption, card, note, row, Kind, Row};
use crate::theme::CLEAR;
use crate::ui::{Act, Cur, Ui};

/// страницы: ключ кнопки, имя, подпись
pub const TABS: &[(&str, &str, &str)] = &[
    ("fxtab_general", "general", "общее"),
    ("fxtab_snow", "snow", "снег"),
    ("fxtab_rain", "rain", "дождь"),
    ("fxtab_storm", "storm", "гроза"),
    ("fxtab_leaves", "leaves", "листья"),
    ("fxtab_sakura", "sakura", "сакура"),
    ("fxtab_fog", "fog", "туман"),
    ("fxtab_light", "light", "свет"),
];

/// значок страницы
fn tab_icon(id: &str) -> &'static str {
    match id {
        "general" => "gear",
        "snow" => "snow",
        "rain" => "rain",
        "storm" => "storm",
        "leaves" => "leaf",
        "sakura" => "flower",
        "fog" => "fog",
        _ => "sun",
    }
}

/// шире — кадр и настройки рядом, уже — кадр над ними
const WIDE: i32 = 820;
const STRIP: i32 = 60;

fn pct(v: f32) -> String {
    format!("{}%", (v * 100.0).round())
}

fn times(v: f32) -> String {
    format!("×{v:.1}")
}

/// строка с ползунком: значение v между lo и hi
fn slide<'a>(name: &'a str, v: f32, lo: f32, hi: f32, steps: u8, text: String, key: &'static str) -> Row<'a> {
    row(name, Kind::Slider((v - lo) / (hi - lo), text, Act::SSlider(key, lo, hi, steps.into())))
}

fn flag<'a>(name: &'a str, on: bool, key: &'static str) -> Row<'a> {
    row(name, Kind::Toggle(on, Act::SBool(key)))
}

/// строка со списком: выбранное — словами из него же
fn choice<'a>(st: &State, name: &'a str, key: &'static str) -> Row<'a> {
    let now = crate::dropdown::spec(st, key).and_then(|(all, now)| all.into_iter().find(|x| x.0 == now)).map_or(String::new(), |x| x.1);
    row(name, Kind::Pick(now, Act::Drop(key)))
}

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let mut y = strip(ui, st, b);
    if !st.wall_output_names.is_empty() {
        let one = &st.fx_edit_out;
        let now = if one.is_empty() { crate::i18n::tr("общие эффекты").to_string() } else { one.clone() };
        let mut rows = vec![row("монитор", Kind::Pick(now, Act::Drop("fx_target")))];
        if st.set.fx_outputs.contains_key(one) {
            rows.push(row("использовать общие эффекты", Kind::Press(Act::SCycle("fx_inherit"))));
        }
        y = card(ui, st, b.x, y, b.w, rows);
    }
    let wide = b.w >= WIDE;
    let (lw, sx, sw) = if wide {
        let lw = (b.w - 16) / 2;
        (lw, b.x + lw + 16, b.w - lw - 16)
    } else {
        (b.w, b.x, b.w)
    };
    // пропорции экрана, в узком окне — пониже
    let sh = if wide { lw * 9 / 16 } else { (lw * 9 / 16).min(260) };
    let top = if wide { y } else { y + sh + 12 };
    let c = R::new(sx, top, sw, b.h);
    let bottom = match st.fx_tab {
        "general" => general(ui, st, c),
        "fog" => fog(ui, st, c),
        "light" => light(ui, st, c),
        id => fall(ui, st, c, crate::fxset::keys(id).id),
    };
    ui.cv.reach = ui.cv.reach.max(bottom);
    // широко: кадр держится у верха видимой части, пока настройки листаются
    let at = if wide { (b.y + crate::bars::page_at(st) + 4).max(y).min((bottom - sh).max(y)) } else { y };
    frame(ui, st, R::new(b.x, at, lw, sh));
}

/// страницы сверху: значок и под ним имя
fn strip(ui: &mut Ui, st: &State, b: R) -> i32 {
    let t = ui.t;
    let all = R::new(b.x, b.y, b.w, STRIP);
    ui.cv.pxbox(all, &BoxStyle::new(t.surface, CLEAR).radius(26));
    let n = TABS.len() as i32;
    let cells: Vec<(R, Act)> = TABS
        .iter()
        .enumerate()
        .map(|(i, x)| {
            let (a, z) = ((b.w - 8) * i as i32 / n, (b.w - 8) * (i as i32 + 1) / n);
            (R::new(all.x + 4 + a, all.y + 4, z - a, STRIP - 8), Act::SCycle(x.0))
        })
        .collect();
    let now = TABS.iter().position(|x| x.1 == st.fx_tab);
    crate::glide::track(ui, st, "fx-tabs", &cells, now, t.text, &|ui, i, r, ink| {
        ui.cv.icon_px(tab_icon(TABS[i].1), r.x + r.w / 2 - 10, r.y + 7, 20, ink);
        ui.text_center(px(13), R::new(r.x, r.y + 29, r.w, 18), TABS[i].2, ink);
    });
    all.bottom() + 12
}

/// живой кадр и круглые кнопки в его углу
fn frame(ui: &mut Ui, st: &State, r: R) {
    let t = ui.t;
    let p = &st.fxprev;
    p.size.set((r.w, r.h));
    crate::barpop::picture(ui, r, 16, |ui| match &p.img {
        Some(img) if (img.w, img.h) == (r.w, r.h) => ui.cv.blit(img, r.x, r.y),
        _ => {
            ui.cv.fill(r, t.surface.alpha(1.0));
            ui.text_center(PX, r, "готовлю кадр…", t.text_dim);
        }
    });
    // объект (если найден), без эффекта, пауза
    let object = crate::fxprev::shared(st) && (st.cut.data.is_some() || st.cut.held.is_some());
    let mut btns: Vec<(&str, bool, &'static str)> = vec![];
    if object {
        btns.push((if p.view == 2 { "gauge" } else { "image" }, p.view > 0, "fxprev_view"));
    }
    btns.push((if p.compare { "eye_off" } else { "eye" }, p.compare, "fxprev_compare"));
    btns.push((if p.paused { "play" } else { "pause" }, p.paused, "fxprev_pause"));
    let side = 34;
    let mut x = r.right() - 10 - side * btns.len() as i32 - 6 * (btns.len() as i32 - 1);
    for (icon, on, act) in btns {
        let b = R::new(x, r.bottom() - 10 - side, side, side);
        let hot = ui.hover(b);
        let fill = if on { t.red.alpha(1.0) } else { t.bg.alpha(if hot { 0.95 } else { 0.75 }) };
        crate::ctlpanel::blob(ui, b, side / 2, fill);
        crate::ctlpanel::icon_mid(ui, b, icon, 18, if on { t.on_accent } else { t.text_hi });
        ui.zone(b, Act::SCycle(act), Cur::Pointer);
        x += side + 6;
    }
    // что в кадре вместо эффекта
    let what = match (p.compare, p.view, p.paused) {
        (true, ..) => "без эффекта",
        (_, 1, _) => "объект",
        (_, 2, _) => "глубина",
        (.., true) => "пауза",
        _ => return,
    };
    let w = ui.w(px(14), what) + 24;
    let l = R::new(r.x + 10, r.bottom() - 40, w, 28);
    crate::ctlpanel::blob(ui, l, 14, t.bg.alpha(0.75));
    ui.text_center(px(14), l, what, t.text_hi);
}

/// «ещё настройки»: редкое свёрнуто. Возвращает y следующей и раскрыто ли
fn more(ui: &mut Ui, st: &State, b: R, y: i32) -> (i32, bool) {
    let open = st.fxprev.more;
    let name = if open { "свернуть" } else { "ещё настройки" };
    (card(ui, st, b.x, y, b.w, vec![row(name, Kind::Pick(String::new(), Act::SCycle("fxprev_more")))]), open)
}

fn general(ui: &mut Ui, st: &State, b: R) -> i32 {
    use crate::snow::{kind, Kind as Fall};
    let fx = crate::fxset::View::edit(st);
    let mode = fx.cfg.snow_mode.as_str();
    let mut y = caption(ui, b.x, b.y, b.w, "осадки");
    let mut rows = vec![choice(st, "что идёт", "snow_mode")];
    // по сезону и по погоде: что выпало сейчас
    if matches!(mode, "season" | "weather") {
        let now = match kind(&fx) {
            Some((Fall::Rain, true)) => "гроза",
            Some((k, _)) => k.name(),
            None if mode == "weather" && st.weather.at == 0 => "погода ещё не пришла",
            None => "ничего",
        };
        rows.push(row("сейчас", Kind::Value(crate::i18n::tr_cap(now).to_string())));
    }
    rows.push(choice(st, "кадров в секунду", "snow_fps"));
    y = card(ui, st, b.x, y, b.w, rows);
    objects(ui, st, R::new(b.x, y, b.w, b.h))
}

/// объекты на обоях: модель, что найдено, край маски
fn objects(ui: &mut Ui, st: &State, b: R) -> i32 {
    use crate::cutout::{have, mb, status, tier};
    let (s, c) = (&st.set, &st.cut);
    let mut y = caption(ui, b.x, b.y, b.w, "объекты на обоях");
    let mut rows = vec![flag("искать объекты", s.cut_on, "cut_on"), choice(st, "модель", "cut_tier")];
    rows.push(match c.dl {
        Some((d, all)) => row("скачиваю", Kind::Value(format!("{} / {}", mb(d), mb(all)))),
        None if have(tier(&s.cut_tier)) => row("удалить модель", Kind::Press(Act::SCycle("cut_del"))),
        None => row("скачать модель", Kind::Press(Act::SCycle("cut_dl"))),
    });
    y = card(ui, st, b.x, y, b.w, rows);
    let (msg, bad) = status(st);
    if !msg.is_empty() {
        if bad {
            let h = ui.f.wrap_height(PX, &msg, b.w - 32, 4);
            ui.wrap(PX, R::new(b.x + 16, y - 4, b.w - 32, h), &msg, ui.t.alert, 4);
            y += h + 10;
        } else {
            y = note(ui, b, y, &msg);
        }
    }
    y = note(ui, b, y, "маска объекта — с основных обоев");
    if c.held.is_none() {
        return y;
    }
    // сам объект и глубина — в кадре (кнопка «объект»); остальное нужно редко
    let (y, open) = more(ui, st, b, y);
    if !open {
        return y;
    }
    let mut rows = vec![];
    if !c.busy {
        rows.push(row("пересчитать", Kind::Press(Act::SCycle("cut_redo"))));
    }
    let use_it = if c.data.is_some() { "не использовать на этих обоях" } else { "всё равно использовать" };
    rows.push(row(use_it, Kind::Press(Act::SCycle("cut_toggle"))));
    rows.push(flag("сам отключать неудачную вырезку", s.cut_auto, "cut_auto"));
    let edge = if s.cut_edge > 0.0 { format!("+{} px", s.cut_edge) } else { format!("{} px", s.cut_edge) };
    rows.push(slide("край объекта", s.cut_edge, -6.0, 6.0, 12, edge, "cut_edge"));
    rows.push(slide("мягкость края", s.cut_soft, 0.0, 6.0, 6, format!("{} px", s.cut_soft), "cut_soft"));
    card(ui, st, b.x, y, b.w, rows)
}

/// цвет: список, а у своего hex — ещё поле с образцом
fn color(ui: &mut Ui, st: &State, b: R, y: i32, id: &str, mut rows: Vec<Row>) -> i32 {
    let c = crate::fxset::color(st.set.fx_for(&st.fx_edit_out), id);
    rows.push(choice(st, "цвет", crate::fxset::color_key(id)));
    let y = card(ui, st, b.x, y, b.w, rows);
    let Some(hex) = crate::theme::parse_hex(c).filter(|_| c.starts_with('#')) else { return y };
    let r = R::new(b.x, y, b.w, 54);
    crate::setnew::plate(ui, r, true, true, ui.t.surface);
    let dot = R::new(r.x + 14, r.cy() - 13, 26, 26);
    crate::ctlpanel::blob(ui, dot, 13, crate::gfx::C(0xff00_0000 | hex));
    let f = &st.fx_hex;
    let on = st.field_focus == Some("fx_hex");
    crate::wallnew::line(ui, R::new(r.x + 38, r.y, r.w - 38, r.h), (f, c, on, false), Act::SField("fx_hex"), "применить", !f.text.is_empty(), "fx_hex_apply");
    r.bottom() + 12
}

/// снег, дождь, гроза, листья, сакура
fn fall(ui: &mut Ui, st: &State, b: R, id: &'static str) -> i32 {
    let fx = crate::fxset::View::edit(st);
    let p = crate::fxset::get(fx.cfg, id);
    let k = crate::fxset::keys(id);
    let now = crate::snow::kind(&fx).map(|(k, s)| crate::snow::kind_id(k, s)) == Some(id);
    let mut y = card(ui, st, b.x, b.y, b.w, vec![row("идёт сейчас", Kind::Toggle(now, Act::SPick("snow_mode", if now { "off" } else { id })))]);
    y = caption(ui, b.x, y, b.w, "частицы");
    let mut rows = vec![
        slide("плотность", p.density, 0.1, 1.0, 18, pct(p.density), k.density),
        slide("скорость", p.speed, 0.3, 2.0, 17, times(p.speed), k.speed),
        slide("ветер", p.wind, 0.0, 2.0, 20, times(p.wind), k.wind),
        slide("размер", p.size, 0.5, 2.0, 15, times(p.size), k.size),
    ];
    if id == "snow" && crate::snow::SKINS.len() > 1 {
        rows.push(choice(st, "вид снега", "snow_skin"));
    }
    y = color(ui, st, b, y, id, rows);
    let (y, open) = more(ui, st, b, y);
    if !open {
        return y;
    }
    let y = caption(ui, b.x, y, b.w, "слои");
    let y = card(ui, st, b.x, y, b.w, vec![flag("за объектами обоев", p.behind, k.behind), flag("над значками стола", p.over, k.over)]);
    let y = caption(ui, b.x, y, b.w, "земля");
    let height = |name| slide(name, p.height, 0.5, 2.0, 15, times(p.height), k.height);
    let rows = match id {
        "snow" => vec![flag("сугробы", p.ground, k.ground), flag("шапки", p.caps, k.caps), height("высота сугробов и шапок")],
        "rain" | "storm" => vec![
            flag("брызги", p.splash, k.splash),
            flag("капли по бокам", p.runs, k.runs),
            flag("лужи", p.ground, k.ground),
            height("глубина луж"),
        ],
        _ => vec![
            flag("ложатся вниз", p.ground, k.ground),
            flag("цепляются", p.caps, k.caps),
            slide("сколько лежат", p.lie, 5.0, 120.0, 23, crate::tf!("{} с", "{} s", p.lie as i32), k.lie),
        ],
    };
    let y = card(ui, st, b.x, y, b.w, rows);
    if id != "storm" {
        return y;
    }
    let y = caption(ui, b.x, y, b.w, "молнии");
    card(ui, st, b.x, y, b.w, vec![
        slide("как часто", p.flash_rate, 0.3, 3.0, 27, times(p.flash_rate), k.flash_rate),
        slide("яркость", p.flash_bright, 0.2, 1.0, 16, pct(p.flash_bright), k.flash_bright),
    ])
}

fn fog(ui: &mut Ui, st: &State, b: R) -> i32 {
    let f = &st.set.fx_for(&st.fx_edit_out).fx_fog;
    let rows = vec![choice(st, "когда", "fog.mode"), slide("густота", f.density, 0.1, 1.0, 18, pct(f.density), "fog.density")];
    let y = color(ui, st, b, b.y, "fog", rows);
    let (y, open) = more(ui, st, b, y);
    if !open {
        return y;
    }
    card(ui, st, b.x, y, b.w, vec![
        flag("клочья у земли", f.wisps, "fog.wisps"),
        slide("скорость клочьев", f.speed, 0.2, 3.0, 28, times(f.speed), "fog.speed"),
        slide("высота клочьев", f.wisp_h, 0.1, 0.6, 10, pct(f.wisp_h), "fog.wispH"),
        flag("объект остаётся чётким", f.keep_obj, "fog.keepObj"),
    ])
}

fn light(ui: &mut Ui, st: &State, b: R) -> i32 {
    let l = &st.set.fx_for(&st.fx_edit_out).fx_light;
    let always = l.mode == "always";
    let share = |name, v: f32, key| slide(name, v, 0.0, 1.0, 20, pct(v), key);
    let mut rows = vec![choice(st, "когда", "light.mode"), share("сила оттенков", l.strength, "light.strength")];
    if !always {
        rows.push(share("днём объект меняется меньше", l.obj, "light.obj"));
    }
    let y = card(ui, st, b.x, b.y, b.w, rows);
    let (y, open) = more(ui, st, b, y);
    if !open {
        return y;
    }
    let y = caption(ui, b.x, y, b.w, if always { "свои оттенки: фон" } else { "свои оттенки ночью: фон" });
    let y = card(ui, st, b.x, y, b.w, vec![
        share("затемнение", l.bg_dark, "light.bgDark"),
        share("синева", l.bg_blue, "light.bgBlue"),
        share("желтизна", l.bg_warm, "light.bgWarm"),
    ]);
    let y = caption(ui, b.x, y, b.w, if always { "свои оттенки: объект" } else { "свои оттенки ночью: объект" });
    card(ui, st, b.x, y, b.w, vec![
        share("затемнение", l.obj_dark, "light.objDark"),
        share("синева", l.obj_blue, "light.objBlue"),
        share("желтизна", l.obj_warm, "light.objWarm"),
    ])
}
