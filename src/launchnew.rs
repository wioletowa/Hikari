// Вкладка «лаунчер» нового окна: общее, курсы, перевод, калькулятор, история.
// Здесь только рисунок; значения, списки, поля и действия — в launchset.rs.

use crate::app::State;
use crate::ctlpanel::{blob, icon_mid};
use crate::font::PX;
use crate::gfx::R;
use crate::launchset::{backends, drop_spec, field, get_bool, get_i64, get_str, home_currencies, lang_name, PROVIDERS, SVCS, TABS};
use crate::setnew::{caption, card, hint, note, plate, row, switch, toggles, top_tabs, Kind, Row, LINE};
use crate::ui::{Act, Cur, Ui};
use hikari_launch::convert::currency;

const TALL: i32 = 54;

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let now = if st.lset.tab.is_empty() { "general" } else { st.lset.tab };
    let tabs: Vec<_> = TABS.iter().map(|(id, name)| (*name, now == *id, Act::LaunchTab(id))).collect();
    let b = top_tabs(ui, st, "launcher", b, &tabs);
    match now {
        "rates" => rates(ui, st, b),
        "translate" => translate(ui, st, b),
        "calc" => calc(ui, st, b),
        "history" => history(ui, st, b),
        _ => general(ui, st, b),
    }
}

fn opt<'a>(name: &'a str, sec: &'static str, key: &'static str, on: bool) -> Row<'a> {
    row(name, Kind::Toggle(on, Act::LaunchOpt(sec, key)))
}

/// строка со списком: выбранное — словами из него же
fn choice<'a>(st: &State, name: &'a str, key: &'static str) -> Row<'a> {
    let now = drop_spec(st, key).and_then(|(all, now)| all.into_iter().find(|x| x.0 == now)).map_or(String::new(), |x| x.1);
    row(name, Kind::Pick(now, Act::Drop(key)))
}

fn number<'a>(name: &'a str, v: String, path: &'static str) -> Row<'a> {
    row(name, Kind::Nudge(v, Act::LaunchNum(path, -1), Act::LaunchNum(path, 1)))
}

/// поле ввода строкой карточки; Enter сохраняет
fn entry(ui: &mut Ui, st: &State, r: R, (first, last): (bool, bool), key: &'static str, ph: &str) {
    plate(ui, r, first, last, ui.t.surface);
    field(ui, st, R::new(r.x + 10, r.cy() - 17, r.w - 20, 34), key, ph);
}

fn general(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let y = caption(ui, b.x, b.y, b.w, "что искать");
    let list = PROVIDERS
        .iter()
        .map(|(id, name)| (*name, get_bool(s, &format!("{id}.enabled"), true), Act::LaunchOpt(id, "enabled")))
        .collect();
    let y = toggles(ui, b.x, y, b.w, list);

    let v = crate::launcher::view(st);
    let y = caption(ui, b.x, y, b.w, "окно");
    let y = card(ui, st, b.x, y, b.w, vec![
        number("ширина", format!("{} px", v.width), "view.width"),
        number("строк без прокрутки", v.rows.to_string(), "view.rows"),
        choice(st, "приложения", "launcher.view.style"),
        choice(st, "где открывать", "launcher.view.place"),
        opt("описания приложений", "view", "descriptions", v.descriptions),
        opt("всегда раскрыт", "view", "always_expanded", v.always_expanded),
        opt("анимации", "view", "animations", v.anim),
    ]);

    let y = caption(ui, b.x, y, b.w, "команды");
    let y = card(ui, st, b.x, y, b.w, vec![opt("подтверждать вторым Enter", "power", "confirm", get_bool(s, "power.confirm", true))]);
    let y = caption(ui, b.x, y, b.w, "терминал для Ctrl+Enter");
    let term = hikari_launch::base::exec::default_terminal().join(" ");
    entry(ui, st, R::new(b.x, y, b.w, TALL), (true, true), "launcher.terminal", &term);
}

fn rates(ui: &mut Ui, st: &State, b: R) {
    let y = caption(ui, b.x, b.y, b.w, "мои валюты — «100 долларов» покажет в них");
    let y = currencies(ui, st, R::new(b.x, y, b.w, 0));
    let y = card(ui, st, b.x, y, b.w, vec![
        choice(st, "¥ — это", "launcher.convert.yen_symbol"),
        choice(st, "обновлять", "launcher.convert.refresh_minutes"),
    ]);
    let l = &st.lset;
    let line = if l.rates_busy {
        crate::tf!("загружаю курсы…", "fetching rates…")
    } else if let Some(e) = &l.rates_err {
        crate::tf!("не загрузились: {}", "failed: {}", e)
    } else if let Some(at) = l.rates_at {
        crate::tf!("последняя загрузка: {}", "last fetched: {}", currency::local_time(at))
    } else {
        crate::tf!("ещё не загружались", "not fetched yet")
    };
    let kind = if l.rates_busy { Kind::Value(String::new()) } else { Kind::Press(Act::LaunchDo("rates")) };
    card(ui, st, b.x, y, b.w, vec![Row { name: "обновить сейчас", sub: &line, icon: "repeat", kind }]);
}

/// карточка с валютами: щелчок убирает, последняя капсула открывает список
fn currencies(ui: &mut Ui, st: &State, b: R) -> i32 {
    let t = ui.t;
    let list = home_currencies(&st.set);
    let mut caps: Vec<(String, &str, Act)> =
        list.iter().enumerate().map(|(i, c)| (format!("{c} {}", currency::sign(c)), "close", Act::LaunchCurDel(i))).collect();
    // последнюю валюту убрать нельзя
    if let [only] = &mut caps[..] {
        only.1 = "";
    }
    caps.push((crate::i18n::tr_cap("добавить").into(), "plus", Act::Drop("launcher.cur_add")));
    let (mut x, mut y) = (b.x + 14, b.y + 12);
    let mut at = vec![];
    for (name, icon, act) in caps {
        let w = ui.f.width(PX, &name) + if icon.is_empty() { 28 } else { 46 };
        if x + w > b.right() - 14 && x > b.x + 14 {
            (x, y) = (b.x + 14, y + 38);
        }
        at.push((R::new(x, y, w, 30), name, icon, act));
        x += w + 8;
    }
    let r = R::new(b.x, b.y, b.w, y + 30 + 12 - b.y);
    plate(ui, r, true, true, t.surface);
    for (c, name, icon, act) in at {
        let hot = !icon.is_empty() && ui.hover(c);
        blob(ui, c, 15, if hot { t.dim } else { t.border });
        ui.cv.text_in(ui.f, PX, R::new(c.x + 14, c.y, c.w - 14, c.h), &name, t.text);
        if !icon.is_empty() {
            ui.cv.icon_px(icon, c.right() - 26, c.y + 8, 14, if hot { t.text_hi } else { t.text_dim });
            ui.zone(c, act, Cur::Pointer);
        }
    }
    r.bottom() + 12
}

fn translate(ui: &mut Ui, st: &State, b: R) {
    let (t, s) = (ui.t, &st.set);
    let y = caption(ui, b.x, b.y, b.w, "языки");
    let y = card(ui, st, b.x, y, b.w, vec![
        choice(st, "кириллицу — на", "launcher.translate.default_target"),
        choice(st, "остальное — на", "launcher.translate.fallback_target"),
    ]);
    let dt = lang_name(&get_str(s, "translate.default_target", "en"));
    let ft = lang_name(&get_str(s, "translate.fallback_target", "ru"));
    let text = crate::tf!("если язык не назван: «tr привет» → {dt}, «tr hello» → {ft}", "when no language is named: «tr привет» → {dt}, «tr hello» → {ft}");
    let y = note(ui, b, y, &text);
    let y = card(ui, st, b.x, y, b.w, vec![
        opt("переводить длинный текст сразу", "translate", "auto", get_bool(s, "translate.auto", false)),
        choice(st, "ждать ответа", "launcher.translate.timeout_ms"),
    ]);
    let y = note(ui, b, y, "сразу — от четырёх слов, если ничего не нашлось. Такой текст уходит в сервис перевода");

    let mut y = caption(ui, b.x, y, b.w, "сервисы");
    // включённые — в своём порядке, за ними выключенные
    let order = backends(s);
    let mut list: Vec<usize> = order.iter().filter_map(|id| SVCS.iter().position(|x| x.0 == id)).collect();
    list.extend((0..SVCS.len()).filter(|i| !order.iter().any(|x| x == SVCS[*i].0)));
    for (n, &i) in list.iter().enumerate() {
        let (id, name, need) = SVCS[i];
        let pos = order.iter().position(|x| x == id);
        // что сервису нужно — под ним, у включённого
        let fields: &[(&'static str, &str)] = match id {
            _ if pos.is_none() => &[],
            "deepl" => &[("launcher.deepl.key", "ключ API (…:fx — бесплатный)")],
            "libretranslate" => &[("launcher.libre.url", "https://…"), ("launcher.libre.key", "ключ, если нужен")],
            "lingva" => &[("launcher.lingva.url", "https://lingva.ml")],
            "yandex" => &[("launcher.yandex.key", "ключ API"), ("launcher.yandex.folder", "каталог (b1g…)")],
            _ => &[],
        };
        let end = n + 1 == list.len();
        let r = R::new(b.x, y, b.w, TALL);
        plate(ui, r, n == 0, end && fields.is_empty(), if ui.hover(r) { t.surface_hi } else { t.surface });
        ui.zone(r, Act::LaunchSvcOn(i), Cur::Pointer);
        switch(ui, R::new(r.right() - 56, r.cy() - 12, 40, 24), pos.is_some());
        let mut right = r.right() - 68;
        if let Some(p) = pos {
            for (icon, d, live) in [("down", 1, p + 1 < order.len()), ("up", -1, p > 0)] {
                right -= 32;
                if !live {
                    continue;
                }
                let c = R::new(right, r.cy() - 15, 30, 30);
                if ui.hover(c) {
                    blob(ui, c, 15, t.dim);
                }
                icon_mid(ui, c, icon, 18, t.text_hi);
                ui.zone(c, Act::LaunchSvcMove(i, d), Cur::Pointer);
            }
        }
        let label = pos.map_or(name.to_string(), |p| format!("{}. {name}", p + 1));
        let w = right - r.x - 24;
        ui.text_in(PX, R::new(r.x + 16, r.y + 7, w, 20), &label, t.text);
        ui.text_in(PX, R::new(r.x + 16, r.y + 27, w, 20), need, t.text_dim);
        y += TALL + 2;
        for (k, (key, ph)) in fields.iter().enumerate() {
            entry(ui, st, R::new(b.x, y, b.w, TALL), (false, end && k + 1 == fields.len()), key, crate::i18n::tr(ph));
            y += TALL + 2;
        }
    }
    note(ui, b, y + 10, "по порядку: следующий отвечает, если прежний не смог");
}

fn calc(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let digits = get_i64(s, "calc.precision", 10);
    let y = card(ui, st, b.x, b.y, b.w, vec![
        number("значащих цифр", digits.to_string(), "calc.precision"),
        choice(st, "разделитель", "launcher.calc.decimal"),
    ]);
    // пример — тем же форматом, что в лаунчере
    let comma = match get_str(s, "calc.decimal", "").as_str() {
        "." => false,
        "," => true,
        _ => hikari_launch::base::number::locale_uses_comma(),
    };
    let pi = hikari_launch::base::number::format_number(std::f64::consts::PI * 1000.0, digits as usize, comma, true);
    let y = note(ui, b, y, &crate::tf!("пример: 1000π = {pi}", "example: 1000π = {pi}"));
    let text = crate::tf!("Enter копирует число с точкой — его поймёт любая программа", "Enter copies the number with a dot, which any program understands");
    note(ui, b, y, &text);
}

fn history(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let y = caption(ui, b.x, b.y, b.w, "чаще всего запускаешь");
    let at = R::new(b.x, y, b.w, b.h);
    let Some(e) = st.launch.engine() else {
        hint(ui, at, &crate::tf!("загружаю…", "loading…"));
        return;
    };
    let top = e.history().top(10);
    if top.is_empty() {
        hint(ui, at, &crate::tf!("пока пусто — история копится с запусками из лаунчера", "empty for now: it grows as you launch things"));
        return;
    }
    let max = top[0].1.max(1);
    let name_w = b.w * 9 / 20;
    let mut y = y;
    for (i, (key, n)) in top.iter().enumerate() {
        let r = R::new(b.x, y, b.w, LINE);
        plate(ui, r, i == 0, i + 1 == top.len(), t.surface);
        let item = e.item(key);
        let c = R::new(r.x + 14, r.cy() - 12, 24, 24);
        let img = match item.map(|it| &it.icon) {
            Some(hikari_launch::Icon::Name(name)) => ui.ic.app(name, 24),
            Some(hikari_launch::Icon::Path(p)) => ui.ic.file(p, 24),
            _ => None,
        };
        match img {
            Some(img) => ui.cv.image(&img, c.x, c.y, 1.0),
            None => icon_mid(ui, c, "term", 20, t.text_dim),
        }
        let title = item.map_or_else(|| key.trim_end_matches(".desktop").to_string(), |it| it.title.clone());
        // имена программ — как есть
        ui.cv.text_in(ui.f, PX, R::new(r.x + 50, r.y, name_w - 50, r.h), &title, t.text);
        // полоса — доля от самого частого
        let bar = R::new(r.x + name_w + 8, r.cy() - 4, r.w - name_w - 8 - 64, 8);
        blob(ui, bar, 4, t.border);
        let w = (bar.w as i64 * *n as i64 / max as i64) as i32;
        blob(ui, R::new(bar.x, bar.y, w.max(bar.h), bar.h), 4, if i == 0 { t.red } else { t.text_dim });
        ui.cv.text_right(ui.f, PX, R::new(bar.right(), r.y, r.right() - 16 - bar.right(), r.h), &n.to_string(), t.text);
        y += LINE + 2;
    }
    let (total, distinct) = e.history().totals();
    let sub = crate::tf!("всего {total} запусков, {distinct} разных", "{total} launches of {distinct} things");
    let name = if st.lset.clear_armed { "точно? нажми ещё раз" } else { "сбросить счётчики" };
    card(ui, st, b.x, y + 10, b.w, vec![Row { name, sub: &sub, icon: "trash", kind: Kind::Press(Act::LaunchDo("clear")) }]);
}
