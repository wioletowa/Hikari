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
                    | Msg::Themes(..)
                    | Msg::Wall(..)
                    | Msg::WhApplied(..)
                    | Msg::Cut(..)
                    | Msg::CutDl(..)
                    | Msg::Desk(..)
                    | Msg::DeskRenamed(..)
                    | Msg::DeskDropped(..)
                    | Msg::DeskPlaced(..)
                    | Msg::DeskPasted(..)
                    | Msg::HidePicked(..)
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
                let layout_only = wm::layout_only(&v);
                let overview = self.st.wm.overview;
                let ws_before = self.st.wm.ws.iter().find(|w| w.focused).map(|w| w.id);
                let evs = self.st.wm.handle(v);
                self.island_ws(ws_before);
                self.tuck_sync();
                // фокус мог уйти на другой монитор: полоса у края — за ним
                self.peek_sync();
                if self.st.wm.overview != overview {
                    // поверх игры кайма видна только в обзоре: захват звука — тоже
                    self.viz_sync();
                }
                // обзор, окна стола (пустой стол — тоже повод для плашки)
                self.ovmedia_sync();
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
                }
                let old = &self.st.audio;
                let touched = old.ready && (a.volume != old.volume || a.muted != old.muted);
                let mic = old.ready && (a.mic != old.mic || a.mic_muted != old.mic_muted);
                self.st.audio = a;
                // первые секунды — состояние при старте, а не действие человека
                if self.st.started.elapsed() > Duration::from_millis(2500) {
                    if touched {
                        self.show_osd("volume");
                    } else if mic {
                        self.show_osd("mic");
                    }
                }
                self.dirty_where(|k| {
                    matches!(k, SKind::Bar | SKind::Popup | SKind::Osd | SKind::OvMedia)
                });
            }
            Msg::Viz(v) => {
                // ~30 раз в секунду: перерисовать только то, где эквалайзер (всплывашка с плеером,
                // виджет музыки, бар с модулем media), а не все бары и виджеты на всех мониторах
                self.st.viz = v;
                let isl = crate::island::shows_viz(&self.st);
                let (s, pop) = (
                    &self.st.set,
                    crate::popups::shows_viz(&self.st) || (isl && self.st.popup_is("island")),
                );
                // эквалайзерам плеера хватит ~30 fps: каждый второй кадр
                let playing = self.st.media.playing() && self.st.viz_at.elapsed().as_millis() >= 30;
                if playing {
                    self.st.viz_at = std::time::Instant::now();
                }
                // островок раздвинут на смену трека — его эквалайзер в баре
                let bar = playing
                    && ((s.on_bar("media") && s.media_viz != "off")
                        || (isl && !self.st.popup_is("island")));
                let ws: Vec<u32> = if playing {
                    s.widgets
                        .iter()
                        .filter(|w| w.on && w.kind == "media" && crate::widgets::media_look(w) == "eq")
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
            Msg::Media(m) => self.media_got(m),
            Msg::Players(l) => self.media_players(l),
            Msg::SmartPause(r) => {
                self.st.spause = r;
                self.dirty(&SKind::Settings);
            }
            Msg::Themes(l, note, applied) => self.themes_listed(l, note, applied),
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
                self.dirty_where(|k| matches!(k, SKind::Popup | SKind::Widget(_) | SKind::OvMedia));
            }
            Msg::Notif(n) => self.on_notif(n),
            Msg::NotifClose(id) => {
                self.st.notifs.remove(id, false);
                self.sync_notifs();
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
                if !n.ask.is_empty() && self.st.popup_is("net") {
                    self.st.wifi_target = n.ask.clone();
                    self.st.wifi_pass.clear();
                    self.st.field_focus = Some("wifi");
                }
                self.st.net = n;
                self.dirty(&SKind::Popup);
            }
            Msg::Bt(mut b) => {
                // сигналы BlueZ не знают, что идёт сопряжение: его состояние держим до ответа
                if !b.op {
                    b.msg = std::mem::take(&mut self.st.bt.msg);
                    b.busy = std::mem::take(&mut self.st.bt.busy);
                }
                // адаптер включился (или шелл запустился с включённым): доверенные — подключить
                let came_up = b.present && b.powered && !(self.st.bt.present && self.st.bt.powered);
                self.st.bt = b;
                self.island_bt();
                if came_up && self.st.set.bt_connect_on {
                    crate::net::bt_connect_pass(self.tx.clone());
                }
                self.dirty_where(|k| matches!(k, SKind::Popup | SKind::Bar));
            }
            Msg::Pam(ok) => self.on_pam(ok),
            Msg::WhResults(gen, r) => self.wh_results(gen, r),
            Msg::WhThumb(gen, id, img) => self.wh_thumb(gen, id, img),
            Msg::WhApplied(r) => self.wh_applied(r),
            Msg::Jobs(l) => self.on_jobs(l),
            Msg::Camera(u) => {
                self.st.camera = u;
                self.dirty(&SKind::Bar);
            }
            Msg::Profiles(profiles, failed) => {
                self.st.profiles_busy = false;
                self.st.profiles = profiles;
                if failed {
                    self.toast_note(
                        crate::i18n::tr("батарея"),
                        crate::i18n::tr("не удалось сменить профиль питания"),
                    );
                }
                if self.st.popup_is("bat") {
                    self.dirty(&SKind::Popup);
                }
            }
            Msg::BatLimit(now, failed) => self.bat_limit_done(now, failed),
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
            Msg::Wall(n, img, accent) => self.wall_ready(n, img, accent),
            Msg::Cut(n, r) => self.cut_ready(n, r),
            Msg::CutDl(g, r) => self.cut_dl(g, r),
            Msg::Weather(w) => self.weather_got(w),
            Msg::LaunchWake => self.launcher_woke(),
            Msg::Plug(id, gen, line) => self.plug_msg(id, gen, line),
            Msg::Clip(e) => self.clip_event(e),
            Msg::SnapGrabbed(imgs) => self.on_grabbed(imgs),
            Msg::SnapNiri(info) => self.on_niri(info),
            Msg::SnapDone {
                path,
                copied,
                err,
                thumb,
            } => self.on_snap_done(path, copied, err, thumb),
            Msg::SnapText(qr, text) => self.on_snap_text(qr, text),
            Msg::ClipThumb(job, key, img) => self.clip_thumb(job, key, img),
            Msg::ClipFile(job, path, info, thumb) => self.clip_file(job, path, info, thumb),
            Msg::LaunchRates(r) => self.launch_rates_done(r),
            Msg::Desk(dir, items) => self.desk_got(dir, items),
            Msg::DeskThumb(k, img) => self.desk_thumb(k, img),
            Msg::DeskDone(err) => self.desk_done(err),
            Msg::DeskDropped(paths, at, mv) => self.desk_dropped(paths, at, mv),
            Msg::DeskRenamed(dir, pairs) => self.desk_renamed(dir, pairs),
            Msg::DeskPlaced(names, at, err) => self.desk_placed(names, at, err),
            Msg::DeskInfo(s) => self.desk_info(s),
            Msg::Caffeine(gen, fd) => self.caffeine_ready(gen, fd),
            Msg::EmojiCopy(ch) => self.emoji_copied(ch),
            Msg::PrepareSleep => self.prepare_sleep(),
            Msg::HidePicked(app) => self.hide_toggle(app),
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
