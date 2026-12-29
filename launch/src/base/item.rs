//! What providers hand to the launcher: result rows and what Enter does with them.

use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    None,
    /// Freedesktop icon name, looked up in the icon theme.
    Name(String),
    /// Absolute path to a png/svg.
    Path(PathBuf),
    /// A symbol drawn on a tile (calculator "=", a currency sign).
    Glyph(String),
    /// A picture drawn by the launcher itself: "run" (an arrow).
    Builtin(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spawn {
    pub argv: Vec<String>,
    pub cwd: Option<PathBuf>,
    /// Run inside the configured terminal emulator.
    pub terminal: bool,
    /// Needs a second Enter (reboot, power off).
    pub confirm: bool,
}

impl Spawn {
    pub fn new(argv: Vec<String>) -> Self {
        Self {
            argv,
            cwd: None,
            terminal: false,
            confirm: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Spawn(Spawn),
    /// Put the text on the clipboard.
    Copy(String),
    /// Open a URL in the default browser.
    Open(String),
    None,
}

#[derive(Clone, Debug)]
pub struct Item {
    /// Stable across reloads, for history: `<provider>:<id>`.
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub icon: Icon,
    /// Matched more weakly than the title: generic name, keywords, executable.
    pub keywords: String,
    pub action: Action,
    /// Items with the same key collapse into the one from the earliest provider: the
    /// `zen-browser` command hides behind the Zen Browser app.
    pub dedup: Option<String>,
    /// What Alt+Enter does (open a translation on the service's site).
    pub secondary: Option<Action>,
    /// A part of the subtitle shown in italics ("Выполнить в fish").
    pub emphasis: Option<String>,
    /// Waiting for data from the network (rates, a translation): the trailing "…"
    /// breathes, and the real row fades in when it arrives.
    pub busy: bool,
    /// The title wraps onto more lines instead of being cut (a long translation); the row
    /// grows to fit it.
    pub wrap: bool,
}

impl Item {
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        icon: Icon,
        action: Action,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: subtitle.into(),
            icon,
            keywords: String::new(),
            action,
            dedup: None,
            secondary: None,
            emphasis: None,
            busy: false,
            wrap: false,
        }
    }
}

/// Called by a provider when data it fetched in the background arrived (exchange rates,
/// a translation), so the launcher asks it again.
pub type Waker = std::sync::Arc<dyn Fn() + Send + Sync>;

/// A source of results. Each lives in its own crate and is registered in the binary.
pub trait Provider: Send {
    fn id(&self) -> &'static str;

    /// Hands over the waker; providers with background work keep it.
    fn set_waker(&mut self, _waker: Waker) {}

    /// Items for the shared fuzzy list (apps, binaries, power actions).
    fn items(&mut self) -> Vec<Item> {
        Vec::new()
    }

    /// Whether `items` would now return something else (files changed on disk).
    fn changed(&mut self) -> bool {
        false
    }

    /// Instant answers to the whole query (calculator, converter), shown above the list.
    fn answer(&mut self, _query: &str) -> Vec<Item> {
        Vec::new()
    }

    /// Rows shown above the fallback for a query nothing matched: it may be plain text.
    fn prose(&mut self, _query: &str) -> Vec<Item> {
        Vec::new()
    }

    /// Rows for a query nothing else matched ("run as a command"); also what Shift+Enter
    /// activates whatever the list shows.
    fn fallback(&mut self, _query: &str) -> Vec<Item> {
        Vec::new()
    }

    /// Ranking weight in percent of the match score: below 100 sinks this provider's
    /// items under equally good matches from others.
    fn weight(&self) -> u32 {
        100
    }
}
