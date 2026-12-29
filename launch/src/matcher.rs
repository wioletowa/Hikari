//! Collects items from the providers and ranks them against the query with nucleo, the
//! fzf algorithm from Helix.

use crate::base::{Item, Provider, history::History};
use nucleo_matcher::{
    Config, Matcher, Utf32String,
    pattern::{CaseMatching, Normalization, Pattern},
};

/// A result row: the item and which chars of its title matched (char indices, sorted).
#[derive(Clone, Debug)]
pub struct Row {
    pub item: Item,
    pub highlight: Vec<u32>,
}

struct Entry {
    item: Item,
    title: Utf32String,
    keywords: Utf32String,
    /// Lowercased keywords for the substring test.
    keywords_lower: String,
    /// Shadowed by an item with the same dedup key from an earlier provider.
    hidden: bool,
}

pub struct Engine {
    providers: Vec<Box<dyn Provider>>,
    /// Per provider, so one that changed reloads alone.
    entries: Vec<Vec<Entry>>,
    matcher: Matcher,
    limit: usize,
    history: History,
}

impl Engine {
    pub fn new(providers: Vec<Box<dyn Provider>>, limit: usize) -> Self {
        let mut engine = Self {
            entries: providers.iter().map(|_| Vec::new()).collect(),
            providers,
            matcher: Matcher::new(Config::DEFAULT),
            limit,
            history: History::in_memory(),
        };
        for i in 0..engine.providers.len() {
            engine.load(i);
        }
        engine
    }

    fn load(&mut self, i: usize) {
        let items = self.providers[i].items();
        self.entries[i] = items
            .into_iter()
            .map(|item| Entry {
                title: item.title.as_str().into(),
                keywords: item.keywords.as_str().into(),
                keywords_lower: item.keywords.to_lowercase(),
                hidden: false,
                item,
            })
            .collect();
        self.dedup();
    }

    /// Hides items whose dedup key an earlier provider already has. Items of one provider
    /// never hide each other: Writer and Calc both run `libreoffice`.
    fn dedup(&mut self) {
        let mut owner: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for (p, entries) in self.entries.iter_mut().enumerate() {
            for e in entries.iter_mut() {
                e.hidden = match &e.item.dedup {
                    Some(k) => *owner.entry(k.clone()).or_insert(p) != p,
                    None => false,
                };
            }
        }
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    pub fn history_mut(&mut self) -> &mut History {
        &mut self.history
    }

    /// Пункт списка по ключу истории (`zen.desktop` или полный id).
    pub fn item(&self, key: &str) -> Option<&Item> {
        let app = format!("app:{key}");
        self.entries
            .iter()
            .flatten()
            .map(|e| &e.item)
            .find(|i| i.id == key || i.id == app)
    }

    pub fn set_history(&mut self, history: History) {
        self.history = history;
    }

    /// Remembers that `id` was chosen, if it is one of the list's items (results computed
    /// from the query, like a calculation, have nothing to remember).
    pub fn record(&mut self, id: &str) {
        if self.entries.iter().flatten().any(|e| e.item.id == id) {
            self.history.record(id);
        }
    }

    pub fn set_waker(&mut self, waker: crate::base::Waker) {
        for p in &mut self.providers {
            p.set_waker(waker.clone());
        }
    }

    /// Reloads providers whose sources changed, and launch counts edited on disk. Cheap;
    /// called on every show.
    /// true — какой-то провайдер перечитался (поставили или удалили программу).
    pub fn refresh(&mut self) -> bool {
        self.history.refresh();
        let mut any = false;
        for i in 0..self.providers.len() {
            if self.providers[i].changed() {
                self.load(i);
                any = true;
            }
        }
        any
    }

    /// Every distinct icon of the loaded items, to rasterize ahead of time.
    pub fn icons(&self) -> Vec<crate::base::Icon> {
        let mut out: Vec<crate::base::Icon> = Vec::new();
        for e in self.entries.iter().flatten() {
            if e.item.icon != crate::base::Icon::None && !out.contains(&e.item.icon) {
                out.push(e.item.icon.clone());
            }
        }
        out
    }

    pub fn len(&self) -> usize {
        self.entries.iter().map(Vec::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn query(&mut self, query: &str) -> Vec<Row> {
        if query.trim().is_empty() {
            return Vec::new();
        }
        let mut rows: Vec<Row> = Vec::new();
        for p in &mut self.providers {
            // "переведи 100 рублей в евро" is about money, not about languages
            let money = p.id() == "translate" && rows.iter().any(|r| r.item.id.starts_with("convert"));
            let query = if money { "" } else { query };
            rows.extend(p.answer(query).into_iter().map(|item| Row {
                item,
                highlight: Vec::new(),
            }));
        }

        let pattern = Pattern::parse(query, CaseMatching::Smart, Normalization::Smart);
        let weights: Vec<u32> = self.providers.iter().map(|p| p.weight()).collect();
        // Keywords only count when every query word appears in them as is: fuzzy matching
        // over a long keyword list finds almost anything ("ze" in "zip tar").
        let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let query_lower = query.trim().to_lowercase();
        // (tier, launches, weighted score, entry, highlight)
        let mut scored: Vec<(Tier, u32, u32, &Entry, Vec<u32>)> = Vec::new();
        let mut indices = Vec::new();
        let history = &self.history;
        for (p, entries) in self.entries.iter().enumerate() {
            for e in entries.iter().filter(|e| !e.hidden) {
                indices.clear();
                let launches = history.count(&e.item.id);
                if let Some(score) =
                    pattern.indices(e.title.slice(..), &mut self.matcher, &mut indices)
                {
                    indices.sort_unstable();
                    indices.dedup();
                    let tier = tier(&e.item.title.to_lowercase(), &query_lower, &terms);
                    scored.push((tier, launches, score * weights[p] / 100, e, indices.clone()));
                } else if terms.iter().all(|t| e.keywords_lower.contains(t.as_str()))
                    && let Some(score) = pattern.score(e.keywords.slice(..), &mut self.matcher)
                {
                    scored.push((
                        Tier::Keyword,
                        launches,
                        score * weights[p] / 100,
                        e,
                        Vec::new(),
                    ));
                }
            }
        }
        // Like fuzzel: the kind of match first, then how often it was launched, then the
        // match score, then shorter titles (closer to what was typed), then by name.
        scored.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| b.2.cmp(&a.2))
                .then_with(|| {
                    a.3.item
                        .title
                        .chars()
                        .count()
                        .cmp(&b.3.item.title.chars().count())
                })
                .then_with(|| a.3.item.title.cmp(&b.3.item.title))
        });
        let room = self.limit.saturating_sub(rows.len());
        rows.extend(
            scored
                .into_iter()
                .take(room)
                .map(|(_, _, _, e, highlight)| Row {
                    item: e.item.clone(),
                    highlight,
                }),
        );
        if rows.is_empty() {
            rows = self
                .providers
                .iter_mut()
                .flat_map(|p| p.prose(query))
                .map(|item| Row { item, highlight: Vec::new() })
                .collect();
            rows.extend(self.fallback(query));
        }
        rows
    }

    /// Every item for an empty query (Down in an empty field): most launched first, then by name.
    pub fn all(&self) -> Vec<Row> {
        let mut list: Vec<(u32, &Entry)> = self
            .entries
            .iter()
            .flatten()
            .filter(|e| !e.hidden)
            .map(|e| (self.history.count(&e.item.id), e))
            .collect();
        list.sort_by(|a, b| {
            b.0.cmp(&a.0).then_with(|| {
                a.1.item
                    .title
                    .to_lowercase()
                    .cmp(&b.1.item.title.to_lowercase())
            })
        });
        list.into_iter()
            .map(|(_, e)| Row {
                item: e.item.clone(),
                highlight: Vec::new(),
            })
            .collect()
    }

    /// The providers' rows for running the query as is (Shift+Enter, or nothing matched).
    pub fn fallback(&mut self, query: &str) -> Vec<Row> {
        if query.trim().is_empty() {
            return Vec::new();
        }
        self.providers
            .iter_mut()
            .flat_map(|p| p.fallback(query))
            .map(|item| Row {
                item,
                highlight: Vec::new(),
            })
            .collect()
    }
}

/// How a title matched, best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Tier {
    /// The title starts with the query: "ze" → Zen Browser.
    Prefix,
    /// Every query word starts a word of the title: "br" → Zen Browser.
    WordStart,
    /// The query appears as is inside the title: "ze" → Alize.
    Substring,
    /// Letters in order with gaps: "zb" → Zen Browser.
    Fuzzy,
    /// Only the keywords matched.
    Keyword,
}

fn tier(title: &str, query: &str, terms: &[String]) -> Tier {
    if title.starts_with(query) {
        return Tier::Prefix;
    }
    let words: Vec<&str> = title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if !terms.is_empty()
        && terms
            .iter()
            .all(|t| words.iter().any(|w| w.starts_with(t.as_str())))
    {
        return Tier::WordStart;
    }
    if title.contains(query) {
        return Tier::Substring;
    }
    Tier::Fuzzy
}

#[cfg(test)]
mod tests {
    use crate::base::{Action, Icon};

    use super::*;

    struct Fixed<T>(Vec<T>);

    /// Lower weight, a fallback row, and items that may duplicate `Fixed` ones.
    struct Low(Vec<&'static str>);

    impl Provider for Low {
        fn id(&self) -> &'static str {
            "low"
        }
        fn items(&mut self) -> Vec<Item> {
            Fixed(self.0.clone()).items()
        }
        fn weight(&self) -> u32 {
            50
        }
        fn fallback(&mut self, q: &str) -> Vec<Item> {
            vec![Item::new(
                "run",
                format!("run {q}"),
                "",
                Icon::None,
                Action::None,
            )]
        }
    }

    impl<T: AsRef<str> + Send + Sync + 'static> Provider for Fixed<T> {
        fn id(&self) -> &'static str {
            "fixed"
        }
        fn items(&mut self) -> Vec<Item> {
            self.0
                .iter()
                .map(|t| {
                    let t = t.as_ref();
                    let (title, kw) = t.split_once('|').unwrap_or((t, ""));
                    let mut item = Item::new(title, title, "", Icon::None, Action::None);
                    item.keywords = kw.into();
                    item.dedup = Some(title.to_lowercase());
                    item
                })
                .collect()
        }
    }

    fn titles(e: &mut Engine, q: &str) -> Vec<String> {
        e.query(q).into_iter().map(|r| r.item.title).collect()
    }

    #[test]
    fn ranks_prefix_and_word_starts() {
        let mut e = Engine::new(
            vec![Box::new(Fixed(vec![
                "Alize",
                "Zen Browser",
                "Size Viewer",
                "Zed",
            ]))],
            10,
        );
        let t = titles(&mut e, "ze");
        assert_eq!(&t[..2], ["Zed", "Zen Browser"]);
        assert!(t.contains(&"Alize".to_string()));
        assert_eq!(titles(&mut e, "zb"), ["Zen Browser"]);
    }

    #[test]
    fn keywords_rank_below_titles() {
        let mut e = Engine::new(
            vec![Box::new(Fixed(vec![
                "Firefox|web browser internet",
                "Webcam",
                "Archiver|zip tar",
            ]))],
            10,
        );
        assert_eq!(titles(&mut e, "web"), ["Webcam", "Firefox"]);
        assert_eq!(titles(&mut e, "brow"), ["Firefox"]);
        assert!(
            titles(&mut e, "ze").is_empty(),
            "keywords are not matched fuzzily"
        );
    }

    #[test]
    fn highlight_and_case() {
        let mut e = Engine::new(vec![Box::new(Fixed(vec!["Zen Browser", "Терминал"]))], 10);
        let r = e.query("zb");
        assert_eq!(r[0].highlight, [0, 4]);
        assert_eq!(titles(&mut e, "терм"), ["Терминал"]);
        assert!(
            titles(&mut e, "ZE").is_empty(),
            "upper case in the query is case-sensitive"
        );
        assert!(titles(&mut e, "  ").is_empty());
    }

    #[test]
    fn weight_dedup_fallback() {
        let mut e = Engine::new(
            vec![
                Box::new(Fixed(vec!["Zen", "Firefox", "zen"])),
                Box::new(Low(vec!["zen", "zed", "firefox-bin"])),
            ],
            10,
        );
        assert_eq!(
            titles(&mut e, "zen"),
            ["Zen", "zen"],
            "same key inside one provider stays"
        );
        assert_eq!(
            titles(&mut e, "ze"),
            ["Zen", "zen", "zed"],
            "Low's zen is hidden by Fixed's"
        );
        assert_eq!(
            titles(&mut e, "fire"),
            ["Firefox", "firefox-bin"],
            "weight 50 sinks the longer exact match"
        );
        assert_eq!(titles(&mut e, "qqq"), ["run qqq"]);
        assert_eq!(e.fallback("ze").len(), 1);
    }

    #[test]
    fn launches_order_within_the_kind_of_match() {
        let mut e = Engine::new(
            vec![Box::new(Fixed(vec!["Zed", "Zen Browser", "Alize", "Size"]))],
            10,
        );
        assert_eq!(
            titles(&mut e, "ze")[..2],
            ["Zed", "Zen Browser"],
            "prefixes before substrings"
        );
        e.record("Zen Browser");
        assert_eq!(
            titles(&mut e, "ze")[..2],
            ["Zen Browser", "Zed"],
            "launches decide among prefixes"
        );
        for _ in 0..50 {
            e.record("Alize");
        }
        assert_eq!(
            titles(&mut e, "ze")[..2],
            ["Zen Browser", "Zed"],
            "launches never lift a substring over a prefix"
        );
        assert_eq!(titles(&mut e, "zed")[0], "Zed");
        e.record("not-an-item");
        assert_eq!(e.history.count("not-an-item"), 0);
    }

    #[test]
    fn tiers() {
        let t = |title: &str, q: &str| {
            tier(
                title,
                q,
                &q.split_whitespace().map(String::from).collect::<Vec<_>>(),
            )
        };
        assert_eq!(t("zen browser", "ze"), Tier::Prefix);
        assert_eq!(t("zen browser", "br"), Tier::WordStart);
        assert_eq!(t("zen browser", "ze br"), Tier::WordStart);
        assert_eq!(t("alize", "ze"), Tier::Substring);
        assert_eq!(t("zen browser", "zb"), Tier::Fuzzy);
    }

    /// `cargo test --release -p dart-match -- --ignored bench --nocapture`
    #[test]
    #[ignore]
    fn bench() {
        let names: Vec<String> = (0..4000)
            .map(|i| format!("command-{i}-tool{}", i % 97))
            .collect();
        let mut e = Engine::new(vec![Box::new(Fixed(names))], 50);
        for q in ["c", "co", "tool5", "cmd 12", "zzz"] {
            let t = std::time::Instant::now();
            let n = (0..20).map(|_| e.query(q).len()).sum::<usize>() / 20;
            println!(
                "{q:>8}: {n} rows, {:?} per query over 4000 items",
                t.elapsed() / 20
            );
        }
    }

    #[test]
    fn limit() {
        let mut e = Engine::new(vec![Box::new(Fixed(vec!["a1", "a2", "a3"]))], 2);
        assert_eq!(e.query("a").len(), 2);
    }
}
