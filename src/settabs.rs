// Прежнее окно настроек: простые вкладки, которых в новом (setnew.rs) ещё нет: блокировка, место и
// погода, язык и службы, остатки анимаций, OSD и плееров. Клики — setclick.rs.

use crate::app::State;
use crate::font::PX;
use crate::gfx::R;
use crate::settings::{num_btn, opt_btn, title};
use crate::ui::{Act, Tone, Ui};

/// образцы курсора: стрелка, рука, текст, ожидание, перенос, размер
pub(crate) const SHAPES: [&[&str]; 6] = [
    &["default", "left_ptr", "arrow"],
    &["pointer", "hand2", "hand1", "pointing_hand"],
    &["text", "xterm", "ibeam"],
    &["wait", "watch", "progress", "left_ptr_watch"],
    &["move", "fleur", "all-scroll", "grabbing"],
    &[
        "nwse-resize",
        "size_fdiag",
        "bottom_right_corner",
        "se-resize",
    ],
];

/// от анимаций осталось размытие: рисует его компоновщик (ext-background-effect), если оно включено
/// в его конфиге
pub(crate) fn tab_anim(ui: &mut Ui, st: &State, b: R) {
    let y = title(ui, b.x, b.y, b.w, "панели");
    ui.toggle(R::new(b.x, y, b.w, 26), "размытие под панелями", "", st.set.blur_shell, Act::SBool("blur_shell"));
}

pub(crate) fn tab_system(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let (lx, rx) = (b.x, b.x + half + 20);
    let mut y = title(ui, b.x, b.y, b.w, "простой");
    let mins = |m: u32| {
        if m == 0 {
            "никогда".to_string()
        } else {
            crate::tf!("{m} мин", "{m} min")
        }
    };
    ui.slider(
        R::new(lx, y, half, 40),
        "заблокировать через",
        s.lock_after as f32 / 60.0,
        &mins(s.lock_after),
        12,
        Act::SSlider("lock_after", 0.0, 60.0, 20),
    );
    ui.slider(
        R::new(rx, y, half, 40),
        "погасить экран через",
        s.screen_off_after as f32 / 60.0,
        &mins(s.screen_off_after),
        12,
        Act::SSlider("screen_off_after", 0.0, 60.0, 20),
    );
    y += 52;
    y = title(ui, b.x, y, b.w, "сейчас");
    let bw = (b.w - 12) / 3;
    for (i, (label, icon, act)) in [
        ("заблокировать", "lock", Act::SCycle("do_lock")),
        ("процессы", "cpu", Act::SysMon),
        ("перечитать", "reboot", Act::SCycle("reload")),
    ]
    .into_iter()
    .enumerate()
    {
        ui.button(
            R::new(b.x + i as i32 * (bw + 6), y, bw, 28),
            label,
            icon,
            Tone::Plain,
            false,
            true,
            act,
        );
    }
    crate::screen_time_ui::draw_settings(ui, st, R::new(b.x, y + 46, b.w, (b.bottom() - y - 46).max(0)));
}

/// одно место на всё: ночной свет по солнцу и погода
pub(crate) fn tab_place(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let (lx, rx) = (b.x, b.x + half + 20);
    // ночной свет: wlsunset; по координатам — от заката до восхода, иначе по часам
    let mut y = title(ui, b.x, b.y, b.w, "ночной свет: по солнцу или по часам");
    let has = crate::proc::which("wlsunset");
    ui.toggle(
        R::new(lx, y, half, 40),
        "теплее вечером",
        if has {
            "ночной режим экрана через wlsunset"
        } else {
            "нужен wlsunset"
        },
        s.night,
        Act::SBool("night"),
    );
    num_btn(
        ui,
        R::new(rx, y + 6, half, 26),
        "температура, K",
        s.num("night_temp"),
        "night_temp",
    );
    y += 46;
    // координаты есть — по закату и восходу, часы тогда не нужны
    let gf = st.field_focus == Some("night_geo");
    let by_sun = crate::night::geo(&s.night_geo).is_some();
    ui.field(
        R::new(lx, y, half, 26),
        &st.geo_field,
        if s.night_geo.is_empty() {
            "широта, долгота — по солнцу"
        } else {
            &s.night_geo
        },
        gf,
        false,
        Act::SField("night_geo"),
    );
    if by_sun {
        ui.text_in(
            PX,
            R::new(rx + 8, y, half - 8, 26),
            "по закату и восходу",
            ui.t.text_faint,
        );
    } else {
        let qw = (half - 8) / 2;
        num_btn(
            ui,
            R::new(rx, y, qw, 26),
            "с",
            s.num("night_on_h"),
            "night_on_h",
        );
        num_btn(
            ui,
            R::new(rx + qw + 8, y, qw, 26),
            "до",
            s.num("night_off_h"),
            "night_off_h",
        );
    }
    y += 40;
    // погода — вкладка панели управления, осадки на обоях и часы за объектом
    y = title(ui, b.x, y, b.w, "погода");
    let wf = st.field_focus == Some("weather_city");
    ui.field(
        R::new(lx, y, half, 26),
        &st.weather_field,
        if s.weather_city.is_empty() {
            "город или широта, долгота"
        } else {
            &s.weather_city
        },
        wf,
        false,
        Act::SField("weather_city"),
    );
    opt_btn(
        ui,
        R::new(rx, y, half, 26),
        "единицы",
        if s.weather_units == "f" {
            "°F, mph"
        } else {
            "°C, м/с"
        },
        Act::SCycle("weather_units"),
    );
}

/// плашка плеера в обзоре — всё, что осталось от «плееров»
pub(crate) fn tab_media(ui: &mut Ui, st: &State, b: R) {
    overview_player(ui, st, b);
}

/// язык, фоновые службы и файл настроек
pub(crate) fn tab_svc(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let (lx, rx) = (b.x, b.x + half + 20);
    let mut y = title(ui, b.x, b.y, b.w, "язык");
    let lang = match s.lang.as_str() {
        "ru" => "Русский", // i18n-ok: name of the language
        "en" => "English",
        _ => "авто",
    };
    opt_btn(ui, R::new(lx, y, half, 26), "язык", lang, Act::Drop("lang"));
    y += 40;
    y = title(ui, b.x, y, b.w, "службы");
    ui.toggle(
        R::new(lx, y, half, 26),
        "сервер уведомлений",
        "",
        s.agent_notif,
        Act::SBool("agent_notif"),
    );
    ui.toggle(
        R::new(rx, y, half, 26),
        "трей",
        "",
        s.agent_tray,
        Act::SBool("agent_tray"),
    );
}

/// от OSD остался отступ: места и время — в новом окне
pub(crate) fn tab_osd(ui: &mut Ui, st: &State, b: R) {
    let y = title(ui, b.x, b.y, b.w, "OSD");
    num_btn(ui, R::new(b.x, y, (b.w - 20) / 2, 26), "отступ", st.set.num("osd_offset"), "osd_offset");
}

/// плашка плеера в обзоре niri (ovmedia.rs)
fn overview_player(ui: &mut Ui, st: &State, b: R) -> i32 {
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let mut y = title(ui, b.x, b.y, b.w, "плеер в обзоре");
    let (lx, rx) = (b.x, b.x + half + 20);
    ui.toggle(
        R::new(lx, y, half, 26),
        "показывать",
        "",
        s.ovm,
        Act::SBool("ovm"),
    );
    ui.toggle(
        R::new(rx, y, half, 26),
        "оставлять на паузе",
        "",
        s.ovm_paused,
        Act::SBool("ovm_paused"),
    );
    y += 34;
    ui.toggle(
        R::new(lx, y, half, 26),
        "обложка",
        "",
        s.ovm_art,
        Act::SBool("ovm_art"),
    );
    ui.toggle(
        R::new(rx, y, half, 26),
        "перемотка",
        "",
        s.ovm_seek,
        Act::SBool("ovm_seek"),
    );
    y += 34;
    ui.toggle(
        R::new(lx, y, half, 26),
        "громкость",
        "",
        s.ovm_vol,
        Act::SBool("ovm_vol"),
    );
    ui.toggle(
        R::new(rx, y, half, 26),
        "выбор плеера",
        "",
        s.ovm_players,
        Act::SBool("ovm_players"),
    );
    y += 34;
    ui.toggle(
        R::new(lx, y, half, 26),
        "на пустом рабочем столе",
        "",
        s.ovm_desk,
        Act::SBool("ovm_desk"),
    );
    y += 34;
    let name =
        |l: &[(&str, &'static str)], v: &str| l.iter().find(|x| x.0 == v).map_or(l[0].1, |x| x.1);
    opt_btn(
        ui,
        R::new(b.x, y, b.w, 26),
        "где",
        name(crate::ovmedia::SIDES, &s.ovm_side),
        Act::Drop("ovm_side"),
    );
    y += 32;
    opt_btn(
        ui,
        R::new(b.x, y, b.w, 26),
        "ширина",
        name(crate::ovmedia::WIDTHS, &s.ovm_width),
        Act::Drop("ovm_width"),
    );
    y += 34;
    ui.slider(
        R::new(b.x, y, b.w, 40),
        "отступ от бара или края",
        s.ovm_gap as f32 / 120.0,
        &format!("{} px", s.ovm_gap),
        12,
        Act::SSlider("ovm_gap", 0.0, 120.0, 12),
    );
    y + 40
}

