// Вкладки «система» нового окна: Wi-Fi, Bluetooth, блокировка, место и погода, игры, язык и службы.
// Здесь только рисунок; действия — в setclick.rs, click.rs и net.rs.

use crate::app::State;
use crate::ctlpanel::{blob, icon_mid};
use crate::font::PX;
use crate::gfx::R;
use crate::net::{BtDev, WifiNet};
use crate::setnew::{caption, card, flag, hint, note, pill, plate, row, switch, Kind, Row, LINE};
use crate::ui::{Act, Cur, Field, Ui};

const TALL: i32 = 54;
/// высота поля пароля — как в окошке панели (quick.rs)
const PASS: i32 = crate::quick::PASS;

/// строка с полем справа; Enter сохраняет. Не в фокусе — в подсказке то, что сейчас
fn entry(ui: &mut Ui, st: &State, r: R, ends: (bool, bool), name: &str, (f, key): (&Field, &'static str), ph: &str) {
    let t = ui.t;
    plate(ui, r, ends.0, ends.1, t.surface);
    let w = (r.w * 3 / 5).min(360);
    ui.text_in(PX, R::new(r.x + 16, r.y, r.w - w - 34, r.h), name, t.text);
    ui.field(R::new(r.right() - 10 - w, r.cy() - 16, w, 32), f, ph, st.field_focus == Some(key), false, Act::SField(key));
}

// ── Wi-Fi ───────────────────────────────────────────────────────────────────

pub fn wifi(ui: &mut Ui, st: &State, b: R) {
    let s = &st.net;
    if s.loaded && !s.wifi_present {
        hint(ui, b, "Wi-Fi не найден: в машине нет адаптера или не запущен NetworkManager");
        return;
    }
    let mut rows = vec![row("Wi-Fi", Kind::Toggle(s.wifi_on, Act::Wifi(!s.wifi_on)))];
    if s.wifi_on {
        rows.push(row("искать сети", Kind::Press(Act::WifiRescan)));
    }
    rows.push(row("все подключения", Kind::Press(Act::NetEditor)));
    let mut y = card(ui, st, b.x, b.y, b.w, rows);
    if !s.msg.is_empty() {
        // пока идёт подключение — это ход дела, потом — причина отказа
        let ink = if s.busy { ui.t.text_dim } else { ui.t.alert };
        ui.text_in(PX, R::new(b.x + 16, y - 4, b.w - 32, 20), &s.msg, ink);
        y += 26;
    }
    if !s.wifi_on {
        if s.loaded {
            note(ui, b, y, "выключен: сети появятся, когда включишь");
        } else {
            note(ui, b, y, "ищу сети…");
        }
        return;
    }
    // имена сетей скрыты настройкой — видно только то, что под мышью
    let hide = st.auto_quiet();
    if !st.wifi_target.is_empty() {
        let c = R::new(b.x, y, b.w, PASS);
        let fill = ui.t.surface;
        plate(ui, c, true, true, fill);
        let title = if hide {
            crate::i18n::tr_cap("пароль").to_string()
        } else {
            crate::tf!("Пароль от {}", "Password for {}", st.wifi_target)
        };
        crate::quick::pass_card(ui, st, c, &title);
        y += PASS + 12;
    }
    let list = crate::quick::nets(st);
    if list.is_empty() {
        hint(ui, R::new(b.x, y, b.w, b.h), if s.loaded { "сетей не видно" } else { "ищу сети…" });
        return;
    }
    for (name, active) in [("подключена", true), ("сети", false)] {
        let group: Vec<&WifiNet> = list.iter().copied().filter(|n| n.active == active).collect();
        if group.is_empty() {
            continue;
        }
        y = caption(ui, b.x, y, b.w, name);
        let n = group.len();
        for (i, net) in group.into_iter().enumerate() {
            let r = R::new(b.x, y, b.w, TALL);
            network(ui, st, net, r, (i == 0, i + 1 == n), !hide || ui.hover(r));
            y += TALL + 2;
        }
        y += 10;
    }
    ui.cv.reach = ui.cv.reach.max(y);
}

/// строка сети: значок (замок — нужен пароль), имя, под ним состояние и сигнал; справа — кнопка
fn network(ui: &mut Ui, st: &State, net: &WifiNet, r: R, ends: (bool, bool), seen: bool) {
    let t = ui.t;
    plate(ui, r, ends.0, ends.1, t.surface);
    let k = R::new(r.x + 12, r.cy() - 16, 32, 32);
    blob(ui, k, 16, if net.active { t.red } else { t.surface_hi });
    let icon = if net.secure && !net.known { "lock" } else { "wifi" };
    icon_mid(ui, k, icon, 18, if net.active { t.on_accent } else { t.text_hi });
    let what = if net.active { "отключить" } else { "подключить" };
    let w = ui.w(PX, what) + 28;
    let right = r.right() - 12;
    pill(ui, R::new(right - w, r.cy() - 15, w, 30), what, false, !st.net.busy, Act::WifiNet(net.ssid.clone()));
    let (x, tw) = (k.right() + 12, right - w - 12 - k.right() - 12);
    // имя сети — как есть
    let name = if seen { net.ssid.as_str() } else { "••••••••" };
    ui.cv.text_in(ui.f, PX, R::new(x, r.y + 7, tw, 20), name, t.text);
    let sub = match (net.active, net.known, net.secure) {
        (true, ..) => crate::tf!("подключено · {} %", "connected · {} %", net.signal),
        (_, true, _) => crate::tf!("сохранена · {} %", "saved · {} %", net.signal),
        (_, _, true) => crate::tf!("с паролем · {} %", "password · {} %", net.signal),
        _ => crate::tf!("открытая · {} %", "open · {} %", net.signal),
    };
    ui.cv.text_in(ui.f, PX, R::new(x, r.y + 27, tw, 20), &crate::i18n::cap(&sub), t.text_dim);
}

// ── Bluetooth ───────────────────────────────────────────────────────────────

pub fn bt(ui: &mut Ui, st: &State, b: R) {
    let s = &st.bt;
    if !s.present {
        hint(ui, b, "адаптер не найден: в машине нет bluetooth или не запущена служба (systemctl enable --now bluetooth)");
        return;
    }
    let mut rows = vec![
        row("Bluetooth", Kind::Toggle(s.powered, Act::BtPower(!s.powered))),
        Row {
            name: "подключать при включении",
            sub: "к доверенным устройствам — само",
            icon: "",
            kind: Kind::Toggle(st.set.bt_connect_on, Act::BtConnectOn),
        },
    ];
    if s.powered {
        // идёт поиск — нажимать нечего
        rows.push(if s.discovering { row("ищу рядом…", Kind::Value(String::new())) } else { row("искать устройства", Kind::Press(Act::BtScan)) });
    }
    let mut y = card(ui, st, b.x, b.y, b.w, rows);
    if !s.msg.is_empty() {
        let ink = ui.t.alert;
        ui.text_in(PX, R::new(b.x + 16, y - 4, b.w - 32, 20), &crate::tf!("не вышло: {}", "failed: {}", s.msg), ink);
        y += 26;
    }
    if !s.powered {
        note(ui, b, y, "выключен: устройства появятся, когда включишь");
        return;
    }
    type Group<'a> = (&'a str, fn(&BtDev) -> bool);
    let groups: [Group<'_>; 3] = [
        ("подключены", |d| d.connected),
        ("сопряжены", |d| d.paired && !d.connected),
        ("рядом", |d| !d.paired && !d.connected),
    ];
    for (name, keep) in groups {
        let list: Vec<&BtDev> = s.devices.iter().filter(|d| keep(d)).take(16).collect();
        if list.is_empty() && name != "рядом" {
            continue;
        }
        y = caption(ui, b.x, y, b.w, name);
        if list.is_empty() {
            let text = if s.discovering { "ищу… поднеси устройство и включи на нём сопряжение" } else { "никого: нажми «искать устройства»" };
            y = hint(ui, R::new(b.x, y, b.w, b.h), text);
        }
        let n = list.len();
        for (i, d) in list.into_iter().enumerate() {
            device(ui, st, d, R::new(b.x, y, b.w, TALL), (i == 0, i + 1 == n));
            y += TALL + 2;
        }
        y += 10;
    }
}

/// строка устройства: значок, имя, под ним состояние; справа — подключить или отключить и «забыть»
fn device(ui: &mut Ui, st: &State, d: &BtDev, r: R, ends: (bool, bool)) {
    let t = ui.t;
    let busy = st.bt.busy == d.path;
    plate(ui, r, ends.0, ends.1, t.surface);
    let k = R::new(r.x + 12, r.cy() - 16, 32, 32);
    blob(ui, k, 16, if d.connected { t.red } else { t.surface_hi });
    icon_mid(ui, k, crate::net::bt_icon(&d.icon, &d.name), 18, if d.connected { t.on_accent } else { t.text_hi });
    let what = match (busy, d.connected, d.paired) {
        (true, ..) => "подождите…",
        (_, true, _) => "отключить",
        (_, _, true) => "подключить",
        _ => "сопрячь",
    };
    let mut right = r.right() - 12;
    if d.paired {
        let c = R::new(right - 30, r.cy() - 15, 30, 30);
        let hot = !busy && ui.hover(c);
        blob(ui, c, 15, if hot { t.dim } else { t.border });
        icon_mid(ui, c, "trash", 16, if busy { t.text_faint } else { t.text_hi });
        if !busy {
            ui.zone(c, Act::BtForget(d.path.clone()), Cur::Pointer);
        }
        right = c.x - 8;
    }
    let w = ui.w(PX, what) + 28;
    pill(ui, R::new(right - w, r.cy() - 15, w, 30), what, false, !busy, Act::BtDev(d.path.clone()));
    let (x, tw) = (k.right() + 12, right - w - 12 - k.right() - 12);
    // имя устройства — как есть
    if !d.paired && !busy {
        ui.cv.text_in(ui.f, PX, R::new(x, r.y, tw, r.h), &d.name, t.text);
        return;
    }
    ui.cv.text_in(ui.f, PX, R::new(x, r.y + 7, tw, 20), &d.name, t.text);
    let low = d.connected && d.battery.is_some_and(|p| p <= 15);
    let sub = crate::i18n::cap(&crate::btsheet::note(st, d)).to_string();
    ui.cv.text_in(ui.f, PX, R::new(x, r.y + 27, tw, 20), &sub, if low { t.alert } else { t.text_dim });
}

// ── блокировка ──────────────────────────────────────────────────────────────

pub fn lock(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let mins = |m: u32, key| {
        let text = if m == 0 { crate::i18n::tr_cap("никогда").to_string() } else { crate::tf!("{m} мин", "{m} min") };
        Kind::Slider(m as f32 / 60.0, text, Act::SSlider(key, 0.0, 60.0, 20))
    };
    let y = caption(ui, b.x, b.y, b.w, "простой");
    let y = card(ui, st, b.x, y, b.w, vec![
        row("заблокировать через", mins(s.lock_after, "lock_after")),
        row("погасить экран через", mins(s.screen_off_after, "screen_off_after")),
    ]);
    let y = caption(ui, b.x, y, b.w, "сейчас");
    card(ui, st, b.x, y, b.w, vec![
        Row { name: "заблокировать", sub: "", icon: "lock", kind: Kind::Press(Act::SCycle("do_lock")) },
        Row { name: "процессы", sub: "", icon: "cpu", kind: Kind::Press(Act::SysMon) },
        Row { name: "перечитать", sub: "", icon: "reboot", kind: Kind::Press(Act::SCycle("reload")) },
    ]);
}

// ── место и погода ──────────────────────────────────────────────────────────

pub fn place(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let y = caption(ui, b.x, b.y, b.w, "ночной свет");
    let sub = if crate::proc::which("wlsunset") { "ночной режим экрана через wlsunset" } else { "нужен wlsunset" };
    let y = card(ui, st, b.x, y, b.w, vec![
        Row { name: "теплее вечером", sub, icon: "", kind: Kind::Toggle(s.night, Act::SBool("night")) },
        row("температура, K", Kind::Step(s.num("night_temp").to_string(), "night_temp")),
    ]);
    // координаты есть — по закату и восходу, часы тогда не нужны
    let by_sun = crate::night::geo(&s.night_geo).is_some();
    let ph = if s.night_geo.is_empty() { "широта, долгота" } else { &s.night_geo };
    entry(ui, st, R::new(b.x, y, b.w, LINE + 6), (true, true), "координаты", (&st.geo_field, "night_geo"), ph);
    let mut y = y + LINE + 18;
    if by_sun {
        y = note(ui, b, y, "по закату и восходу");
    } else {
        y = note(ui, b, y, "с координатами — по закату и восходу, без них — по часам");
        y = card(ui, st, b.x, y, b.w, vec![
            row("включать в", Kind::Step(format!("{:02}:00", s.num("night_on_h")), "night_on_h")),
            row("выключать в", Kind::Step(format!("{:02}:00", s.num("night_off_h")), "night_off_h")),
        ]);
    }
    // погода — вкладка панели управления, осадки на обоях и часы за объектом
    let y = caption(ui, b.x, y, b.w, "погода");
    let ph = if s.weather_city.is_empty() { "город или широта, долгота" } else { &s.weather_city };
    entry(ui, st, R::new(b.x, y, b.w, LINE + 6), (true, false), "город", (&st.weather_field, "weather_city"), ph);
    let f = s.weather_units == "f";
    let r = R::new(b.x, y + LINE + 8, b.w, LINE);
    // вторая строка той же карточки
    let t = ui.t;
    plate(ui, r, false, true, t.surface);
    ui.text_in(PX, R::new(r.x + 16, r.y, r.w / 2, r.h), "единицы", t.text);
    let mut right = r.right() - 12;
    for (name, on) in [("°F, mph", f), ("°C, м/с", !f)] {
        let w = ui.w(PX, name) + 28;
        let c = R::new(right - w, r.cy() - 15, w, 30);
        pill(ui, c, name, on, true, if on { Act::Block } else { Act::SCycle("weather_units") });
        right = c.x - 8;
    }
}

// ── игры ────────────────────────────────────────────────────────────────────

pub fn games(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let y = card(ui, st, b.x, b.y, b.w, vec![flag("не беспокоить", s.game_dnd, "game_dnd")]);
    let y = note(ui, b, y, "уведомления — молча в историю, пока игра или окно на весь экран в фокусе");
    let y = caption(ui, b.x, y, b.w, "что считать игрой");
    let r = R::new(b.x, y, b.w, TALL);
    plate(ui, r, true, true, ui.t.surface);
    let shown = (&st.game_field, "свои игры: app-id через запятую, osu!, minecraft*", st.field_focus == Some("game_apps"), false);
    crate::wallnew::line(ui, r, shown, Act::SField("game_apps"), "применить", st.game_field.text.trim() != s.game_apps, "game_apply");
    let text = crate::tf!(
        "Steam и gamescope — всегда. app-id окна видно в «{}»",
        "Steam and gamescope always. A window's app-id is in «{}»",
        crate::wm::APPID_HINT
    );
    let y = note(ui, b, r.bottom() + 12, &text);
    let y = caption(ui, b.x, y, b.w, "выбрать из приложений");
    apps(ui, st, R::new(b.x, y, b.w, b.h));
}

/// поиск и под ним программы переключателями
fn apps(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let q = st.game.search.text.trim().to_lowercase();
    let hit = |v: &str| v.to_lowercase().contains(&q);
    let list: Vec<_> = st
        .apps
        .iter()
        .filter(|a| q.is_empty() || hit(&a.name) || hit(&a.wm_class) || hit(&a.id) || q.contains('.') && hit(&format!("{}.desktop", a.id)))
        .collect();
    let top = R::new(b.x, b.y, b.w, TALL);
    plate(ui, top, true, false, t.surface);
    let focus = st.field_focus == Some("game_search");
    ui.field(R::new(top.x + 10, top.cy() - 17, top.w - 20, 34), &st.game.search, "название, .desktop или класс окна", focus, false, Act::SField("game_search"));
    let mut y = top.bottom() + 2;
    if list.is_empty() {
        let r = R::new(b.x, y, b.w, LINE);
        plate(ui, r, false, true, t.surface);
        ui.text_in(PX, R::new(r.x + 16, r.y, r.w - 32, r.h), "нет подходящих приложений", t.text_dim);
        return;
    }
    let clip = ui.cv.clip_rect();
    let n = list.len();
    for (i, app) in list.into_iter().enumerate() {
        let r = R::new(b.x, y, b.w, TALL);
        y += TALL + 2;
        // строки за краем окна: ни значков с диска, ни зон
        if r.bottom() <= clip.y || r.y >= clip.bottom() {
            continue;
        }
        plate(ui, r, false, i + 1 == n, if ui.hover(r) { t.surface_hi } else { t.surface });
        let k = R::new(r.x + 12, r.cy() - 16, 32, 32);
        if ui.ic.has_app(&app.icon) {
            ui.app_icon(&app.icon, k.x + 2, k.y + 2, 28, 1.0);
        } else {
            blob(ui, k, 16, t.surface_hi);
            icon_mid(ui, k, "grid", 16, t.text_hi);
        }
        let sub = if app.wm_class.is_empty() || app.wm_class == app.id {
            format!("{}.desktop", app.id)
        } else {
            format!("{}.desktop · {}", app.id, app.wm_class)
        };
        // имена программ — как есть
        let (x, w) = (k.right() + 12, r.right() - k.right() - 12 - 68);
        ui.cv.text_in(ui.f, PX, R::new(x, r.y + 7, w, 20), &app.name, t.text);
        ui.cv.text_in(ui.f, PX, R::new(x, r.y + 27, w, 20), &sub, t.text_dim);
        switch(ui, R::new(r.right() - 56, r.cy() - 12, 40, 24), st.set.game_desktops.contains(&app.id));
        ui.zone(r, Act::SGame(app.id.clone()), Cur::Pointer);
    }
    ui.cv.reach = ui.cv.reach.max(y);
}

// ── язык и службы ───────────────────────────────────────────────────────────

pub fn svc(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let lang = match s.lang.as_str() {
        "ru" => "Русский", // i18n-ok: name of the language
        "en" => "English",
        _ => crate::i18n::tr_cap("авто"),
    };
    let y = card(ui, st, b.x, b.y, b.w, vec![row("язык", Kind::Pick(lang.to_string(), Act::Drop("lang")))]);
    let y = caption(ui, b.x, y, b.w, "службы");
    card(ui, st, b.x, y, b.w, vec![
        flag("сервер уведомлений", s.agent_notif, "agent_notif"),
        flag("трей", s.agent_tray, "agent_tray"),
    ]);
}
