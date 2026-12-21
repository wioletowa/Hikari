// Глубокие ссылки на реальные элементы вкладок. Индекс не запускает отрисовку, проба
// геометрии нужна один раз, только после выбора результата. Ключи действий не переводятся.
use crate::app::{App, State};
use crate::gfx::R;
use crate::ui::{Act, Ui};

#[derive(Clone, Copy)]
pub struct Entry {
    pub tab: &'static str,
    pub sub: &'static str,
    pub key: &'static str,
    ru: &'static str,
    en: &'static str,
}

macro_rules! entries {
    ($($tab:literal / $sub:literal { $($key:literal => $ru:literal ; $en:literal ,)* })*) => {
        pub const ENTRIES: &[Entry] = &[$($(Entry {
            tab: $tab, sub: $sub, key: $key, ru: $ru, en: $en
        },)*)*];
    };
}

entries! {
    "dock"/"" {
        "dock_opacity" => "прозрачность дока" ; "dock opacity",
        "dock" => "показывать док" ; "show dock",
        "dock_side" => "край экрана дока" ; "dock screen edge",
        "dock_hide" => "автоскрытие дока" ; "dock auto-hide",
        "dock_margin" => "отступ дока" ; "dock margin",
        "dock_size" => "размер значков дока" ; "dock icon size",
        "dock_gap" => "между значками дока" ; "dock icon spacing",
        "dock_pad" => "поля дока" ; "dock padding",
        "dock_anim" => "увеличение под курсором в доке" ; "dock magnification",
        "dock_magnify_size" => "размер увеличенного значка дока" ; "dock magnification size",
        "dock_labels" => "названия значков дока" ; "dock icon labels",
        "dock_bounce" => "анимировать запуск из дока" ; "dock launch bounce",
        "dock_urgent_bounce" => "прыжок при запросе внимания" ; "dock attention bounce",
        "dock_bg" => "фон дока" ; "dock background",
        "dock_label_style" => "стиль подписи дока" ; "dock label style",
        "dock_shape" => "форма дока" ; "dock shape",
        "dock_radius" => "радиус углов дока" ; "dock corner radius",
        "dock_dots" => "метки открытых окон в доке" ; "dock window indicators",
        "dock_blur" => "размытие дока" ; "dock blur",
        "dock_border" => "рамка дока" ; "dock border",
        "dock_shadow" => "тень дока" ; "dock shadow",
        "dock_running" => "открытые программы в доке" ; "running applications in dock",
        "dock_launcher" => "кнопка лаунчера в доке" ; "dock launcher button",
        "dock_trash" => "корзина в доке" ; "dock trash",
        "dock_sep" => "разделитель дока" ; "dock separator",
        "dock_locked" => "не менять закреплённые в доке" ; "lock dock pins",
    }
    "anim"/"" {
        "animations" => "включить анимации" ; "enable animations",
        "anim_close" => "анимация закрытия" ; "closing animation",
        "anim_speed" => "скорость анимаций" ; "animation speed",
        "reveal" => "стиль появления панелей" ; "panel reveal animation style",
        "reveal_grain" => "размер клеток появления" ; "reveal cell size",
        "blur_shell" => "размытие под панелями" ; "blur behind shell panels",
        "scanlines" => "строки развёртки" ; "scanlines",
    }
    "color"/"palette" {
        "tint" => "насыщенность фона" ; "background tint",
        "glass" => "прозрачность панелей" ; "shell panel opacity",
        "opaque" => "панели без прозрачности" ; "opaque panels",
        "dim" => "затемнение под меню" ; "dim behind menus",
        "light" => "светлая или тёмная тема" ; "light or dark theme",
    }
    "look"/"" {
        "font_shell" => "шрифт шелла" ; "shell font",
        "font_size" => "размер шрифта" ; "font size",
        "icon_style" => "стиль значков" ; "icon style",
        "icon_pixel" => "пиксельные значки" ; "pixel icons",
        "icon_tint" => "значки в цвет палитры" ; "tinted icons",
        "cursor_theme" => "тема курсора" ; "cursor theme",
        "cursor_size" => "размер курсора" ; "cursor size",
    }
    "bar"/"" {
        "bar_pos" => "край экрана бара: сверху, снизу, слева, справа" ; "bar screen edge: top, bottom, left, right",
        "bar_hide" => "автоскрытие бара" ; "bar auto-hide",
        "bar_width_pc" => "ширина бара" ; "bar width",
        "bar_float" => "плавающий бар" ; "floating bar",
        "bar_peek" => "бар поверх полноэкранного" ; "bar over fullscreen",
        "bar_margin" => "отступ плавающего бара" ; "floating bar margin",
        "bar_radius" => "скругление бара" ; "bar corner radius",
        "bar_gap" => "между модулями бара" ; "bar module spacing",
        "bar_center_align" => "расположение середины бара" ; "bar center alignment",
    }
    "notif"/"" {
        "dnd" => "не беспокоить" ; "do not disturb",
        "cast_dnd" => "тихо при демонстрации экрана" ; "do not disturb during screen sharing",
        "notif_timeout" => "время уведомлений на экране" ; "notification timeout",
        "notif_pos" => "место уведомлений (углы или по центру)" ; "notification position (corners or center)",
        "notif_mode" => "вид уведомлений (минимальный, только имя, обычный)" ; "notification display (minimal, sender only, normal)",
        "notif_offset" => "отступ уведомлений" ; "notification offset",
        "notif_hover_pause" => "пауза уведомления под курсором" ; "pause notifications on hover",
        "notif_max" => "сколько карточек уведомлений" ; "maximum notification cards",
        "notif_history" => "размер истории уведомлений" ; "notification history length",
        "notif_images" => "картинки в уведомлениях" ; "notification images",
    }
    "osd"/"" {
        "osd_time" => "время на экране OSD" ; "OSD duration",
        "osd_pos" => "место OSD" ; "OSD position",
        "osd_offset" => "отступ OSD" ; "OSD offset",
    }
    "wall"/"" {
        "wall_fit" => "подгонка обоев" ; "wallpaper fit",
        "wall_tone" => "окраска обоев" ; "wallpaper tone",
        "wall_dim" => "затемнение обоев" ; "wallpaper dimming",
        "wall_pixel" => "пиксельные клетки обоев" ; "wallpaper pixel size",
        "wall_fade" => "стиль смены обоев" ; "wallpaper transition",
        "wall_fade_time" => "длительность смены обоев" ; "wallpaper transition duration",
    }
    "wallfx"/"general" {
        "snow_mode" => "что идёт на обоях" ; "wallpaper precipitation",
        "snow_fps" => "кадров в секунду эффекты обоев" ; "wallpaper effects FPS",
    }
    "desk"/"" {
        "widget_grid" => "плотность сетки виджетов" ; "widget grid density",
        "desk" => "показывать значки на рабочем столе" ; "show desktop icons",
        "desk_hidden" => "скрытые файлы на столе" ; "hidden files on desktop",
        "desk_thumbs" => "миниатюры на рабочем столе" ; "desktop thumbnails",
        "desk_size" => "размер значков рабочего стола" ; "desktop icon size",
        "font_widgets" => "шрифт виджетов" ; "widget font",
    }
    "launcher"/"general" {
        "view.width" => "ширина окна лаунчера" ; "launcher width",
        "view.rows" => "строк без прокрутки в лаунчере" ; "launcher rows",
        "launcher.view.style" => "сетка или список лаунчера" ; "launcher grid or list",
        "launcher.view.place" => "где открывать лаунчер" ; "launcher position",
        "view.descriptions" => "описания приложений в лаунчере" ; "launcher application descriptions",
        "view.always_expanded" => "лаунчер всегда раскрыт" ; "launcher always expanded",
        "view.animations" => "анимации лаунчера" ; "launcher animations",
        "power.confirm" => "подтверждать вторым Enter" ; "launcher require confirmation",
    }
    "launcher"/"calc" {
        "calc.precision" => "точность калькулятора лаунчера" ; "launcher calculator precision",
    }
    "clipboard"/"" {
        "clip_pos" => "место буфера обмена" ; "clipboard position",
        "clip_limit" => "сколько хранить в истории буфера" ; "clipboard history limit",
        "clip_opacity" => "прозрачность буфера обмена" ; "clipboard opacity",
        "clip_blur" => "размытие под буфером обмена" ; "clipboard background blur",
        "clip_blur_private" => "скрывать содержимое буфера в приватном режиме" ; "clipboard private mode masking",
    }
    "snap"/"" {
        "shot_save" => "куда сохранять скриншоты" ; "where to save screenshots",
        "shot_confirm" => "когда готов скриншот" ; "screenshot confirmation",
        "shot_loupe" => "лупа при выборе скриншота" ; "screenshot magnifier",
        "shot_pointer" => "курсор на снимке" ; "screenshot cursor",
        "shot_notify" => "уведомление о скриншоте" ; "screenshot notification",
        "record_quality" => "запись экрана: качество видео" ; "screen recording video quality",
        "record_format" => "формат видео" ; "video recording format",
        "record_cursor" => "показывать курсор при записи экрана" ; "record mouse cursor",
        "record_size" => "размер видео" ; "video recording resolution",
        "record_dir_choose" => "папка сохранения записи экрана" ; "recording output folder",
        "record_remember" => "запомнить выбор монитора" ; "remember display selection",
    }
    "system"/"" {
        "screen_time_enabled" => "учитывать экранное время" ; "track screen time",
        "screen_time_clear" => "очистить историю экранного времени" ; "clear screen time history",
        "lock_after" => "заблокировать через" ; "lock screen timeout",
        "screen_off_after" => "погасить экран через" ; "screen off timeout",
    }
    "media"/"" {
        "media_art_net" => "обложки из сети" ; "download album art",
        "smart_pause" => "умная пауза" ; "smart pause",
        "smart_pause_delay" => "задержка умной паузы" ; "smart pause delay",
        "pip_follow" => "картинка в картинке на всех столах" ; "picture-in-picture on all workspaces",
    }
    "ovm"/"" {
        "ovm" => "показывать плеер в обзоре" ; "show overview player",
        "ovm_art" => "обложка плеера в обзоре" ; "overview player album cover",
        "ovm_side" => "место плеера в обзоре" ; "overview player position",
        "ovm_width" => "ширина плеера в обзоре" ; "overview player width",
        "ovm_gap" => "отступ плеера в обзоре" ; "overview player gap",
    }
    "place"/"" {
        "night" => "ночной свет" ; "night light",
    }
    "svc"/"" {
        "lang" => "язык интерфейса" ; "interface language",
        "agent_notif" => "сервер уведомлений" ; "notification daemon",
        "agent_tray" => "системный трей" ; "system tray service",
    }
}

impl Entry {
    pub fn label(self) -> &'static str {
        crate::i18n::select(self.ru, self.en)
    }

    fn built(self) -> bool {
        crate::settings::tab_on(self.tab)
            && (!self.key.starts_with("record_") || crate::features::NIRI)
            && (crate::features::DESKTOP
                || !matches!(self.key, "desk" | "desk_hidden" | "desk_thumbs" | "desk_size"))
    }

    fn available(self, st: &State) -> bool {
        if !self.built() || (self.tab == "bar" && crate::island::on(&st.set)) {
            return false;
        }
        let s = &st.set;
        match self.key {
            "dock_magnify_size" => s.dock_anim == "magnify",
            "dock_radius" => s.dock_shape != "pixel",
            "wall_fade_time" => s.wall_fade != "none",
            "bar_margin" => s.bar_float,
            "bar_radius" => s.bar_float || !crate::bar::strip(s),
            "smart_pause_delay" => s.smart_pause,
            "screen_time_enabled" => st.screen_time.available || st.screen_time.enabled(),
            "screen_time_clear" => st.screen_time.has_history(),
            _ => true,
        }
    }

    pub fn on_page(self, st: &State) -> bool {
        self.tab == st.stab
            && match self.tab {
                "color" => st.color_page == 0,
                "launcher" => {
                    st.lset.tab == self.sub || (self.sub == "general" && st.lset.tab.is_empty())
                }
                "wallfx" => st.fx_tab == self.sub,
                _ => true,
            }
    }

    fn matches(self, act: &Act) -> bool {
        match act {
            Act::SCycle("theme_light" | "theme_dark") => self.key == "light",
            Act::SSlider(k, ..)
            | Act::SBool(k)
            | Act::SNum(k, _)
            | Act::SPick(k, _)
            | Act::Drop(k)
            | Act::LaunchNum(k, _)
            | Act::SFontOpen(k)
            | Act::SCycle(k) => *k == self.key,
            Act::LaunchOpt(sec, key) => {
                self.key.strip_prefix(sec).and_then(|s| s.strip_prefix('.')) == Some(*key)
            }
            Act::SNotifMode(_) => self.key == "notif_mode",
            Act::SNotifPos(_) => self.key == "notif_pos",
            Act::WidgetGridPreset(_) => self.key == "widget_grid",
            Act::SDockShape(_) => self.key == "dock_shape",
            Act::SDockMark(_) => self.key == "dock_dots",
            _ => false,
        }
    }

    /// Координаты настоящей зоны: объединяем плитки одного выбора, расширяем шкалу до подписи.
    pub fn rect(self, zones: &[crate::ui::Zone]) -> Option<R> {
        zones
            .iter()
            .filter(|z| self.matches(&z.act))
            .map(|z| {
                let r = z.r;
                if matches!(z.act, Act::SSlider(..)) {
                    R::new(r.x, r.y - 18, r.w, r.h + 18)
                } else {
                    r
                }
            })
            .reduce(|a, b| {
                let x = a.x.min(b.x);
                let y = a.y.min(b.y);
                R::new(
                    x,
                    y,
                    a.right().max(b.right()) - x,
                    a.bottom().max(b.bottom()) - y,
                )
            })
    }
}

fn norm(s: &str) -> String {
    s.to_lowercase().replace('ё', "е")
}

fn rank(q: &str, labels: [&str; 2]) -> Option<u8> {
    if labels.contains(&q) {
        return Some(0);
    }
    if labels.iter().any(|s| s.contains(q)) {
        return Some(1);
    }
    // «док прозрачность», «ночной свет» — порядок не важен.
    labels
        .iter()
        .any(|s| q.split_whitespace().all(|word| s.contains(word)))
        .then_some(2)
}

pub fn hits(st: &State, q: &str) -> Vec<usize> {
    let q = norm(q.trim());
    if q.is_empty() {
        return vec![];
    }
    static TEXT: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
    let text = TEXT.get_or_init(|| ENTRIES.iter().map(|e| (norm(e.ru), norm(e.en))).collect());
    let mut list: Vec<(u8, usize)> = ENTRIES
        .iter()
        .enumerate()
        .filter(|(_, t)| t.available(st))
        .filter_map(|(i, _)| rank(&q, [&text[i].0, &text[i].1]).map(|k| (k, i)))
        .collect();
    list.sort_unstable();
    list.into_iter().map(|(_, i)| i).collect()
}

#[derive(Clone, Copy)]
pub struct Focus {
    pub id: usize,
    pub at: std::time::Instant,
}

pub const GLOW: std::time::Duration = std::time::Duration::from_secs(2);

impl Focus {
    pub fn entry(self, st: &State) -> Option<Entry> {
        ENTRIES
            .get(self.id)
            .copied()
            .filter(|e| e.on_page(st) && e.available(st))
    }
}

fn glow_strength(elapsed: std::time::Duration, animated: bool) -> f32 {
    if !animated {
        return 0.62;
    }
    let t = (elapsed.as_secs_f32() / GLOW.as_secs_f32()).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// Заливка всей строки и растушёвка к краям. Полосы не накладываются друг на друга:
/// и фон заметен сразу, и символы с делениями остаются читаемыми.
fn paint_glow(cv: &mut crate::gfx::Canvas, r: R, tint: crate::gfx::C, a: f32) {
    for (d, factor) in [
        (-4, 0.08),
        (-3, 0.14),
        (-2, 0.25),
        (-1, 0.40),
        (0, 0.57),
        (1, 0.72),
        (2, 0.86),
        (3, 0.95),
    ] {
        cv.outline(r.inset(d), tint.alpha(a * factor), 1);
    }
    cv.fill(r.inset(4), tint.alpha(a));
}

pub fn glow(ui: &mut Ui, st: &State, focus: Focus, r: R, body: R) {
    let a = glow_strength(focus.at.elapsed(), st.animations());
    let clip = R::new(body.x - 4, body.y - 4, body.w + 8, body.h + 8);
    if a <= 0.0 || r.w < 9 || r.inter(&clip).h < 13 {
        return;
    }
    let t = ui.t;
    let tint = if t.light {
        t.red
    } else {
        t.ember.lerp(t.text_hi, 0.18)
    };
    ui.cv.push_clip(clip);
    paint_glow(&mut ui.cv, r, tint, a * if t.light { 0.17 } else { 0.23 });
    ui.cv.pop_clip();
    ui.anim |= st.animations();
}

impl App {
    pub fn search_go(&mut self, id: usize) {
        let Some(e) = ENTRIES.get(id).copied().filter(|e| e.available(&self.st)) else {
            return;
        };
        match e.tab {
            "color" => self.st.color_page = 0,
            "launcher" => self.st.lset.tab = e.sub,
            "wallfx" => {
                self.st.fx_tab = e.sub;
                self.fxprev_changed();
            }
            "look" => self.st.font_open = None,
            _ => {}
        }
        self.settings_click(&Act::STab(e.tab));
        self.drop_close();
        self.st.sscroll = (0, e.tab);
        self.st.flash = None;
        self.st.flash_seek.set(false);
        self.st.flash_off.set(None);
        self.st.search_focus = Some(Focus {
            id,
            at: std::time::Instant::now(),
        });
        self.st.search_seek.set(true);
        self.dirty_panels();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Settings;

    #[test]
    fn recording_search_has_real_control_ids() {
        for (k, act, query) in [
            ("record_quality",Act::Drop("record_quality"),"запись экрана"),
            ("record_format",Act::Drop("record_format"),"формат видео"),
            ("record_size",Act::Drop("record_size"),"размер видео"),
            ("record_cursor",Act::SBool("record_cursor"),"курсор"),
            ("record_dir_choose",Act::SCycle("record_dir_choose"),"папка"),
            ("record_remember",Act::SBool("record_remember"),"монитора"),
        ] {
            let e = ENTRIES.iter().find(|e| e.key==k).unwrap();
            assert!(e.matches(&act)); assert!(rank(query,[e.ru,e.en]).is_some());
        }
    }
    #[test]
    fn search_glow_tints_the_row_and_feathers_past_its_edge() {
        use crate::gfx::{Canvas, C};
        let bg = C::hex(0x171010);
        let mut pixels = vec![bg.0; 48 * 40];
        let r = R::new(8, 8, 30, 22);
        let mut cv = Canvas::new(&mut pixels, 48, 40);
        cv.fill(R::new(20, 13, 1, 1), C::hex(0xfafafa));
        paint_glow(&mut cv, r, C::hex(0xe04460), 0.23);
        let at = |x: usize, y: usize| C(cv.buf[y * 48 + x]).rgbf().0;
        assert!(at(20, 20) > at(20, 6), "центр ярче края");
        assert!(at(20, 6) > at(20, 2), "у края есть мягкое сияние");
        assert!(at(20, 13) > 0.90, "надпись остаётся светлой");
        assert_eq!(C(cv.buf[20]).0, bg.0, "вне растушёвки фон не меняется");
    }

    #[test]
    fn search_glow_has_a_gentle_two_second_fade_without_flashing() {
        use std::time::Duration;
        assert_eq!(glow_strength(Duration::ZERO, true), 1.0);
        let first = glow_strength(Duration::from_millis(250), true);
        let mid = glow_strength(Duration::from_secs(1), true);
        assert!(first > 0.9 && first > mid);
        assert_eq!(glow_strength(GLOW, true), 0.0);
        assert_eq!(
            glow_strength(Duration::ZERO, false),
            glow_strength(GLOW, false)
        );
    }

    #[test]
    fn exact_and_reordered_results_are_found_in_both_languages() {
        let e = &ENTRIES[0];
        assert_eq!(rank("прозрачность дока", [e.ru, e.en]), Some(0));
        assert_eq!(rank("dock opacity", [e.ru, e.en]), Some(0));
        assert_eq!(rank("opacity dock", [e.ru, e.en]), Some(2));
        assert_eq!(rank("dock radius", [e.ru, e.en]), None);
    }

    #[test]
    fn desktop_tab_keeps_widget_controls_without_the_file_icons_module() {
        let st = State::new(Settings::default(), crate::wm::Wm::default());
        let t = crate::settings::find("desk").expect("вкладка нужна для виджетов");
        assert!(crate::settings::search_hit(t, "редактор виджетов").is_some());
        assert_eq!(
            crate::settings::search_hit(t, "скрытые файлы").is_some(),
            crate::features::DESKTOP
        );
        let has_hit = |q, key| hits(&st, q).into_iter().any(|id| ENTRIES[id].key == key);
        assert!(has_hit("шрифт виджетов", "font_widgets"));
        assert_eq!(
            has_hit("скрытые файлы", "desk_hidden"),
            crate::features::DESKTOP
        );

        let mut fonts = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("");
        let mut buf = vec![0; 800 * 600];
        let mut ui = Ui {
            cv: crate::gfx::Canvas::new(&mut buf, 800, 600),
            f: &mut fonts,
            ic: &mut icons,
            t: st.t,
            zones: vec![],
            ptr: None,
            down: false,
            anim: false,
            blink: false,
            tr: crate::i18n::tr,
        };
        (t.draw)(&mut ui, &st, R::new(205, 48, 567, 536));
        let has_zone = |act| ui.zones.iter().any(|z| z.act == act);
        assert!(has_zone(Act::SEdit));
        assert!(has_zone(Act::SBool("widgets_shown")));
        for act in [
            Act::SBool("desk"),
            Act::SBool("desk_hidden"),
            Act::SBool("desk_thumbs"),
            Act::SCycle("desk_size"),
            Act::SCycle("desk_lines"),
            Act::SCycle("desk_folder"),
        ] {
            assert_eq!(has_zone(act.clone()), crate::features::DESKTOP, "{act:?}");
        }
    }

    #[test]
    fn each_search_target_points_to_a_real_zone_on_its_tab() {
        let mut st = State::new(Settings::default(), crate::wm::Wm::default());
        // Обе зоны экранного времени условны: поддерживаемый вход и сохранённая история.
        let history_dir = tempfile::tempdir().unwrap();
        let history = history_dir.path().join("screen-time.json");
        std::fs::write(&history, "{}").unwrap();
        st.screen_time = crate::screen_time::ScreenTime::load(history);
        st.screen_time.available = true;
        let mut fonts = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("");
        let mut buf = vec![0; 800 * 600];
        let mut groups = std::collections::BTreeSet::new();
        for e in ENTRIES {
            groups.insert((e.tab, e.sub));
        }
        let mut missing = vec![];
        let mut verified = std::collections::BTreeSet::new();
        for alternate in [false, true] {
            st.set.dock_shape = if alternate { "round" } else { "pixel" }.into();
            st.set.smart_pause = alternate;
            st.set.bar_float = alternate;
            for &(tab, sub) in &groups {
                let Some(t) = crate::settings::find(tab) else {
                    continue;
                };
                st.flow_ui.cancel_launch_review();
                st.stab = tab;
                if tab == "launcher" {
                    st.lset.tab = sub;
                }
                if tab == "wallfx" {
                    st.fx_tab = sub;
                }
                let mut ui = Ui {
                    cv: crate::gfx::Canvas::new(&mut buf, 800, 600),
                    f: &mut fonts,
                    ic: &mut icons,
                    t: st.t,
                    zones: vec![],
                    ptr: None,
                    down: false,
                    anim: false,
                    blink: false,
                    tr: crate::i18n::tr,
                };
                ui.cv.probe = true;
                ui.cv.push_clip(R::new(0, 0, 0, 0));
                (t.draw)(&mut ui, &st, R::new(205, 48, 567, 536));
                for e in ENTRIES
                    .iter()
                    .copied()
                    .filter(|e| e.tab == tab && e.sub == sub && e.available(&st))
                {
                    if e.rect(&ui.zones).is_none() {
                        missing.push((tab, sub, e.key));
                    } else {
                        verified.insert((tab, sub, e.key));
                    }
                }
            }
        }
        let expected = ENTRIES.iter().filter(|e| e.built()).count();
        assert_eq!(
            verified.len(),
            expected,
            "все доступные по сборке настройки покрыты"
        );
        assert!(missing.is_empty(), "без зоны: {missing:?}");
    }

    #[test]
    fn all_ids_are_unique_on_their_page() {
        let mut seen = std::collections::BTreeSet::new();
        for e in ENTRIES {
            assert!(seen.insert((e.tab, e.sub, e.key)), "{}", e.key);
        }
    }
}
