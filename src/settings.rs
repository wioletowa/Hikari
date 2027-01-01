// Настройки: обычное окно композитора (app-id hikari-settings). Здесь — само окно: открыть, закрыть,
// клавиши, прокрутка и поиск по вкладкам; вид и список вкладок — setnew.rs. Всё применяется сразу и
// пишется в ~/.config/hikari/settings.json (его можно править и руками — шелл подхватит).

use crate::app::{App, SKind, State};
pub use crate::bartab::BarEd;
use crate::gfx::R;
use crate::ui::{Act, Ui};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};

/// наименьший размер окна: под него свёрстаны вкладки
pub const SIZE: (i32, i32) = (800, 600);
/// шаг колеса, пикселей
pub(crate) const WHEEL: i32 = 48;

/// Umbriel не уменьшает окно ниже заявленного минимума. Оставить место под рамку и
/// зазоры, а на невысоком экране пользоваться штатной прокруткой вкладок и списка.
fn umbriel_window_size((w, h): (i32, i32), (side, bars): (i32, i32)) -> (i32, i32) {
    (
        w.saturating_sub(side).saturating_sub(32).clamp(600, SIZE.0),
        h.saturating_sub(bars).saturating_sub(48).clamp(240, SIZE.1),
    )
}

/// размер окна настроек, каким его оставили: компоновщик со стопкой окон его не помнит
fn size_path() -> std::path::PathBuf {
    hikari_px::paths::state_dir().join("settings-window.json")
}

fn kept_size() -> Option<(i32, i32)> {
    let (w, h) = serde_json::from_str(&std::fs::read_to_string(size_path()).ok()?).ok()?;
    (w > 0 && h > 0).then_some((w, h))
}

pub struct Tab {
    pub id: &'static str,
    pub name: &'static str,
    pub icon: &'static str,
    pub draw: fn(&mut Ui, &State, R),
    /// что на вкладке, через запятую: по этим словам её находит поиск
    pub keys: &'static str,
}

pub(crate) const fn tab(
    id: &'static str,
    name: &'static str,
    icon: &'static str,
    draw: fn(&mut Ui, &State, R),
    keys: &'static str,
) -> Tab {
    Tab {
        id,
        name,
        icon,
        draw,
        keys,
    }
}

/// вкладка модуля, что не собран (features.rs), — не показывать
pub fn tab_on(id: &str) -> bool {
    (id != "launcher" || crate::features::LAUNCHER)
        && (id != "clipboard" || crate::features::CLIPBOARD)
        && (id != "snap" || crate::features::SNAP)
        && (id != "wallfx" || crate::features::WEATHER)
}

/// подходит ли вкладка под поиск: Some(что нашлось — слово с вкладки или "" по имени)
pub fn search_hit(t: &Tab, q: &str) -> Option<&'static str> {
    if q.is_empty() {
        return Some("");
    }
    if t.name.to_lowercase().contains(q) || crate::i18n::tr(t.name).to_lowercase().contains(q) {
        return Some("");
    }
    t.keys
        .split(", ")
        .find(|k| k.to_lowercase().contains(q) || crate::i18n::tr(k).to_lowercase().contains(q))
}

/// вкладки, что видны в сайдбаре сейчас (с учётом поиска)
pub fn visible(st: &State) -> Vec<&'static Tab> {
    let q = st.set_search.text.trim().to_lowercase();
    crate::setnew::all()
        .filter(|t| search_hit(t, &q).is_some() && (t.id != "debug" || st.about.debug))
        .collect()
}

/// прокрутка открытой вкладки (сдвиг запомнен для неё; другая вкладка начинается сверху)
pub fn scroll_of(st: &State) -> i32 {
    // страница укоротилась и её подвинули при рисовании — App ещё не перенёс в sscroll
    if let Some(o) = st.page_off.get() {
        return o;
    }
    if st.sscroll.1 == st.stab {
        st.sscroll.0
    } else {
        0
    }
}

impl App {
    /// окно настроек сейчас: размер от niri (не открыто — наименьший)
    fn settings_size(&self) -> (i32, i32) {
        self.surfs
            .values()
            .find(|s| s.kind == SKind::Settings)
            .map_or(SIZE, |s| (s.w, s.h))
    }

    /// открыть окно настроек (открыто — закрыть)
    pub fn toggle_settings(&mut self) {
        if self.st.settings_shown {
            self.close_settings();
        } else {
            self.open_settings();
        }
    }

    pub fn open_settings(&mut self) {
        if self.st.locked || self.st.settings_shown {
            return;
        }
        self.close_popup();
        self.close_menu();
        // железо — заранее: пока дойдут до «о шелле», оно уже прочитано
        self.about_load();
        self.tab_probe();
        self.st.hex.set(&self.st.set.accent.clone());
        if self.st.sel_widget == 0 {
            self.st.sel_widget = self.st.set.widgets.first().map(|w| w.id).unwrap_or(0);
        }
        let size = if crate::features::UMBRIEL {
            let out = self.focus_out();
            let (bt, br, bb, bl) = self.bar_reserve(&out);
            let mut reserved = (bl + br, bt + bb);
            if self.st.set.dock_hide == "never" {
                if let Some(dock) = self.find_on(&SKind::Dock, &out).and_then(|id| self.surfs.get(&id)) {
                    let panel = crate::dock::panel(&self.st, dock.w, dock.h);
                    let margin = self.st.set.dock_margin;
                    if matches!(self.st.set.dock_side.as_str(), "left" | "right") {
                        reserved.0 += panel.w + margin;
                    } else {
                        reserved.1 += panel.h + margin;
                    }
                }
            }
            umbriel_window_size(self.output_size(&out), reserved)
        } else {
            let out = self.focus_out();
            let (bt, br, bb, bl) = self.bar_reserve(&out);
            let (ow, oh) = self.output_size(&out);
            crate::setnew::window_size((ow - bl - br, oh - bt - bb))
        };
        // каким его оставили, но не больше экрана
        let size = self.settings_kept.or_else(kept_size).map_or(size, |(w, h)| {
            let (ow, oh) = self.output_size(&self.focus_out());
            (w.min(ow).max(size.0.min(crate::setnew::MIN.0)), h.min(oh).max(size.1.min(crate::setnew::MIN.1)))
        });
        let min = (size.0.min(crate::setnew::MIN.0), size.1.min(crate::setnew::MIN.1));
        self.st.settings_shown = self
            .mk_window(SKind::Settings, "hikari-settings", "настройки", size, min)
            .is_some();
        self.sound_sync();
        self.dirty(&SKind::Bar);
        self.fxprev_changed();
    }

    pub fn close_settings(&mut self) {
        #[cfg(all(feature = "connect-preview", target_os = "linux"))]
        self.connect_discovery_reset();
        self.st.flow_ui.leave_page();
        self.dismiss_notif_test();
        if let Some(s) = self.settings_kept {
            if kept_size() != Some(s) {
                let _ = std::fs::write(size_path(), serde_json::to_string(&s).unwrap_or_default());
            }
        }
        for id in self.find(&SKind::Settings) {
            self.destroy(id);
        }
        self.st.settings_shown = false;
        // набранный пароль не храним; поле открытого окошка панели не трогаем
        if !crate::quick::wifi_open(&self.st) {
            self.wifi_forget();
        }
        self.sound_sync();
        self.st.screen_time.clear_pending = false;
        if self.st.config_path_mode.is_some() {
            self.config_path_cancel();
        }
        self.st.field_focus = None;
        self.st.drop = None;
        // окошки поверх вкладки закрываются вместе с окном; вкладка, зона и прокрутка остаются
        self.st.bar_ed.add = None;
        self.st.isl_ed.gear = None;
        self.st.isl_ed.add = false;
        self.st.isl_ed.slot_add = None;
        // код настроек велик, а нужен изредка: через полминуты — из памяти
        self.shed_at = Some(std::time::Instant::now() + std::time::Duration::from_secs(30));
        self.dirty(&SKind::Bar);
    }

    /// колесо над вкладкой: листать, если есть куда (true — пролистали)
    pub fn settings_scroll(&mut self, d: i32) -> bool {
        self.settings_scroll_by(d * WHEEL)
    }

    /// то же в пикселях: быстрое колесо и тачпад листают ровно на сколько крутнули
    pub fn settings_scroll_by(&mut self, px: i32) -> bool {
        self.drop_close();
        let (w, h) = self.settings_size();
        let view = crate::setnew::body_rect(w, h).h;
        let max = (self.st.sscroll_h.get() - view).max(0);
        if max == 0 {
            return false;
        }
        let at = (scroll_of(&self.st) + px).clamp(0, max);
        self.st.page_off.set(None);
        self.st.sscroll = (at, self.st.stab);
        self.dirty_panels();
        true
    }

    /// колесо над списком вкладок
    pub fn settings_side_scroll(&mut self, px: i32) {
        let (w, h) = self.settings_size();
        let list = crate::setnew::list_rect(w, h);
        let max = (self.st.stab_h.get() - list.h).max(0);
        self.st.stab_scroll.set((self.st.stab_scroll.get() + px).clamp(0, max));
        self.dirty_panels();
    }
}

impl App {
    /// при открытии вкладки: что ей нужно, читается с диска
    pub fn tab_probe(&mut self) {
        if self.st.stab != "flow" { self.st.flow_ui.leave_page(); }
        self.sound_sync();
        if self.st.stab == "config" {
            self.bak_refresh();
        }
        if self.st.stab == "about" {
            self.about_opened();
        }
        if self.st.stab == "games" {
            self.st.game_field.set(&self.st.set.game_apps);
        }
        if self.st.stab == "wifi" {
            self.wifi_look();
        } else if !crate::quick::wifi_open(&self.st) {
            self.wifi_forget();
        }
    }

    pub fn settings_key(&mut self, e: &KeyEvent) {
        if self.flow_key(e) { return; }
        if self.st.drop.is_some() && e.keysym == Keysym::Escape {
            return self.drop_close();
        }
        if self.wifi_key(e) {
            self.dirty_panels();
            return;
        }
        if let Some(f) = self.st.field_focus {
            match e.keysym {
                Keysym::Escape => {
                    // поиск: Esc сначала стирает, потом уходит из поля
                    if f == "config_path" {
                        self.config_path_cancel();
                    } else if f == "set_search" && !self.st.set_search.text.is_empty() {
                        self.st.set_search.set("");
                        self.st.stab_scroll.set(0);
                        self.st.search_pos = 0;
                    } else {
                        self.st.field_focus = None;
                    }
                }
                Keysym::Return | Keysym::KP_Enter if f == "set_search" => {
                    if let Some(t) = visible(&self.st).get(self.st.search_pos) {
                        self.settings_click(&Act::STab(t.id));
                    }
                    self.st.field_focus = None;
                }
                Keysym::Down | Keysym::Up if f == "set_search" && !self.st.set_search.text.trim().is_empty() => {
                    let n = visible(&self.st).len();
                    if n > 0 {
                        let p = self.st.search_pos.min(n - 1);
                        self.st.search_pos = (p + if e.keysym == Keysym::Down { 1 } else { n - 1 }) % n;
                    }
                }
                Keysym::Down | Keysym::Up | Keysym::Tab | Keysym::ISO_Left_Tab
                    if f == "set_search" =>
                {
                    self.st.field_focus = None;
                    return self.settings_key(e);
                }
                Keysym::Return | Keysym::KP_Enter => {
                    if f == "config_path" {
                        self.config_path_submit();
                    } else if f == "hex" {
                        self.apply_hex();
                    } else if f == "fx_hex" {
                        self.settings_click(&Act::SCycle("fx_hex_apply"));
                    } else if f == "game_search" {
                        self.st.field_focus = None;
                    } else if f == "game_apps" {
                        self.settings_click(&Act::SCycle("game_apply"));
                    } else if f == "night_geo" {
                        self.settings_click(&Act::SCycle("geo_apply"));
                    } else if f == "weather_city" {
                        self.settings_click(&Act::SCycle("weather_apply"));
                    } else if f == "wh_key" {
                        self.settings_click(&Act::SCycle("wh_key_apply"));
                    } else if f == "shelf_dir" {
                        self.st.field_focus = None;
                    } else if f == "wh_dir" {
                        self.settings_click(&Act::SCycle("wh_dir_apply"));
                    } else if f == "shot_path" {
                        self.settings_click(&Act::SCycle("shot_path_apply"));
                    } else if f == "font_search" {
                        self.font_first();
                    } else if f.starts_with("launcher.") {
                        self.launch_field_apply(f);
                    } else if f == "plugin_param" {
                        self.plug_field_apply();
                    } else if f == "launcher_cmd" {
                        self.settings_click(&Act::SCycle("launcher_apply"));
                    } else {
                        self.settings_click(&Act::SCycle("wall_apply"));
                    }
                }
                _ => {
                    let mods = self.mods;
                    let field = match f {
                        "hex" => &mut self.st.hex,
                        "fx_hex" => &mut self.st.fx_hex,
                        "game_apps" => &mut self.st.game_field,
                        "game_search" => &mut self.st.game.search,
                        "night_geo" => &mut self.st.geo_field,
                        "weather_city" => &mut self.st.weather_field,
                        "launcher_cmd" => &mut self.st.launcher_field,
                        "plugin_param" => &mut self.st.plug_field,
                        f if f.starts_with("launcher.") => &mut self.st.lset.edit,
                        "font_search" => &mut self.st.font_search,
                        "set_search" => &mut self.st.set_search,
                        "wh_key" => &mut self.st.wh_key_field,
                        "wh_dir" => &mut self.st.wh_dir_field,
                        "shot_path" => &mut self.st.shot_path_field,
                        "shelf_dir" => &mut self.st.shelf_dir_field,
                        "config_path" => &mut self.st.config_path,
                        _ => &mut self.st.wall_field,
                    };
                    App::edit_field(field, e, &mods);
                    // кнопки «применить» у этой строки нет: набранное действует сразу
                    if f == "shelf_dir" {
                        self.st.set.shelf_dir = self.st.shelf_dir_field.text.trim().into();
                    }
                    // поиск сменился — список с начала
                    if f == "game_search" {
                        self.st.sscroll = (0, "games");
                    }
                    if f == "font_search" {
                        self.st.font_scroll = 0;
                    }
                    if f == "set_search" {
                        self.st.stab_scroll.set(0);
                        self.st.search_pos = 0;
                    }
                }
            }
            self.dirty_panels();
            return;
        }
        if self.st.stab == "notif" && self.st.drop.is_none() && !self.mods.ctrl && !self.mods.alt {
            let f = self.st.notif_settings_focus;
            match e.keysym {
                Keysym::Tab | Keysym::ISO_Left_Tab => {
                    let back = self.mods.shift || e.keysym == Keysym::ISO_Left_Tab;
                    if f == 2 && !back {
                        self.st.notif_settings_focus = 0; // дальше — штатная навигация вкладок
                    } else if f > 0 || !back {
                        self.st.notif_settings_focus = if back { f.saturating_sub(1) } else { f + 1 };
                        self.st.sscroll = (0, "notif");
                        self.dirty(&SKind::Settings);
                        return;
                    }
                }
                Keysym::Escape if f != 0 => {
                    self.st.notif_settings_focus = 0;
                    self.dirty(&SKind::Settings);
                    return;
                }
                _ => {
                    if let Some(act) = crate::notifnew::key_action(&self.st.set, f, e.keysym) {
                        self.settings_click(&act);
                        return;
                    }
                }
            }
        }
        match e.keysym {
            Keysym::Escape if self.st.stab == "config" && self.st.config_path_mode.is_some() => {
                self.config_path_cancel();
            }
            Keysym::Escape
                if self.st.stab == "config"
                    && self.st.config_plan.is_some()
                    && self.st.config_test.is_none()
                    && !self.st.config_picker_busy =>
            {
                self.config_cancel_review();
            }
            Keysym::Escape => self.close_settings(),
            // поиск: «/» или Ctrl+F
            Keysym::slash | Keysym::f | Keysym::F
                if e.keysym == Keysym::slash || self.mods.ctrl =>
            {
                self.st.field_focus = Some("set_search");
            }
            Keysym::Tab | Keysym::ISO_Left_Tab | Keysym::Down | Keysym::Up => {
                let back =
                    e.keysym == Keysym::ISO_Left_Tab || e.keysym == Keysym::Up || self.mods.shift;
                // по видимым: при поиске — только по найденным
                let ids: Vec<&'static str> = visible(&self.st).iter().map(|t| t.id).collect();
                if ids.is_empty() {
                    return;
                }
                let n = ids.len();
                let i = ids.iter().position(|x| *x == self.st.stab).unwrap_or(0);
                self.settings_click(&Act::STab(ids[if back { (i + n - 1) % n } else { (i + 1) % n }]));
            }
            // листать вкладку: страница, начало, конец
            Keysym::Page_Down | Keysym::Page_Up => {
                let (w, h) = self.settings_size();
                let page = (crate::setnew::body_rect(w, h).h - 40) / WHEEL;
                self.settings_scroll(if e.keysym == Keysym::Page_Down {
                    page
                } else {
                    -page
                });
            }
            Keysym::Home => {
                self.settings_scroll(-1000);
            }
            Keysym::End => {
                self.settings_scroll(1000);
            }
            _ => {}
        }
        if self.st.settings_shown {
            self.dirty_panels();
        }
    }
}

#[cfg(test)]
mod umbriel_window_tests {
    use super::*;

    #[test]
    fn settings_fit_small_umbriel_outputs_and_keep_both_scroll_areas() {
        // 1280×720 в масштабе 150% — 853×480 логических точек.
        for (output, reserved, expected) in [
            ((853, 480), (0, 32), (800, 400)),
            ((800, 500), (0, 32), (768, 420)),
            ((800, 500), (70, 32), (698, 420)),
            ((853, 480), (0, 96), (800, 336)),
        ] {
            let (w, h) = umbriel_window_size(output, reserved);
            assert_eq!((w, h), expected);
            assert!(w < output.0 - reserved.0 && h < output.1 - reserved.1);
            assert!(crate::setnew::body_rect(w, h).h > WHEEL && crate::setnew::list_rect(w, h).h > WHEEL);
        }
        assert_eq!(umbriel_window_size((1920, 1080), (0, 32)), SIZE);
    }
}
