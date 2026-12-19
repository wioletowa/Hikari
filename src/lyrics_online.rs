//! Opt-in, bounded queries to LRCLIB. Never sends player identifiers or URLs.
use serde::Deserialize;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const MAX_BODY: usize = 1024 * 1024;
const TRAILER: &str = "\nHIKARI_LRCLIB:";
const MAX_LRC: usize = 128 * 1024;
const CACHE_MAX_RECORDS: usize = 12;
const CACHE_MAX_LYRICS_BYTES: usize = 192 * 1024;
const GAP: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, PartialEq)]
struct Query {
    artist: String,
    title: String,
    album: String,
    length: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    track_name: String,
    artist_name: String,
    #[serde(default)]
    album_name: String,
    duration: f64,
    #[serde(default)]
    instrumental: bool,
    synced_lyrics: Option<String>,
}

fn clean(s: &str) -> Option<&str> {
    let s = s.trim();
    (!s.is_empty() && s.len() <= 300 && !s.chars().any(char::is_control)).then_some(s)
}

fn normalized(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn title(s: &str) -> &str {
    for suffix in [
        " (Official Music Video)",
        " [Official Music Video]",
        " (Official Video)",
        " [Official Video]",
        " (Official Audio)",
        " [Official Audio]",
    ] {
        if let Some(n) = s.len().checked_sub(suffix.len()) {
            if s.get(n..).is_some_and(|t| t.eq_ignore_ascii_case(suffix)) {
                return s[..n].trim_end();
            }
        }
    }
    s
}

fn without_feature(name: &str) -> &str {
    let Some((pre, after)) = name.rsplit_once(" (").or_else(|| name.rsplit_once(" [")) else {
        return name;
    };
    let Some(label) = after.strip_suffix([')', ']']) else {
        return name;
    };
    if ["feat. ", "featuring ", "ft. "].iter().any(|p| {
        label
            .get(..p.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(p))
    }) {
        pre.trim_end()
    } else {
        name
    }
}

fn primary_credit(artist: &str) -> &str {
    artist.split([',', ';']).next().unwrap_or(artist).trim()
}

fn candidates(artist: &str, name: &str, duration: f64, album: &str) -> Vec<Query> {
    let Some(name) = clean(name).map(title).and_then(clean) else {
        return vec![];
    };
    let length = (duration.is_finite() && (1.0..=7200.0).contains(&duration)).then_some(duration);
    let album = clean(album).unwrap_or("").to_string();
    let mut out = Vec::with_capacity(3);
    let mut push = |a: &str, t: &str| {
        let q = Query {
            artist: a.into(),
            title: t.into(),
            album: album.clone(),
            length,
        };
        if !out.contains(&q) {
            out.push(q);
        }
    };
    if let Some(artist) = clean(artist) {
        push(artist, name);
        if length.is_some() {
            let a = primary_credit(artist);
            let t = without_feature(name);
            if clean(a).is_some() && clean(t).is_some() {
                push(a, t);
            }
        }
    }
    // Some web players use the uploader as the artist. Use explicit
    // "Artist - Title" metadata only with corroborating track duration.
    if let (Some(_), Some((a, t))) = (length, name.split_once(" - ")) {
        if let (Some(a), Some(t)) = (clean(a), clean(t)) {
            push(a, t);
        }
    }
    out
}

fn matches_artist(expected: &str, got: &str, with_duration: bool) -> bool {
    let expected = normalized(expected);
    let got = normalized(got);
    expected == got
        || (got.contains(',') && got.split(',').all(|name| name.trim() == expected))
        || (with_duration
            && !expected.is_empty()
            && primary_credit(&expected) == primary_credit(&got))
}

fn select(q: &Query, rows: Vec<Record>) -> Option<String> {
    let target = normalized(&q.title);
    let relaxed_title = q.length.map(|_| normalized(without_feature(&q.title)));
    let album = normalized(&q.album);
    let mut matches: Vec<_> = rows
        .into_iter()
        .take(20)
        .filter_map(|r| {
            let lrc = r
                .synced_lyrics
                .filter(|s| !s.is_empty() && s.len() <= MAX_LRC)?;
            let exact_title = normalized(&r.track_name) == target;
            let same_title = exact_title
                || relaxed_title
                    .as_ref()
                    .is_some_and(|t| normalized(without_feature(&r.track_name)) == *t);
            if r.instrumental
                || !same_title
                || !matches_artist(&q.artist, &r.artist_name, q.length.is_some())
                || !r.duration.is_finite()
            {
                return None;
            }
            let delta = q.length.map_or(0.0, |d| (d - r.duration).abs());
            let exact_artist = matches_artist(&q.artist, &r.artist_name, false);
            let album_match = !album.is_empty() && album == normalized(&r.album_name);
            (delta <= 2.5).then_some((!album_match, !exact_title, !exact_artist, delta, lrc))
        })
        .collect();
    matches.sort_by(|a, b| {
        (a.0, a.1, a.2)
            .cmp(&(b.0, b.1, b.2))
            .then_with(|| a.3.total_cmp(&b.3))
    });
    let best = matches.first()?;
    // With no duration to disambiguate, accept only one distinct timing track.
    if q.length.is_none() && matches.iter().any(|row| row.4 != best.4) {
        return None;
    }
    Some(best.4.clone())
}

#[derive(Default)]
struct Session {
    cache: VecDeque<(Query, Instant, Option<String>)>,
    next: Option<Instant>,
}
impl Session {
    fn remember(&mut self, q: Query, lyrics: Option<String>, now: Instant) {
        let bytes = lyrics.as_ref().map_or(0, String::len);
        if bytes > CACHE_MAX_LYRICS_BYTES {
            return;
        }
        while self.cache.len() >= CACHE_MAX_RECORDS
            || bytes
                + self
                    .cache
                    .iter()
                    .map(|(_, _, l)| l.as_ref().map_or(0, String::len))
                    .sum::<usize>()
                > CACHE_MAX_LYRICS_BYTES
        {
            self.cache.pop_front();
        }
        self.cache.push_back((q, now, lyrics));
    }
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

fn request(q: Query, cancelled: &dyn Fn() -> bool) -> Option<String> {
    let mut guard = SESSION.lock().ok()?;
    if cancelled() {
        return None;
    }
    let state = guard.get_or_insert_with(Session::default);
    let now = Instant::now();
    state.cache.retain(|(_, at, lrc)| {
        now.duration_since(*at) < Duration::from_secs(if lrc.is_some() { 3600 } else { 120 })
    });
    if let Some(row) = state.cache.iter().find(|row| row.0 == q) {
        return row.2.clone();
    }
    if let Some(next) = state.next {
        if let Some(wait) = next.checked_duration_since(now) {
            // Do not stall the worker for a provider-imposed cooldown.
            if wait > GAP {
                return None;
            }
            std::thread::sleep(wait);
        }
    }
    if cancelled() {
        return None;
    }
    state.next = Some(Instant::now() + GAP);
    let mut cmd = crate::proc::curl_get(
        5,
        MAX_BODY as u64,
        "https://lrclib.net/api/search",
        &[
            ("track_name", q.title.clone()),
            ("artist_name", q.artist.clone()),
        ],
    );
    // Include the status and Retry-After in a separate tail, without logging lyrics.
    let ua = concat!(
        "Hikari/",
        env!("CARGO_PKG_VERSION"),
        " (https://github.com/wioletowa/Hikari)"
    );
    let o = crate::proc::owned(cmd.args([
        "-A",
        ua,
        "--write-out",
        concat!("\nHIKARI_LRCLIB:", "%{http_code} %{header_json}"),
    ]))
    .output()
    .ok()?;
    if !o.status.success() || o.stdout.len() > MAX_BODY + 8192 {
        return None;
    }
    let data = std::str::from_utf8(&o.stdout).ok()?;
    let (body, trailer) = data.rsplit_once(TRAILER)?;
    let (status, headers) = trailer.split_once(' ')?;
    match status {
        "429" | "503" => {
            let seconds = serde_json::from_str::<serde_json::Value>(headers)
                .ok()
                .and_then(|h| h["retry-after"][0].as_str()?.trim().parse::<u64>().ok())
                .unwrap_or(60);
            // Avoid overflowing Instant on a malformed or unrealistic response.
            state.next = Instant::now()
                .checked_add(Duration::from_secs(seconds.max(2)))
                .or_else(|| Instant::now().checked_add(Duration::from_secs(86400)));
            return None;
        }
        "200" => {}
        _ => return None,
    }
    let rows = serde_json::from_str::<Vec<Record>>(body).ok()?;
    let result = select(&q, rows);
    state.remember(q, result.clone(), Instant::now());
    result
}

pub(super) fn find(
    artist: &str,
    title: &str,
    length: f64,
    album: &str,
    cancelled: impl Fn() -> bool,
) -> Option<String> {
    candidates(artist, title, length, album)
        .into_iter()
        .take_while(|_| !cancelled())
        .find_map(|query| request(query, &cancelled))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(a: &str, t: &str, d: f64, l: &str) -> Record {
        Record {
            artist_name: a.into(),
            album_name: String::new(),
            track_name: t.into(),
            duration: d,
            instrumental: false,
            synced_lyrics: Some(l.into()),
        }
    }

    #[test]
    #[ignore = "Requires access to the official LRCLIB endpoint"]
    fn real_lrclib_returns_timed_lines_for_public_fixture() {
        let result = find("Rick Astley", "Never Gonna Give You Up", 213.0, "", || {
            false
        });
        assert!(result
            .as_deref()
            .is_some_and(|lrc| lrc.lines().any(|line| line.starts_with('['))));
    }

    #[test]
    fn cache_limits_entries_and_lyrics_bytes() {
        let mut s = Session::default();
        let q = candidates("Artist", "Track", 180.0, "").remove(0);
        for _ in 0..30 {
            s.remember(q.clone(), None, Instant::now());
        }
        assert_eq!(s.cache.len(), CACHE_MAX_RECORDS);
        for _ in 0..30 {
            s.remember(q.clone(), Some("x".repeat(100 * 1024)), Instant::now());
        }
        assert_eq!(s.cache.len(), 1);
    }

    #[test]
    fn structured_and_browser_metadata_keep_version() {
        let c = candidates("Uploader", "Артист - Трек (Official Audio)", 178.0, "");
        assert_eq!(c[0].title, "Артист - Трек");
        assert_eq!((&*c[1].artist, &*c[1].title), ("Артист", "Трек"));
        assert_eq!(
            candidates("Artist", "Track (Live)", 176.0, "")[0].title,
            "Track (Live)"
        );
        assert!(candidates("", "Artist - Track", 0.0, "").is_empty());
    }

    #[test]
    fn uses_album_and_recognizes_credit_variants_without_matching_covers_or_live() {
        let q = candidates("Artist, Guest", "Track (feat. Guest)", 180.0, "Original").remove(0);
        let exact = entry(
            "Artist, Guest",
            "Track (feat. Guest)",
            180.,
            "other edition",
        );
        let mut album = entry("Artist", "Track", 180., "correct album");
        album.album_name = "Original".into();
        let cover = entry("New Singer", "Track", 180., "cover");
        let live = entry("Artist", "Track (Live)", 180., "live");
        let speed = entry("Artist", "Track (Sped Up)", 180., "speed");
        assert_eq!(
            select(&q, vec![exact, cover, live, speed, album]).as_deref(),
            Some("correct album")
        );
        let q = candidates("Artist, Guest", "Track (feat. Guest)", 0.0, "Original").remove(0);
        assert!(select(&q, vec![entry("Artist", "Track", 180., "uncertain")]).is_none());
    }

    #[test]
    fn refuses_wrong_version_duration_artist_and_ambiguous_unknown_duration() {
        let q = candidates("Artist", "Track", 180.0, "").remove(0);
        assert!(select(
            &q,
            vec![
                entry("Artist", "Track (Live)", 180., "wrong"),
                entry("Other", "Track", 180., "wrong"),
                entry("Artist", "Track", 187., "wrong")
            ]
        )
        .is_none());
        assert_eq!(
            select(
                &q,
                vec![
                    entry("Artist", "Track", 181., "later"),
                    entry("Artist, Artist", "track", 180., "best")
                ]
            )
            .as_deref(),
            Some("best")
        );
        let q = candidates("Artist", "Track", 0.0, "").remove(0);
        assert!(select(
            &q,
            vec![
                entry("Artist", "Track", 180., "a"),
                entry("Artist", "Track", 190., "b")
            ]
        )
        .is_none());
    }
}
