// Кодирование потока, уже разрешённого порталом; исходные кадры никогда не пишутся на диск.
use crate::record::{Capture, Error, Stop};
use crate::record_draft::Spec;
use crate::record_opts::Format;
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

fn plugins(names: &[&str]) -> bool {
    names.iter().all(|e| {
        Command::new("gst-inspect-1.0")
            .arg(e)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    })
}

fn ffmpeg_has(group: &str, item: &str) -> bool {
    Command::new("ffmpeg")
        .args(["-hide_banner", group])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .is_some_and(|o| {
            String::from_utf8_lossy(&o.stdout).lines().any(|l| {
                l.split_ascii_whitespace()
                    .nth(1)
                    .is_some_and(|items| items.split(',').any(|s| s == item))
            })
        })
}

pub(super) fn check_tools(cap: &Capture) -> Result<(), Error> {
    if !plugins(&[
        "pipewiresrc",
        "queue",
        "videoconvert",
        "videocrop",
        "videorate",
        "fdsink",
    ]) || (cap.resizes() && !plugins(&["videoscale"]))
    {
        return Err(Error::Tool);
    }
    let f = cap.prefs.format;
    let available = match f {
        Format::Webm => plugins(&["vp8enc", "webmmux"]),
        Format::Mkv => plugins(&["vp8enc", "matroskamux"]),
        Format::Mp4 => {
            plugins(&["y4menc"])
                && ffmpeg_has("-encoders", "libx264")
                && ffmpeg_has("-muxers", "mp4")
        }
    };
    available.then_some(()).ok_or(Error::Format(f))
}

/// есть чем писать звук
pub(super) fn can_sound(cap: &Capture) -> bool {
    plugins(crate::record_sound::PLUGINS)
        && (cap.prefs.format != Format::Mp4 || plugins(&["matroskamux"]))
        && crate::record_sound::server()
}

pub(super) struct Pipeline {
    gst: Child,
    ffmpeg: Option<Child>,
}

/// Умирает вместе с оболочкой, но обычный «Стоп» завершает контейнер штатным EOS.
fn inherited(cmd: &mut Command, fds: [Option<i32>; 2]) {
    let parent = std::process::id();
    unsafe {
        cmd.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) != 0 {
                return Err(io::Error::last_os_error());
            }
            if libc::getppid() as u32 != parent {
                return Err(io::Error::from_raw_os_error(libc::ESRCH));
            }
            for fd in fds.into_iter().flatten() {
                if libc::fcntl(fd, libc::F_SETFD, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
}

impl Pipeline {
    pub fn spawn(
        cap: &Capture,
        portal: &crate::record_portal::Portal,
        draft: &File,
        sound: bool,
    ) -> io::Result<Self> {
        let source = portal.fd.as_raw_fd();
        let dest = draft.as_raw_fd();
        let r = cap.frame.crop;
        let (w, h) = cap.output.physical;
        let (fw, fh) = (cap.frame.width, cap.frame.height);
        let format = cap.prefs.format;
        let mut gst = Command::new("gst-launch-1.0");
        gst.args(["-q", "-e", "pipewiresrc"])
            .arg(format!("fd={source}"))
            .arg(format!("path={}", portal.node))
            .args([
                "do-timestamp=true",
                // часы — системные: у потока niri они стоят вместе с картинкой, и звук терялся.
                // keepalive-time сюда нельзя: без часов niri запись не завершается
                "provide-clock=false",
                "!",
                &format!("video/x-raw,width={w},height={h}"),
                "!",
                "queue",
                "max-size-buffers=3",
                "max-size-bytes=0",
                "max-size-time=0",
                "leaky=downstream",
                "!",
                "videoconvert",
                "!",
                "video/x-raw,format=BGRx",
                "!",
                "videocrop",
            ])
            .arg(format!("left={}", r.x))
            .arg(format!("right={}", w - r.right()))
            .arg(format!("top={}", r.y))
            .arg(format!("bottom={}", h - r.bottom()));
        // Сначала обрезка в RGB, только затем масштаб и субдискретизация цвета.
        // Фильтр не берёт пиксели из окружения рамки даже у нечётной границы.
        if cap.resizes() {
            gst.args([
                "!",
                "videoscale",
                "add-borders=false",
                "!",
                &format!("video/x-raw,format=BGRx,width={fw},height={fh},pixel-aspect-ratio=1/1"),
            ]);
        }
        // В MP4 со звуком кадры едут в FFmpeg через Matroska — с метками времени, общими со звуком.
        // У YUY2 при чётной ширине строки без выравнивания, у I420 в Matroska оно осталось бы.
        let mixed = sound && format == Format::Mp4;
        let pixels = if mixed { "YUY2" } else { "I420" };
        gst.args([
            "!",
            "videoconvert",
            "!",
            &format!("video/x-raw,format={pixels},width={fw},height={fh},pixel-aspect-ratio=1/1"),
            "!",
            "videorate",
            "skip-to-first=true",
            "!",
            &format!("video/x-raw,framerate={}/1", cap.fps),
            "!",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null());

        if format == Format::Mp4 {
            // Y4M передаёт точную геометрию/FPS и упаковывает строки без выравнивания
            // GstVideoInfo; простой rawvideo неверен, например, на ширине 962.
            if mixed {
                gst.args(["queue", "max-size-buffers=8", "max-size-bytes=0", "max-size-time=0", "!"])
                    .args(["matroskamux", "name=mux", "streamable=true", "!", "fdsink", "fd=1", "sync=false"])
                    .args(crate::record_sound::branch("mux"));
            } else {
                gst.args(["y4menc", "!", "fdsink", "fd=1", "sync=false"]);
            }
            gst.stdout(Stdio::piped());
            inherited(&mut gst, [Some(source), None]);
            let mut pipeline = Self {
                gst: gst.spawn()?,
                ffmpeg: None,
            };
            let result = (|| {
                let input = pipeline
                    .gst
                    .stdout
                    .take()
                    .ok_or_else(|| io::Error::other("missing encoder pipe"))?;
                let mut ff = Command::new("ffmpeg");
                ff.args([
                    "-v",
                    "error",
                    "-nostdin",
                    "-y",
                    "-f",
                    if mixed { "matroska" } else { "yuv4mpegpipe" },
                    "-i",
                    "pipe:0",
                    "-map",
                    "0:v:0",
                    "-map",
                    "0:a?",
                    "-c:a",
                    "aac",
                    "-b:a",
                    "192k",
                    "-r",
                    &cap.fps.to_string(),
                    "-c:v",
                    "libx264",
                    "-threads",
                    "4",
                    "-preset",
                    "veryfast",
                    "-tune",
                    "zerolatency",
                    "-crf",
                    &cap.prefs.quality.h264().to_string(),
                    "-pix_fmt",
                    "yuv420p",
                    // Закрытый фрагмент остаётся читаемым без итогового moov после SIGKILL.
                    "-g",
                    &cap.fps.to_string(),
                    "-movflags",
                    "+empty_moov+default_base_moof+frag_keyframe",
                    "-frag_duration",
                    "1000000",
                    "-flush_packets",
                    "1",
                    "-f",
                    "mp4",
                ])
                .arg(format!("/proc/self/fd/{dest}"))
                .stdin(Stdio::from(input))
                .stdout(Stdio::null())
                .stderr(Stdio::null());
                inherited(&mut ff, [Some(dest), None]);
                pipeline.ffmpeg = Some(ff.spawn()?);
                Ok(())
            })();
            if let Err(e) = result {
                pipeline.abort();
                return Err(e);
            }
            return Ok(pipeline);
        }

        let (cq, per_pixel) = cap.prefs.quality.vp8();
        let bitrate = (i64::from(fw) * i64::from(fh) * i64::from(cap.fps) * i64::from(per_pixel)
            / 1000)
            .clamp(128_000, 60_000_000);
        gst.args([
            "vp8enc",
            "deadline=1",
            "cpu-used=8",
            "threads=4",
            "keyframe-max-dist=60",
            "end-usage=cq",
        ])
        .arg(format!("cq-level={cq}"))
        .arg(format!("target-bitrate={bitrate}"))
        .args([
            "!",
            "queue",
            "!",
            if format == Format::Mkv {
                "matroskamux"
            } else {
                "webmmux"
            },
            "name=mux",
            "!",
            "fdsink",
            &format!("fd={dest}"),
            "sync=false",
        ]);
        if sound {
            gst.args(crate::record_sound::branch("mux"));
        }
        gst.stdout(Stdio::null());
        inherited(&mut gst, [Some(source), Some(dest)]);
        Ok(Self {
            gst: gst.spawn()?,
            ffmpeg: None,
        })
    }

    /// чьи потоки звука искать у сервера
    pub fn pid(&self) -> u32 {
        self.gst.id()
    }

    pub fn alive(&mut self) -> bool {
        matches!(self.gst.try_wait(), Ok(None))
            && self
                .ffmpeg
                .as_mut()
                .is_none_or(|c| matches!(c.try_wait(), Ok(None)))
    }

    pub fn abort(&mut self) {
        let _ = self.gst.kill();
        if let Some(ff) = self.ffmpeg.as_mut() {
            let _ = ff.kill();
        }
        let _ = self.gst.wait();
        if let Some(ff) = self.ffmpeg.as_mut() {
            let _ = ff.wait();
        }
    }

    pub fn finish(&mut self, stop: &Stop) -> Result<(), Error> {
        // SIGINT → EOS у gst-launch (-e). FFmpeg получает EOF после полного последнего кадра,
        // пишет индекс MP4 и выходит без отдельного сигнала.
        if unsafe { libc::kill(self.gst.id() as i32, libc::SIGINT) } != 0 {
            return Err(Error::Encoder);
        }
        let until = Instant::now() + Duration::from_secs(8);
        while Instant::now() < until && stop.mode() == 1 {
            let gst = self.gst.try_wait().map_err(|_| Error::Encoder)?;
            let ff = self
                .ffmpeg
                .as_mut()
                .map(Child::try_wait)
                .transpose()
                .map_err(|_| Error::Encoder)?;
            if gst.is_some_and(|s| !s.success()) || ff.flatten().is_some_and(|s| !s.success()) {
                return Err(Error::Encoder);
            }
            if gst.is_some() && ff.is_none_or(|s| s.is_some()) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        Err(if stop.mode() == 1 {
            Error::Encoder
        } else {
            Error::Changed
        })
    }
}

fn header(file: &File) -> Option<[u8; 128]> {
    // Независимое положение чтения, не менять offset файлового дескриптора кодировщика.
    let mut head = [0; 128];
    File::open(fd_path(file))
        .and_then(|mut f| f.read_exact(&mut head))
        .ok()?;
    Some(head)
}

fn fd_path(file: &File) -> String {
    format!("/proc/self/fd/{}", file.as_raw_fd())
}

fn output(
    mut c: Command, fds: [Option<i32>; 2], timeout: Duration,
    cancelled: &impl Fn() -> bool,
) -> Result<Output, Error> {
    c.stdin(Stdio::null()).stderr(Stdio::null());
    inherited(&mut c, fds);
    let mut child = c.spawn().map_err(|_| Error::DraftTool)?;
    let io = format!("/proc/{}/io", child.id());
    let mut last = None;
    let mut changed = Instant::now();
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            if !status.success() { return Err(Error::DraftInvalid); }
            return child.wait_with_output().map_err(|_| Error::DraftInvalid);
        }
        // Считаем байты чтения/записи, а не время всего фильма. Это также
        // видит финальную перестановку MP4 moov после обработки последнего кадра.
        let progress = std::fs::read_to_string(&io).ok().and_then(|s| {
            let bytes = |k: &str| s.lines().find_map(|l| l.strip_prefix(k))?.trim().parse::<u64>().ok();
            Some((bytes("rchar:")?, bytes("wchar:")?))
        });
        if progress != last { last = progress; changed = Instant::now(); }
        let cancel = cancelled();
        if cancel || changed.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(if cancel { Error::Cancelled } else { Error::DraftStalled });
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn ebml_size(buf: &[u8]) -> Option<(usize, usize)> {
    let first = *buf.first()?;
    let width = first.leading_zeros() as usize + 1;
    if width > 8 {
        return None;
    }
    let (a, rest) = buf.get(..width)?.split_first()?;
    let value = rest
        .iter()
        .try_fold(usize::from(*a & ((0xffu16 >> width) as u8)), |n, &b| {
            n.checked_mul(256)?.checked_add(usize::from(b))
        })?;
    Some((value, width))
}

fn ebml_header_type(head: &[u8], doc_type: &[u8]) -> bool {
    let Some(header) = head.strip_prefix(&[0x1a, 0x45, 0xdf, 0xa3]) else {
        return false;
    };
    let Some((size, width)) = ebml_size(header) else {
        return false;
    };
    let Some(mut children) = header.get(width..width.saturating_add(size)) else {
        return false;
    };
    while let Some(&first) = children.first() {
        let id_len = first.leading_zeros() as usize + 1;
        if id_len > 4 {
            return false;
        }
        let Some((id, rest)) = children.split_at_checked(id_len) else {
            return false;
        };
        let Some((size, width)) = ebml_size(rest) else {
            return false;
        };
        let Some((value, rest)) = rest.get(width..).and_then(|r| r.split_at_checked(size)) else {
            return false;
        };
        if id == [0x42, 0x82] {
            // EBML допускает нулевое дополнение строк, его пишет GStreamer.
            return value
                .strip_prefix(doc_type)
                .is_some_and(|tail| tail.iter().all(|&b| b == 0));
        }
        children = rest;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn running_io_outlasts_timeout_but_a_stalled_child_is_not_reported_as_corrupt() {
        let mut writes = Command::new("sh");
        writes.args(["-c", "i=0; while [ $i -lt 12 ]; do printf x > /dev/null; sleep 0.05; i=$((i+1)); done"]);
        assert!(output(writes,[None,None],Duration::from_millis(300),&||false).is_ok());
        let mut stuck = Command::new("sleep"); stuck.arg("4");
        assert!(matches!(output(stuck,[None,None],Duration::from_millis(180),&||false),Err(Error::DraftStalled)));
    }
    #[test]
    fn distinguishes_document_types_and_accepts_gstreamer_padding() {
        let a = [
            0x1a, 0x45, 0xdf, 0xa3, 0x01, 0, 0, 0, 0, 0, 0, 8, 0x42, 0x82, 0x85, b'w', b'e', b'b',
            b'm', 0,
        ];
        let b = [
            0x1a, 0x45, 0xdf, 0xa3, 0x8b, 0x42, 0x82, 0x88, b'm', b'a', b't', b'r', b'o', b's',
            b'k', b'a',
        ];
        assert!(ebml_header_type(&a, b"webm"));
        assert!(!ebml_header_type(&a, b"matroska"));
        assert!(ebml_header_type(&b, b"matroska"));
        assert!(!ebml_header_type(&a[..a.len() - 1], b"webm"));
        assert!(!ebml_header_type(&[0x1a, 0x45, 0xdf, 0xa3, 0x80], b"webm"));
        assert_eq!(ebml_size(&[0, 0, 0, 0, 0, 0, 0, 0, 0]), None);
    }
}

pub(super) fn valid_file(file: &File, spec: Spec, cancelled: &impl Fn() -> bool) -> Result<bool, Error> {
    let Some(head) = header(file) else {
        return Ok(false);
    };
    let correct_header = match spec.format {
        Format::Webm => ebml_header_type(&head, b"webm"),
        Format::Mkv => ebml_header_type(&head, b"matroska"),
        // Оба MP4, которые пишет FFmpeg, начинаются ftyp с ISO или MP4 brand.
        Format::Mp4 => {
            &head[4..8] == b"ftyp"
                && matches!(
                    &head[8..12],
                    b"isom" | b"iso5" | b"iso6" | b"mp41" | b"mp42" | b"avc1"
                )
        }
    };
    if !correct_header {
        return Ok(false);
    }
    let mut c = Command::new("ffprobe");
    c.args(["-v", "error", "-protocol_whitelist", "file", "-read_intervals", "%+#1", "-show_entries",
        "stream=codec_name,codec_type,width,height,r_frame_rate:packet=stream_index:format=format_name",
        "-of", "json"])
        .arg(fd_path(file)).stdout(Stdio::piped());
    let probe = output(
        c,
        [Some(file.as_raw_fd()), None],
        Duration::from_secs(8),
        cancelled,
    )?;
    let Ok(j) = serde_json::from_slice::<serde_json::Value>(&probe.stdout) else {
        return Ok(false);
    };
    // одна картинка и не больше одной дорожки звука
    let Some((stream, sound)) = j["streams"].as_array().and_then(|items| {
        let (video, rest): (Vec<_>, Vec<_>) = items.iter().partition(|s| s["codec_type"] == "video");
        match (&video[..], &rest[..]) {
            ([v], []) => Some((*v, None)),
            ([v], [a]) => Some((*v, Some(*a))),
            _ => None,
        }
    }) else {
        return Ok(false);
    };
    let codec = if spec.format == Format::Mp4 { "aac" } else { "opus" };
    if sound.is_some_and(|a| a["codec_type"] != "audio" || a["codec_name"] != codec) {
        return Ok(false);
    }
    let names = j["format"]["format_name"].as_str().unwrap_or_default();
    let expected = match spec.format {
        Format::Webm | Format::Mkv => ("vp8", "matroska"),
        Format::Mp4 => ("h264", "mp4"),
    };
    Ok(names.split(',').any(|n| n == expected.1)
        && stream["codec_name"] == expected.0
        && stream["width"] == spec.width
        && stream["height"] == spec.height
        && stream["r_frame_rate"] == format!("{}/1", spec.fps)
        && j["packets"].as_array().is_some_and(|p| !p.is_empty()))
}

pub(super) fn remux(
    src: &File,
    dst: &File,
    fmt: Format,
    recover: bool,
    cancelled: &impl Fn() -> bool,
) -> Result<(), Error> {
    let mut c = Command::new("ffmpeg");
    c.args([
        "-v",
        "error",
        "-nostdin",
        "-y",
        "-abort_on",
        "empty_output",
        "-protocol_whitelist",
        "file",
    ]);
    if recover {
        c.args(["-fflags", "+discardcorrupt"]);
    }
    c.args([
        "-i",
        &fd_path(src),
        "-map",
        "0:v:0",
        "-map",
        "0:a?",
        "-sn",
        "-dn",
        "-c",
        "copy",
    ]);
    if fmt == Format::Mp4 {
        // Публикуемый MP4 снова обычный, с moov впереди для совместимости/перемотки.
        c.args(["-movflags", "+faststart"]);
    }
    c.arg("-f").arg(match fmt {
        Format::Mkv => "matroska",
        _ => fmt.key(),
    });
    c.arg(fd_path(dst)).stdout(Stdio::null());
    output(
        c,
        [Some(src.as_raw_fd()), Some(dst.as_raw_fd())],
        Duration::from_secs(120),
        cancelled,
    ).map(|_| ())
}

pub(super) fn decodes(file: &File, cancelled: &impl Fn() -> bool) -> Result<(), Error> {
    let mut c = Command::new("ffmpeg");
    c.args([
        "-v",
        "error",
        "-nostdin",
        "-xerror",
        "-protocol_whitelist",
        "file",
        "-abort_on",
        "empty_output",
        "-i",
        &fd_path(file),
        "-map",
        "0:v:0",
        "-map",
        "0:a?",
        "-sn",
        "-dn",
        "-f",
        "null",
        "-",
    ])
    .stdout(Stdio::null());
    output(
        c,
        [Some(file.as_raw_fd()), None],
        Duration::from_secs(120),
        cancelled,
    ).map(|_| ())
}
