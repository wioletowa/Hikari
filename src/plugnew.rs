// Вкладка «плагины» нового окна: список, а под раскрытым плагином — разрешения, куда поставить его
// части и его же параметры. Запуск и протокол — plugins.rs, песочница — plugbox.rs.

use crate::app::State;
use crate::font::{px, PX};
use crate::gfx::R;
use crate::plugbox::PERMS;
use crate::plugins::{granted, lang, or_id, params, wants, Plugin, Status};
use crate::setnew::{caption, card, hint, note, plate, row, switch, Kind, Row};
use crate::ui::{Act, Cur, Field, Ui};
use serde_json::Value;

const TALL: i32 = 62;

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let mut y = card(ui, st, b.x, b.y, b.w, vec![row("открыть папку плагинов", Kind::Press(Act::PlugDir))]);
    if !crate::plugbox::available() {
        y = hint(ui, R::new(b.x, y, b.w, b.h), "для плагинов нужен пакет bubblewrap: без песочницы они не запускаются");
    }
    let list = &st.plug.list;
    if list.is_empty() {
        hint(ui, R::new(b.x, y, b.w, b.h), "плагинов нет: положи в папку плагин, и он запустится сам");
        return;
    }
    for p in list {
        y = plugin(ui, st, R::new(b.x, y, b.w, 0), p);
    }
    y = note(ui, b, y, "плагины работают в песочнице: без интернета и твоих файлов, пока не разрешишь");
    ui.cv.reach = ui.cv.reach.max(y);
}

/// что с плагином: текст и плохо ли это
fn state(st: &State, p: &Plugin) -> (String, bool) {
    let on = !st.set.plugins_off.contains(&p.id);
    match &p.status {
        Status::Crashed(e) => (crate::tf!("упал: {}", "crashed: {}", e), true),
        Status::Bad(e) => (format!("plugin.toml: {e}"), true),
        _ if !on => (crate::tf!("выключен", "off"), false),
        _ if wants(st, p) => (crate::tf!("просит разрешение", "asks for a permission"), false),
        Status::Running => (lang(&p.man.description, &p.man.description_en).to_string(), false),
        Status::Off => (crate::tf!("запускается…", "starting…"), false),
    }
}

fn plugin(ui: &mut Ui, st: &State, b: R, p: &Plugin) -> i32 {
    let t = ui.t;
    let on = !st.set.plugins_off.contains(&p.id);
    let open = st.plug.opened.as_ref() == Some(&p.id);
    let r = R::new(b.x, b.y, b.w, TALL);
    plate(ui, r, true, true, if ui.hover(r) { t.surface_hi } else { t.surface });
    ui.zone(r, Act::PlugOpen(p.id.clone()), Cur::Pointer);
    let sw = R::new(r.right() - 56, r.cy() - 12, 40, 24);
    let tw = sw.x - 40 - r.x - 16;
    // имя и описание — слова плагина, их не переводим
    ui.cv.text_in(ui.f, PX, R::new(r.x + 16, r.y + 10, tw, 22), p.man.title(&p.id), t.text);
    let (text, bad) = state(st, p);
    let text = if text.is_empty() { p.id.clone() } else { crate::i18n::cap(&text) };
    ui.cv.text_in(ui.f, px(14), R::new(r.x + 16, r.y + 33, tw, 18), &text, if bad { t.alert } else { t.text_dim });
    ui.cv.icon_px(if open { "up" } else { "down" }, sw.x - 32, r.cy() - 9, 18, t.text_dim);
    switch(ui, sw, on);
    ui.zone(sw.inset(-8), Act::PlugToggle(p.id.clone()), Cur::Pointer);
    let y = r.bottom() + 12;
    if !open {
        return y;
    }
    details(ui, st, R::new(b.x + 12, y, b.w - 12, 0), p) + 6
}

fn details(ui: &mut Ui, st: &State, b: R, p: &Plugin) -> i32 {
    let mut y = b.y;
    if matches!(p.status, Status::Crashed(_) | Status::Bad(_)) {
        y = card(ui, st, b.x, y, b.w, vec![row("перезапустить", Kind::Press(Act::PlugRetry(p.id.clone())))]);
    }
    // разрешения: только те, что плагин просит, и его же словами — зачем
    let have = granted(st, p);
    let asks: Vec<(&(&str, &str, &str), &str)> = PERMS.iter().filter_map(|x| Some((x, p.man.asks(x.0)?))).collect();
    if !asks.is_empty() {
        y = caption(ui, b.x, y, b.w, "разрешения");
        let rows = asks
            .iter()
            .map(|(x, _)| Row { name: x.1, sub: x.2, kind: Kind::Toggle(have.iter().any(|h| h == x.0), Act::PlugGrant(p.id.clone(), x.0)), icon: "" })
            .collect();
        y = card(ui, st, b.x, y, b.w, rows);
        // слова самого плагина — отдельно от наших
        for (x, why) in asks.iter().filter(|a| !a.1.is_empty()) {
            y = note(ui, b, y, &crate::tf!("{}: плагин пишет «{}»", "{}: the plugin says “{}”", crate::i18n::tr_cap(x.1), why));
        }
        if have.len() > 1 && have.iter().any(|h| h == "network") && have.iter().any(|h| h == "home") {
            y = note(ui, b, y, "с обоими разрешениями плагин может отправить твои файлы в сеть");
        }
    }
    // что он видит и без разрешений
    let mut sees = vec![];
    if p.man.events.iter().any(|e| e == "notify") {
        sees.push(crate::i18n::tr("текст уведомлений"));
    }
    if p.man.events.iter().any(|e| e == "track") {
        sees.push(crate::i18n::tr("что играет"));
    }
    if p.man.launcher.as_ref().is_some_and(|l| l.prefix.is_empty()) {
        sees.push(crate::i18n::tr("всё, что набираешь в лаунчере"));
    }
    if !sees.is_empty() {
        y = note(ui, b, y, &crate::tf!("видит: {}", "sees: {}", sees.join(", ")));
    }

    let s = &st.set;
    let mut rows: Vec<Row> = vec![];
    for part in &p.man.bar {
        let m = format!("plugin:{}:{}", p.id, part.id);
        let at = [&s.bar_left, &s.bar_center, &s.bar_right].iter().position(|l| l.contains(&m)).map_or(0, |i| i as u8 + 1);
        let kind = Kind::Choice([(0, "нет"), (1, "слева"), (2, "центр"), (3, "справа")].map(|(i, n)| (n, at == i, Act::PlugPlace(m.clone(), i))).to_vec());
        rows.push(Row { name: or_id(lang(&part.name, &part.name_en), &part.id), sub: "", kind, icon: "" });
    }
    if !rows.is_empty() {
        y = caption(ui, b.x, y, b.w, "в баре");
        y = card(ui, st, b.x, y, b.w, rows);
    }
    let rows: Vec<Row> = p
        .man
        .widget
        .iter()
        .map(|part| row(or_id(lang(&part.name, &part.name_en), &part.id), Kind::Press(Act::PlugWidgetAdd(format!("{}:{}", p.id, part.id)))))
        .collect();
    if !rows.is_empty() {
        y = caption(ui, b.x, y, b.w, "поставить на рабочий стол");
        y = card(ui, st, b.x, y, b.w, rows);
    }
    if crate::features::SNAP {
        let parts = p.man.shot_tool.iter().map(|x| (x, "t")).chain(p.man.shot_action.iter().map(|x| (x, "x")));
        let rows: Vec<Row> = parts
            .map(|(part, pre)| {
                let id = format!("{pre}:plugin:{}:{}", p.id, part.id);
                let on = crate::snapbar::placed(s, &id);
                row(or_id(lang(&part.name, &part.name_en), &part.id), Kind::Toggle(on, Act::SnapSlotPlace(crate::snapbar::intern(&id))))
            })
            .collect();
        if !rows.is_empty() {
            y = caption(ui, b.x, y, b.w, "в панели скриншота");
            y = card(ui, st, b.x, y, b.w, rows);
        }
    }
    if let Some(l) = &p.man.launcher {
        let text = if l.prefix.is_empty() { crate::tf!("в лаунчере: на любой запрос", "in the launcher: any query") } else { crate::tf!("в лаунчере: запрос с «{}»", "in the launcher: queries starting with “{}”", l.prefix) };
        y = note(ui, b, y, &text);
    }
    if p.man.param.is_empty() {
        return y;
    }
    y = caption(ui, b.x, y, b.w, "параметры");
    let vals = params(st, p);
    let n = p.man.param.len();
    for (i, prm) in p.man.param.iter().enumerate() {
        let name = lang(&prm.name, &prm.name_en);
        let name = if name.is_empty() { prm.key.as_str() } else { name };
        let v = vals.get(&prm.key).cloned().unwrap_or(Value::Null);
        let act = Act::PlugParam(p.id.clone(), prm.key.clone());
        y = param(ui, st, R::new(b.x, y, b.w, 48), (i == 0, i + 1 == n), p, prm, name, &v, act);
    }
    y + 10
}

#[allow(clippy::too_many_arguments)]
fn param(ui: &mut Ui, st: &State, r: R, (first, last): (bool, bool), p: &Plugin, prm: &crate::plugins::Param, name: &str, v: &Value, act: Act) -> i32 {
    let t = ui.t;
    let press = matches!(prm.kind.as_str(), "bool" | "choice");
    plate(ui, r, first, last, if press && ui.hover(r) { t.surface_hi } else { t.surface });
    let half = r.w / 2 - 24;
    ui.cv.text_in(ui.f, PX, R::new(r.x + 16, r.y, half, r.h), &crate::i18n::cap(name), t.text);
    match prm.kind.as_str() {
        "bool" => {
            switch(ui, R::new(r.right() - 56, r.cy() - 12, 40, 24), v.as_bool().unwrap_or(false));
            ui.zone(r, act, Cur::Pointer);
        }
        "choice" => {
            ui.cv.icon_px("repeat", r.right() - 34, r.cy() - 8, 16, t.text_dim);
            let w = half.min(ui.f.width(PX, v.as_str().unwrap_or("")) + 2);
            ui.cv.text_in(ui.f, PX, R::new(r.right() - 44 - w, r.y, w, r.h), v.as_str().unwrap_or(""), t.text_dim);
            ui.zone(r, act, Cur::Pointer);
        }
        _ => {
            let editing = st.field_focus == Some("plugin_param") && st.plug_edit.as_ref().is_some_and(|(a, k)| *a == p.id && *k == prm.key);
            let f = R::new(r.right() - 10 - half, r.cy() - 17, half, 34);
            let mut now = Field::default();
            now.set(v.as_str().unwrap_or(""));
            ui.field(f, if editing { &st.plug_field } else { &now }, "Enter — сохранить", editing, false, Act::PlugField(p.id.clone(), prm.key.clone()));
        }
    }
    r.bottom() + 2
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::sample;

    const WEATHER: &str = r#"
name = "Погода"
description = "температура в баре и прогноз на столе"
exec = "main.py"
events = ["notify"]
[permissions]
network = "прогноз с open-meteo.com"
[[bar]]
id = "temp"
name = "температура"
[[widget]]
id = "card"
name = "прогноз"
[[param]]
key = "city"
name = "город"
type = "text"
default = "Москва"
[[param]]
key = "feels"
name = "ощущается как"
type = "bool"
"#;

    #[test]
    fn permissions_are_off_until_the_user_gives_them() {
        let mut st = State::new(Default::default(), Default::default());
        let mut p = sample("w", WEATHER);
        assert!(granted(&st, &p).is_empty() && wants(&st, &p));
        st.set.plugin_grants.insert("w".into(), vec!["network".into(), "home".into()]);
        // данное, но не запрошенное не действует
        assert_eq!(granted(&st, &p), ["network"]);
        assert!(!wants(&st, &p));
        p.man.permissions.clear();
        assert!(granted(&st, &p).is_empty() && !wants(&st, &p));
    }

    #[test]
    fn plugins_page() {
        for light in [false, true] {
            let mut st = State::new(Default::default(), Default::default());
            (st.set_new, st.stab, st.set.light) = (true, "plugins", light);
            st.t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, light);
            let mut bad = sample("broken", "name = \"Сломанный\"\nexec = \"x\"");
            bad.status = Status::Crashed("ModuleNotFoundError: No module named 'requests'".into());
            st.plug.list = vec![sample("w", WEATHER), sample("t", "name = \"Помодоро\"\ndescription = \"таймер на столе\"\nexec = \"x\""), bad];
            st.plug.opened = Some("w".into());
            for (w, h) in [(640, 420), (800, 1200), (1240, 848)] {
                let z = crate::setnew::tests::zones(&st, w, h);
                assert!(z.contains(&Act::PlugOpen("w".into())) && z.contains(&Act::PlugToggle("w".into())), "{w}");
                if h > 1000 {
                    for a in [Act::PlugGrant("w".into(), "network"), Act::PlugPlace("plugin:w:temp".into(), 3), Act::PlugWidgetAdd("w:card".into()), Act::PlugParam("w".into(), "feels".into()), Act::PlugField("w".into(), "city".into())] {
                        assert!(z.contains(&a), "{a:?}");
                    }
                    assert!(!z.contains(&Act::PlugGrant("w".into(), "home")), "не просит — не предлагаем");
                }
            }
        }
    }
}
