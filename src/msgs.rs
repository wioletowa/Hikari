// Сообщения нитей (Msg): данные источников (niri, звук, сеть, D-Bus, сканы) приходят сюда и
// ложатся в State; что поменялось — помечается к перерисовке.

use crate::app::*;
use crate::{dbus, wm};
use std::time::Duration;

impl App {
    // ── сообщения нитей ─────────────────────────────────────────────────────
    pub(crate) fn on_msg(&mut self, m: Msg) {
        if self.st.config_test.is_some()
            && matches!(
                &m,
                Msg::Backups(..)
                    | Msg::Templates(..)
                    | Msg::Wall(..)
                    | Msg::WhApplied(..)
                    | Msg::Cut(..)
                    | Msg::CutDl(..)
                    | Msg::Desk(..)
                    | Msg::DeskRenamed(..)
                    | Msg::DeskDropped(..)
                    | Msg::DeskPlaced(..)
                    | Msg::DeskPasted(..)
                    | Msg::PhotoImported(..)
                    | Msg::PrepareSleep
            )
        {
            self.config_end_test();
        }
        match m {
            Msg::ConfigPicked { save, path } => self.config_picked(save, path),
            Msg::Backups(entries, result, reload) => {
                self.st.backups = entries;
                self.st.bak_busy = false;
                self.st.bak_msg =
                    result.unwrap_or_else(|e| crate::tf!("не вышло: {}", "failed: {}", e));
                if reload {
                    self.ipc("reload");
                }
                self.dirty_panels();
            }
            Msg::Wm(v) => {
                #[cfg(feature = "umbriel")]
                if !self.st.wm.accepts_focus_sample(&v) {
                    return;
                }
                let layout_only = wm::layout_only(&v);
                let overview = self.st.wm.overview;
                let ws_before = self.st.wm.ws.iter().find(|w| w.focused).map(|w| w.id);
                let focus_update = self.st.screen_time.observe(|| wm::screen_time_event(&v));
                let changed = focus_update == Some(wm::FocusUpdate::Changed);
                let before = if changed {
                    self.st.wm.focused_win().map(|w| (w.id, w.app_id.clone()))
                } else { None };
                let focus_was = self.st.wm.focused_win().map(|w| w.id);
                let evs = self.st.wm.handle(v);
                self.notif_focus(focus_was);
                if matches!(focus_update, Some(wm::FocusUpdate::Disconnected | wm::FocusUpdate::Snapshot)) {
                    self.st.screen_time.stop_segment();
                }
                if self.st.screen_time.enabled() && (overview != self.st.wm.overview ||
                    (changed &&
                        before.as_ref().map(|(id, app)| (*id, app.as_str()))
                        != self.st.wm.focused_win().map(|w| (w.id, w.app_id.as_str())))) {
                    self.st.screen_time.stop_segment();
                }
                if self.st.wm.casting && self.st.notifs.has_test() {
                    self.dismiss_notif_test();
                }
                self.island_ws(ws_before);
                self.folder_watch();
                // стол сменился: окна «картинка в картинке» — за ним
                self.pip_follow(ws_before);
                self.tuck_sync();
                // фокус мог уйти на другой монитор: полоса у края — за ним
                self.peek_sync();
                if self.st.wm.overview != overview {
                    // поверх игры кайма видна только в обзоре: захват звука — тоже
                    self.viz_sync();
                }
                for e in evs {
                    match e {
                        wm::Ev::KbSwitched => {
                            self.show_osd("layout");
                            // метка раскладки на экране блокировки
                            if self.st.locked {
                                for l in self.lock_surfs.iter_mut() {
                                    l.dirty = true;
                                }
                            }
                        }
                        wm::Ev::NewWindow(id) => self.on_new_window(id),
                        wm::Ev::Changed => {}
                    }
                }
                self.game_sync();
                self.flow_refresh();
                if !layout_only {
                    self.sync_dock();
                    // окна и столы видны только в баре и доке: виджеты и всплывашки их не рисуют,
                    // а события niri идут на каждую смену фокуса
                    self.dirty_where(|k| matches!(k, SKind::Bar | SKind::Dock));
                }
            }
            Msg::Ipc(cmd) => self.ipc(&cmd),
            Msg::Audio(mut a) => {
                // тянут ползунок панели: свежее — его значение, а не запоздалый ответ
                if self.ctl_holding() {
                    a.volume = self.st.audio.volume;
                    a.mic = self.st.audio.mic;
                }
                let old = &self.st.audio;
                let touched = old.ready && (a.volume != old.volume || a.muted != old.muted);
                let mic = old.ready && (a.mic != old.mic || a.mic_muted != old.mic_muted);
                let old = std::mem::replace(&mut self.st.audio, a);
                self.sound_audio(&old);
                self.st.flow_volume.audio_changed();
                self.flow_refresh();
                // первые секунды — состояние при старте, а не действие человека
                if self.st.started.elapsed() > Duration::from_millis(2500) {
                    if touched {
                        self.show_osd("volume");
                    } else if mic {
                        self.show_osd("mic");
                    }
                }
                self.dirty_where(|k| {
                    matches!(k, SKind::Bar | SKind::Popup | SKind::Osd)
                });
            }
            Msg::SoundFail(f) => {
                self.st.sound.fail = f;
                self.dirty(&SKind::Settings);
            }
            Msg::SoundRestart(bt, ok) => self.sound_restarted(bt, ok),
            Msg::MicLevel(n) => {
                self.st.sound.level = n;
                self.dirty(&SKind::Settings);
            }
            Msg::Viz(v) => {
                // ~30 раз в секунду: перерисовать только то, где эквалайзер (всплывашка с плеером,
                // виджет музыки, бар с модулем media), а не все бары и виджеты на всех мониторах
                self.st.viz_push(v);
                let isl = crate::island::shows_viz(&self.st);
                let (s, pop) = (
                    &self.st.set,
                    crate::popups::shows_viz(&self.st) || (isl && self.st.popup_is("island")),
                );
                // это лишь толчок: дальше эквалайзер сам просит кадры в частоту монитора (viz_live)
                let due = self.st.viz_at.elapsed().as_millis() >= 30 || self.st.viz.iter().all(|v| *v == 0.0);
                let playing = self.st.media.playing() && due;
                if due {
                    self.st.viz_at = std::time::Instant::now();
                }
                // островок раздвинут на смену трека — его эквалайзер в баре
                let bar = playing
                    && ((s.on_bar("media") && s.media_viz != "off")
                        || (isl && !self.st.popup_is("island")));
                let ws: Vec<u32> = if due {
                    s.widgets
                        .iter()
                        .filter(|w| {
                            w.on && w.kind == crate::widget_viz::KIND
                        })
                        .map(|w| w.id)
                        .collect()
                } else {
                    vec![]
                };
                self.dirty_where(|k| match k {
                    SKind::Popup => pop && playing,
                    SKind::Bar => bar,
                    SKind::Widget(id) => ws.contains(id),
                    _ => false,
                });
            }
            Msg::Media(m) => {
                let was = self.st.media.title.is_empty();
                self.media_got(m);
                // плашка музыки в шторке появилась или пропала — окно меняет высоту
                if was != self.st.media.title.is_empty() {
                    self.resize_popup();
                }
            },
            Msg::MediaWidgetControls(inst, caps) => self.media_widget_controls(&inst, caps),
            Msg::Players(l) => self.media_players(l),
            Msg::SmartPause(r) => {
                self.st.spause = r;
                self.dirty(&SKind::Settings);
            }
            Msg::Templates(r, recolor) => self.templates_done(r, recolor),
            Msg::About(specs, machine) => {
                (self.st.about.specs, self.st.about.machine) = (specs, machine);
                self.dirty_panels();
            }
            Msg::Art(url, img) => {
                let (px, hd, big) =
                    img.map_or((None, None, None), |(a, b, c)| (Some(a), Some(b), Some(c)));
                if let Some(hd) = hd {
                    self.st.art_hd.insert(url.clone(), std::rc::Rc::new(hd));
                }
                if let Some(big) = big {
                    self.st.art_big.insert(url.clone(), std::rc::Rc::new(big));
                }
                self.st.art.insert(url, px.map(std::rc::Rc::new));
                self.dirty_where(|k| matches!(k, SKind::Popup | SKind::Widget(_)));
            }
            Msg::Notif(n) => self.on_notif(n),
            Msg::NotifClose(id) => {
                // программа отозвала своё (прочитано в ней или на телефоне) — и из списка тоже
                self.st.notifs.remove(id, true);
                self.sync_notifs();
                self.dirty(&SKind::Bar);
                self.dirty(&SKind::Popup);
                // по спецификации: закрыто вызовом CloseNotification
                dbus::notif_closed(id, 3);
            }
            Msg::Tray(e) => {
                dbus::apply(&mut self.st.tray, e);
                self.dirty(&SKind::Bar);
                if self.st.popup_is("tray") {
                    self.dirty(&SKind::Popup);
                }
            }
            Msg::TrayMenu(svc, items) => self.open_tray_menu(&svc, items),
            Msg::Net(n) => {
                // сети не хватило пароля — поле под ней, курсор в нём
                let tab = self.st.settings_shown && self.st.stab == "wifi";
                if !n.ask.is_empty() && (tab || self.st.popup_is("net") || crate::quick::wifi_open(&self.st)) {
                    self.st.wifi_target = n.ask.clone();
                    self.st.wifi_pass.clear();
                    self.st.field_focus = Some("wifi");
                    if tab {
                        self.st.sscroll = (0, "wifi");
                    }
                }
                let same = self.st.net.wifi_present == n.wifi_present && self.st.net.loaded == n.loaded;
                self.st.net = n;
                if !same && self.st.popup_is("control") {
                    // плитка появилась или ушла: у панели другая высота
                    self.resize_popup();
                }
                self.dirty(&SKind::Popup);
                if tab {
                    self.dirty(&SKind::Settings);
                }
            }
            Msg::Bt(mut b) => {
                // сигналы BlueZ не знают, что идёт сопряжение: его состояние держим до ответа
                if !b.op {
                    b.msg = std::mem::take(&mut self.st.bt.msg);
                    b.busy = std::mem::take(&mut self.st.bt.busy);
                }
                // адаптер включился (или шелл запустился с включённым): доверенные — подключить
                let mut batteries: Vec<u32> = self.st.set.widgets.iter()
                    .filter(|w| w.kind == "btbattery" && (w.on || self.st.editing))
                    .map(|w| w.id).collect();
                if !batteries.is_empty() && !crate::widget_bt_battery::changed(&self.st.bt, &b) {
                    batteries.clear();
                }
                let came_up = b.present && b.powered && !(self.st.bt.present && self.st.bt.powered);
                self.st.bt = b;
                self.flow_refresh();
                self.island_bt();
                if came_up && self.st.set.bt_connect_on {
                    crate::net::bt_connect_pass(self.tx.clone());
                }
                self.dirty_where(|k| matches!(k, SKind::Popup | SKind::Bar)
                    || matches!(k, SKind::Widget(id) if batteries.contains(id)));
            }
            Msg::Pam(n, ok) => self.on_pam(n, ok),
            Msg::WhResults(gen, r) => self.wh_results(gen, r),
            Msg::WhThumb(gen, id, img) => self.wh_thumb(gen, id, img),
            Msg::WallBig(born, got) => self.wall_big_ready(born, got),
            Msg::WhApplied(r) => self.wh_applied(r),
            Msg::Jobs(l) => self.on_jobs(l),
            Msg::Camera(u) => {
                self.st.camera = u;
                self.dirty(&SKind::Bar);
            }
            Msg::ProfilesRefresh => self.power_profiles(None),
            Msg::Profiles(profiles, selected, failed) => {
                self.power_profiles_received(profiles, selected, failed);
            }
            Msg::BatLimit(now, failed) => self.bat_limit_done(now, failed),
            Msg::BatteryHistory(id, view) => self.battery_history_done(id, view),
            Msg::Leds(mut l, event) => {
                if self.ctl_holding() {
                    l.bright = self.st.leds.bright;
                }
                let old = std::mem::replace(&mut self.st.leds, l);
                if self.st.started.elapsed() > Duration::from_millis(2500) {
                    for kind in event.events(old, l) {
                        if !self.st.pending_leds.contains(&kind) {
                            self.st.pending_leds.push_back(kind);
                        }
                    }
                    self.next_led_osd();
                }
            }
            Msg::Lights(mut l) => {
                // ползунок ведут: его значение свежее
                if self.ctl_holding() {
                    for x in &mut l {
                        if let Some(o) = self.st.lights.iter().find(|o| (o.kbd, &o.name) == (x.kbd, &x.name)) {
                            x.now = o.now;
                        }
                    }
                }
                self.st.lights = l;
                self.dirty(&SKind::Popup);
            }
            Msg::Wall(n, img, accent, key) => self.wall_ready(n, img, accent, key),
            Msg::WallExtra(out, n, img) => self.wall_extra_ready(out, n, img),
            Msg::Cut(n, r) => self.cut_ready(n, r),
            Msg::CutDl(g, r) => self.cut_dl(g, r),
            Msg::OcrDl(g, r) => self.ocr_dl(g, r),
            Msg::Weather(w) => self.weather_got(w),
            Msg::TaskShot(s) => self.task_view_shot(s),
            Msg::LaunchWake => self.launcher_woke(),
            Msg::AppImage(m) => self.appimage_made(m),
            Msg::TextCopied(action, ok) => self.text_copied(action, ok),
            Msg::Plug(id, gen, line) => self.plug_msg(id, gen, line),
            Msg::PlugImg(path, img) => self.plug_img(path, img),
            Msg::Clip(e) => self.clip_event(e),
            Msg::SnapGrabbed(imgs) => self.on_grabbed(imgs),
            Msg::SnapNiri(info) => self.on_niri(info),
            Msg::Record(token, event) => {
                self.record_event(token, event);
                self.flow_refresh();
            }
            Msg::RecordDrafts(list) => self.record_draft_notes(list),
            Msg::RecordDraftDone(note, id, result) => self.record_draft_done(note, &id, result),
            Msg::RecordDirectory(r) => self.record_directory_picked(r),
            Msg::SnapDone {
                path,
                copied,
                err,
                thumb,
            } => self.on_snap_done(path, copied, err, thumb),
            Msg::SnapCopied(id, ok) => self.on_snap_copied(id,ok),
            Msg::SnapTranslation(event) => self.on_snap_translation(event),
            Msg::SnapQr(update) => {
                if let Some(qr) = self.st.snap.as_mut().and_then(|s| s.qr.as_mut()) {
                    if let Some(out) = qr.receive(update) { self.snap_dirty_out(&out); }
                }
            }
            Msg::SnapText(qr, text) => self.on_snap_text(qr, text),
            Msg::SnapPlug(id, req, r) => self.on_snap_plug(id, req, r),
            Msg::ClipThumb(job, key, img) => self.clip_thumb(job, key, img),
            Msg::ClipFile(job, path, info, thumb) => self.clip_file(job, path, info, thumb),
            Msg::LaunchRates(r) => self.launch_rates_done(r),
            Msg::Desk(dir, items) => self.desk_got(dir, items),
            Msg::DeskThumb(k, img) => self.desk_thumb(k, img),
            Msg::DeskDone(err) => self.desk_done(err),
            Msg::PhotoImported(id, tag, names, skipped) => self.photo_imported(id, tag, names, skipped),
            Msg::PhotoPreview(id,key,img) => self.photo_loaded(id,key,img),
            Msg::Shelf(m) => self.shelf_msg(m),
            Msg::FolderDrop(id, paths) => self.folder_add(id, &paths),
            Msg::DeskDropped(paths, at, mv) => self.desk_dropped(paths, at, mv),
            Msg::DeskRenamed(dir, pairs) => self.desk_renamed(dir, pairs),
            Msg::DeskPlaced(names, at, err) => self.desk_placed(names, at, err),
            Msg::DeskInfo(s) => self.desk_info(s),
            Msg::Caffeine(gen, fd) => self.caffeine_ready(gen, fd),
            Msg::EmojiCopy(ch) => self.emoji_copied(ch),
            Msg::PrepareSleep => {
                self.st.screen_time.suspended = true;
                #[cfg(all(feature = "connect-preview", target_os = "linux"))]
                self.connect_discovery_reset();
                self.screen_time_reset_input();
                self.prepare_sleep();
            }
            Msg::ResumeSleep => {
                self.st.flow_when_facts.wake();
                self.st.screen_time.suspended = false;
                self.screen_time_reset_input();
            }
            Msg::IconsRecolored => {
                self.res.icons.drop_cache();
                self.dirty_all();
            }
            Msg::DeskPasted(paths, dest, cut, cell) => self.desk_pasted(paths, dest, cut, cell),
            Msg::WallsListed(gen, dir, dirs, files, more) => {
                self.walls_listed(gen, dir, dirs, files, more)
            }
            Msg::WallThumb(gen, i, img) => self.walls_thumb(gen, i, img),
        }
    }

    pub(crate) fn on_new_window(&mut self, _id: u64) {}
}
