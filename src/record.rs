// Запись области: niri или umbriel + ScreenCast portal → PipeWire → GStreamer, только видео.
// Ни временный файл, ни уведомление не появляются до явного выбора и проверки монитора.
use crate::app::{App, Msg, SKind, State};
use crate::gfx::{R};
use crate::record_opts::{Format, Frame, Prefs};
use crate::ui::{Act, Cur, Ui};
use std::borrow::Cow;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use wayland_client::protocol::{wl_callback, wl_output};
use wayland_client::{Connection, Dispatch, QueueHandle};

const ABORT: u8 = 2;
/// Дольше рамку не ждём: оверлей снимка держит клавиатуру.
const FRAME_WAIT: Duration = Duration::from_millis(300);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Output {
    pub name: String,
    description: (String, String),
    global: u32,
    pub pos: (i32, i32),
    pub logical: (i32, i32),
    pub physical: (i32, i32),
    transform: wl_output::Transform,
}

#[derive(Clone)]
pub(super) struct Capture {
    pub output: Output,
    selection: R,
    pub frame: Frame,
    pub fps: u8,
    pub prefs: Prefs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Cancelled,
    Portal,
    Backend,
    WrongMonitor,
    Tool,
    Cursor,
    Format(Format),
    Geometry,
    Encoder,
    File,
    Changed,
    DraftInvalid,
    DraftStalled,
    DraftUnavailable,
    DraftTool,
}

impl Error {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Cancelled => "запись отменена",
            Self::Portal => "не удалось открыть портал записи экрана",
            Self::Backend if crate::features::UMBRIEL => "нужен портал umbriel: xdg-desktop-portal-umbriel",
            Self::Backend => "нужны свежий niri и портал GNOME с защитой окон",
            Self::WrongMonitor => "выбери в портале тот же монитор, что и при выделении",
            Self::Tool => "нужны GStreamer с PipeWire и ffprobe",
            Self::Cursor => "портал не поддерживает выбранный режим курсора",
            Self::Format(Format::Webm) => "WebM недоступен: нужен VP8 и muxer WebM",
            Self::Format(Format::Mkv) => "MKV недоступен: нужен VP8 и muxer Matroska",
            Self::Format(Format::Mp4) => "MP4 недоступен: нужны FFmpeg с libx264 и GStreamer Y4M",
            Self::Geometry => "эта область или масштаб монитора не поддерживается",
            Self::Encoder => "кодировщик не сохранил видео",
            Self::File => "не удалось записать файл в выбранную папку",
            Self::Changed => "монитор изменился во время записи",
            Self::DraftStalled => crate::i18n::select("обработка видео остановилась, черновик сохранён", "video processing stalled; the draft was kept"),
            Self::DraftInvalid => "видео не читается, исходный черновик оставлен",
            Self::DraftUnavailable => "черновик уже обработан, занят или недоступен",
            Self::DraftTool => "для восстановления нужны FFmpeg и ffprobe",
        }
    }
}

pub(super) struct Stop(Weak<AtomicU8>);
impl Stop {
    pub(super) fn mode(&self) -> u8 {
        self.0
            .upgrade()
            .map(|t| t.load(Ordering::Acquire))
            .unwrap_or(ABORT)
    }
    pub fn requested(&self) -> bool {
        self.mode() != 0
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Рамка записи создана, но ещё не нарисована: под ней пока оверлей снимка.
    Framing { since: Instant },
    Arming,
    Starting,
    Running { since: Instant, seconds: u64 },
    Finishing,
}

impl Phase {
    fn button(self) -> Option<Cow<'static, str>> {
        match self {
            Self::Starting => Some(Cow::Borrowed("Отмена")),
            Self::Running { seconds, .. } => Some(Cow::Owned(format_elapsed(seconds))),
            Self::Framing { .. } | Self::Arming | Self::Finishing => None,
        }
    }

    fn advance(&mut self, now: Instant) -> bool {
        let Self::Running { since, seconds } = self else {
            return false;
        };
        let elapsed = now.saturating_duration_since(*since).as_secs();
        if elapsed <= *seconds {
            return false;
        }
        *seconds = elapsed;
        true
    }
}

fn format_elapsed(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h == 0 {
        format!("{m:02}:{s:02}")
    } else {
        format!("{h}:{m:02}:{s:02}")
    }
}

pub struct Session {
    cap: Capture,
    flag: Arc<AtomicU8>,
    phase: Phase,
}

pub enum Update {
    Running(Instant),
    Remembered(String),
    Done(Result<PathBuf, Error>),
}

pub struct Barrier(Weak<AtomicU8>);

impl Output {
    pub(super) fn permission_key(&self) -> crate::record_permission::Monitor {
        crate::record_permission::Monitor {
            name: self.name.clone(),
            make_model: self.description.clone(),
            pos: self.pos,
            logical: self.logical,
            physical: self.physical,
            transform: self.transform as u32,
        }
    }
}

impl Capture {
    fn new(output: Output, area: R, scale: f64, fps: u8, prefs: Prefs) -> Option<Self> {
        let (w, h) = output.logical;
        let (pw, ph) = output.physical;
        // xdg-output даёт округлённый логический размер. Масштаб запрашиваем у
        // поверхности выделения и проверяем по физическому режиму, не угадываем.
        if !(output.transform == wl_output::Transform::Normal
            || (output.name == "winit" && output.transform == wl_output::Transform::Flipped180))
            || !scale.is_finite()
            || !(1.0..=4.0).contains(&scale)
            || !(1..=8192).contains(&pw)
            || !(1..=8192).contains(&ph)
            || w < 1
            || h < 1
            || (w as f64 * scale - pw as f64).abs() > scale * 0.51
            || (h as f64 * scale - ph as f64).abs() > scale * 0.51
            || area.x < 0
            || area.y < 0
            || area.w <= 0
            || area.h <= 0
            || area.x.checked_add(area.w)? > w
            || area.y.checked_add(area.h)? > h
            || !matches!(fps, 30 | 60)
        {
            return None;
        }

        let start = |p: i32| (p as f64 * scale - 0.000001).ceil() as i32;
        let end = |p: i32| (p as f64 * scale + 0.000001).floor() as i32;
        let x = start(area.x);
        let y = start(area.y);
        // Полная ось выделения совпадает с краями монитора, даже если
        // его логический размер округлён вниз при дробном масштабе.
        let right = if area.x == 0 && area.w == w {
            pw
        } else {
            end(area.right()).min(pw)
        };
        let bottom = if area.y == 0 && area.h == h {
            ph
        } else {
            end(area.bottom()).min(ph)
        };
        let crop = R::new(x, y, right - x, bottom - y);
        let frame = prefs.frame(crop)?;
        Some(Self {
            output,
            selection: area,
            frame,
            fps,
            prefs,
        })
    }

    pub(super) fn resizes(&self) -> bool {
        (self.frame.width, self.frame.height) != (self.frame.crop.w, self.frame.crop.h)
    }
}

impl State {
    pub(crate) fn flow_recording(&self) -> bool {
        // Arming до запроса портала, Finishing до завершения фактического потока.
        self.record.is_some()
    }

    fn record_controls(&self) -> Option<&Session> {
        self.record.as_ref().filter(|s| {
            matches!(s.phase, Phase::Starting | Phase::Running { .. }) && !self.locked
        })
    }

    pub fn record_bar_has_stop(&self) -> bool {
        self.record_controls().is_some()
    }

    pub fn record_bar_label(&self) -> Option<Cow<'static, str>> {
        self.record_controls()?.phase.button()
    }
}

impl App {
    fn record_outputs(&self) -> Vec<Output> {
        self.outputs
            .outputs()
            .filter_map(|obj| {
                let i = self.outputs.info(&obj)?;
                Some(Output {
                    name: i.name?,
                    description: (i.make, i.model),
                    global: i.id,
                    logical: i.logical_size?,
                    pos: i.logical_position?,
                    physical: i.modes.iter().find(|m| m.current)?.dimensions,
                    transform: i.transform,
                })
            })
            .collect()
    }

    /// выбрать зону и сразу писать: без панели снималки
    pub fn record_pick(&mut self) {
        self.drop_popup();
        if !crate::features::RECORD {
            return;
        }
        if self.st.annotate.as_ref().is_some_and(|a| a.drawing) {
            self.annotate_mode(false);
        }
        self.snap_start(crate::snap::Mode::Area, 0, false);
        self.st.snap_record = self.st.snap_wait;
    }

    /// зона записи выделена
    pub(crate) fn record_area(&mut self) {
        let Some(sn) = self.st.snap.as_mut() else { return };
        // мельче кодек не возьмёт: дрогнула рука, пусть выделят ещё раз
        if sn.sel.as_ref().is_none_or(|(_, r)| r.w < 18 || r.h < 18) {
            sn.sel = None;
            self.snap_hint(crate::i18n::select("зона слишком маленькая", "the area is too small"));
            self.dirty(&SKind::Snap);
            return;
        }
        let fps = sn.record_fps;
        self.record_start(fps);
        if self.st.record.is_none() {
            let why = self.st.snap.as_ref().and_then(|s| s.record_error);
            self.snap_close();
            if let Some(why) = why {
                self.toast_note(why, "");
            }
        }
    }

    pub fn record_start(&mut self, fps: u8) {
        if self.quit || self.restart {
            return;
        }
        if !crate::features::RECORD
            || self.st.locked
            || self.st.record.is_some()
        {
            return;
        }
        let Some((mode, (out, r))) = self
            .st
            .snap
            .as_ref()
            .filter(|s| !s.busy && s.drag.is_none() && s.flash.is_none())
            .and_then(|s| Some((s.mode, s.sel.clone()?)))
        else {
            return;
        };
        if !mode.allows_recording(r, self.snap_out_size(&out)) {
            return;
        }
        let outs = self.record_outputs();
        let geometry = outs
            .iter()
            .find(|o| o.name == out)
            .filter(|o| {
                outs.iter()
                    .filter(|n| n.pos == o.pos && n.logical == o.logical)
                    .count()
                    == 1
            })
            .and_then(|o| {
                let s = self
                    .surfs
                    .values()
                    .find(|s| s.kind == SKind::Snap && s.output == out)?;
                ((s.w, s.h) == o.logical).then_some((o.clone(), s.scale))
            })
            .and_then(|(o, scale)| {
                Capture::new(o, r, scale, fps, self.st.set.record_settings.clone())
            });
        let failure = if geometry.is_none() {
            Some(Error::Geometry)
        } else if !crate::proc::which("gst-launch-1.0") || !crate::proc::which("ffprobe") {
            Some(Error::Tool)
        } else {
            None
        };
        if let Some(err) = failure {
            if let Some(sn) = self.st.snap.as_mut() {
                sn.record_error = Some(err.label());
            }
            self.dirty(&SKind::Snap);
            return;
        }
        let Some(cap) = geometry else {
            return;
        };
        self.wifi_qr_clear();
        self.close_popup_now();
        // Оверлей доживает до первого кадра рамки (record_handoff) и больше не принимает команд.
        if let Some(sn) = self.st.snap.as_mut() {
            sn.busy = true;
        }
        let (size, area) = (cap.output.logical, cap.selection);
        self.st.record = Some(Session {
            cap,
            flag: Arc::new(AtomicU8::new(0)),
            phase: Phase::Framing { since: Instant::now() },
        });
        self.flow_refresh();
        self.record_frame_open(&out, size, area);
    }

    /// Рамка ждёт configure всех своих полос, чтобы появиться целиком в одном кадре.
    pub(crate) fn record_frame_waiting(&self) -> bool {
        self.st.record.as_ref().is_some_and(|s| matches!(s.phase, Phase::Framing { .. }))
            && self.surfs.values().any(|s| matches!(s.kind, SKind::RecordFrame(_)) && !s.configured)
    }

    /// Рамка нарисована — снять оверлей снимка в той же отправке компоновщику: между ними нет
    /// ни пустого кадра, ни двойного затемнения. Портал открывается только после этого.
    pub(crate) fn record_handoff(&mut self) {
        let Some(Session { phase: Phase::Framing { since }, .. }) = &self.st.record else {
            return;
        };
        let drawn = self
            .surfs
            .values()
            .filter(|s| matches!(s.kind, SKind::RecordFrame(_)))
            .all(|s| !s.fresh);
        if !drawn && since.elapsed() < FRAME_WAIT {
            return;
        }
        // Иначе замороженный снимок мог бы показать приватное окно, закрытое для
        // screencast. Дождаться, пока компоновщик обработает уничтожение слоёв (Flow тоже).
        self.snap_close();
        let Some(s) = &mut self.st.record else {
            return;
        };
        s.phase = Phase::Arming;
        let barrier = Barrier(Arc::downgrade(&s.flag));
        self.conn.display().sync(&self.qh, barrier);
    }

    fn record_arm(&mut self, token: &Weak<AtomicU8>) {
        let Some(s) = &mut self.st.record else {
            return;
        };
        if s.phase != Phase::Arming || !token.ptr_eq(&Arc::downgrade(&s.flag)) {
            return;
        }
        if self.st.locked || s.flag.load(Ordering::Acquire) != 0 {
            self.st.record = None;
            self.record_frame_close();
            return;
        }
        s.phase = Phase::Starting;
        let cap = s.cap.clone();
        let flag = Arc::downgrade(&s.flag);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let stop = Stop(flag.clone());
            let result = run(&cap, &stop, |token| {
                let _ = tx.send(Msg::Record(flag.clone(), Update::Remembered(token)));
            }, || {
                let _ = tx.send(Msg::Record(flag.clone(), Update::Running(Instant::now())));
            });
            let _ = tx.send(Msg::Record(flag, Update::Done(result)));
        });
        self.dirty_record_controls();
        self.record_sync();
    }

    pub fn record_stop(&mut self, abort: bool) {
        let Some(s) = &mut self.st.record else {
            return;
        };
        if s.phase == Phase::Finishing { return; }
        if matches!(s.phase, Phase::Framing { .. }) {
            self.st.record = None;
            self.snap_close();
        } else if s.phase == Phase::Arming {
            self.st.record = None;
        } else {
            s.flag
                .fetch_max(if abort { ABORT } else { 1 }, Ordering::AcqRel);
            s.phase = Phase::Finishing;
        }
        self.record_frame_close();
        self.dirty_record_controls();
        self.record_sync();
    }

    /// Повторный запуск скриншотилки завершает видео, не создавая снимок.
    pub(crate) fn record_stop_from_snap(&mut self) -> bool {
        let Some(s) = &self.st.record else {
            return false;
        };
        if s.phase != Phase::Finishing {
            self.record_stop(false);
        }
        true
    }

    pub fn record_output_removed(&mut self, removed: u32) {
        if self
            .st
            .record
            .as_ref()
            .is_some_and(|s| s.cap.output.global == removed)
        {
            self.record_stop(true);
        }
    }

    fn dirty_record_controls(&mut self) {
        let island = self.st.popup_is("island");
        self.dirty_where(|kind| *kind == SKind::Bar || (island && *kind == SKind::Popup));
    }

    pub fn record_tick(&mut self, now: Instant) {
        if self.st.record.as_mut().is_some_and(|s| s.phase.advance(now)) {
            self.dirty_record_controls();
        }
        self.record_sync();
    }

    pub fn record_sync(&mut self) {
        let active = self.st.record.as_ref().filter(|s| s.phase != Phase::Finishing);
        if active.is_some_and(|s| self.st.locked || !self.record_outputs().contains(&s.cap.output)) {
            self.record_stop(true);
        }
    }

    pub fn record_forget_if_disabled(&mut self) {
        if self.st.set.record_settings.remember_monitor {
            return;
        }
        // Даже если галочку снова включат до ответа портала, старая попытка
        // больше не сможет записать выданное ей разрешение.
        if let Some(s) = &mut self.st.record {
            s.cap.prefs.remember_monitor = false;
        }
        crate::record_permission::forget();
    }

    pub fn record_event(&mut self, flag: Weak<AtomicU8>, update: Update) {
        let Some(s) = &mut self.st.record else {
            return;
        };
        if !flag.ptr_eq(&Arc::downgrade(&s.flag)) {
            return;
        }
        match update {
            Update::Remembered(token) => {
                if s.phase == Phase::Starting && s.cap.prefs.remember_monitor
                    && self.st.set.record_settings.remember_monitor && !self.st.locked
                {
                    let output = s.cap.output.clone();
                    if self.record_outputs().contains(&output) {
                        crate::record_permission::save(&output.permission_key(), token);
                    }
                }
                return;
            }
            Update::Running(since) if s.phase == Phase::Starting => {
                s.phase = Phase::Running { since, seconds: since.elapsed().as_secs() };
            }
            Update::Running(_) => return,
            Update::Done(r) => {
                self.st.record = None;
                self.record_frame_close();
                match r {
                    Ok(p) if self.restart => self.st.record_saved_on_restart = Some(p),
                    Ok(p) => self.record_note(p),
                    Err(Error::Cancelled) => (),
                    Err(e) => {
                        self.toast_note("запись не сохранилась", e.label());
                        self.record_find_drafts();
                    }
                }
            }
        }
        self.dirty_record_controls();
        self.record_sync();
    }

    pub(crate) fn record_note(&mut self, path: PathBuf) {
        self.shelf_clip(&path);
        let id = 10_400_000 + (self.st.started.elapsed().as_millis() % 90_000) as u32;
        // Используем то же локальное действие уведомления, что у снимков.
        let live: Vec<u32> = self.st.notifs.history.iter().map(|n| n.id).collect();
        self.st.shot_files.retain(|k, _| live.contains(k));
        if let Some(dir) = path.parent() {
            self.st.shot_files.insert(id, dir.to_path_buf());
        }
        self.on_notif(crate::dbus::Incoming {
            sender: None,
            id,
            app_key: "internal:hikari-record".into(),
            app: "hikari-record".into(),
            icon: String::new(),
            summary: crate::i18n::tr("запись сохранена").into(),
            body: hikari_px::paths::pretty(&path),
            actions: vec![("folder".into(), crate::i18n::tr("открыть папку").into())],
            urgency: 1,
            talk: false,
            image: None,
            timeout: -1,
        });
    }
}

impl Dispatch<wl_callback::WlCallback, Barrier> for App {
    fn event(
        app: &mut App,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        b: &Barrier,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        app.record_arm(&b.0);
    }
}

pub fn menu(ui: &mut Ui, sn: &crate::snap::Snap, rec: R, fps: R) {
    // красный круг с белой точкой одинаков при любом акценте и FPS
    let hot = !sn.busy && ui.hover(rec);
    let white = crate::theme::WHITE;
    crate::ctlpanel::blob(ui, rec, rec.w / 2, if hot { RED.lerp(white, 0.15) } else { RED });
    let d = rec.w as f32 * 0.38;
    ui.cv.smooth_dot(rec.x as f32 + (rec.w as f32 - d) / 2.0, rec.y as f32 + (rec.h as f32 - d) / 2.0, d, white);
    if !sn.busy {
        ui.zone(rec, Act::SnapBtn("rec-start"), Cur::Pointer);
    }
    let text = if sn.record_fps == 60 { "60 FPS" } else { "30 FPS" };
    crate::ctlpanel::blob(ui, fps, fps.h / 2, ui.t.surface);
    crate::soft::word(ui, fps, text, false, !sn.busy, Act::SnapBtn("rec-fps"));
}

/// красный записи: один при любой палитре
const RED: crate::gfx::C = crate::gfx::C(0xffe01d28);
/// белый кружок в таблетке и поля
const DOT: i32 = 12;
const PAD: i32 = 9;

pub fn bar_button_width(ui: &mut Ui, label: &str) -> i32 {
    // цифры все по самой широкой: соседние модули не дрожат каждую секунду
    let wide = (0..10).map(|d| ui.w(crate::font::PX, &d.to_string())).max().unwrap_or(0);
    let text: i32 = if label.starts_with(|c: char| c.is_ascii_digit()) {
        label.chars().map(|c| if c.is_ascii_digit() { wide } else { ui.w(crate::font::PX, &c.to_string()) }).sum()
    } else {
        ui.w(crate::font::PX, label)
    };
    PAD + DOT + 7 + text + PAD + 4
}

/// таблетка записи: красная, в ней белый кружок и время; щелчок останавливает
pub fn stop_button(ui: &mut Ui, r: R, label: &str) {
    let b = stop_pill(ui, R::new(r.x, r.y + 4, r.w, r.h - 8));
    let dot = R::new(b.x + PAD, b.y + (b.h - DOT) / 2, DOT, DOT);
    crate::ctlpanel::blob(ui, dot, DOT / 2, crate::theme::WHITE);
    let x = dot.right() + 7;
    ui.text_in(crate::font::PX, R::new(x, b.y, b.right() - x, b.h), label, crate::theme::WHITE);
    ui.zone(r, Act::RecordStop, Cur::Pointer);
}

/// подложка таблетки, под курсором чуть светлее
pub(crate) fn stop_pill(ui: &mut Ui, b: R) -> R {
    let fill = if ui.hover(b) { RED.lerp(crate::theme::WHITE, 0.15) } else { RED };
    crate::ctlpanel::blob(ui, b, b.h.min(b.w) / 2, fill);
    b
}

fn video_dir(prefs: &Prefs) -> Result<PathBuf, Error> {
    if !prefs.directory.is_empty() {
        let path = prefs.configured_dir();
        return (path.is_absolute() && path.is_dir())
            .then_some(path)
            .ok_or(Error::File);
    }
    use std::os::unix::ffi::OsStringExt;
    let mut path = Command::new("xdg-user-dir")
        .arg("VIDEOS")
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| {
            let p = PathBuf::from(std::ffi::OsString::from_vec(
                o.stdout.strip_suffix(b"\n")?.to_vec(),
            ));
            p.is_absolute().then_some(p)
        });
    let home = std::env::var_os("HOME")
        .ok_or(Error::File)
        .map(PathBuf::from)?;
    if path.as_ref().is_none_or(|p| *p == home) {
        path = Some(home.join("Videos"));
    }
    Ok(path.ok_or(Error::File)?.join("Hikari"))
}

fn run(
    cap: &Capture,
    stop: &Stop,
    // Обновление токена сохраняется только в главном потоке, где читаются настройки.
    remember: impl FnOnce(String),
    active: impl FnOnce(),
) -> Result<PathBuf, Error> {
    if stop.requested() {
        return Err(Error::Cancelled);
    }
    crate::record_encode::check_tools(cap)?;
    let dir = video_dir(&cap.prefs)?;
    let mut portal = futures_lite::future::block_on(crate::record_portal::Portal::open(cap, stop))?;
    if let Some(token) = portal.restore_token.take().filter(|_| !stop.requested()) {
        remember(token);
    }
    let result = (|| {
        if stop.requested() {
            return Err(Error::Cancelled);
        }
        if cap.prefs.directory.is_empty() {
            std::fs::create_dir_all(&dir).map_err(|_| Error::File)?;
        }
        let draft = crate::record_draft::Draft::create(
            &dir,
            crate::record_draft::Spec {
                format: cap.prefs.format,
                width: cap.frame.width,
                height: cap.frame.height,
                fps: cap.fps,
            },
        )?;
        let mut child = match crate::record_encode::Pipeline::spawn(cap, &portal, &draft.file) {
            Ok(child) => child,
            Err(_) => {
                draft.discard_empty();
                return Err(Error::Encoder);
            }
        };
        let result = (|| {
            let mut active = Some(active);
            let until = Instant::now() + Duration::from_secs(12);
            loop {
                match stop.mode() {
                    ABORT => return Err(Error::Changed),
                    1 if active.is_none() => break child.finish(stop),
                    1 => return Err(Error::Cancelled),
                    _ => (),
                }
                if !child.alive() {
                    return Err(Error::Encoder);
                }
                if active.is_some() {
                    if draft
                        .file
                        .metadata()
                        .map(|m| m.len() > 256)
                        .unwrap_or(false)
                    {
                        if let Some(show) = active.take() {
                            show();
                        }
                    } else if Instant::now() >= until {
                        return Err(Error::Encoder);
                    }
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        })();
        if let Err(e) = result {
            child.abort();
            draft.discard_empty();
            return Err(e);
        }
        Ok(draft)
    })();
    futures_lite::future::block_on(portal.close());
    drop(portal);
    result?.save(&|| stop.mode() == ABORT)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn output() -> Output {
        Output {
            name: "test".into(),
            description: ("test".into(), "screen".into()),
            global: 1,
            pos: (0, 0),
            logical: (1280, 720),
            physical: (1920, 1080),
            transform: wl_output::Transform::Normal,
        }
    }
    #[test]
    fn recording_timer_starts_at_running_and_ticks_once_per_second() {
        let since = Instant::now();
        let mut phase = Phase::Starting;
        assert!(!phase.advance(since + Duration::from_secs(30)));
        assert_eq!(phase.button().as_deref(), Some("Отмена"));
        phase = Phase::Running { since, seconds: 0 };
        assert_eq!(phase.button().as_deref(), Some("00:00"));
        assert!(!phase.advance(since + Duration::from_millis(999)));
        assert!(phase.advance(since + Duration::from_secs(1)));
        assert_eq!(phase.button().as_deref(), Some("00:01"));
        assert!(!phase.advance(since + Duration::from_millis(1999)));
        assert!(phase.advance(since + Duration::from_secs(3599)));
        assert_eq!(phase.button().as_deref(), Some("59:59"));
        assert!(phase.advance(since + Duration::from_secs(3600)));
        assert_eq!(phase.button().as_deref(), Some("1:00:00"));
        assert!(!phase.advance(since + Duration::from_secs(200)));
        assert_eq!(format_elapsed(99 * 3600 + 1), "99:00:01");
        assert_eq!(format_elapsed(100 * 3600 + 1), "100:00:01");
        assert!(Phase::Finishing.button().is_none());
        assert!(Phase::Arming.button().is_none());
        assert!(Phase::Framing { since }.button().is_none());
    }

    fn assert_hit(ui: &Ui, r: R) -> R {
        let hit = ui.zones.iter().find(|z| z.act == Act::RecordStop).unwrap();
        let x = hit.r.x + hit.r.w / 2;
        let y = hit.r.cy();
        assert!(r.contains(x as f64, y as f64));
        assert_eq!(
            ui.zones.iter().rev().find(|z| z.r.contains(x as f64, y as f64)).unwrap().act,
            Act::RecordStop,
        );
        assert_eq!(hit.cur, Cur::Pointer);
        hit.r
    }

    fn preview(name: &str, ui: &Ui, w: i32, h: i32) {
        let Some(dir) = std::env::var_os("HIKARI_RECORD_PREVIEW") else { return };
        let path = PathBuf::from(dir).join(name);
        let mut rgb = Vec::new();
        for p in &ui.cv.buf[..(w * h) as usize] {
            let p = if *p >> 24 == 0 { 0x18202d } else { *p };
            rgb.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        }
        let img = image::RgbImage::from_raw(w as u32, h as u32, rgb).unwrap();
        let file = std::fs::File::create_new(path).unwrap();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::BufWriter::new(file), image::ImageFormat::Png)
            .unwrap();
    }

    /// полка открыта — «стопа» в островке нет, как и остальных модулей; закрылась — вернулся
    #[test]
    fn recording_button_leaves_while_the_shelf_is_open() {
        use crate::shelf_liquid::H as DEEP;
        const W: i32 = 720;
        let h = DEEP + crate::bar::SHADE;
        let mut fonts = crate::font::Fonts::with("Inter");
        let mut icons = crate::icons::Icons::new("");
        for (edge, hang) in [("top", true), ("top", false), ("bottom", true), ("bottom", false)] {
            let mut st = State::new(crate::config::Settings::default(), crate::wm::Wm::default());
            (st.set.bar_island, st.set.island_hang, st.set.island_edge) = (true, hang, edge.into());
            let cap = Capture::new(output(), R::new(0, 0, 1280, 720), 1.5, 30, Prefs::default()).unwrap();
            let phase = Phase::Running { since: Instant::now(), seconds: 65 };
            st.record = Some(Session { cap, flag: Arc::new(AtomicU8::new(0)), phase });
            let mut px = vec![0; (W * h) as usize];
            // первый кадр сообщает полке размер островка, второй — уже по нему
            for pass in 0..3 {
                if pass < 2 {
                    st.shelf.opened("test");
                } else {
                    st.shelf.shelf_shut();
                }
                px.fill(0);
                let mut ui = Ui {
                    cv: crate::gfx::Canvas::new(&mut px, W, h), f: &mut fonts, ic: &mut icons, t: st.t, zones: vec![],
                    ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
                };
                crate::shelf::draw_bar(&mut ui, &st, "test", W, h);
                let stop = ui.zones.iter().any(|z| z.act == Act::RecordStop);
                assert_eq!(stop, pass == 2, "{edge} {hang}: проход {pass}");
                if pass > 0 {
                    preview(&format!("recording-shelf-{edge}-{hang}-{pass}.png"), &ui, W, h);
                }
            }
        }
    }

    #[test]
    fn recording_button_in_bar_and_both_island_states() {
        const W: i32 = 720;
        const H: i32 = crate::app::BAR_H + crate::bar::SHADE;
        let mut st = State::new(crate::config::Settings::default(), crate::wm::Wm::default());
        let cap = Capture::new(output(), R::new(0, 0, 1280, 720), 1.5, 30, Prefs::default()).unwrap();
        st.record = Some(Session { cap, flag: Arc::new(AtomicU8::new(0)), phase: Phase::Starting });
        assert!(st.record_bar_has_stop());
        let mut fonts = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("");
        let mut pixels = vec![0; (W * H) as usize];
        let mut pane = Vec::new();
        let mut ui = Ui {
            cv: crate::gfx::Canvas::new(&mut pixels, W, H),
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
        let draw = |ui: &mut Ui, st: &State| {
            ui.zones.clear();
            crate::bar::draw(ui, st, "test", W, H);
            assert_hit(ui, R::new(0, 0, W, H))
        };
        // Не сравниваем фон бара: подтверждаем выделенную зону и красный маркер.
        let pending = draw(&mut ui, &st);
        let since = Instant::now();
        st.record.as_mut().unwrap().phase = Phase::Running { since, seconds: 65 };
        let running = draw(&mut ui, &st);
        // кнопка по своему тексту: время короче «отмены», а минуты и секунды ширину не меняют
        assert!(running.w < pending.w && running.right() == pending.right());
        preview("recording-bar.png", &ui, W, H);
        let in_running = |x: i32, y: i32| (y * W + x) as usize;
        assert_eq!(ui.cv.buf[in_running(running.x + 5, (H - 1) / 2)], RED.0, "таблетка красная");
        assert_eq!(ui.cv.buf[in_running(running.x + PAD + DOT / 2, (H - 1) / 2)], crate::theme::WHITE.0, "в ней белый кружок");
        st.set.bar_island = true;
        st.record.as_mut().unwrap().phase = Phase::Running { since, seconds: 3600 };
        ui.cv.buf.fill(0);
        draw(&mut ui, &st);
        preview("recording-island.png", &ui, W, H);
        // Проверка раскрытого островка отдельным холстом в обеих позициях.
        let (w, h) = crate::island::panel_size(&st);
        pane.resize((w * h) as usize, 0);
        ui.cv = crate::gfx::Canvas::new(&mut pane, w, h);
        for edge in ["top", "bottom"] {
            st.set.island_edge = edge.into();
            ui.zones.clear();
            crate::island::draw_panel(&mut ui, &st, "test", w, h);
            assert_hit(&ui, R::new(0, 0, w, h));
        }
        // После Stop/Cancel закрепление снимается, зона не остаётся даже до финализации.
        st.record.as_mut().unwrap().phase = Phase::Finishing;
        assert!(!st.record_bar_has_stop());
        ui.zones.clear();
        crate::island::draw_panel(&mut ui, &st, "test", w, h);
        assert!(!ui.zones.iter().any(|z| z.act == Act::RecordStop));
    }

    /// «Стоп» — в начале правой (у бокового бара — нижней) группы, её модули с места не сдвигаются.
    #[test]
    fn recording_button_leads_the_right_group() {
        const LONG: i32 = 1280;
        const THICK: i32 = crate::app::BAR_H + crate::bar::SHADE;
        let cap = Capture::new(output(), R::new(0, 0, 1280, 720), 1.5, 30, Prefs::default()).unwrap();
        let mut fonts = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("");
        for pos in ["top", "left"] {
            let (w, h) = if pos == "top" { (LONG, THICK) } else { (THICK, LONG) };
            let mut set = crate::config::Settings::default();
            set.bar_pos = pos.into();
            (set.bar_left, set.bar_center) = (vec![], vec![]);
            set.bar_right = ["cpu", "ram", "clock"].map(String::from).into();
            let mut st = State::new(set, crate::wm::Wm::default());
            let mut pixels = vec![0; (w * h) as usize];
            let mut ui = Ui {
                cv: crate::gfx::Canvas::new(&mut pixels, w, h),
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
            let along = |r: R| if pos == "top" { (r.x, r.right()) } else { (r.y, r.bottom()) };
            let mut modules = |st: &State| -> (Vec<(i32, i32)>, Option<(i32, i32)>) {
                ui.zones.clear();
                crate::bar::draw(&mut ui, st, "test", w, h);
                let stop = ui.zones.iter().find(|z| z.act == Act::RecordStop).map(|z| along(z.r));
                let rest = ui.zones.iter().filter(|z| !matches!(z.act, Act::BarBg | Act::RecordStop));
                (rest.map(|z| along(z.r)).collect(), stop)
            };
            let (calm, none) = modules(&st);
            assert!(!calm.is_empty() && none.is_none());
            let phase = Phase::Running { since: Instant::now(), seconds: 65 };
            st.record = Some(Session { cap: cap.clone(), flag: Arc::new(AtomicU8::new(0)), phase });
            let (busy, stop) = modules(&st);
            assert_eq!(calm, busy, "{pos}: модули сдвинулись");
            let first = calm.iter().map(|z| z.0).min().unwrap();
            assert!(stop.unwrap().1 <= first, "{pos}: {stop:?} не перед {first}");
        }
    }

    #[test]
    fn crop_rounds_inward_at_fractional_scale() {
        let c = Capture::new(output(), R::new(11, 17, 103, 55), 1.5, 60, Prefs::default()).unwrap();
        assert_eq!(c.frame.crop, R::new(17, 26, 154, 82));
    }
    #[test]
    fn whole_monitor_includes_last_pixel_with_fractional_scaling() {
        let mut o = output();
        o.logical = (1097, 617);
        let c = Capture::new(o, R::new(0, 0, 1097, 617), 1.75, 30, Prefs::default()).unwrap();
        assert_eq!(c.frame.crop, R::new(0, 0, 1920, 1080));
        assert_eq!((c.frame.width, c.frame.height), (1920, 1080));
    }
    #[test]
    fn rejects_geometry_that_would_overcapture() {
        assert!(
            Capture::new(output(), R::new(9, 0, 1290, 700), 1.5, 30, Prefs::default()).is_none()
        );
        assert!(
            Capture::new(output(), R::new(0, 0, 100, 100), 1.25, 30, Prefs::default()).is_none()
        );
        let mut o = output();
        o.transform = wl_output::Transform::_90;
        assert!(Capture::new(o, R::new(0, 0, 100, 100), 1.5, 30, Prefs::default()).is_none());
    }
}
