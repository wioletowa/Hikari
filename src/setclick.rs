// Настройки: что делает щелчок (Act::S…) — меняет Settings и применяет (settings_changed);
// вкладкам со своими файлами — их обработчики (обои).

use crate::app::{App, SKind};
use crate::theme::{parse_hex, PRESETS};
use crate::ui::Act;

impl App {
    /// клики внутри настроек; true — обработано
    pub fn settings_click(&mut self, a: &Act) -> bool {
        if self.style_click(a) {
            return true;
        }
        if crate::screen_time_ui::settings_action(a) {
            self.screen_time_settings_click(a);
            return true;
        }
        let preview = self.notif_edit_capture(matches!(
            a,
            Act::SNotifPos(_) | Act::SNotifMode(_)
                | Act::SNum("notif_offset" | "notif_offset_x", _)
                | Act::SBool("dnd" | "cast_dnd" | "notif_hover_pause" | "notif_critical_stay" | "notif_images")
        ));
        let s = &mut self.st.set;
        match a {
            Act::SNotifPos(pos) => {
                if s.notif_pos != *pos {
                    s.notif_pos = (*pos).into();
                }
            }
            Act::SNotifMode(mode) => {
                if s.notif_mode == mode.id() {
                    return true;
                }
                s.notif_mode = mode.id().into();
                self.sync_notifs();
                self.dirty(&SKind::Popup);
            }
            Act::STab(id) => {
                #[cfg(all(feature = "connect-preview", target_os = "linux"))]
                if *id != "connect" && self.st.stab == "connect" {
                    self.connect_discovery_reset();
                }
                if *id != "notif" && self.st.notifs.has_test() {
                    self.dismiss_notif_test();
                }
                if !matches!(*id, "system" | "time") {
                    self.st.screen_time.clear_pending = false;
                }
                self.st.notif_settings_focus = 0;
                self.st.page_off.set(None);
                self.st.stab = id;
                self.st.field_focus = None;
                self.st.bar_ed.add = None;
                self.tab_probe();
                self.st.news_ask = None;
                if *id == "news" {
                    self.news_seen();
                }
            }
            Act::NewsLink(addr) => self.news_go(addr, false),
            Act::CopyLog => {
                let s = format!("{}\n{}", crate::cmd::log_head(), hikari_px::log::tail(300));
                if crate::launcher::copy_text(&s) {
                    self.toast_note("лог скопирован", "");
                } else {
                    self.toast_note("лог не скопирован", "hikari log");
                }
            }
            Act::NewsAll => self.st.news_all = !self.st.news_all,
            Act::NewsPick(i) => {
                self.st.news_all = false;
                self.st.news_pick = *i;
                self.st.news_kind = None;
            }
            Act::NewsKind(k) => {
                self.st.news_kind = (self.st.news_kind != Some(*k)).then_some(*k);
            }
            Act::NewsAsk(yes) => match self.st.news_ask.take() {
                Some(addr) if *yes => self.news_go(addr, true),
                _ => {}
            },
            Act::SGame(id) => {
                if s.game_desktops.contains(id) {
                    s.game_desktops.retain(|k| k != id);
                } else {
                    s.game_desktops.push(id.clone());
                }
                self.st.field_focus = None;
                self.game_sync();
            }
            Act::SWallPick(i, job) => self.wall_pick(*i, *job),
            Act::SPreset(i) => {
                s.palette = PRESETS[*i].id.into();
                s.accent.clear();
                // цвет выбран руками: обои его больше не перекрашивают
                s.wall_accent = false;
                s.accent2.clear();
                self.st.hex.set(&format!("#{:06x}", PRESETS[*i].accent));
                self.settings_changed();
            }
            Act::SNum(k, d) => {
                let before = s.num(k);
                s.step_num(k, *d);
                if matches!(*k, "notif_offset" | "notif_offset_x") && before == s.num(k) {
                    return true;
                }
                self.settings_changed();
                // Только OSD переякоривается. Уже видимые уведомления остаются в своей ленте.
                if *k == "osd_offset" {
                    self.renew_notif(SKind::Osd);
                }
            }
            Act::SThemeApp(id) => {
                match s.theme_apps.iter().position(|a| a == id) {
                    Some(i) => {
                        s.theme_apps.remove(i);
                    }
                    None => s.theme_apps.push(id.to_string()),
                }
                self.settings_changed();
                if *id == "templates" {
                    self.templates_refresh(true);
                }
                return true;
            }
            Act::LaunchOpt(..)
            | Act::LaunchTab(_)
            | Act::LaunchNum(..)
            | Act::LaunchCurDel(_)
            | Act::LaunchSvcOn(_)
            | Act::LaunchSvcMove(..)
            | Act::LaunchDo(_) => {
                let a = a.clone();
                self.launch_set_click(&a);
            }
            Act::ShelfFormat(k) => {
                match s.shelf_formats.iter().position(|x| x == k) {
                    Some(i) => {
                        s.shelf_formats.remove(i);
                    }
                    None => s.shelf_formats.push(k.to_string()),
                }
                self.settings_changed();
            }
            Act::SOsd(k) => {
                match s.osd_kinds.iter().position(|x| x == k) {
                    Some(i) => {
                        s.osd_kinds.remove(i);
                    }
                    None => s.osd_kinds.push(k.to_string()),
                }
                self.settings_changed();
            }
            Act::SDockShape(shape) => {
                let radius = crate::dock_preview::corner(shape);
                if s.dock_radius != radius {
                    s.dock_radius = radius;
                    self.settings_changed();
                }
            }
            Act::SPick(key, v) => {
                let (key, v) = (*key, *v);
                self.st.drop = Some(crate::dropdown::Drop {
                    key,
                    at: crate::gfx::R::new(0, 0, 0, 0),
                    kind: SKind::Settings,
                    top: 0,
                });
                self.drop_pick(v.to_string());
            }
            Act::SDockMark(mark) => {
                let changed = s.dock_dots != mark.is_some()
                    || mark.is_some_and(|style| s.dock_dot_style != style);
                if changed {
                    s.dock_dots = mark.is_some();
                    if let Some(style) = mark {
                        s.dock_dot_style = (*style).into();
                    }
                    self.settings_changed();
                }
            }
            Act::SBool(k) => {
                match *k {
                    "animations" => s.animations = !s.animations,
                    "shade_bat_pct" => s.shade_bat_pct = !s.shade_bat_pct,
                    "shade_vol_pct" => s.shade_vol_pct = !s.shade_vol_pct,
                    "shade_active" => s.shade_active = !s.shade_active,
                    "anim_close" => s.anim_close = !s.anim_close,
                    "cut_on" => s.cut_on = !s.cut_on,
                    "cut_auto" => s.cut_auto = !s.cut_auto,
                    "bar_float" => s.bar_float = !s.bar_float,
                    "taskbar_start" => s.taskbar_start = !s.taskbar_start,
                    "taskbar_labels" => s.taskbar_labels = !s.taskbar_labels,
                    "taskbar_preview" => s.taskbar_preview = !s.taskbar_preview,
                    "taskbar_date" => s.taskbar_date = !s.taskbar_date,
                    "bar_taskbar" => {
                        s.bar_taskbar = !s.bar_taskbar;
                        crate::taskbar::own_pins(s);
                    }
                    "bar_peek" => s.bar_peek = !s.bar_peek,
                    "widget_contrast" => s.widget_contrast = !s.widget_contrast,
                    "widgets_shown" => s.widgets_shown = !s.widgets_shown,
                    "opaque" => s.opaque = !s.opaque,
                    "blur_shell" => s.blur_shell = !s.blur_shell,
                    "clock_seconds" => s.clock_seconds = !s.clock_seconds,
                    "clock_12h" => s.clock_12h = !s.clock_12h,
                    "gpu_show_load" => s.gpu_show_load = !s.gpu_show_load,
                    "gpu_show_temp" => s.gpu_show_temp = !s.gpu_show_temp,
                    "gpu_icon" => s.gpu_icon = !s.gpu_icon,
                    "bat_hide_full" => s.bat_hide_full = !s.bat_hide_full,
                    "bat_time" => s.bat_time = !s.bat_time,
                    "jobs_notify" => s.jobs_notify = !s.jobs_notify,
                    "jobs_pkg" => s.jobs_pkg = !s.jobs_pkg,
                    "jobs_build" => s.jobs_build = !s.jobs_build,
                    "jobs_dl" => s.jobs_dl = !s.jobs_dl,
                    "jobs_fetch" => s.jobs_fetch = !s.jobs_fetch,
                    "jobs_timers" => s.jobs_timers = !s.jobs_timers,
                    "clock_date" => s.clock_date = !s.clock_date,
                    "dnd" => s.dnd = !s.dnd,
                    "backup_daily" => s.backup_daily = !s.backup_daily,
                    "cast_dnd" => s.cast_dnd = !s.cast_dnd,
                    "notif_hover_pause" => s.notif_hover_pause = !s.notif_hover_pause,
                    "notif_images" => crate::notif::toggle_images(s),
                    "notif_critical_stay" => s.notif_critical_stay = !s.notif_critical_stay,
                    "dock" => s.dock = !s.dock,
                    "dock_bounce" => s.dock_bounce = !s.dock_bounce,
                    "dock_blur" => s.dock_blur = !s.dock_blur,
                    "dock_border" => s.dock_border = !s.dock_border,
                    "dock_shadow" => s.dock_shadow = !s.dock_shadow,
                    "dock_sep" => s.dock_sep = !s.dock_sep,
                    "dock_locked" => s.dock_locked = !s.dock_locked,
                    "dock_urgent_bounce" => s.dock_urgent_bounce = !s.dock_urgent_bounce,
                    "dock_running" => s.dock_running = !s.dock_running,
                    "dock_preview" => s.dock_preview = !s.dock_preview,
                    "dock_labels" => s.dock_labels = !s.dock_labels,
                    "dock_launcher" => s.dock_launcher = !s.dock_launcher,
                    "dock_trash" => s.dock_trash = !s.dock_trash,
                    "game_dnd" => s.game_dnd = !s.game_dnd,
                    "desk" => s.desk = !s.desk,
                    "desk_thumbs" => s.desk_thumbs = !s.desk_thumbs,
                    "wall_air" => {
                        s.wall_air = !s.wall_air;
                        self.air_sync();
                    }
                    "desk_hidden" => {
                        s.desk_hidden = !s.desk_hidden;
                        self.desk_watch();
                    }
                    "night" => s.night = !s.night,
                    "agent_notif" => s.agent_notif = !s.agent_notif,
                    "agent_tray" => s.agent_tray = !s.agent_tray,
                    "media_art_net" => s.media_art_net = !s.media_art_net,
                    "smart_pause" => s.smart_pause = !s.smart_pause,
                    "pip_follow" => s.pip_follow = !s.pip_follow,
                    "shelf" => {
                        s.shelf = !s.shelf;
                        self.shelf_sync();
                    }
                    "shelf_autoclose" => s.shelf_autoclose = !s.shelf_autoclose,
                    "shelf_clip_open" => s.shelf_clip_open = !s.shelf_clip_open,
                    "clip_blur" => s.clip_blur = !s.clip_blur,
                    "shot_loupe" => s.shot_loupe = !s.shot_loupe,
                    "shot_pointer" => s.shot_pointer = !s.shot_pointer,
                    "shot_notify" => s.shot_notify = !s.shot_notify,
                    "record_cursor" => s.record_settings.show_cursor = !s.record_settings.show_cursor,
                    "record_remember" => s.record_settings.remember_monitor = !s.record_settings.remember_monitor,
                    "clip_blur_private" => s.clip_blur_private = !s.clip_blur_private,
                    k => {
                        if k.contains('.') {
                            crate::fxset::toggle(s.fx_for_mut(&self.st.fx_edit_out), k);
                        }
                    }
                }
                self.settings_changed();
            }
            Act::SFontOpen(k) => self.font_toggle(k),
            Act::SFont(n) => self.font_pick(n.clone()),
            Act::SCycle(k) if k.starts_with("fxtab_") => {
                self.st.fx_tab = &k[6..];
                self.st.field_focus = None;
                self.st.fx_hex.wipe();
                self.fxprev_changed();
            }
            Act::SCycle(k @ ("fxprev_compare" | "fxprev_pause" | "fxprev_view" | "fxprev_more")) => {
                self.fxprev_toggle(&k[7..]);
            }
            Act::SCycle("fx_inherit") => {
                self.inherit_fx();
            }
            Act::SCycle("fx_hex_apply") => {
                let (id, text) = (self.st.fx_tab, self.st.fx_hex.text.clone());
                if crate::fxset::apply_hex(self.st.set.fx_for_mut(&self.st.fx_edit_out), id, &text) {
                    self.st.field_focus = None;
                    self.st.fx_hex.wipe();
                    self.settings_changed();
                }
            }
            Act::SCycle(k) if k.starts_with("cut_") => {
                self.cut_click(k);
            }
            Act::SCycle(k) if k.starts_with("ocr_") => self.ocr_click(k),
            Act::SCycle(k) => match *k {
                "clip_clear" => self.clip_clear_click(),
                "bak_make" => self.bak_make(),
                "bak_keep" => {
                    let k = crate::backups::KEEP;
                    let i = k.iter().position(|v| *v == self.st.set.backup_keep).map_or(0, |i| i + 1);
                    self.st.set.backup_keep = k[i % k.len()];
                    self.settings_changed();
                }
                "clip_private" => self.clip_private(None),
                "shelf_list" => self.st.shelf.list_open = !self.st.shelf.list_open,
                "osd_test" => {
                    // первое включённое: выключенные OSD не показываются и для пробы
                    if let Some(k) = crate::notif::OSD_KINDS
                        .iter()
                        .map(|k| k.0)
                        .find(|k| self.st.set.osd_kinds.iter().any(|x| x == k))
                    {
                        self.show_osd(k);
                    }
                }
                "taskbar_page" => {
                    (self.st.stab, self.st.bar_page) = ("bar", 1);
                    (self.st.bar_ed.add, self.st.bar_ed.open) = (None, None);
                    self.st.sscroll = (0, self.st.stab);
                    self.dirty_panels();
                }
                "bar_page_bar" | "bar_page_task" => {
                    self.st.bar_page = u8::from(*k == "bar_page_task");
                    (self.st.bar_ed.add, self.st.bar_ed.open) = (None, None);
                    self.st.sscroll = (0, self.st.stab);
                    self.dirty_panels();
                }
                "color_page_pal" | "color_page_apps" => {
                    self.st.color_page = u8::from(*k == "color_page_apps");
                    self.st.sscroll = (0, self.st.stab);
                    if self.st.color_page == 1 {
                        self.templates_refresh(true);
                    }
                    self.dirty_panels();
                }
                "tmpl_open" => self.template_open_dir(),
                "tmpl_add" => self.template_add(),
                "tmpl_keep" => self.template_ask(None),
                "hex_apply" => self.apply_hex(),
                "about_light" => self.st.about.ripple(),
                "theme_dark" | "theme_light" => {
                    s.light = *k == "theme_light";
                    self.settings_changed();
                }
                "wh_key_apply" => {
                    let k: String = self
                        .st
                        .wh_key_field
                        .text
                        .trim()
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric())
                        .collect();
                    self.st.set.wallhaven_key = k;
                    hikari_px::ui::wipe(&mut self.st.wh_key_field.text);
                    self.st.wh_key_field.cur = 0;
                    self.st.field_focus = None;
                    self.settings_changed();
                }
                "record_dir_choose" => self.record_choose_dir(),
                "record_dir_reset" if !self.st.record_dir_picking => {
                    self.st.set.record_settings.directory.clear();
                    self.settings_changed();
                }
                "shot_path_apply" => {
                    let p = self.st.shot_path_field.text.trim().to_string();
                    self.st.set.shot_path = if p.is_empty() {
                        crate::snap::DEFAULT_PATH.into()
                    } else {
                        p
                    };
                    self.st.field_focus = None;
                    self.settings_changed();
                }
                "wh_dir_apply" => {
                    self.st.set.wallhaven_dir = self.st.wh_dir_field.text.trim().to_string();
                    self.st.field_focus = None;
                    self.settings_changed();
                }
                "wall_apply" => {
                    let p = self.st.wall_field.text.clone();
                    let out = self.st.wall_edit_out.clone();
                    self.set_wall_for(&out, &p);
                }
                "weather_apply" => {
                    self.st.set.weather_city =
                        self.st.weather_field.text.trim().chars().take(80).collect();
                    self.st.field_focus = None;
                    self.settings_changed();
                    self.weather_reset();
                }
                "desk_size" => {
                    let s = &mut self.st.set;
                    s.desk_size = match s.desk_size {
                        48 => 56,
                        56 => 64,
                        64 => 96,
                        _ => 48,
                    };
                    self.settings_changed();
                }
                "desk_lines" => {
                    let s = &mut self.st.set;
                    s.desk_lines = s.desk_lines % 3 + 1;
                    self.settings_changed();
                }
                "desk_folder" => App::open_dir(crate::desk::desktop_dir().display().to_string()),
                "weather_units" => {
                    self.st.set.weather_units = if self.st.set.weather_units == "f" {
                        "c"
                    } else {
                        "f"
                    }
                    .into();
                    self.settings_changed();
                    self.weather_reset();
                }
                "geo_apply" => {
                    let g = self.st.geo_field.text.trim().to_string();
                    // пусто — по часам; иначе только верные координаты
                    if g.is_empty() || crate::night::geo(&g).is_some() {
                        self.st.set.night_geo = g;
                        self.st.field_focus = None;
                        self.settings_changed();
                    }
                }
                "game_apply" => {
                    let p = self.st.game_field.text.trim().to_string();
                    self.st.set.game_apps = p;
                    self.st.field_focus = None;
                    self.game_sync();
                }
                "do_lock" => {
                    self.close_modal();
                    self.lock_now();
                }
                "reload" => self.ipc("reload"),
                "launcher_apply" => {
                    self.st.set.launcher_cmd = self.st.launcher_field.text.trim().to_string();
                    self.st.field_focus = None;
                    self.settings_changed();
                }
                "open_config" => {
                    // на диске должно быть то, что сейчас в настройках
                    if self.save_now().is_err() {
                        return true;
                    }
                    // настройки — слой над окнами: редактор открылся бы под ними (#8)
                    self.close_modal();
                    App::spawn(&[
                        "xdg-open".into(),
                        crate::config::settings_path().display().to_string(),
                    ]);
                }
                _ => {}
            },
            Act::STmplDel(i) => self.template_ask(Some(*i)),
            Act::STmplTrash(i) => self.template_trash(*i),
            Act::STmplEnable(i) => self.template_pending(*i, true),
            Act::STmplDrop(i) => self.template_pending(*i, false),
            Act::SModDel(si, i) => {
                let l = s.side_mut(*si);
                if *i < l.len() {
                    l.remove(*i);
                }
                self.settings_changed();
            }
            Act::SModNew(m) => {
                // клик в списке «добавить»: в конец своей колонки (без списка — в привычное место)
                s.migrate_hidden_separators();
                let m = crate::config::bar_module_kind(m).to_owned();
                // список остаётся открытым: добавляют и по нескольку
                match self.st.bar_ed.add {
                    Some(si) => s.side_mut(si).push(m),
                    None if m == "tasks" => s.bar_center.push(m),
                    None if matches!(m.as_str(), "launcher" | "workspaces") => s.bar_left.push(m),
                    None => {
                        let at = s
                            .bar_right
                            .iter()
                            .position(|x| x == "settings" || x == "power")
                            .unwrap_or(s.bar_right.len());
                        s.bar_right.insert(at, m);
                    }
                }
                self.settings_changed();
            }
            Act::SModHide(_) | Act::SBarSepToggle(..) => {
                if crate::bartab::apply_bar_visibility(s, a) {
                    self.settings_changed();
                }
            }
            Act::STaskHide(m) => {
                if let Some(i) = s.taskbar_hidden.iter().position(|x| x == m) {
                    s.taskbar_hidden.remove(i);
                } else {
                    s.taskbar_hidden.push(m.clone());
                }
                self.settings_changed();
            }
            Act::SModGear(m, i) => {
                let id = crate::barnew::row_id(m, self.st.bar_ed.zone.min(2), *i);
                let o = &mut self.st.bar_ed.open;
                *o = if o.as_ref() == Some(&id) { None } else { Some(id) };
            }
            Act::SBarAdd(si) => {
                self.st.bar_ed.add = if self.st.bar_ed.add == Some(*si) {
                    None
                } else {
                    Some(*si)
                };
            }
            Act::SBarZone(z) => {
                self.st.bar_ed.zone = (*z).min(2);
                self.st.bar_ed.add = None;
                self.dirty_panels();
            }
            Act::SBarReset(si) => {
                s.reset_bar_side(*si);
                self.settings_changed();
            }
            Act::WidgetGridPreset(preset) => self.widget_grid_preset(*preset),
            Act::SEdit => {
                self.close_all();
                self.set_editing(true);
            }
            Act::SField(k) => {
                self.st.field_focus = Some(k);
                if *k == "shot_path" && self.st.shot_path_field.text.is_empty() {
                    let p = self.st.set.shot_path.clone();
                    self.st.shot_path_field.set(&p);
                }
                if *k == "shelf_dir" {
                    let p = self.st.set.shelf_dir.clone();
                    self.st.shelf_dir_field.set(&p);
                }
                if *k == "wh_dir" && self.st.wh_dir_field.text.is_empty() {
                    let p = self.st.set.wallhaven_dir.clone();
                    self.st.wh_dir_field.set(&p);
                }
                if k.starts_with("launcher.") {
                    self.launch_field_focus(k);
                }
                if *k == "launcher_cmd" && self.st.launcher_field.text.is_empty() {
                    let p = self.st.set.launcher_cmd.clone();
                    self.st.launcher_field.set(&p);
                }
                if *k == "weather_city" && self.st.weather_field.text.is_empty() {
                    let p = self.st.set.weather_city.clone();
                    self.st.weather_field.set(&p);
                }
                if *k == "night_geo" && self.st.geo_field.text.is_empty() {
                    let p = self.st.set.night_geo.clone();
                    self.st.geo_field.set(&p);
                }
                if *k == "game_apps" && self.st.game_field.text.is_empty() {
                    let p = self.st.set.game_apps.clone();
                    self.st.game_field.set(&p);
                }
                if *k == "fx_hex" && self.st.fx_hex.text.is_empty() {
                    let p = crate::fxset::color(self.st.set.fx_for(&self.st.fx_edit_out), self.st.fx_tab).clone();
                    self.st.fx_hex.set(&p);
                }
                if *k == "wall" && self.st.wall_field.text.is_empty() {
                    self.wall_field_sync();
                }
            }
            _ => return self.wall_click(a),
        }
        self.notif_edit_finished(preview);
        self.dirty_panels();
        true
    }

    pub(crate) fn apply_hex(&mut self) {
        let mut h = self.st.hex.text.trim().to_string();
        if !h.starts_with('#') {
            h.insert(0, '#');
        }
        if parse_hex(&h).is_some() {
            self.st.set.accent = h.to_lowercase();
            self.st.set.wall_accent = false;
            self.st.set.accent2.clear();
            self.st.field_focus = None;
            self.settings_changed();
        }
    }
}
