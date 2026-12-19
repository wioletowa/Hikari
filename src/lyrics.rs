//! User-supplied UTF-8 LRC first, opt-in synchronized LRCLIB results second.
use crate::media::{MediaState, MusicSource};
use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread::Builder;

const MAX_FILE: usize = 128 * 1024;
const MAX_CUES: usize = 2048;

#[derive(Default)]
struct Timeline(Vec<(i64, String, Vec<(i64, usize)>)>);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Line,
    Marquee,
    Word,
}

impl Mode {
    pub fn from_id(id: &str) -> Self {
        match id {
            "marquee" => Self::Marquee,
            "word" => Self::Word,
            _ => Self::Line,
        }
    }
}

pub struct Frame<'a> {
    pub text: &'a str,
    pub elapsed: i64,
    pub span: i64,
    marks: &'a [(i64, usize)],
}

impl<'a> Frame<'a> {
    pub fn word(&self) -> Option<(&'a str, usize)> {
        if !self.marks.is_empty() {
            let i = self
                .marks
                .partition_point(|(when, _)| *when <= self.elapsed)
                .checked_sub(1)?;
            let start = self.marks[i].1;
            let end = self.marks.get(i + 1).map_or(self.text.len(), |p| p.1);
            let word = self.text.get(start..end)?.trim_end();
            if !word.is_empty() {
                return Some((word, start));
            }
            return None;
        }
        let count = self.text.split_whitespace().count();
        let i = (self.elapsed.clamp(0, self.span) * count as i64 / self.span) as usize;
        let word = self
            .text
            .split_whitespace()
            .nth(i.min(count.saturating_sub(1)))?;
        Some((word, word.as_ptr() as usize - self.text.as_ptr() as usize))
    }
}

fn line_with_marks(raw: &str, start: i64) -> (String, Vec<(i64, usize)>) {
    let mut remaining = raw.trim();
    let mut line = String::new();
    let mut marks = Vec::new();
    loop {
        if let Some(rest) = remaining.strip_prefix('<') {
            if let Some((time, more)) = rest.split_once('>') {
                if let Some(ms) = timestamp(time) {
                    let rel = ms - start;
                    if rel >= 0
                        && marks.last().is_none_or(|&(old, _)| rel >= old)
                        && marks.len() < 128
                    {
                        marks.push((rel, line.len()));
                    }
                    remaining = more;
                    continue;
                }
            }
        }
        let Some(c) = remaining.chars().next() else {
            break;
        };
        remaining = &remaining[c.len_utf8()..];
        if !c.is_control() {
            line.push(c);
        }
        if line.len() >= 512 {
            break;
        }
    }
    while marks.last().is_some_and(|&p| p.1 >= line.len()) {
        marks.pop();
    }
    (line, marks)
}

impl Timeline {
    fn parse(s: &str) -> Self {
        let mut cues = Vec::new();
        let mut offset = 0;
        for row in s.trim_start_matches('\u{feff}').lines() {
            let mut text = row.trim();
            if let Some(ms) = text
                .strip_prefix("[offset:")
                .and_then(|s| s.strip_suffix(']'))
            {
                offset = ms.trim().parse::<i32>().unwrap_or(0) as i64;
                continue;
            }
            let mut times = Vec::new();
            while let Some((tag, rest)) = text.strip_prefix('[').and_then(|s| s.split_once(']')) {
                let Some(ms) = timestamp(tag) else { break };
                if times.len() == 32 {
                    break;
                }
                times.push(ms);
                text = rest;
            }
            let Some(&first) = times.first() else {
                continue;
            };
            let (text, marks) = line_with_marks(text, first);
            for ms in times {
                if cues.len() == MAX_CUES {
                    break;
                }
                cues.push((ms, text.clone(), marks.clone()));
            }
        }
        cues.sort_by_key(|cue| cue.0);
        for (ms, _, _) in &mut cues {
            *ms += offset;
        }
        Self(cues)
    }

    fn at(&self, ms: i64) -> Option<usize> {
        let i = self
            .0
            .partition_point(|(time, _, _)| *time <= ms)
            .checked_sub(1)?;
        (!self.0[i].1.is_empty()).then_some(i)
    }
}

fn timestamp(tag: &str) -> Option<i64> {
    let (min, sec) = tag.split_once(':')?;
    let (sec, fraction) = sec.split_once('.').unwrap_or((sec, ""));
    if min.is_empty()
        || min.len() > 4
        || sec.len() != 2
        || fraction.len() > 3
        || !min
            .bytes()
            .chain(sec.bytes())
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let sec: i64 = sec.parse().ok()?;
    if sec >= 60 {
        return None;
    }
    let ms = fraction.parse::<i64>().unwrap_or(0) * 10_i64.pow(3 - fraction.len() as u32);
    Some((min.parse::<i64>().ok()? * 60 + sec) * 1000 + ms)
}

#[derive(Clone, PartialEq, Eq)]
struct Track {
    directory: String,
    online: bool,
    source: MusicSource,
    player: String,
    id: String,
    artist: String,
    title: String,
}

impl Track {
    fn matches(&self, directory: &str, online: bool, m: &MediaState) -> bool {
        self.directory == directory
            && self.online == online
            && self.source == m.music_source()
            && self.player == m.inst
            && self.id == m.track_id
            && self.artist == m.artist
            && self.title == m.title
    }

    fn load(&self) -> Option<Timeline> {
        let name = if self.artist.is_empty() {
            format!("{}.lrc", self.title)
        } else {
            format!("{} - {}.lrc", self.artist, self.title)
        };
        if name.len() > 255 || name.contains(['/', '\\']) || name.chars().any(char::is_control) {
            return None;
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(Path::new(&self.directory).join(name))
            .ok()?;
        let meta = file.metadata().ok()?;
        if !meta.is_file() || meta.len() > MAX_FILE as u64 {
            return None;
        }
        let mut text = String::new();
        file.take((MAX_FILE + 1) as u64)
            .read_to_string(&mut text)
            .ok()?;
        (text.len() <= MAX_FILE).then(|| Timeline::parse(&text))
    }
}

#[derive(Default)]
pub struct Lyrics {
    track: Option<Track>,
    pending: Option<Pending>,
    timeline: Timeline,
    cue: Option<usize>,
}

struct Pending {
    key: Track,
    result: Receiver<Option<Timeline>>,
    cancelled: Arc<AtomicBool>,
}

// Both cue selection and word highlighting use the same adjusted media clock.
fn lyrics_ms(position_secs: f64, offset_ms: i32) -> i64 {
    ((position_secs * 1000.0) as i64).saturating_add(i64::from(offset_ms.clamp(-2000, 2000)))
}

impl Lyrics {
    #[cfg(test)]
    pub fn refresh(
        &mut self,
        directory: &str,
        online: bool,
        offset_ms: i32,
        m: &MediaState,
    ) -> bool {
        self.refresh_with_wake(directory, online, offset_ms, m, || {})
    }

    pub(crate) fn refresh_with_wake(
        &mut self,
        directory: &str,
        online: bool,
        offset_ms: i32,
        m: &MediaState,
        wake: impl FnOnce() + Send + 'static,
    ) -> bool {
        let source = m.music_source();
        let local = Path::new(directory).is_absolute() && source != MusicSource::YouTubeVideo;
        let online = online && source.may_lookup();
        let eligible = (local || online)
            && !m.inst.is_empty()
            && !m.title.is_empty()
            && !m.track_id.is_empty();
        let matching = |key: &Track| eligible && key.matches(directory, online, m);
        let mut dirty = false;
        if !self.track.as_ref().is_some_and(matching) {
            dirty |= self.cue.take().is_some();
            self.track = None;
            self.timeline.0.clear();
        }
        if let Some(job) = &self.pending {
            if !matching(&job.key) {
                job.cancelled.store(true, Ordering::Relaxed);
            }
            match job.result.try_recv() {
                Ok(timeline) => {
                    let job = self.pending.take().unwrap();
                    if !job.cancelled.load(Ordering::Relaxed) && matching(&job.key) {
                        self.track = Some(job.key);
                        self.timeline = timeline.unwrap_or_default();
                    }
                }
                Err(TryRecvError::Disconnected) => self.pending = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if eligible && (!online || m.playing()) && self.track.is_none() && self.pending.is_none() {
            let key = Track {
                directory: directory.into(),
                online,
                source,
                player: m.inst.clone(),
                id: m.track_id.clone(),
                artist: m.artist.clone(),
                title: m.title.clone(),
            };
            let duration = m.length;
            let album = m.album.clone();
            let (tx, rx) = mpsc::channel();
            let cancelled = Arc::new(AtomicBool::new(false));
            let task = key.clone();
            let task_cancelled = Arc::clone(&cancelled);
            self.pending = Builder::new()
                .name("lyrics".into())
                .spawn(move || {
                    let timeline = local.then(|| task.load()).flatten().or_else(|| {
                        task.online
                            .then(|| {
                                crate::lyrics_online::find(
                                    &task.artist,
                                    &task.title,
                                    duration,
                                    &album,
                                    || task_cancelled.load(Ordering::Relaxed),
                                )
                            })
                            .flatten()
                            .map(|text| Timeline::parse(&text))
                    });
                    if tx.send(timeline).is_ok() {
                        wake();
                    }
                })
                .ok()
                .map(|_| Pending {
                    key,
                    result: rx,
                    cancelled,
                });
        }
        let next = if eligible && m.playing() && m.position_known {
            self.timeline.at(lyrics_ms(m.now_pos(), offset_ms))
        } else {
            None
        };
        dirty |= next != self.cue;
        self.cue = next;
        dirty
    }

    pub fn frame(
        &self,
        directory: &str,
        online: bool,
        offset_ms: i32,
        m: &MediaState,
    ) -> Option<Frame<'_>> {
        let source = m.music_source();
        let online = online && source.may_lookup();
        (source != MusicSource::YouTubeVideo
            && m.playing()
            && m.position_known
            && self
                .track
                .as_ref()
                .is_some_and(|t| t.matches(directory, online, m)))
        .then(|| {
            // Select the cue and the word from the same playback snapshot,
            // even if a seek or a redraw arrived before the periodic tick.
            let ms = lyrics_ms(m.now_pos(), offset_ms);
            let i = self.timeline.at(ms)?;
            let row = &self.timeline.0[i];
            let span = self
                .timeline
                .0
                .get(i + 1)
                .map_or(3000, |next| next.0 - row.0)
                .clamp(200, 8000);
            Some(Frame {
                text: &row.1,
                elapsed: (ms - row.0).max(0),
                span,
                marks: &row.2,
            })
        })
        .flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_result_wakes_without_a_position_and_video_never_uses_it() {
        let mut m = MediaState {
            inst: "fixture".into(),
            artist: "Hikari Lab".into(),
            title: "Paper Constellations".into(),
            track_id: "/fixture".into(),
            status: "Playing".into(),
            pos: 1.5,
            ..Default::default()
        };
        let directory = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/island-lyrics");
        let mut l = Lyrics::default();
        let (signal, ready) = mpsc::channel();
        l.refresh_with_wake(directory, true, 0, &m, move || signal.send(()).unwrap());
        ready
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        assert!(!l.refresh(directory, true, 0, &m));
        assert!(
            l.frame(directory, true, 0, &m).is_none(),
            "render waits for playback clock"
        );
        m.position_known = true;
        assert!(l.frame(directory, true, 0, &m).is_some());
        m.music_source = MusicSource::YouTubeVideo;
        assert!(l.frame(directory, true, 0, &m).is_none());
        l.refresh(directory, true, 0, &m);
        assert!(
            l.pending.is_none(),
            "ordinary YouTube must not start any lookup"
        );
    }

    #[test]
    fn timing_offset_advances_delays_and_clamps() {
        let timeline = Timeline::parse("[00:01.00] First\n[00:02.00] Second");
        let idx = |position, offset| timeline.at(lyrics_ms(position, offset));
        assert_eq!(idx(0.75, 0), None);
        assert_eq!(idx(0.75, 250), Some(0));
        assert_eq!(idx(1.75, 250), Some(1));
        assert_eq!(idx(1.5, -750), None);
        assert_eq!(lyrics_ms(5.0, 4000), 7000);
        assert_eq!(lyrics_ms(5.0, -4000), 3000);
    }

    #[test]
    fn timing_repeat_offset_unicode_and_blank() {
        let t = Timeline::parse(
            "\u{feff}[ar:test]\n[0:04.002][0:07.1] Привет 🌊\n[0:06.00]\n[offset:+100]",
        );
        let line = |ms| t.at(ms).map(|i| t.0[i].1.as_str());
        assert_eq!(line(4101), None);
        assert_eq!(line(4102), Some("Привет 🌊"));
        assert_eq!(line(6100), None);
        assert_eq!(line(7200), Some("Привет 🌊"));
        assert_eq!(line(4200), Some("Привет 🌊")); // reverse seek, no monotonic cursor
    }

    #[test]
    fn enhanced_cues_move_at_the_marked_time_and_seek_back() {
        let t = Timeline::parse("[00:03.00]<00:03.00>Первая <00:04.70>вторая");
        let row = &t.0[0];
        assert_eq!(&row.1, "Первая вторая");
        let f = |elapsed| Frame {
            text: &row.1,
            elapsed,
            span: 4000,
            marks: &row.2,
        };
        assert_eq!(f(1699).word().unwrap().0, "Первая");
        let (word, offset) = f(1700).word().unwrap();
        assert_eq!((word, offset), ("вторая", "Первая ".len()));
        assert_eq!(f(200).word().unwrap().0, "Первая");
    }

    #[test]
    fn line_only_word_fallback_is_bounded() {
        let f = |elapsed| Frame {
            text: "one   два three",
            elapsed,
            span: 3000,
            marks: &[],
        };
        assert_eq!(f(0).word().unwrap().0, "one");
        assert_eq!(f(1000).word().unwrap().0, "два");
        assert_eq!(f(9000).word().unwrap().0, "three");
    }

    #[test]
    fn seek_and_cue_boundary_do_not_wait_for_the_poll_tick() {
        let mut m = MediaState {
            inst: "fixture".into(),
            title: "track".into(),
            track_id: "/fixture".into(),
            status: "Playing".into(),
            position_known: true,
            pos: 1.4,
            ..Default::default()
        };
        let l = Lyrics {
            track: Some(Track {
                directory: "/fixture".into(),
                online: false,
                source: MusicSource::Unknown,
                player: m.inst.clone(),
                id: m.track_id.clone(),
                artist: m.artist.clone(),
                title: m.title.clone(),
            }),
            timeline: Timeline::parse("[00:01]first phrase\n[00:02]next words\n[00:03]"),
            cue: Some(0),
            ..Default::default()
        };
        assert_eq!(
            l.frame("/fixture", false, 0, &m).unwrap().text,
            "first phrase"
        );
        m.pos = 2.01;
        m.at = std::time::Instant::now();
        let frame = l.frame("/fixture", false, 0, &m).unwrap();
        assert_eq!(
            (frame.text, frame.word().unwrap().0),
            ("next words", "next")
        );
        m.pos = 3.05;
        assert!(l.frame("/fixture", false, 0, &m).is_none());
        m.pos = 1.01;
        assert_eq!(
            l.frame("/fixture", false, 0, &m).unwrap().word().unwrap().0,
            "first"
        );
    }

    #[test]
    fn malformed_and_excessive_cues_are_bounded() {
        assert_eq!(timestamp("0:60.010"), None);
        assert_eq!(timestamp("0:09.9000"), None);
        assert_eq!(timestamp("0:+1"), None);
        let t = Timeline::parse(&"[1:01.010] x\n".repeat(4096));
        assert_eq!(t.0.len(), MAX_CUES);
    }
}
