// Клики и колесо: зона под курсором → действие. ЛКМ — основное, ПКМ — меню / второе,
// СКМ — третье (закрыть окно, свернуть). Колесо — громкость, столы, месяцы.

use crate::app::{App, Modal, SKind};
use crate::gfx::R;
use crate::ctlpanel::CtlAct;
use crate::ui::Act;
use crate::{audio, net};

pub const LMB: u32 = 0x110;
pub const RMB: u32 = 0x111;
const MMB: u32 = 0x112;

impl App {
    /// откуда открывать всплывашку: центр зоны в координатах монитора
    fn anchor(&self, sid: u32, zone: R) -> (String, i32, i32) {
        let s = self.surfs.get(&sid);
        let out = s
            .map(|s| s.output.clone())
            .unwrap_or_else(|| self.focus_out());
        let (mx, my) = s.map(|s| s.margin).unwrap_or((0, 0));
        (out, mx + zone.x + zone.w / 2, my + zone.bottom())
    }

    /// середина зоны на мониторе: у бокового бара всплывашки и меню встают напротив неё
    fn at_mid(&self, sid: u32, zone: R) -> (i32, i32) {
        let (mx, my) = self.surfs.get(&sid).map(|s| s.margin).unwrap_or((0, 0));
        (mx + zone.x + zone.w / 2, my + zone.y + zone.h / 2)
    }

    pub fn on_click(&mut self, a: Act, button: u32, sid: u32, zone: R) {
        // полоса прокрутки всё сделала, пока её держали
        if matches!(a, Act::Roll(_)) {
            return;
        }
        #[cfg(all(feature = "connect-preview", target_os = "linux"))]
        if let Act::Connect(action) = a {
            if button == LMB && self.surf_kind(sid) == Some(SKind::Settings) {
                self.connect_discovery_click(action);
            }
            return;
        }
        if matches!(a, Act::OpenFlow | Act::FlowBarRun(_) | Act::FlowBarSettings) {
            if button != LMB || self.st.locked || self.st.screen_time.suspended || self.st.config_test.is_some() {
                return;
            }
            let surface = self.surf_kind(sid);
            match a {
                Act::OpenFlow if surface == Some(SKind::Bar) => {
                    let (out, _, _) = self.anchor(sid, zone);
                    self.open_popup("flow", &out, self.at_mid(sid, zone));
                }
                Act::FlowBarRun(id) if surface == Some(SKind::Popup) && self.st.popup_is("flow") => {
                    if self.flow_run_manual(id) {
                        self.close_popup();
                    }
                }
                Act::FlowBarSettings if surface == Some(SKind::Popup) && self.st.popup_is("flow") => {
                    self.close_popup();
                    self.open_settings_tab("flow");
                }
                _ => {}
            }
            return;
        }
        if let Act::Flow(a) = a {
            if button == LMB && self.surf_kind(sid) == Some(SKind::Settings) {
                self.flow_ui_click(a, sid, zone);
            }
            return;
        }
        if let Act::Sound(a) = a {
            if button == LMB && self.surf_kind(sid) == Some(SKind::Settings) {
                self.sound_click(a, sid, zone);
            }
            return;
        }
        if matches!(a, Act::Config(_)) {
            if button == LMB
                && matches!(
                    self.surf_kind(sid),
                    Some(SKind::Settings | SKind::ConfigTest)
                )
            {
                self.config_ui_click(&a);
            }
            return;
        }
        if self.st.config_test.is_some() && matches!(a, Act::PowerDo(_) | Act::ISys(_)) {
            self.config_end_test();
        }
        if self.st.config_test.is_some() {
            if let Act::STab(
                id @ ("config" | "about" | "color" | "look" | "anim" | "bar" | "dock" | "desktop"),
            ) = a
            {
                self.st.stab = id;
                self.st.field_focus = None;
                self.dirty_panels();
                return;
            }
            if !matches!(
                &a,
                Act::Settings
                    | Act::Block
                    | Act::Power
                    | Act::Ws(_)
                    | Act::Task(_)
                    | Act::DockItem(_)
                    | Act::Popup("sys" | "sound" | "net" | "bt" | "media" | "cal")
                    | Act::CalMonth(_)
                    | Act::CalDay(_)
            ) || button != LMB
            {
                return;
            }
        }
        // Только явные зоны компактного плеера; смена страницы и жесты
        // не проходят через общий MediaPlay и не пачкают весь интерфейс.
        match a {
            Act::Photo(id) | Act::PhotoRemove(id, _) if button == RMB => { self.photo_arm(id); return; },
            Act::PhotoRemove(id, ref name) => { if button == LMB { self.photo_remove(id,name); } return; }
            Act::Photo(_) => return,
            Act::WidgetMusicPage(id, page) => {
                if button == LMB
                    && self.st.widget_music_pages.dots_visible(id, std::time::Instant::now())
                {
                    self.widget_music_page(sid, id, page);
                }
                return;
            }
            Act::WidgetMusicToggle(id, page) => {
                if button == LMB { self.widget_music_toggle(sid, id, page); }
                return;
            }
            Act::WidgetMusicScroll(_) => return,
            _ => {}
        }
        let kind = self.surf_kind(sid);
        if matches!(a, Act::MediaPlay | Act::MediaPrev | Act::MediaNext)
            && self.widget_media_rejects(sid, &a) {
            return;
        }
        // клик мимо всплывашки/меню
        // ушли от карточки с полем ответа — оно сворачивается
        if self.st.reply.open && !self.st.reply.list && !matches!(kind, Some(SKind::Notifs(_))) {
            self.reply_fold();
        }
        if kind == Some(SKind::Catcher) {
            self.close_popup();
            self.close_menu();
            if self.st.walls_anchored {
                self.close_modal();
            }
            return;
        }
        // вписывали время таймера вкладки и щёлкнули мимо — поставить набранное
        if self.st.watch.edit.is_some() && a != Act::WatchTime {
            self.watch_edit_done(true);
        }
        match &a {
            Act::WatchTime => return self.watch_time_click(),
            Act::SwGo => return self.sw_go(),
            Act::SwLap => return self.sw_lap(),
            Act::TimerGo(id) => return self.timer_go(*id),
            Act::JobRow(_)
            | Act::JobFocus(_)
            | Act::JobStop(_)
            | Act::JobOpen(_)
            | Act::JobDismiss(_)
            | Act::JobsClear
            | Act::JobTimerDel(_) => {
                self.job_click(&a);
                return;
            }
            Act::TimerReset(id) => return self.timer_reset(*id),
            Act::NotesCheck(id, line) => return self.notes_check(*id, *line),
            Act::NotesBody(id) => {
                let (x, y) = self
                    .ptr
                    .filter(|p| p.0 == sid)
                    .map(|p| (p.1 as i32, p.2 as i32))
                    .unwrap_or((zone.x, zone.y));
                return self.notes_click(*id, x, y);
            }
            _ => {}
        }
        if a == Act::InfoClose {
            return self.desk_info_close();
        }
        // стол: выделяет нажатие (desk_press), отпускание только уточняет
        if matches!(a, Act::DeskItem(_) | Act::DeskBg) {
            return self.desk_release(&a, button);
        }
        match &a {
            Act::Drop(k) => return self.drop_open(k, sid, zone),
            Act::DropPick(v) => return self.drop_pick(v.clone()),
            Act::DropClose | Act::DropScroll => return self.drop_close(),
            _ => {}
        }
        if button == RMB && self.quick_open(&a) {
            return;
        }
        if let (Act::PlugBar(m), LMB) = (&a, button) {
            if let Some(who) = self.plug_popup_of(m) {
                let (out, _, _) = self.anchor(sid, zone);
                return self.plug_popup_open(who, &out, self.at_mid(sid, zone));
            }
        }
        if self.snapbar_click(&a, button) || self.plug_click(&a, button) {
            return;
        }
        if self.scene_click(&a, button) || self.folder_click(&a, button) {
            return;
        }
        if crate::screen_time_ui::settings_action(&a) && button != LMB {
            return;
        }
        // правая кнопка по картинке в выборе обоев: посмотреть крупно, а не поставить
        if button == RMB {
            match &a {
                Act::WallPick(i) => return self.walls_big(*i, zone),
                Act::WhPick(id) => return self.wh_big(id, zone),
                _ => {}
            }
        }
        if self.upd_click(&a) || self.settings_click(&a) || self.island_click(&a) || self.wh_click(&a) {
            return;
        }
        let (out, ax, ay) = self.anchor(sid, zone);
        match a {
            Act::Block => {
                if self.st.field_focus.is_some() && kind != Some(SKind::Modal) {
                    self.st.field_focus = None;
                }
            }
            // ── выбор обоев ─────────────────────────────────────────────────
            Act::WallPick(i) => self.walls_pick(i),
            Act::WallBigClose => {
                self.wall_big_close();
            }
            Act::WallsBack => self.walls_back(),
            Act::WallsUp => self.walls_up(),
            Act::WallsHere => self.walls_here(),
            Act::WallsSort => {
                self.st.set.walls_sort = if self.st.set.walls_sort == "name" {
                    "new"
                } else {
                    "name"
                }
                .into();
                let d = self.st.walls.dir.clone();
                self.walls_go(d);
            }
            // ── бар ─────────────────────────────────────────────────────────
            // своя команда (fuzzel, rofi…) — она; без неё — встроенный лаунчер
            Act::Launcher | Act::DockLauncher if self.st.set.launcher_cmd.trim().is_empty() => {
                self.launcher_toggle()
            }
            Act::Launcher | Act::DockLauncher => App::sh(&self.st.set.launcher_cmd.clone()),
            // Зона хранит ID реально нарисованной строки, не её прошлый индекс.
            Act::LaunchRow(id) => {
                if let Some(i) = self.st.launch.rows.iter().position(|r| r.item.id == id) {
                    if button == RMB && self.mods.shift { self.launcher_to_desk(i); }
                    else if button == RMB { self.launcher_pin(i); } else { self.launcher_click(i); }
                }
            }
            Act::EmojiCell(i) => self.emoji_pick(i, button == RMB),
            Act::EmojiRecent(k) => self.emoji_recent_pick(k, button == RMB),
            Act::EmojiCat(k) => self.emoji_cat(k),
            Act::ClipCard(i) => self.clip_copy(i),
            Act::ClipPin(i) => self.clip_pin(i),
            // корзина на карточке — нарочно: удаляет и закреплённые
            Act::ClipDel(i) => self.clip_delete(i, true),
            Act::ClipSettings => self.clip_settings(),
            Act::ClipPrivate => self.clip_private(None),
            Act::ClipPinOnly => self.clip_pin_only(),
            Act::ClipClear => self.clip_clear_click(),
            Act::LaunchDrag => self.launcher_header_click(),
            Act::Caffeine => self.toggle_caffeine(),
            Act::PowerProfile(id) => self.power_profiles(Some(id)),
            Act::NightToggle => self.night_toggle(),
            Act::BarWalls => self.walls_at(&out, self.at_mid(sid, zone), false),
            Act::WallsWeb(on) => self.walls_web(on),
            Act::CtlTile(k) => self.control_tile(&k),
            Act::CtlSettings => self.control_settings(),
            Act::Ctl(a) => self.ctl_act(a),
            Act::CtlTab(k) => self.switch_tab(k),
            Act::ScreenTimeRange(i) => {
                if button == LMB { self.screen_time_set_range(i); }
            }
            Act::ScreenTimeDay(d) => {
                let h = &mut self.st.screen_time;
                h.day = (d != h.today()).then_some(d);
                self.dirty(&SKind::Settings);
            }
            Act::ScreenTimeMonth(d) => {
                let first = crate::timenew::first_month(&self.st);
                let h = &mut self.st.screen_time;
                h.month = (h.month + d).clamp(first, 0);
                self.dirty(&SKind::Settings);
            }
            Act::CalcKey(k) => self.calc_key(k),
            Act::CalcHist(i) => self.calc_hist(i),
            Act::CalcClear => self.st.calc.clear_history(),
            Act::CalcCaret(n) => self.calc_caret(n),
            Act::CtlViz => {
                // стили по кругу, после последнего — «выкл» (захват звука не нужен), затем снова первый
                let st = crate::widgets::STYLES;
                self.st.set.ctl_viz = match st.iter().position(|(k, _)| *k == self.st.set.ctl_viz) {
                    Some(i) if i + 1 < st.len() => st[i + 1].0.into(),
                    Some(_) => "off".into(),
                    None => st[0].0.into(),
                };
                self.media_sync();
                self.settings_changed();
            }
            Act::CtlWeatherSet => {
                self.close_popup();
                self.open_settings_tab("system");
                self.st.field_focus = Some("weather_city");
            }
            Act::CtlWall => {
                self.close_popup();
                self.walls_open(false, false);
            }
            Act::ReplySend => self.reply_send(),
            Act::Power => self.toggle_modal(Modal::Power),
            Act::Settings => self.toggle_settings(),
            Act::Ws(id) => {
                if let Some(ws) = self.st.wm.ws.iter().find(|w| w.id == id).cloned() {
                    self.st.wm.focus_ws(&ws);
                }
            }
            Act::BatLimit(v) => self.bat_limit_set(v),
            Act::Task(id) => match button {
                RMB => {
                    let (x, y) = self.bar_menu_at(&out, (ax - 20, ay + 2), self.at_mid(sid, zone));
                    self.open_window_menu(id, &out, x, y)
                }
                MMB => self.st.wm.close_window(id),
                _ => self.st.wm.toggle_minimize(id),
            },
            Act::Tray(svc) => {
                let Some(it) = self.st.tray.iter().find(|t| t.service == svc) else {
                    return;
                };
                let (bus, path, menu, is_menu) =
                    (it.bus.clone(), it.path.clone(), it.menu.clone(), it.is_menu);
                // меню программы: под значком в баре или под её строкой во всплывашке трея
                // раскрытый островок — тоже всплывашка, но меню у него под полосой, как у бара
                let in_popup = kind == Some(SKind::Popup) && !self.st.popup_is("island");
                // из списка трея — меню над курсором; из бара — под баром (над нижним)
                let at_ptr = self
                    .ptr
                    .filter(|p| p.0 == sid)
                    .zip(self.surfs.get(&sid))
                    .map(|(p, s)| (s.margin.0 + p.1 as i32, s.margin.1 + p.2 as i32));
                self.tray_anchor = Some(match (in_popup, at_ptr) {
                    (true, Some((px, py))) => (out.clone(), px - 12, py - 4, true),
                    (true, None) => (out.clone(), ax - zone.w / 2 + 8, ay - zone.h, true),
                    _ => {
                        let below = if crate::bar::low(&self.st.set) {
                            ay
                        } else {
                            self.bar_bottom(&out) + 2
                        };
                        let (x, y) = self.bar_menu_at(&out, (ax - 20, below), self.at_mid(sid, zone));
                        (out.clone(), x, y, false)
                    }
                });
                if button == RMB || (button == LMB && is_menu) {
                    if !menu.is_empty() {
                        crate::dbus::tray_menu(&svc, &bus, &menu, self.tx.clone());
                    } else {
                        crate::dbus::tray_call(&bus, &path, "ContextMenu", ax, ay);
                    }
                } else {
                    crate::dbus::tray_call(
                        &bus,
                        &path,
                        if button == MMB {
                            "SecondaryActivate"
                        } else {
                            "Activate"
                        },
                        ax,
                        ay,
                    );
                    // программа открыла окно: всплывашка трея своё сделала
                    if in_popup {
                        self.close_popup();
                    }
                }
            }
            Act::Kb => self.st.wm.kb(crate::wm::Kb::Next),
            Act::Popup(k) => match (k, button) {
                ("sound", RMB) => audio::toggle_mute(),
                ("sound", MMB) => App::spawn(&["pavucontrol".into()]),
                // музыка: ПКМ — пауза/играть, СКМ — следующий трек
                ("media", RMB) => self.media_ctl("play-pause"),
                ("media", MMB) => self.media_ctl("next"),
                ("net", RMB) | ("bt", RMB) => App::spawn(&[if k == "net" {
                    "nm-connection-editor"
                } else {
                    "blueman-manager"
                }
                .into()]),
                ("cal", RMB) => {
                    self.st.set.dnd = !self.st.set.dnd;
                    self.settings_changed();
                }
                ("sys", RMB) => self.open_sysmon(),
                // шторку открывает только её кнопка; свои окошки у часов, сети и других модулей ещё
                // не переделаны
                _ if kind == Some(SKind::Bar)
                    && !crate::control::OLD_PAGES
                    && k != "control"
                    && crate::control::is_tab(k)
                    && !crate::barpop::has(k)
                    && !crate::island::on(&self.st.set) => {}
                _ => {
                    // сбоку всплывашка встаёт на высоте значка
                    self.open_popup(k, &out, self.at_mid(sid, zone))
                }
            },
            // ── питание ─────────────────────────────────────────────────────
            Act::PowerDo(i) => self.power_do(i),
            Act::ISys(a) => {
                self.close_popup();
                self.sys_action(a);
            }
            // ── меню ────────────────────────────────────────────────────────
            // ПКМ по программе в списке трея (из островка) — её меню, как ПКМ по значку
            Act::Menu(i) if button == RMB && self.menu_tray_svc(i).is_some() => {
                let Some(svc) = self.menu_tray_svc(i) else {
                    return;
                };
                let Some(it) = self.st.tray.iter().find(|t| t.service == svc) else {
                    return;
                };
                let (bus, path, menu) = (it.bus.clone(), it.path.clone(), it.menu.clone());
                let at = self
                    .ptr
                    .filter(|p| p.0 == sid)
                    .zip(self.surfs.get(&sid))
                    .map_or((ax, ay), |(p, s)| {
                        (s.margin.0 + p.1 as i32, s.margin.1 + p.2 as i32)
                    });
                // меню программы — под курсором, на месте строки: курсор сразу на нём
                self.tray_anchor = Some((out.clone(), at.0 - 12, at.1 - 10, false));
                // меню программы встанет подуровнем списка («назад» — к списку); без своего меню у
                // программы — её собственное, список закрыть
                if !menu.is_empty() {
                    crate::dbus::tray_menu(&svc, &bus, &menu, self.tx.clone());
                    self.tray_sub = Some(svc);
                } else {
                    self.close_menu();
                    crate::dbus::tray_call(&bus, &path, "ContextMenu", at.0, at.1);
                }
            }
            Act::Menu(i) => self.menu_pick(i),
            Act::MenuBack => self.menu_pick(0),
            Act::MenuChip(i, j) => self.menu_chip(i, j),
            Act::WSet(_, "_panel", cmd) => self.widget_panel_go(cmd),
            Act::WFontFocus => {
                if self.st.menu.as_ref().is_some_and(|m| m.nav.page == crate::wpanel::Page::Font) {
                    self.st.field_focus = Some("w_font_search");
                    self.dirty(&SKind::Menu);
                }
            }
            Act::WFont(id, name) => {
                if button == LMB { self.widget_font_pick(id, &name); }
            }
            Act::WSet(id, key, val) => {
                let picking_face=self.st.menu.as_ref().is_some_and(|m|match m.nav.page{
                    crate::wpanel::Page::Faces => key=="style",
                    crate::wpanel::Page::Choice(_) => true,
                    _=>false,
                });
                if matches!(key, "close" | "on" | "dup") {
                    self.close_menu();
                }
                if key != "close" {
                    self.menu_act(crate::menu::MAct::Widget(id, key, val.to_string()));
                    if picking_face {
                        if let Some(m)=self.st.menu.as_mut(){m.nav.page=crate::wpanel::Page::Look;m.nav.part=0;m.cur=None;}
                    }
                    self.menu_refresh();
                }
            }
            Act::WDel(id) => {
                self.close_menu();
                self.menu_act(crate::menu::MAct::WidgetDel(id));
            }
            // ── всплывашки ──────────────────────────────────────────────────
            Act::CalMonth(d) => {
                self.st.cal_month = if d == 0 { 0 } else { self.st.cal_month + d };
                // «к сегодня» — и выбор снимается
                if d == 0 {
                    self.st.cal_pick = None;
                }
            }
            Act::CalDay(day) => {
                self.st.cal_pick = if self.st.cal_pick == Some(day) {
                    None
                } else {
                    Some(day)
                };
            }
            Act::VolSlider | Act::MicSlider | Act::AppVol(_) => {}
            Act::VolMute => audio::toggle_mute(),
            Act::MicMute => audio::toggle_mic(),
            Act::AppMute(i) => audio::mute_stream(i),
            Act::Sink(name) => {
                // у другого выхода своя громкость: прежнюю не держать
                self.st.ctl_hold = None;
                audio::set_sink(&name)
            }
            Act::SinkPort(sink, port) => {
                self.st.ctl_hold = None;
                audio::set_port(&sink, &port)
            }
            Act::Source(name) => {
                self.st.ctl_hold = None;
                audio::set_source(&name)
            }
            Act::MediaPlay | Act::Vinyl => self.media_ctl("play-pause"),
            // сразу на экране и в списке плееров (из него собирается показанный), плеер подтвердит
            // своей строкой
            Act::MediaRepeat => {
                let rep: String =
                    crate::media::repeat_next(&self.st.media.inst, &self.st.media.repeat).into();
                self.media_patch(|m| m.repeat = rep.clone());
            }
            Act::MediaShuffle => {
                crate::media::shuffle_toggle(&self.st.media.inst);
                self.media_patch(|m| m.shuffle = m.shuffle.map(|v| !v));
            }
            Act::MediaNext => self.media_ctl("next"),
            Act::MediaPrev => self.media_ctl("previous"),
            // шапка всплывашки музыки: ЛКМ — следующий плеер, ПКМ — прошлый
            Act::MediaPlayer => self.media_step(if button == RMB { -1 } else { 1 }),
            Act::Wifi(on) => net::wifi_cmd(
                vec![
                    "radio".into(),
                    "wifi".into(),
                    if on { "on" } else { "off" }.into(),
                ],
                self.tx.clone(),
                self.st.net.clone(),
            ),
            Act::WifiNet(ssid) => self.wifi_connect(&ssid),
            Act::WifiQr if button == LMB => self.wifi_qr_toggle(),
            Act::RecordStop if button == LMB => self.record_stop(false),
            Act::WifiRescan => {
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(crate::app::Msg::Net(net::query_wifi(true)));
                });
            }
            Act::NetEditor => {
                self.close_popup();
                App::open_tool(&["nm-connection-editor"], &["nmtui"]);
            }
            Act::BtManager => {
                self.close_popup();
                self.open_settings_tab("bt");
            }
            Act::BtPower(on) => net::bt_power(&self.st.bt.adapter.clone(), on, self.tx.clone()),
            Act::BtDev(path) => {
                let Some(d) = self.st.bt.devices.iter().find(|d| d.path == path).cloned() else {
                    return;
                };
                self.st.bt.busy = path;
                net::bt_toggle_dev(d, self.tx.clone(), self.st.bt.clone());
            }
            Act::BtOpen(path) => {
                // свернул — список остаётся там, куда его докрутило раскрытое
                self.st.bt_scroll = self.st.bt_shown.get();
                self.st.bt_open = if self.st.bt_open == path {
                    String::new()
                } else {
                    path
                };
            }
            Act::BtTrust(path) => {
                let Some(d) = self.st.bt.devices.iter().find(|d| d.path == path).cloned() else {
                    return;
                };
                let on = !d.trusted;
                net::bt_trust(d, on, self.tx.clone());
            }
            Act::BtList(_) => {
                self.st.bt_scroll = self.st.bt_shown.get();
                self.st.bt_open.clear();
            }
            Act::BtConnectOn => {
                self.st.set.bt_connect_on = !self.st.set.bt_connect_on;
                self.settings_changed();
            }
            Act::BtForget(path) => {
                let Some(d) = self.st.bt.devices.iter().find(|d| d.path == path).cloned() else {
                    return;
                };
                self.st.bt_open.clear();
                net::bt_remove(&self.st.bt.adapter.clone(), d, self.tx.clone());
            }
            Act::BakRestore(n) => self.bak_restore(&n),
            Act::BakDel(n) => self.bak_del(&n),
            Act::BtScan => net::bt_scan(&self.st.bt.adapter.clone(), self.tx.clone()),
            Act::Dnd => {
                self.st.set.dnd = !self.st.set.dnd;
                self.settings_changed();
            }
            Act::NotifStackOpen(key) if button == LMB => {
                if matches!(kind, Some(SKind::Notifs(_))) {
                    if !self.st.popup_is("cal") {
                        let (out, _, _) = self.anchor(sid, zone);
                        self.open_popup("cal", &out, self.at_mid(sid, zone));
                    }
                    self.st.notifs.expanded.insert(key.clone());
                    self.st.notif_scroll = crate::popups::notif_stack_offset(&self.st, &key);
                } else if !self.st.notifs.expanded.remove(&key) {
                    self.st.notifs.expanded.insert(key);
                }
            }
            Act::NotifStackMenu(key) if button == LMB => {
                let menu = &mut self.st.notifs.menu_app;
                *menu = if menu.as_deref() == Some(key.as_str()) { None } else { Some(key) };
            }
            Act::NotifMuteApp(key) if button == LMB => self.notif_toggle_history_only(&key),
            Act::NotifClearApp(key) if button == LMB => self.notif_clear(Some(&key)),
            Act::NotifClear => self.notif_clear(None),
            Act::NotifDismissStack(key) if button == LMB => self.notif_dismiss_stack(&key),
            Act::NotifDel(id) => {
                self.st.notifs.remove(id, kind == Some(SKind::Popup));
                crate::dbus::notif_closed(id, 2);
                self.sync_notifs();
            }
            Act::NotifAct(..) if !crate::notif::Mode::get(&self.st.set).full() => {},
            Act::NotifAct(id, key) if key == "inline-reply" => self.reply_open(id, kind == Some(SKind::Popup)),
            Act::NotifAct(id, key) => {
                // своё уведомление скриншота: открыть снимок или его папку
                if !self.own_note_action(id, &key) {
                    crate::dbus::notif_action(id, &key);
                }
                self.st.notifs.remove(id, false);
                crate::dbus::notif_closed(id, 2);
                self.sync_notifs();
            }
            Act::NotifClick(id) => {
                if button == RMB {
                    self.st.notifs.remove(id, false);
                    crate::dbus::notif_closed(id, 2);
                    self.sync_notifs();
                } else {
                    self.notif_click(id, true);
                    if kind == Some(SKind::Popup) {
                        self.close_popup();
                    }
                }
            }
            Act::DockItem(i) => self.dock_click(i, button, sid, zone),
            Act::DockTrash => App::open_trash(),
            Act::SoundTab => {
                self.close_popup();
                self.open_settings_tab("sound");
            }
            Act::SysMon => {
                self.close_all();
                self.open_sysmon();
            }
            // ── виджеты ─────────────────────────────────────────────────────
            Act::WDrag(id) | Act::WMenu(id) | Act::WResize(id, _) => {
                self.select_widget(id);
                if button == RMB || matches!(a, Act::WMenu(_)) {
                    self.open_widget_menu(id);
                }
            }
            Act::EditDone => self.widget_editor_finish(),
            Act::LockField => {}
            Act::LockGo => self.lock_go(),
            _ => {}
        }
        self.dirty_all();
    }

    pub fn on_wheel(&mut self, a: Act, d: i32) {
        if self.st.config_test.is_some()
            && !matches!(
                a,
                Act::SScroll | Act::SSideScroll | Act::Ws(_) | Act::CalMonth(_) | Act::CalDay(_) | Act::Popup("cal")
            )
        {
            return;
        }
        let up = d < 0;
        // режим расстановки: колесо над виджетом ничего не делает (размер — за боковые ручки)
        if let Act::WDrag(_) | Act::WMenu(_) = a {
            return;
        }
        // большой вид уведомлений островка: колесо листает карточки
        if self.st.popup_is("island")
            && self
                .st
                .island
                .big
                .as_ref()
                .is_some_and(|b| b.kind == "notifs" && !b.back)
        {
            let n = self.st.notifs.history_rows().len();
            let s = &mut self.st.island.notif_skip;
            *s = if up {
                s.saturating_sub(1)
            } else {
                (*s + 1).min(n.saturating_sub(1))
            };
            self.dirty(&SKind::Popup);
            return;
        }
        // поверх панели управления открыто окошко Bluetooth: колесо листает его список
        if self.st.popup_is("control") && crate::btsheet::is_open(&self.st) {
            self.bt_sheet_scroll(up);
            return;
        }
        if self.st.popup_is("control") && crate::quick::is_open(&self.st) {
            return self.quick_wheel(&a, up);
        }
        // окошки бара: ползунок — его шаг, список листается; над самим баром колесо — как всегда
        if matches!(a, Act::Ctl(CtlAct::Slide(_))) {
            return self.quick_wheel(&a, up);
        }
        if crate::barpop::rolls(&self.st)
            && matches!(a, Act::Block | Act::Sink(_) | Act::SinkPort(..) | Act::Source(_) | Act::WifiNet(_) | Act::Wifi(_) | Act::NetEditor)
        {
            return self.quick_wheel(&a, up);
        }
        if self.st.popup_is("bt") && matches!(a, Act::Block | Act::BtOpen(_) | Act::BtDev(_)) {
            return self.bt_sheet_scroll(up);
        }
        if self.st.popup_is("cal")
            && matches!(a, Act::NotifList | Act::NotifClick(_) | Act::NotifStackOpen(_) | Act::NotifAct(..))
        {
            self.note_scroll(up);
            return;
        }
        match a {
            Act::Popup("sound" | "media" | "control") | Act::VolSlider | Act::VolMute => {
                self.st.flow_volume.manual_override();
                audio::step_volume(if up { 1 } else { -1 })
            }
            Act::CtlBright => self
                .ctl_brightness(self.st.leds.bright.unwrap_or(0.5) + if up { 0.05 } else { -0.05 }),
            Act::CtlVol => self
                .ctl_volume((self.st.audio.volume + if up { 0.05 } else { -0.05 }).clamp(0.0, 1.0)),
            Act::Popup("fan") | Act::FanLevel | Act::Ctl(CtlAct::Fan(_)) => {
                self.st.fan.step(up);
                self.dirty(&SKind::Popup);
                self.dirty(&SKind::Bar);
            }
            Act::WallPick(_) | Act::WallsScroll => self.walls_scroll(if up { -1 } else { 1 }),
            Act::DropPick(_) | Act::DropScroll => self.drop_scroll(if up { -1 } else { 1 }),
            Act::SFont(_) | Act::SFontScroll => self.font_scroll(if up { -1 } else { 1 }),
            Act::MicSlider | Act::MicMute => {
                let v = (self.st.audio.mic + if up { 0.05 } else { -0.05 }).clamp(0.0, 1.0);
                audio::set_mic(v);
            }
            Act::AppVol(i) | Act::AppMute(i) => {
                if let Some(s) = self.st.audio.streams.iter().find(|s| s.idx == i) {
                    audio::set_stream(i, (s.vol + if up { 0.05 } else { -0.05 }).clamp(0.0, 1.0));
                }
            }
            Act::Ws(_) => {
                self.st.wm.act(crate::wm::Do::WsStep(up));
            }
            Act::DockItem(i) => self.dock_wheel(i, up),
            Act::Vinyl => self.vinyl_wheel(up),
            Act::PlugBar(_) => {
                self.plug_wheel(&a, up);
            }
            Act::WatchTime => self.timer_wheel(crate::timer::TAB, up),
            Act::CalcList | Act::CalcHist(_) => self.calc_scroll(up),
            Act::LaunchList | Act::LaunchRow(_) => self.launcher_scroll(up),
            Act::EmojiGrid | Act::EmojiCell(_) => self.emoji_scroll(up),
            Act::ClipList | Act::ClipCard(_) | Act::ClipPin(_) | Act::ClipDel(_) => {
                self.clip_scroll(up)
            }
            // уведомления в календаре: колесо над списком или карточкой
            Act::NotifList | Act::NotifClick(_) | Act::NotifDel(_)
            | Act::NotifStackOpen(_) | Act::NotifStackMenu(_)
            | Act::NotifMuteApp(_) | Act::NotifClearApp(_) if self.st.popup_is("cal") => {
                let max = self.st.notif_scroll_max.get();
                self.st.notif_scroll =
                    (self.st.notif_scroll.min(max) + if up { -40 } else { 40 }).clamp(0, max);
                self.dirty(&SKind::Popup);
            }
            Act::NotesBody(id) => {
                let h = self
                    .surfs
                    .values()
                    .find(|s| s.kind == SKind::Widget(id))
                    .map_or(300, |s| s.h);
                self.notes_scroll(id, up, h - 40);
            }
            // колонки bluetooth: колесо над колонкой или её строкой листает её
            Act::BtList(_)
            | Act::BtOpen(_)
            | Act::BtDev(_)
            | Act::BtTrust(_)
            | Act::BtForget(_) => {
                let mine = match &a {
                    Act::BtList(m) => *m,
                    Act::BtOpen(p) | Act::BtDev(p) | Act::BtTrust(p) | Act::BtForget(p) => self
                        .st
                        .bt
                        .devices
                        .iter()
                        .find(|d| &d.path == p)
                        .is_none_or(|d| d.paired),
                    _ => true,
                };
                let k = if mine { 0 } else { 1 };
                let max = self.st.bt_scroll_max.get()[k];
                // от того, что видно: раскрытое могло докрутить список в кадре
                self.st.bt_scroll[k] =
                    (self.st.bt_shown.get()[k] + if up { -1 } else { 1 }).clamp(0, max);
                self.dirty(&SKind::Popup);
            }
            Act::CtlTab(_) => {
                if let Some(k) = self
                    .st
                    .popup
                    .as_ref()
                    .map(|p| crate::control::tab_step(&self.st.set, p.kind, up))
                {
                    self.switch_tab(k);
                }
            }
            Act::Kb => self.st.wm.kb(if up {
                crate::wm::Kb::Prev
            } else {
                crate::wm::Kb::Next
            }),
            // и над числами тоже: они занимают почти весь календарь
            Act::CalMonth(_) | Act::CalDay(_) | Act::Popup("cal") => {
                self.st.cal_month += if up { -1 } else { 1 };
                self.dirty(&SKind::Popup);
            }
            Act::Tray(svc) => {
                if let Some(it) = self.st.tray.iter().find(|t| t.service == svc) {
                    crate::dbus::tray_call(
                        &it.bus,
                        &it.path,
                        "Scroll",
                        if up { -120 } else { 120 },
                        0,
                    );
                }
            }
            Act::SSlider(key, from, to, seg) => {
                let cur = crate::fxset::get_f32(self.st.set.fx_for(&self.st.fx_edit_out), key)
                    .unwrap_or_else(|| crate::prefs::settings_get_f32(&self.st.set, key));
                let step = (to - from) / seg as f32;
                self.slider_set(key, (cur + if up { step } else { -step }).clamp(from, to));
            }
            Act::SNum(k, _) => {
                self.st.set.step_num(k, if up { 1 } else { -1 });
                self.settings_changed();
            }
            _ => {}
        }
    }

    /// первая найденная графическая программа, иначе текстовая в терминале: на чистой системе
    /// nm-connection-editor и blueman часто не стоят, а nmtui и bluetoothctl идут с сервисами
    fn open_tool(gui: &[&str], tui: &[&str]) -> bool {
        if let Some(g) = gui.iter().find(|b| crate::proc::which(b)) {
            App::spawn(&[g.to_string()]);
            return true;
        }
        let Some(bin) = tui.iter().find(|b| crate::proc::which(b)) else {
            return false;
        };
        let term = crate::proc::term();
        let mut v = vec![term.clone()];
        if !term.ends_with("kitty") {
            v.push("-e".into());
        }
        v.push(bin.to_string());
        App::spawn(&v);
        true
    }

    fn open_sysmon(&self) {
        if !App::open_tool(&[], &["btop", "htop"]) {
            App::spawn(&["plasma-systemmonitor".into()]);
        }
    }
}
