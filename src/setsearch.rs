// Глубокие ссылки на реальные элементы вкладок. Индекс не запускает отрисовку, проба
// геометрии нужна один раз, только после выбора результата. Ключи действий не переводятся.
use crate::app::{App, State};
use crate::gfx::R;
use crate::ui::{Act, Ui};

#[derive(Clone, Copy)]
pub struct Entry {
    pub tab: &'static str,
    pub sub: &'static str,
    pub key: &'static str,
    ru: &'static str,
    en: &'static str,
}

macro_rules! entries {
    ($($tab:literal / $sub:literal { $($key:literal => $ru:literal ; $en:literal ,)* })*) => {
        pub const ENTRIES: &[Entry] = &[$($(Entry {
            tab: $tab, sub: $sub, key: $key, ru: $ru, en: $en
        },)*)*];
    };
}

entries! {
    "anim"/"" {
        "blur_shell" => "размытие под панелями" ; "blur behind shell panels",
    }
    "osd"/"" {
        "osd_offset" => "отступ OSD" ; "OSD offset",
    }
    "wallfx"/"general" {
        "snow_mode" => "что идёт на обоях" ; "wallpaper precipitation",
        "snow_fps" => "кадров в секунду эффекты обоев" ; "wallpaper effects FPS",
    }
    "system"/"" {
        "screen_time_enabled" => "учитывать экранное время" ; "track screen time",
        "screen_time_clear" => "очистить историю экранного времени" ; "clear screen time history",
        "lock_after" => "заблокировать через" ; "lock screen timeout",
        "screen_off_after" => "погасить экран через" ; "screen off timeout",
    }
    "media"/"" {
        "ovm" => "показывать плеер в обзоре" ; "show overview player",
        "ovm_art" => "обложка плеера в обзоре" ; "overview player album cover",
        "ovm_side" => "место плеера в обзоре" ; "overview player position",
        "ovm_width" => "ширина плеера в обзоре" ; "overview player width",
        "ovm_gap" => "отступ плеера в обзоре" ; "overview player gap",
    }
    "place"/"" {
        "night" => "ночной свет" ; "night light",
    }
    "svc"/"" {
        "lang" => "язык интерфейса" ; "interface language",
        "agent_notif" => "сервер уведомлений" ; "notification daemon",
        "agent_tray" => "системный трей" ; "system tray service",
    }
}

impl Entry {
    pub fn label(self) -> &'static str {
        crate::i18n::select(self.ru, self.en)
    }

    fn built(self) -> bool {
        crate::settings::tab_on(self.tab)
    }

    fn available(self, st: &State) -> bool {
        if !self.built() {
            return false;
        }
        match self.key {
            "screen_time_enabled" => st.screen_time.available || st.screen_time.enabled(),
            "screen_time_clear" => st.screen_time.has_history(),
            _ => true,
        }
    }

    pub fn on_page(self, st: &State) -> bool {
        self.tab == st.stab && (self.tab != "wallfx" || st.fx_tab == self.sub)
    }

    fn matches(self, act: &Act) -> bool {
        match act {
            Act::SSlider(k, ..)
            | Act::SBool(k)
            | Act::SNum(k, _)
            | Act::SPick(k, _)
            | Act::Drop(k)
            | Act::SCycle(k) => *k == self.key,
            _ => false,
        }
    }

    /// Координаты настоящей зоны: объединяем плитки одного выбора, расширяем шкалу до подписи.
    pub fn rect(self, zones: &[crate::ui::Zone]) -> Option<R> {
        zones
            .iter()
            .filter(|z| self.matches(&z.act))
            .map(|z| {
                let r = z.r;
                if matches!(z.act, Act::SSlider(..)) {
                    R::new(r.x, r.y - 18, r.w, r.h + 18)
                } else {
                    r
                }
            })
            .reduce(|a, b| {
                let x = a.x.min(b.x);
                let y = a.y.min(b.y);
                R::new(
                    x,
                    y,
                    a.right().max(b.right()) - x,
                    a.bottom().max(b.bottom()) - y,
                )
            })
    }
}

fn norm(s: &str) -> String {
    s.to_lowercase().replace('ё', "е")
}

fn rank(q: &str, labels: [&str; 2]) -> Option<u8> {
    if labels.contains(&q) {
        return Some(0);
    }
    if labels.iter().any(|s| s.contains(q)) {
        return Some(1);
    }
    // «док прозрачность», «ночной свет» — порядок не важен.
    labels
        .iter()
        .any(|s| q.split_whitespace().all(|word| s.contains(word)))
        .then_some(2)
}

pub fn hits(st: &State, q: &str) -> Vec<usize> {
    // у нового окна поиск по вкладкам, без отдельных строк
    if st.set_new {
        return vec![];
    }
    let q = norm(q.trim());
    if q.is_empty() {
        return vec![];
    }
    static TEXT: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
    let text = TEXT.get_or_init(|| ENTRIES.iter().map(|e| (norm(e.ru), norm(e.en))).collect());
    let mut list: Vec<(u8, usize)> = ENTRIES
        .iter()
        .enumerate()
        .filter(|(_, t)| t.available(st))
        .filter_map(|(i, _)| rank(&q, [&text[i].0, &text[i].1]).map(|k| (k, i)))
        .collect();
    list.sort_unstable();
    list.into_iter().map(|(_, i)| i).collect()
}

#[derive(Clone, Copy)]
pub struct Focus {
    pub id: usize,
    pub at: std::time::Instant,
}

pub const GLOW: std::time::Duration = std::time::Duration::from_secs(2);

impl Focus {
    pub fn entry(self, st: &State) -> Option<Entry> {
        ENTRIES
            .get(self.id)
            .copied()
            .filter(|e| e.on_page(st) && e.available(st))
    }
}

fn glow_strength(elapsed: std::time::Duration, animated: bool) -> f32 {
    if !animated {
        return 0.62;
    }
    let t = (elapsed.as_secs_f32() / GLOW.as_secs_f32()).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// Заливка всей строки и растушёвка к краям. Полосы не накладываются друг на друга:
/// и фон заметен сразу, и символы с делениями остаются читаемыми.
fn paint_glow(cv: &mut crate::gfx::Canvas, r: R, tint: crate::gfx::C, a: f32) {
    for (d, factor) in [
        (-4, 0.08),
        (-3, 0.14),
        (-2, 0.25),
        (-1, 0.40),
        (0, 0.57),
        (1, 0.72),
        (2, 0.86),
        (3, 0.95),
    ] {
        cv.outline(r.inset(d), tint.alpha(a * factor), 1);
    }
    cv.fill(r.inset(4), tint.alpha(a));
}

pub fn glow(ui: &mut Ui, st: &State, focus: Focus, r: R, body: R) {
    let a = glow_strength(focus.at.elapsed(), st.animations());
    let clip = R::new(body.x - 4, body.y - 4, body.w + 8, body.h + 8);
    if a <= 0.0 || r.w < 9 || r.inter(&clip).h < 13 {
        return;
    }
    let t = ui.t;
    let tint = if t.light {
        t.red
    } else {
        t.ember.lerp(t.text_hi, 0.18)
    };
    ui.cv.push_clip(clip);
    paint_glow(&mut ui.cv, r, tint, a * if t.light { 0.17 } else { 0.23 });
    ui.cv.pop_clip();
    ui.anim |= st.animations();
}

impl App {
    pub fn search_go(&mut self, id: usize) {
        let Some(e) = ENTRIES.get(id).copied().filter(|e| e.available(&self.st)) else {
            return;
        };
        if e.tab == "wallfx" {
            self.st.fx_tab = e.sub;
            self.fxprev_changed();
        }
        self.settings_click(&Act::STab(e.tab));
        self.drop_close();
        self.st.sscroll = (0, e.tab);
        self.st.flash = None;
        self.st.flash_seek.set(false);
        self.st.flash_off.set(None);
        self.st.search_focus = Some(Focus {
            id,
            at: std::time::Instant::now(),
        });
        self.st.search_seek.set(true);
        self.dirty_panels();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Settings;

    #[test]
    fn search_glow_tints_the_row_and_feathers_past_its_edge() {
        use crate::gfx::{Canvas, C};
        let bg = C::hex(0x171010);
        let mut pixels = vec![bg.0; 48 * 40];
        let r = R::new(8, 8, 30, 22);
        let mut cv = Canvas::new(&mut pixels, 48, 40);
        cv.fill(R::new(20, 13, 1, 1), C::hex(0xfafafa));
        paint_glow(&mut cv, r, C::hex(0xe04460), 0.23);
        let at = |x: usize, y: usize| C(cv.buf[y * 48 + x]).rgbf().0;
        assert!(at(20, 20) > at(20, 6), "центр ярче края");
        assert!(at(20, 6) > at(20, 2), "у края есть мягкое сияние");
        assert!(at(20, 13) > 0.90, "надпись остаётся светлой");
        assert_eq!(C(cv.buf[20]).0, bg.0, "вне растушёвки фон не меняется");
    }

    #[test]
    fn search_glow_has_a_gentle_two_second_fade_without_flashing() {
        use std::time::Duration;
        assert_eq!(glow_strength(Duration::ZERO, true), 1.0);
        let first = glow_strength(Duration::from_millis(250), true);
        let mid = glow_strength(Duration::from_secs(1), true);
        assert!(first > 0.9 && first > mid);
        assert_eq!(glow_strength(GLOW, true), 0.0);
        assert_eq!(
            glow_strength(Duration::ZERO, false),
            glow_strength(GLOW, false)
        );
    }

    #[test]
    fn exact_and_reordered_results_are_found_in_both_languages() {
        let e = &ENTRIES[0];
        assert_eq!(rank("размытие под панелями", [e.ru, e.en]), Some(0));
        assert_eq!(rank("blur behind shell panels", [e.ru, e.en]), Some(0));
        assert_eq!(rank("panels blur", [e.ru, e.en]), Some(2));
        assert_eq!(rank("dock radius", [e.ru, e.en]), None);
    }

    #[test]
    fn each_search_target_points_to_a_real_zone_on_its_tab() {
        let mut st = State::new(Settings::default(), crate::wm::Wm::default());
        // Обе зоны экранного времени условны: поддерживаемый вход и сохранённая история.
        let history_dir = tempfile::tempdir().unwrap();
        let history = history_dir.path().join("screen-time.json");
        std::fs::write(&history, "{}").unwrap();
        st.screen_time = crate::screen_time::ScreenTime::load(history);
        st.screen_time.available = true;
        let mut fonts = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("");
        let mut buf = vec![0; 800 * 600];
        let mut groups = std::collections::BTreeSet::new();
        for e in ENTRIES {
            groups.insert((e.tab, e.sub));
        }
        let mut missing = vec![];
        let mut verified = std::collections::BTreeSet::new();
        for alternate in [false, true] {
            st.set.ovm = alternate;
            for &(tab, sub) in &groups {
                let Some(t) = crate::settings::find(tab) else {
                    continue;
                };
                st.stab = tab;
                if tab == "wallfx" {
                    st.fx_tab = sub;
                }
                let mut ui = Ui {
                    cv: crate::gfx::Canvas::new(&mut buf, 800, 600),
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
                ui.cv.probe = true;
                ui.cv.push_clip(R::new(0, 0, 0, 0));
                (t.draw)(&mut ui, &st, R::new(205, 48, 567, 536));
                for e in ENTRIES
                    .iter()
                    .copied()
                    .filter(|e| e.tab == tab && e.sub == sub && e.available(&st))
                {
                    if e.rect(&ui.zones).is_none() {
                        missing.push((tab, sub, e.key));
                    } else {
                        verified.insert((tab, sub, e.key));
                    }
                }
            }
        }
        let expected = ENTRIES.iter().filter(|e| e.built()).count();
        assert_eq!(
            verified.len(),
            expected,
            "все доступные по сборке настройки покрыты"
        );
        assert!(missing.is_empty(), "без зоны: {missing:?}");
    }

    #[test]
    fn all_ids_are_unique_on_their_page() {
        let mut seen = std::collections::BTreeSet::new();
        for e in ENTRIES {
            assert!(seen.insert((e.tab, e.sub, e.key)), "{}", e.key);
        }
    }
}
