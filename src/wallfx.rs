// Вкладка «эффекты обоев»: всё, что оживляет картинку на столе. Сверху — подвкладки: «общее»
// (что идёт, объекты на обоях, часы, ореол) и по одной на каждую погоду (fxset.rs).

use crate::app::State;
use crate::gfx::R;
use crate::ui::{Act, Tone, Ui};

/// подвкладки: ключ кнопки, имя, подпись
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

/// значок подвкладки
pub(crate) fn tab_icon(id: &str) -> &'static str {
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

/// шире — превью и параметры рядом, уже — превью над ними
const WIDE: i32 = 820;

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    // ряд подвкладок: поровну по ширине, открытая — акцентом; места хватает — со значками
    let n = TABS.len() as i32;
    let gap = 6;
    let bw = (b.w - gap * (n - 1)) / n;
    for (i, (act, id, name)) in TABS.iter().enumerate() {
        let on = st.fx_tab == *id;
        let r = R::new(b.x + i as i32 * (bw + gap), b.y, bw, 28);
        ui.button(
            r,
            name,
            if bw >= 86 { tab_icon(id) } else { "" },
            if on { Tone::Primary } else { Tone::Plain },
            false,
            true,
            Act::SCycle(act),
        );
    }
    let mut y = b.y + 38;
    if !st.wall_output_names.is_empty() {
        let selected = if st.fx_edit_out.is_empty() {
            crate::i18n::tr("общие эффекты")
        } else {
            &st.fx_edit_out
        };
        crate::settings::opt_btn(ui, R::new(b.x, y, b.w, 26),
            "монитор", selected, Act::Drop("fx_target"));
        y += 34;
        if !st.fx_edit_out.is_empty() {
            ui.button(R::new(b.x, y, b.w, 26), "использовать общие эффекты", "",
                Tone::Plain, false, st.set.fx_outputs.contains_key(&st.fx_edit_out),
                Act::SCycle("fx_inherit"));
            y += 34;
        }
    }
    y += 6;
    let wide = b.w >= WIDE;
    let (lw, sx, sw) = if wide {
        let lw = (b.w - 16) * 135 / 235;
        (lw, b.x + lw + 16, b.w - lw - 16)
    } else {
        (b.w, b.x, b.w)
    };
    // кадр: пропорции экрана, в узком окне — пониже
    let sh = if wide { lw * 9 / 16 } else { (lw * 9 / 16).min(280) };
    // параметры: рядом с превью или под ним
    let py = if wide { y } else { y + sh + 18 };
    let bottom = panel(ui, st, R::new(sx, py, sw, b.h));
    // широко: превью держится у верха видимой части, пока параметры листаются
    let top = if wide {
        let vis = b.y + crate::bars::page_at(st) + 4;
        vis.max(y).min((bottom - sh).max(y))
    } else {
        y
    };
    preview(ui, st, R::new(b.x, top, lw, sh));
}

/// «ещё»: редкие настройки подвкладки свёрнуты; возвращает низ кнопки и раскрыто ли
pub fn more(ui: &mut Ui, st: &State, x: i32, y: i32, w: i32) -> (i32, bool) {
    let open = st.fxprev.more;
    ui.button(
        R::new(x, y + 4, w, 26),
        if open { "свернуть" } else { "ещё настройки" },
        if open { "up" } else { "down" },
        Tone::Ghost,
        false,
        true,
        Act::SCycle("fxprev_more"),
    );
    (y + 40, open)
}

/// панель параметров открытой подвкладки в рамке: шапка — имя и идёт ли эффект; возвращает низ
fn panel(ui: &mut Ui, st: &State, r: R) -> i32 {
    use crate::font::PX;
    let t = ui.t;
    let id = st.fx_tab;
    let name = TABS.iter().find(|x| x.1 == id).map(|x| x.2).unwrap_or("");
    let head = R::new(r.x, r.y, r.w, 37);
    ui.cv.fill(head, t.panel.alpha(0.7));
    ui.cv.icon(tab_icon(id), head.x + 12, head.y + 11, 2, t.red);
    ui.text_in(PX, R::new(head.x + 36, head.y, head.w - 40, head.h), name, t.text_hi);
    let fx = crate::fxset::View::edit(st);
    let now = crate::snow::kind(&fx).map(|(k, s)| crate::snow::kind_id(k, s)) == Some(id);
    let on = match id {
        "general" => false,
        "fog" => fx.cfg.fx_fog.mode != "off",
        "light" => fx.cfg.fx_light.mode != "off",
        _ => now,
    };
    if id != "general" {
        ui.text_right(
            PX,
            R::new(head.x, head.y, head.w - 12, head.h),
            if on { "включено" } else { "выключено" },
            if on { t.red } else { t.text_faint },
        );
    }
    ui.cv.fill(R::new(r.x, head.bottom(), r.w, 1), t.border);
    let inner = R::new(r.x + 14, head.bottom() + 14, r.w - 28, r.h);
    let y = match id {
        "general" => general(ui, st, inner),
        "fog" => crate::atmo::tab(ui, st, inner, "fog"),
        "light" => crate::atmo::tab(ui, st, inner, "light"),
        id => match TABS.iter().find(|t| t.1 == id) {
            Some((_, id, _)) => crate::fxset::tab(ui, st, inner, id),
            None => inner.y,
        },
    };
    let bottom = y + 8;
    // рамка — поверх, по краю
    for q in [
        R::new(r.x, r.y, r.w, 1),
        R::new(r.x, bottom - 1, r.w, 1),
        R::new(r.x, r.y, 1, bottom - r.y),
        R::new(r.right() - 1, r.y, 1, bottom - r.y),
    ] {
        ui.cv.fill(q, t.border);
    }
    ui.cv.reach = ui.cv.reach.max(bottom);
    bottom
}

/// превью: кадр с эффектом на обоях и значки-кнопки в его углу
fn preview(ui: &mut Ui, st: &State, r: R) {
    use crate::font::PX;
    let t = ui.t;
    let p = &st.fxprev;
    p.size.set((r.w - 2, r.h - 2));
    let scr = R::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2);
    ui.cv.fill(r, t.border);
    match &p.img {
        Some(img) if img.w == scr.w && img.h == scr.h => ui.cv.blit(img, scr.x, scr.y),
        _ => {
            ui.cv.fill(scr, t.code_bg);
            ui.text_center(PX, scr, "готовлю кадр…", t.text_faint);
        }
    }
    // значки: объект (если найден), без эффекта, пауза — в правом нижнем углу кадра
    let obj = crate::fxprev::shared(st) && (st.cut.data.is_some() || st.cut.held.is_some());
    let mut btns: Vec<(&str, bool, &'static str)> = vec![];
    if obj {
        btns.push((if p.view == 2 { "gauge" } else { "image" }, p.view > 0, "fxprev_view"));
    }
    btns.push((if p.compare { "eye_off" } else { "eye" }, p.compare, "fxprev_compare"));
    btns.push((if p.paused { "play" } else { "pause" }, p.paused, "fxprev_pause"));
    let s = 28;
    let mut x = scr.right() - 8 - (s + 4) * btns.len() as i32 + 4;
    let by = scr.bottom() - s - 8;
    for (icon, on, act) in btns {
        let b = R::new(x, by, s, s);
        let hov = ui.hover(b);
        ui.cv.fill(b, if on { t.blood } else { t.bg.alpha(if hov { 0.9 } else { 0.7 }) });
        ui.cv.icon(icon, b.x + 7, b.y + 7, 2, if on || hov { t.text_hi } else { t.text });
        ui.zone(b, Act::SCycle(act), crate::ui::Cur::Pointer);
        x += s + 4;
    }
    // что сейчас вместо эффекта — коротко в левом нижнем углу
    let what = if p.compare {
        "без эффекта"
    } else if p.view == 1 {
        "объект"
    } else if p.view == 2 {
        "глубина"
    } else if p.paused {
        "пауза"
    } else {
        ""
    };
    if !what.is_empty() {
        let tw = ui.w(PX, what) + 16;
        let l = R::new(scr.x + 8, by + 3, tw, 22);
        ui.cv.fill(l, t.bg.alpha(0.75));
        ui.text_center(PX, l, what, t.text);
    }
}

fn general(ui: &mut Ui, st: &State, b: R) -> i32 {
    let y = mode(ui, st, b) + 16;
    ui.text_in(crate::font::PX, R::new(b.x, y, b.w, 18),
        "маска объекта — с основных обоев", ui.t.text_faint);
    crate::cutout::tab(ui, st, R::new(b.x, y + 24, b.w, b.h))
}

/// что идёт и сколько кадров; возвращает низ
fn mode(ui: &mut Ui, st: &State, b: R) -> i32 {
    use crate::settings::opt_btn;
    use crate::snow::{kind, Kind, FPS, MODES};
    let fx = crate::fxset::View::edit(st);
    let s = fx.cfg;
    let half = (b.w - 20) / 2;
    let (lx, rx) = (b.x, b.x + half + 20);
    let name = |l: &[(&'static str, &'static str)], v: &str| {
        l.iter().find(|x| x.0 == v).map(|x| x.1).unwrap_or(l[0].1)
    };
    let mut y = crate::settings::title(ui, b.x, b.y, b.w, "осадки");
    opt_btn(
        ui,
        R::new(lx, y, half, 26),
        "что идёт",
        name(MODES, &s.snow_mode),
        Act::Drop("snow_mode"),
    );
    opt_btn(
        ui,
        R::new(rx, y, half, 26),
        "кадров в секунду",
        name(FPS, &s.snow_fps.to_string()),
        Act::Drop("snow_fps"),
    );
    y += 34;
    // по сезону и по погоде: что выпало сейчас
    if matches!(s.snow_mode.as_str(), "season" | "weather") {
        let now = match kind(&fx) {
            Some((Kind::Rain, true)) => crate::i18n::tr("гроза").to_string(),
            Some((k, _)) => crate::i18n::tr(k.name()).to_string(),
            None if s.snow_mode == "weather" && st.weather.at == 0 => {
                crate::i18n::tr("погода ещё не пришла").to_string()
            }
            None => crate::i18n::tr("ничего").to_string(),
        };
        ui.text_in(
            crate::font::PX,
            R::new(b.x, y, b.w, 18),
            &format!("{}: {now}", crate::i18n::tr("сейчас")),
            ui.t.text_faint,
        );
        y += 24;
    }
    y
}
