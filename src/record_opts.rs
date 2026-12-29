// Настройки записи: на диске вместе с остальными, в поток уходит копия на старте.
use crate::app::{App, Msg, SKind, State};
use crate::font::PX;
use crate::gfx::R;
use crate::settings::{opt_btn, title};
use crate::ui::{Act, Tone, Ui};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    Low,
    High,
    #[default]
    #[serde(other)]
    Medium,
}

impl Quality {
    pub fn from_key(s: &str) -> Self {
        match s {
            "low" => Self::Low,
            "high" => Self::High,
            _ => Self::Medium,
        }
    }
    pub const fn key(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
    pub const fn vp8(self) -> (u8, u32) {
        // CQ и битовый бюджет на пиксель/кадр (в тысячных): больше частота/кадр — выше потолок.
        match self {
            Self::Low => (42, 70),
            Self::Medium => (28, 140),
            Self::High => (15, 250),
        }
    }
    pub const fn h264(self) -> u8 {
        match self {
            Self::Low => 34,
            Self::Medium => 24,
            Self::High => 16,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Mp4,
    Mkv,
    #[default]
    #[serde(other)]
    Webm,
}

impl Format {
    pub fn from_key(s: &str) -> Self {
        match s {
            "mp4" => Self::Mp4,
            "mkv" => Self::Mkv,
            _ => Self::Webm,
        }
    }
    pub const fn key(self) -> &'static str {
        match self {
            Self::Webm => "webm",
            Self::Mp4 => "mp4",
            Self::Mkv => "mkv",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Size {
    Hd1080,
    #[default]
    #[serde(other)]
    Original,
}

impl Size {
    pub fn from_key(s: &str) -> Self {
        if s == "hd1080" {
            Self::Hd1080
        } else {
            Self::Original
        }
    }
    pub const fn key(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::Hd1080 => "hd1080",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Prefs {
    pub quality: Quality,
    pub format: Format,
    pub show_cursor: bool,
    pub remember_monitor: bool,
    pub size: Size,
    /// Пусто = стандартная папка. Выбранная папка дублируется только в настройках.
    pub directory: String,
    /// выбранная в последний раз частота кадров
    pub fps: u8,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            quality: Quality::Medium,
            format: Format::Webm,
            show_cursor: true,
            remember_monitor: false,
            size: Size::Original,
            directory: String::new(),
            fps: 30,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub crop: R,
    pub width: i32,
    pub height: i32,
}

impl Prefs {
    /// запись умеет только 30 и 60
    pub fn rate(&self) -> u8 {
        if self.fps == 60 { 60 } else { 30 }
    }

    pub fn frame(&self, mut crop: R) -> Option<Frame> {
        let (w, h) = (crop.w, crop.h);
        if w < 16 || h < 16 {
            return None;
        }
        let (mut width, mut height) = (w, h);
        if self.size == Size::Hd1080 {
            let (mw, mh) = if w >= h {
                (1920_i64, 1080_i64)
            } else {
                (1080_i64, 1920_i64)
            };
            let (w, h) = (i64::from(w), i64::from(h));
            if w > mw || h > mh {
                if w * mh > h * mw {
                    width = mw as i32;
                    height = ((h * mw + w / 2) / w) as i32;
                } else {
                    height = mh as i32;
                    width = ((w * mh + h / 2) / h) as i32;
                }
            }
        }
        // Все кодировщики получают I420 (2×2). Нечётный VP8 разрешён форматом,
        // но NVDEC округляет его и рисует зелёную строку сверху (WebM и MKV).
        // В исходном размере не масштабируем текст и не захватываем пиксели
        // снаружи: убираем максимум последнюю колонку/строку. При уменьшении
        // оставляем весь исходный crop и округляем лишь размер результата.
        if (width, height) == (crop.w, crop.h) {
            crop.w &= !1;
            crop.h &= !1;
        }
        width &= !1;
        height &= !1;
        (width >= 2 && height >= 2).then_some(Frame {
            crop,
            width,
            height,
        })
    }

    pub fn configured_dir(&self) -> PathBuf {
        if let Some(tail) = self.directory.strip_prefix("~/") {
            hikari_px::paths::home().join(tail)
        } else if self.directory == "~" {
            hikari_px::paths::home()
        } else {
            PathBuf::from(&self.directory)
        }
    }

    pub const fn cursor_mode(&self) -> u32 {
        if self.show_cursor {
            2
        } else {
            1
        } // Embedded / Hidden в XDG ScreenCast.
    }
}

pub const QUALITY: &[(&str, &str)] = &[
    ("low", "Низкое"),
    ("medium", "Среднее"),
    ("high", "Высокое"),
];
pub const FORMATS: &[(&str, &str)] = &[("webm", "WebM"), ("mp4", "MP4 (H.264)"), ("mkv", "MKV")];
pub const SIZES: &[(&str, &str)] = &[("original", "Исходный"), ("hd1080", "До 1080p")];

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    if !crate::features::NIRI {
        return;
    }
    let p = &st.set.record_settings;
    let h = (b.w - 20) / 2;
    let right = b.x + h + 20;
    let y = title(ui, b.x, b.y, b.w, crate::i18n::tr("Запись экрана")) + 8;
    let name = crate::widgets::name_of;
    opt_btn(
        ui,
        R::new(b.x, y, h, 26),
        "качество",
        name(QUALITY, p.quality.key()),
        Act::Drop("record_quality"),
    );
    opt_btn(
        ui,
        R::new(right, y, h, 26),
        "формат",
        name(FORMATS, p.format.key()),
        Act::Drop("record_format"),
    );
    let y = y + 34;
    ui.toggle(
        R::new(b.x, y + 1, h, 26),
        "Показывать курсор",
        "",
        p.show_cursor,
        Act::SBool("record_cursor"),
    );
    opt_btn(
        ui,
        R::new(right, y, h, 26),
        "размер видео",
        name(SIZES, p.size.key()),
        Act::Drop("record_size"),
    );

    let y = y + 34;
    ui.toggle(
        R::new(b.x, y + 1, b.w, 26),
        "Запомнить выбор монитора",
        "Первый раз нужно подтвердить. Дальше решает портал.",
        p.remember_monitor,
        Act::SBool("record_remember"),
    );
    let y = y + 43;
    let t = ui.t;
    let label = if p.directory.is_empty() {
        crate::i18n::tr("Видео/Hikari (XDG)").into()
    } else {
        hikari_px::paths::pretty(&p.configured_dir())
    };
    ui.text_in(PX, R::new(b.x, y, b.w, 20), "Папка сохранения", t.text);
    ui.text_in(PX, R::new(b.x, y + 23, b.w, 24), &label, t.text_dim);
    let enabled = !st.record_dir_picking;
    let choose = 190.min(h);
    let reset = 150.min(h);
    ui.button(
        R::new(b.x, y + 51, choose, 27),
        "выбрать папку…",
        "folder",
        Tone::Plain,
        false,
        enabled,
        Act::SCycle("record_dir_choose"),
    );
    ui.button(
        R::new(b.x + choose + 8, y + 51, reset, 27),
        "по умолчанию",
        "",
        Tone::Plain,
        false,
        enabled && !p.directory.is_empty(),
        Act::SCycle("record_dir_reset"),
    );
    ui.text_in(
        PX,
        R::new(b.x, y + 84, b.w, 20),
        "Применяется со следующей записи · без звука",
        t.text_faint,
    );
}

#[derive(Clone, Copy, Debug)]
pub enum PickError {
    NoDialog,
    BadPath,
}

fn pick_dir(start: &Path) -> Result<Option<String>, PickError> {
    let title = crate::i18n::tr("Папка сохранения");
    let mut cmd = if crate::proc::which("zenity") {
        let mut c = Command::new("zenity");
        c.args(["--file-selection", "--directory", "--title", title]);
        if start.is_dir() {
            let mut initial = start.as_os_str().to_os_string();
            initial.push("/");
            c.arg("--filename").arg(initial);
        }
        c
    } else if crate::proc::which("kdialog") {
        let mut c = Command::new("kdialog");
        c.args(["--title", title, "--getexistingdirectory"])
            .arg(start);
        c
    } else {
        return Err(PickError::NoDialog);
    };
    let res = cmd
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| PickError::NoDialog)?;
    if !res.status.success() {
        return Ok(None);
    }
    let s = std::str::from_utf8(&res.stdout).map_err(|_| PickError::BadPath)?;
    let s = s.strip_suffix('\n').unwrap_or(s);
    let p = PathBuf::from(s);
    if !p.is_absolute() || !p.is_dir() {
        return Err(PickError::BadPath);
    }
    Ok(Some(s.to_string()))
}

impl App {
    pub fn record_choose_dir(&mut self) {
        if self.st.record_dir_picking || !crate::features::NIRI {
            return;
        }
        self.st.record_dir_picking = true;
        self.dirty(&SKind::Settings);
        let prefs = self.st.set.record_settings.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let dir = if prefs.directory.is_empty() {
                hikari_px::paths::xdg_dir("VIDEOS").unwrap_or_else(hikari_px::paths::home)
            } else {
                prefs.configured_dir()
            };
            let _ = tx.send(Msg::RecordDirectory(pick_dir(&dir)));
        });
    }

    pub fn record_directory_picked(&mut self, r: Result<Option<String>, PickError>) {
        self.st.record_dir_picking = false;
        match r {
            Ok(Some(p)) => {
                self.st.set.record_settings.directory = p;
                self.settings_changed();
            }
            Ok(None) => (),
            Err(PickError::NoDialog) => {
                self.toast_note("папку не выбрали", "нужен zenity или kdialog")
            }
            Err(PickError::BadPath) => {
                self.toast_note("папку не выбрали", "выбранная папка недоступна")
            }
        }
        self.dirty(&SKind::Settings);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_defaults_and_explicit_values() {
        let s: crate::config::Settings = serde_json::from_str(r#"{"shotPointer":false}"#).unwrap();
        assert!(!s.shot_pointer);
        assert_eq!(s.record_settings, Prefs::default());
        let p: Prefs =
            serde_json::from_str(r#"{"format":"mp4","size":"hd1080","showCursor":false}"#).unwrap();
        assert_eq!(
            (p.format, p.size, p.quality, p.cursor_mode()),
            (Format::Mp4, Size::Hd1080, Quality::Medium, 1)
        );
        assert_eq!(
            serde_json::from_str::<Prefs>(&serde_json::to_string(&p).unwrap()).unwrap(),
            p
        );
        let unknown: Prefs =
            serde_json::from_str(r#"{"format":"future","size":"future","quality":"future"}"#)
                .unwrap();
        assert_eq!(unknown, Prefs::default());
    }

    #[test]
    fn even_video_geometry_stays_inside_selection_for_every_container() {
        for format in [Format::Webm, Format::Mkv, Format::Mp4] {
            for size in [Size::Original, Size::Hd1080] {
                let p = Prefs {
                    format,
                    size,
                    ..Prefs::default()
                };
                // Оба нечётные, только ширина, только высота и оба чётные.
                for (w, h) in [(963, 685), (963, 684), (962, 685), (962, 684)] {
                    let r = R::new(109, 223, w, h);
                    let even = R::new(r.x, r.y, w & !1, h & !1);
                    assert_eq!(
                        p.frame(r),
                        Some(Frame {
                            crop: even,
                            width: even.w,
                            height: even.h,
                        })
                    );
                }
            }

            let p = Prefs {
                format,
                size: Size::Hd1080,
                ..Prefs::default()
            };
            for (w, h, width, height) in [(3061, 1501, 1920, 940), (1501, 3061, 940, 1920)] {
                let crop = R::new(23, 71, w, h);
                assert_eq!(
                    p.frame(crop),
                    Some(Frame {
                        crop,
                        width,
                        height
                    })
                );
            }
        }
    }

    #[test]
    fn qualities_are_distinct_for_both_encoders() {
        let (low, med, high) = (Quality::Low, Quality::Medium, Quality::High);
        assert!(low.vp8().0 > med.vp8().0 && med.vp8().0 > high.vp8().0);
        assert!(low.vp8().1 < med.vp8().1 && med.vp8().1 < high.vp8().1);
        assert!(low.h264() > med.h264() && med.h264() > high.h264());
    }
}
