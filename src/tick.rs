// Тик шелла: раз в секунду (100 мс, пока что-то движется) — часы, датчики, батарея, файл
// настроек; таймеры простоя (замок, гашение экрана).

use crate::app::*;
use crate::clock::local_now;
use crate::proc::reap_inherited;
use std::time::{Duration, Instant};

/// сколько держать пустой стол, чтобы открылся редактор виджетов
const HOLD: Duration = Duration::from_millis(500);

/// как часто спокойный шелл отдаёт накопленную память и через сколько после закрытия окна
const REST: Duration = Duration::from_secs(300);
const REST_SOON: Duration = Duration::from_secs(30);
/// как часто код уходит из памяти совсем: горячее потом читается с диска, поэтому редко
const SHED: Duration = Duration::from_secs(1800);

impl App {
    /// нажали пустой стол: если через HOLD кнопку не отпустили и не повели — открыть редактор
    pub(crate) fn desk_hold(&mut self) {
        let at = Instant::now();
        self.st.desk_hold = Some(at);
        // похоже на зажатие: полные обои читаются заранее, чтобы вход их не ждал
        let early = calloop::timer::Timer::from_duration(HOLD / 3);
        let _ = self.handle.insert_source(early, move |_, _, app: &mut App| {
            if app.st.desk_hold == Some(at) {
                app.wall_need();
            }
            calloop::timer::TimeoutAction::Drop
        });
        let timer = calloop::timer::Timer::from_duration(HOLD);
        let _ = self.handle.insert_source(timer, move |_, _, app: &mut App| {
            // за это время могли отпустить и нажать снова: это уже другое зажатие
            if app.st.desk_hold == Some(at) {
                app.st.desk_hold = None;
                // кнопка ещё нажата: её отпускание к столу уже не относится
                app.press = None;
                app.st.desk.band = None;
                app.close_all();
                app.set_editing(true);
            }
            calloop::timer::TimeoutAction::Drop
        });
    }

    // ── тик: часы, датчики, файл настроек ───────────────────────────────────
    pub(crate) fn tick_interval(&self) -> Duration {
        let fast = self.st.notifs.has_test()
            || !self.st.notifs.popups.is_empty()
            || !self.st.notifs.leaving.is_empty()
            || self.st.osd.is_some()
            || self.st.field_focus.is_some()
            || self.st.locked;
        // лаунчер: курсор запроса и точки ожидания сети
        let fast = fast
            || matches!(
                self.st.modal,
                Some(
                    crate::app::Modal::Launcher
                        | crate::app::Modal::Clipboard
                        | crate::app::Modal::Emoji
                )
            );
        let fast = fast
            || self.st.island.live.is_some()
            || self.st.island.leave.is_some()
            || self.st.island.held.is_some()
            || self.st.island.closing.is_some()
            || self.st.peek.at.is_some()
            || self.st.peek.on;
        let fast = fast
            || self.st.wall_fade.is_some()
            || self.st.dock_leave.is_some()
            || !self.st.dock_bounce.is_empty()
            || self.st.dock_pop.is_some()
            || self.st.icons_job.is_some()
            // раскрытая папка следит, не ушли ли со стола
            || self.st.folder.is_some();
        // «новое»: точка дышит (news.rs) — только пока окно настроек открыто
        let fast = fast
            || (self.st.settings_shown
                && crate::news::unread(&self.st))
            || self.st.upd.busy();
        // смена обоев: свой темп кадров (обои под окнами niri будит редко); скриншот — вспышка и
        // курсор в горячем углу (snap_tick)
        let ms = if self.st.wall_fade.is_some() || self.st.air.values().any(|a| a.flying()) {
            33
        } else if self.st.snap.is_some() || self.st.snap_wait {
            40
        } else if fast {
            100
        } else {
            1000
        };
        // задачи крутятся: кадр бару на каждый шаг хвоста
        let ms = crate::jobs::step_ms(&self.st).map_or(ms, |s| ms.min(s));
        // змейка карточки музыки бежит
        let ms = match crate::vinyl::frames(&self.st) {
            Some((step, _)) => ms.min(step),
            None => ms,
        };
        // след секунды на часах «циферблат»
        let ms = match crate::widget_clock_dial::frames(&self.st) {
            Some((step, _)) => ms.min(step),
            None => ms,
        };
        Duration::from_millis(self.st.photo.next_ms(ms))
    }

    /// батарея садится: одно уведомление на 10% и одно на 5%, пока не поставят на зарядку
    pub(crate) fn bat_check(&mut self) {
        let Some(b) = self.st.sys.bat else { return };
        if b.charging || b.plugged {
            self.st.bat_warn = 0;
            return;
        }
        let lvl = if b.pct <= 5 {
            2
        } else if b.pct <= 10 {
            1
        } else {
            0
        };
        if lvl > self.st.bat_warn {
            self.st.bat_warn = lvl;
            let left = b
                .mins
                .map(|m| crate::tf!("осталось {} мин", "{} min left", m))
                .unwrap_or_default();
            self.toast_note(
                &crate::tf!("батарея {}%", "battery {}%", b.pct),
                if left.is_empty() {
                    "подключи зарядку"
                } else {
                    &left
                },
            );
        }
    }

    /// открыто что-то своё: сейчас не до уборки памяти
    fn panels_open(&self) -> bool {
        self.st.modal.is_some()
            || self.st.popup.is_some()
            || self.st.settings_shown
            || self.st.editing
            || self.st.locked
            || self.st.snap.is_some()
    }

    /// Шелл спокоен (окон его нет): вернуть системе то, что накопилось за работу, — картинки
    /// закрытого редактора, свободную кучу и отображённый код
    fn rest_tick(&mut self, now: Instant) {
        self.edges_back();
        if !self.st.editing
            && self.st.scene.heavy()
            && !self.stage_up()
        {
            self.st.scene = Default::default();
            hikari_px::trim_heap();
        }
        let busy = self.panels_open()
            || self.st.wall_fade.is_some()
            || self.st.air.values().any(|a| a.flying());
        if busy {
            self.rest_at = now + REST_SOON;
            return;
        }
        if now < self.rest_at {
            return;
        }
        self.rest_at = now + REST;
        hikari_px::trim_heap();
        hikari_px::unmap_code();
        hikari_px::font::unmap();
    }

    /// Программу поставили или убрали при работающем шелле — перечитать список: без этого её окно
    /// в доке и баре остаётся без имени и значка. Ждёт секунду тишины: установка пишет файлы пачкой.
    fn apps_refresh(&mut self) {
        let now = crate::icons::apps_stamp();
        let quiet = now == self.apps_seen;
        self.apps_seen = now;
        if !quiet || self.apps_seen == self.apps_read {
            return;
        }
        self.apps_read = self.apps_seen.clone();
        self.st.apps = crate::icons::load_apps();
        self.res.icons.forget_missing();
        self.dirty_all();
    }

    pub(crate) fn tick(&mut self) {
        self.config_tick();
        // часы и графики в редакторе идут
        if self.st.editing {
            self.dirty(&SKind::EditStage);
        }
        reap_inherited();
        self.screen_time_tick(Instant::now());
        #[cfg(all(feature = "connect-preview", target_os = "linux"))]
        self.connect_discovery_tick();
        // скриншот: вспышка догорела, курсор ушёл из горячего угла — закрыть оверлей
        self.snap_tick();
        self.annotate_expire(Instant::now());
        if self.st.record.is_some() {
            self.record_tick(Instant::now());
        }
        self.save_settings_if_changed();
        if self.st.config_test.is_none() && !self.config_save_blocked {
            self.bak_tick();
            self.icons_poll();
            self.upd_tick();
        }
        self.news_tick();
        // превью эффектов обоев: таймер мог не запуститься (вкладку открыли путём мимо
        // settings_changed) — подхватить; на паузе — кадр под новый размер
        self.fxprev_sync();
        self.fxprev_fit();
        let now = Instant::now();
        // старт позади (конфиги, темы значков, шрифты, все модули) или окно закрыто полминуты
        // назад: их код больше не исполняется — из памяти; нужное вернётся из кеша страниц
        if self.shed_at.is_some_and(|t| now >= t)
            && !self.panels_open()
        {
            // и потом изредка: за часы работы код набирается обратно
            self.shed_at = Some(now + SHED);
            hikari_px::shed_code();
        }
        // мигание курсора ввода — раз в полсекунды
        let blink = (self.st.started.elapsed().as_millis() / 500) % 2 == 0;
        if blink != self.st.blink {
            self.st.blink = blink;
            if self.st.reply.open {
                self.dirty_where(|k| matches!(k, SKind::Notifs(_) | SKind::Popup));
            }
            if matches!(self.st.field_focus, Some("w_font_search" | "w_photo_minutes")) {
                self.dirty(&SKind::Menu);
            } else if self.st.field_focus.is_some() {
                self.dirty_panels();
                self.dirty_where(|k| matches!(k, SKind::Widget(_) | SKind::Popup));
            }
            // замок: курсор мигает только в поле пароля — на мониторе с фокусом (lock.rs, main);
            // на остальных одни обои с часами, их заново не рисовать
            if self.st.locked {
                let fo = self.focus_out();
                let one = self.lock_surfs.len() == 1;
                for l in self.lock_surfs.iter_mut() {
                    if one || l.output == fo {
                        l.dirty = true;
                    }
                }
            }
            if matches!(
                self.st.modal,
                Some(
                    crate::app::Modal::Launcher
                        | crate::app::Modal::Clipboard
                        | crate::app::Modal::Emoji
                )
            ) {
                self.dirty(&SKind::Modal);
            }
        }
        // точки «…» у строки, что ждёт сеть: своим шагом, чаще мигания
        if crate::launcher::busy(&self.st) {
            self.dirty(&SKind::Modal);
        }
        self.photo_tick();
        self.jobs_tick();
        if self.st.config_test.is_none() {
            self.plug_tick();
        }
        if let Some((_, ids)) = crate::vinyl::frames(&self.st) {
            self.dirty_where(|k| matches!(k, SKind::Widget(id) if ids.contains(id)));
        }
        if let Some((_, ids)) = crate::widget_clock_dial::frames(&self.st) {
            let wall = crate::wallclock::widget(&self.st).is_some_and(|w| ids.contains(&w.id));
            self.dirty_where(|k| match k {
                SKind::Widget(id) => ids.contains(id),
                SKind::WallClock => wall,
                _ => false,
            });
        }
        if now.duration_since(self.last_sample) >= Duration::from_millis(990) {
            self.last_sample = now;
            self.launcher_refresh_open();
            // После перетаскивания на HiDPI в пуле остаются десятки МБ.
            // Композитор сохраняет последний буфер до следующего commit.
            if self
                .desk_drawn_at
                .is_some_and(|t| t.elapsed() >= Duration::from_secs(2))
            {
                for s in self.surfs.values_mut().filter(|s| s.kind == SKind::Desk) {
                    s.pool = None;
                    s.presented_pool = None;
                }
                self.desk_drawn_at = None;
            }
            self.weather_tick();
            self.timer_tick();
            // зима пришла или ушла (снег «зимой»)
            let outs = self.output_names();
            if outs.iter().any(|out| {
                crate::snow::on(&crate::fxset::View::new(&self.st, out))
                    != self.find_on(&SKind::Snow, out).is_some()
            }) {
                self.sync_snow();
            }
            // погода сменилась: туман или свет появились или ушли
            if outs.iter().any(|out| {
                crate::atmo::on(&crate::fxset::View::new(&self.st, out))
                    != self.find_on(&SKind::Atmo, out).is_some()
            }) {
                self.sync_atmo();
            }
            self.notes_sync();
            // игра на весь экран закрывает все бары: датчики видеокарты не нужны, а nvidia-smi раз в
            // 3 с под игрой — лишняя работа драйвера (рывки кадров)
            let fo = self.focus_out();
            let hidden = self.st.game.fullscreen
                && self
                    .output_names()
                    .iter()
                    .all(|n| *n == fo || !self.bar_on(n));
            self.st.sys.want_gpu = self.st.sys.has_gpu && self.uses("gpu") && !hidden;
            let had_battery = self.st.sys.bat.is_some();
            let bars = self.st.sys.wifi_bars;
            self.st.sys.sample();
            if bars != self.st.sys.wifi_bars {
                self.dirty(&SKind::Bar);
            }
            self.flow_refresh();
            if self.st.popup_is("bat") && had_battery != self.st.sys.bat.is_some() {
                if self.st.sys.bat.is_some() {
                    self.bat_limit_read();
                    self.battery_history_opened();
                    self.resize_popup();
                } else if self.st.profiles.is_some() {
                    self.resize_popup();
                } else {
                    self.close_popup();
                }
                self.dirty(&SKind::Popup);
            }
            // мощность и время меняются каждую секунду
            if crate::quick::battery_open(&self.st) {
                self.dirty(&SKind::Popup);
            }
            if self.st.popup_is("sys") || crate::island::shows_sys(&self.st) {
                self.st.procs.sample();
            }
            // вентилятор: история копится, пока модуль в баре, — открытая всплывашка видит прошлое
            if crate::features::FAN
                && (self.st.runtime_settings().on_bar("fan")
                    || self.st.runtime_settings().load_has("fan")
                    || self.st.popup_is("sys")
                    || self.st.popup_is("fan")
                    || crate::island::shows_fan(&self.st))
            {
                self.st.fan.sample();
                if self.st.popup_is("fan") || crate::island::shows_fan(&self.st) {
                    self.dirty(&SKind::Popup);
                }
            }
            self.wall_park();
            self.rest_tick(now);
            self.bat_check();
            // память видна только в настройках: не читать её каждую секунду зря
            if self.st.settings_shown || self.st.rss == 0.0 {
                self.st.rss = crate::sys::self_mem_mb();
            }
            // плеер во всплывашке: время и полоса позиции идут (с эквалайзером их двигают его кадры)
            if crate::popups::shows_player(&self.st)
                && self.st.media.playing()
                && !crate::popups::shows_viz(&self.st)
            {
                self.dirty(&SKind::Popup);
            }
            let lt = local_now();
            let playing = self.st.media.playing();
            let updates_each_second = |w: &crate::config::Widget| {
                w.on && (matches!(w.kind.as_str(), "graph" | "net")
                    || (w.kind == "clock" && (!crate::widgets::modern_clock_face(w)
                        || (w.seconds && crate::widgets::clock_face_shows_seconds(w))))
                    || (w.kind == "wallclock" && w.seconds && crate::widgets::clock_face_shows_seconds(w))
                    || (w.kind == "tileclock" && w.tile_clock.show_seconds)
                    || (playing && crate::widgets::styled_media(w)
                        && (!crate::widget_music_pages::is_dot(w)
                            || (self.st.widget_frames.contains_key(&w.id)
                                && self.st.widget_music_pages.progress_each_second(w.id,&self.st.media)))))
            };
            let live_widgets: Vec<u32> = self.st.set.widgets.iter()
                .filter(|w| updates_each_second(w)).map(|w| w.id).collect();
            let sec_needed = self.st.set.clock_seconds || !live_widgets.is_empty();
            if lt.min != self.last_min {
                // новая минута: всё, где есть часы
                self.last_min = lt.min;
                self.dirty_where(|k| {
                    matches!(
                        k,
                        SKind::Bar | SKind::Widget(_) | SKind::Popup | SKind::WallClock
                    )
                });
                for l in self.lock_surfs.iter_mut() {
                    l.dirty = true;
                }
            } else {
                // каждую секунду — только то, что правда меняется: бар (датчики, секунды), виджеты
                // часов, графиков и сети, часы на обоях с секундами. Прочие виджеты не трогать:
                // одинаковый кадр отсекается уже после рисования — работа CPU всё равно идёт
                self.dirty(&SKind::Bar);
                if sec_needed {
                    let wall = self
                        .st
                        .set
                        .widgets
                        .iter()
                        .any(|w| w.on && w.kind == "wallclock" && w.seconds && crate::widgets::clock_face_shows_seconds(w));
                    self.dirty_where(|k| match k {
                        SKind::Widget(id) => live_widgets.contains(id),
                        SKind::WallClock => wall,
                        _ => false,
                    });
                    if self.st.set.clock_seconds {
                        // часы с секундами есть и во всплывашках (островок, календарь)
                        self.dirty(&SKind::Popup);
                        for l in self.lock_surfs.iter_mut() {
                            l.dirty = true;
                        }
                    }
                }
            }
            self.check_settings_file();
            self.apps_refresh();
            self.appimage_renew();
            self.templates_tick();
            // ночной свет упал сам — значок в баре гаснет
            let n = self.st.night.running();
            if n != self.st.night.on {
                self.st.night.on = n;
                self.dirty(&SKind::Bar);
            }
        }
        // смена обоев: карточка панели управления идёт вместе с обоями; конец — отпустить прошлые
        if crate::wall::fade_k(&self.st).is_some() {
            if self.st.popup_is("control") {
                self.dirty(&SKind::Popup);
            }
            // кадр обоев — по таймеру, не дожидаясь ответа niri на прошлый
            let extra = &self.st.wall_extra;
            for s in self.surfs.values_mut().filter(|s| s.kind == SKind::Wall && !extra.contains_key(&s.output)) {
                s.dirty = true;
                s.frame_pending = false;
            }
            // стол закрыт окном на весь экран: под ним не рисуем, и смена сама не дойдёт до конца —
            // время вышло, значит, она закончена; откроют стол — сразу новые обои, без доигрывания
            if self.st.game.fullscreen && crate::wall::fade_k(&self.st).is_some_and(|k| k >= 1.0) {
                crate::wall::finish_fade(&self.st);
            }
            if crate::wall::fade_done(&self.st) {
                self.st.wall_prev = None;
                self.st.wall_fade = None;
                *self.st.wall_mix.borrow_mut() = None;
                self.dirty(&SKind::Wall);
                // слой объекта на время смены пуст — теперь показать
                self.dirty(&SKind::WallObj);
            }
        } else if self.st.wall_fade.is_some() {
            self.st.wall_fade = None;
            self.dirty(&SKind::WallObj);
        }
        self.air_tick();
        // уведомления и всплывашка громкости гаснут сами
        if self.notif_tick() {
            self.sync_notifs();
        }
        self.dock_tick();
        self.caffeine_tick();
        self.dnd_tick();
        self.island_tick();
        self.peek_tick();
        if let Some((_, t)) = self.st.osd {
            if t.elapsed().as_secs_f32() > self.st.set.osd_time {
                self.st.osd = None;
                self.close_kind(&SKind::Osd);
            }
        }
        if self.st.locked {
            self.st.pending_leds.clear();
        } else if self.st.osd.is_none() && self.st.island.live.is_none() {
            self.next_led_osd();
        }
    }

    pub(crate) fn uses(&self, src: &str) -> bool {
        let s = self.st.runtime_settings();
        s.widgets
            .iter()
            .any(|w| w.on && w.kind == "graph" && w.source == src)
            || (src == "gpu"
                && (self.st.popup_is("sys")
                    || crate::island::shows_sys(&self.st)
                    || (self.st.popup_is("island")
                        && s.island_tiles.iter().any(|t| t.kind == "load" && t.opts.iter().any(|o| o == "gpu")))
                    || (s.gpu_metrics_enabled()
                        && !self.st.bar_hidden
                        && !s.bar_hidden.iter().any(|m| m == "gpu")
                        && (if crate::island::on(s) {
                            s.island_mods.iter().chain(&s.island_left).chain(&s.island_right)
                                .any(|m| m == "gpu")
                        } else {
                            s.on_bar("gpu")
                        }))
                    || (!self.st.bar_hidden && !crate::island::on(s) && s.load_has("gpu"))))
    }

    // ── простой: замок и гашение экрана ─────────────────────────────────────
    pub(crate) fn setup_idle(&mut self) {
        let cfg = if self.st.caffeine.on {
            (0, 0)
        } else {
            (self.st.set.lock_after, self.st.set.screen_off_after)
        };
        if cfg == self.idle_cfg && !self.idle_notes.is_empty() {
            return;
        }
        self.idle_cfg = cfg;
        for n in self.idle_notes.drain(..) {
            n.destroy();
        }
        let (Some(idle), Some(seat)) = (self.idle.clone(), self.seat.seats().next()) else {
            return;
        };
        if cfg.0 > 0 {
            self.idle_notes
                .push(idle.get_idle_notification(cfg.0 * 60_000, &seat, &self.qh, 0));
        }
        if cfg.1 > 0 {
            self.idle_notes
                .push(idle.get_idle_notification(cfg.1 * 60_000, &seat, &self.qh, 1));
        }
    }
}

impl App {
    /// сдвиг страницы из рисования — в прокрутку; «новое»: кадры дыханию точки
    fn news_tick(&mut self) {
        if let Some(o) = self.st.page_off.take() {
            self.st.sscroll = (o, self.st.stab);
        }
        if !self.st.settings_shown {
            return;
        }
        if crate::news::unread(&self.st) {
            self.dirty_where(|k| matches!(k, SKind::Settings));
        }
    }
}
