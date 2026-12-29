// Эмодзи-пикер (`hikari launcher --emoji`): сетка эмодзи с поиском, как rofimoji.
// Окно открывается под курсором: курсор — в левом верхнем углу окна, у края экрана — в другом
// углу (окно отражается влево и/или вверх). Выбор печатает эмодзи в поле, где стоял фокус
// (wtype, виртуальная клавиатура), а без wtype или при его ошибке — кладёт в буфер обмена.
//   ←/→/↑/↓ — выбор, PgUp/PgDn — страница, Enter или щелчок — вставить,
//   Shift+Enter или правый щелчок — только скопировать, Esc — закрыть,
//   Ctrl+Tab / Ctrl+Shift+Tab — следующая / прошлая категория.
// Под поиском — строка недавних (между двумя полосками), под ней — ряд категорий.
// Позиция курсора: слой-ловец на весь экран получает от компоновщика вход указателя с его
// координатами; само окно создаётся после этого (или через 150 мс — тогда по центру).
// Набор — Unicode Emoji 16.0 (assets/emoji.tsv) без составных последовательностей: шрифтовый
// движок шелла не собирает лигатуры, флаги и семьи через ZWJ вышли бы кусками.
// i18n: inline pairs

use crate::app::{App, Modal, SKind, State};
use crate::font::{self, PX};
use crate::gfx::{BoxStyle, R};
use crate::ui::{Act, Cur, Ui};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::sync::OnceLock;
use std::time::Duration;
use hikari_launch::editor::LineEditor;

const DATA: &str = include_str!("../assets/emoji.tsv");
/// столбцов и видимых рядов сетки
pub const COLS: usize = 9;
const ROWS: usize = 6;
/// клетка сетки
const CELL: i32 = 40;
/// поле поиска
const HEAD: i32 = 44;
/// строка с именем выбранного внизу
const FOOT: i32 = 24;
/// сколько недавних помнить и показывать в строке под поиском
const RECENT: usize = COLS;
/// строка недавних: клетки и полоски по 1 px сверху и снизу
const RECENT_H: i32 = CELL + 2;
/// ряд категорий
const CATS_H: i32 = 30;
/// категории: значок (эмодзи или пиксельный) и группа Unicode из emoji.tsv; первая — «все»
pub const CATS: [(&str, &str); 10] = [
    ("grid", ""),
    ("😀", "Smileys & Emotion"),
    ("👋", "People & Body"),
    ("🐻", "Animals & Nature"),
    ("🍔", "Food & Drink"),
    ("🚗", "Travel & Places"),
    ("⚽", "Activities"),
    ("💡", "Objects"),
    ("🔣", "Symbols"),
    ("🏁", "Flags"),
];
/// верх сетки
const GRID_Y: i32 = HEAD + RECENT_H + CATS_H + 4;
/// запас сверху под всплытие окна при открытии (render.rs: рамка опускается на него)
const RISE: i32 = 12;

pub struct Emo {
    pub ch: &'static str,
    group: &'static str,
    name: &'static str,
    /// имя по-русски (CLDR), может быть пустым
    ru: &'static str,
    /// ключевые слова CLDR на английском и русском, через ;
    keys: &'static str,
}

fn all() -> &'static [Emo] {
    static ALL: OnceLock<Vec<Emo>> = OnceLock::new();
    ALL.get_or_init(|| {
        DATA.lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| {
                let mut p = l.split('\t');
                Some(Emo {
                    ch: p.next()?,
                    group: p.next()?,
                    name: p.next()?,
                    ru: p.next().unwrap_or(""),
                    keys: p.next().unwrap_or(""),
                })
            })
            .collect()
    })
}

#[derive(Default)]
pub struct Picker {
    pub field: LineEditor,
    /// индексы в all() по запросу
    pub hits: Vec<usize>,
    pub sel: usize,
    /// выбор стоит в строке недавних (номер в ней), а не в сетке
    pub rsel: Option<usize>,
    /// недавние, свежие первыми
    pub recent: Vec<&'static str>,
    /// номер в CATS; 0 — все
    pub cat: usize,
    /// первый видимый ряд
    pub scroll: usize,
    /// ждём координат курсора от ловца, окна ещё нет
    pub waiting: bool,
    /// окно уходит: ввод не принимается
    pub leaving: bool,
}

/// размер окна (с тенью)
pub fn size() -> (i32, i32) {
    (
        COLS as i32 * CELL + 16 + 6,
        GRID_Y + ROWS as i32 * CELL + 6 + FOOT + 6,
    )
}

/// где поставить окно: курсор в левом верхнем углу; не влезает вправо или вниз — окно по
/// другую сторону курсора; на совсем маленьком экране — прижать к краю
pub fn place(cursor: (i32, i32), win: (i32, i32), screen: (i32, i32)) -> (i32, i32) {
    let axis = |c: i32, w: i32, s: i32| {
        let p = if c + w <= s { c } else { c - w };
        p.clamp(0, (s - w).max(0))
    };
    (
        axis(cursor.0, win.0, screen.0),
        axis(cursor.1, win.1, screen.1),
    )
}

/// русская раскладка, набранная вместо английской: «ыьшду» → «smile»
fn latin(q: &str) -> String {
    const RU: &str = "йцукенгшщзхъфывапролджэячсмитьбю";
    const EN: &str = "qwertyuiop[]asdfghjkl;'zxcvbnm,.";
    q.chars()
        .map(|c| match RU.chars().position(|r| r == c) {
            Some(i) => EN.chars().nth(i).unwrap_or(c),
            None => c,
        })
        .collect()
}

/// насколько эмодзи подходит под слова запроса (меньше — лучше), None — не подходит.
/// Каждое слово ищется где угодно: в начале, середине или конце имени, русского имени,
/// ключевых слов и группы
fn rank(e: &Emo, q: &str, words: &[&str]) -> Option<u8> {
    let name = e.name.to_lowercase();
    let ru = e.ru;
    let keys = e.keys;
    let group = e.group.to_lowercase();
    let word_start = |hay: &str, w: &str| {
        hay.split(|c: char| !c.is_alphanumeric())
            .any(|x| x.starts_with(w))
    };
    let named = |w: &str| name.contains(w) || ru.contains(w);
    let keyed = |w: &str| named(w) || keys.contains(w);
    if !words.iter().all(|w| keyed(w) || group.contains(w)) {
        return None;
    }
    Some(
        if name == q || ru == q || keys.split(';').any(|k| k == q) {
            // имя или ключевое слово целиком: «cat», «кот», «love»
            0
        } else if name.starts_with(q) || ru.starts_with(q) {
            1
        } else if words
            .iter()
            .all(|w| word_start(&name, w) || word_start(ru, w))
        {
            2
        } else if words.iter().all(|w| named(w)) {
            3
        } else if words.iter().all(|w| keys.split(';').any(|k| word_start(k, w))) {
            4
        } else if words.iter().all(|w| keyed(w)) {
            5
        } else {
            // совпала только группа («smileys»)
            6
        },
    )
}

/// поиск по имени, русскому имени и ключевым словам в категории `cat` (номер в CATS, 0 — все);
/// набранное не в той раскладке тоже находится. Пусто — вся категория по порядку
/// (недавние — в своей строке над сеткой)
pub fn search(q: &str, cat: usize) -> Vec<usize> {
    let all = all();
    let group = CATS.get(cat).map_or("", |c| c.1);
    let inside = |e: &Emo| group.is_empty() || e.group == group;
    let q = q.trim().to_lowercase();
    if q.is_empty() {
        return (0..all.len()).filter(|&i| inside(&all[i])).collect();
    }
    // как набрано и как было бы в английской раскладке («ыьшду» → «smile»)
    let alt = latin(&q);
    let words: Vec<&str> = q.split_whitespace().collect();
    let alt_words: Vec<&str> = alt.split_whitespace().collect();
    let mut scored: Vec<(u8, usize)> = all
        .iter()
        .enumerate()
        .filter(|(_, e)| inside(e))
        .filter_map(|(i, e)| {
            let a = rank(e, &q, &words);
            let b = (alt != q)
                .then(|| rank(e, &alt, &alt_words))
                .flatten()
                // своя раскладка важнее угаданной
                .map(|r| r + 1);
            a.into_iter().chain(b).min().map(|r| (r, i))
        })
        .collect();
    scored.sort();
    scored.into_iter().map(|(_, i)| i).collect()
}

fn recent_path() -> std::path::PathBuf {
    hikari_px::paths::state_dir().join("emoji-recent")
}

fn recent() -> Vec<String> {
    std::fs::read_to_string(recent_path())
        .map(|t| t.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

/// недавние, которые есть в наборе
fn recent_known() -> Vec<&'static str> {
    recent()
        .iter()
        .filter_map(|r| all().iter().find(|e| e.ch == r).map(|e| e.ch))
        .take(RECENT)
        .collect()
}

fn find(ch: &str) -> Option<&'static Emo> {
    all().iter().find(|e| e.ch == ch)
}

fn remember(ch: &str) {
    let mut r = recent();
    r.retain(|x| x != ch);
    r.insert(0, ch.to_string());
    r.truncate(RECENT);
    let _ = crate::config::write_atomic(&recent_path(), &(r.join("\n") + "\n"));
}

// ── рисование ───────────────────────────────────────────────────────────────

pub fn draw(ui: &mut Ui, st: &State, w: i32, _h: i32) -> R {
    let t = ui.t;
    let p = &st.emoji;
    let fw = w - 6;
    let fr = R::new(0, 0, fw, size().1 - 6);
    ui.frame(fr, false);

    // поле поиска
    ui.cv.icon(
        "search",
        12,
        (HEAD - 21) / 2,
        3,
        if p.field.text().is_empty() {
            t.text_faint
        } else {
            t.red
        },
    );
    let tx = 44;
    let inner = R::new(tx, 0, fw - tx - 12, HEAD);
    let lh = ui.f.line(PX);
    let ty = (HEAD - lh) / 2;
    ui.cv.push_clip(inner);
    let text = p.field.text();
    let bw = ui.f.width(PX, &text[..p.field.cursor()]);
    let shift = (bw - (inner.w - 8)).max(0);
    if text.is_empty() {
        ui.cv.text_in(
            ui.f,
            PX,
            R::new(tx + 6, 0, inner.w - 6, HEAD),
            &crate::tf!("эмодзи: smile, heart, cat…", "emoji: smile, heart, cat…"),
            t.text_faint,
        );
    } else {
        ui.cv.text(ui.f, PX, tx - shift, ty, text, t.text);
    }
    if ui.blink && !p.leaving {
        ui.cv.fill(R::new(tx - shift + bw, ty, 2, lh), t.ember);
    }
    ui.cv.pop_clip();

    // недавние: одна строка между двумя тонкими полосками, без подписи
    let ry = HEAD;
    ui.cv.fill(R::new(8, ry, fw - 16, 1), t.border);
    ui.cv.fill(R::new(8, ry + RECENT_H - 1, fw - 16, 1), t.border);
    for (k, ch) in p.recent.iter().enumerate() {
        let c = R::new(8 + k as i32 * CELL, ry + 1, CELL, CELL);
        if p.rsel == Some(k) {
            ui.cv.pxbox(
                R::new(c.x + 1, c.y + 1, c.w - 2, c.h - 2),
                &BoxStyle::new(t.surface_hi, t.red),
            );
        }
        ui.cv.text_center(ui.f, font::PX24, c, ch, t.text);
        ui.zone(c, Act::EmojiRecent(k), Cur::Pointer);
    }

    // категории
    let cy = ry + RECENT_H + 2;
    let cw = (COLS as i32 * CELL) / CATS.len() as i32;
    let cx0 = 8 + (COLS as i32 * CELL - cw * CATS.len() as i32) / 2;
    for (k, (icon, _)) in CATS.iter().enumerate() {
        let c = R::new(cx0 + k as i32 * cw, cy, cw, CATS_H);
        let on = k == p.cat;
        if on {
            ui.cv.pxbox(
                R::new(c.x + 2, c.y + 1, c.w - 4, c.h - 2),
                &BoxStyle::new(t.surface_hi, t.red),
            );
        }
        if k == 0 {
            ui.cv.icon(
                icon,
                c.x + (c.w - 14) / 2,
                c.y + (c.h - 14) / 2,
                2,
                if on { t.red } else { t.text_dim },
            );
        } else {
            ui.cv.text_center(ui.f, PX, c, icon, t.text);
        }
        ui.zone(c, Act::EmojiCat(k), Cur::Pointer);
    }

    // сетка
    let all = all();
    let gr = R::new(8, GRID_Y, COLS as i32 * CELL, ROWS as i32 * CELL);
    ui.zone(gr, Act::EmojiGrid, Cur::Default);
    let what = crate::bars::tag(&format!("{}/{}", p.cat, p.hits.len()));
    let (row, dy, at) = crate::bars::glide_rows(ui, st, crate::bars::Bar::Emoji, what, p.scroll, CELL);
    let first = row * COLS;
    ui.cv.push_clip(gr);
    for (k, &i) in p.hits.iter().skip(first).take((ROWS + 1) * COLS).enumerate() {
        let n = first + k;
        let c = R::new(
            gr.x + (k % COLS) as i32 * CELL,
            gr.y + (k / COLS) as i32 * CELL - dy,
            CELL,
            CELL,
        );
        if n == p.sel && p.rsel.is_none() {
            ui.cv.pxbox(
                R::new(c.x + 1, c.y + 1, c.w - 2, c.h - 2),
                &BoxStyle::new(t.surface_hi, t.red),
            );
        }
        ui.cv.text_center(ui.f, font::PX24, c, all[i].ch, t.text);
        ui.zone(c.inter(&gr), Act::EmojiCell(n), Cur::Pointer);
    }
    ui.cv.pop_clip();
    if p.hits.is_empty() {
        ui.cv.text_center(
            ui.f,
            PX,
            gr,
            &crate::tf!("ничего не нашлось", "nothing found"),
            t.text_faint,
        );
    }
    // полоса прокрутки
    let rows = p.hits.len().div_ceil(COLS) as i32;
    crate::bars::bar(ui, st, crate::bars::Bar::Emoji, R::new(fw - 7, gr.y, 3, gr.h), (ROWS as i32, rows), at, t.text_faint);
    // имя выбранного
    let cur = match p.rsel {
        Some(k) => p.recent.get(k).and_then(|ch| find(ch)),
        None => p.hits.get(p.sel).map(|&i| &all[i]),
    };
    if let Some(e) = cur {
        let fy = gr.bottom() + 6;
        ui.cv.fill(R::new(8, fy - 1, fw - 16, 1), t.border);
        let full = if e.ru.is_empty() {
            e.name.to_string()
        } else {
            format!("{} · {}", e.name, e.ru)
        };
        let name = ui.f.elide(PX, &full, fw - 24);
        ui.cv
            .text_in(ui.f, PX, R::new(12, fy, fw - 24, FOOT), &name, t.text_dim);
    }
    fr
}

// ── поведение ───────────────────────────────────────────────────────────────

impl App {
    /// `hikari launcher --emoji`: открыть под курсором; открыт — закрыть
    pub fn emoji_toggle(&mut self) {
        if !crate::features::LAUNCHER || self.st.locked {
            return;
        }
        if self.st.modal == Some(Modal::Emoji) {
            self.close_modal();
            return;
        }
        self.close_all();
        let p = &mut self.st.emoji;
        *p = Picker::default();
        p.recent = recent_known();
        p.hits = search("", 0);
        p.waiting = true;
        self.st.modal = Some(Modal::Emoji);
        let out = self.focus_out();
        // ловец: щелчок мимо закрывает, а его вход указателя даёт место курсора
        self.mk_catcher_on(&out, Layer::Overlay);
        let _ = self.handle.insert_source(
            calloop::timer::Timer::from_duration(Duration::from_millis(150)),
            |_, _, app: &mut App| {
                app.emoji_open_at(None);
                calloop::timer::TimeoutAction::Drop
            },
        );
    }

    /// вход или движение указателя над ловцом (координаты экрана): первое — ставит окно
    pub fn emoji_pointer(&mut self, sid: u32, x: f64, y: f64) {
        if self.st.modal == Some(Modal::Emoji)
            && self.st.emoji.waiting
            && self.surf_kind(sid) == Some(SKind::Catcher)
        {
            self.emoji_open_at(Some((x.round() as i32, y.round() as i32)));
        }
    }

    fn emoji_open_at(&mut self, cursor: Option<(i32, i32)>) {
        if self.st.modal != Some(Modal::Emoji) || !self.st.emoji.waiting {
            return;
        }
        self.st.emoji.waiting = false;
        let out = self
            .find(&SKind::Catcher)
            .first()
            .and_then(|id| self.surfs.get(id))
            .map(|s| s.output.clone())
            .unwrap_or_else(|| self.focus_out());
        let scr = self.output_size(&out);
        let (w, h) = size();
        let (x, y) = match cursor {
            // угол рамки — на курсоре. Рамка рисуется на RISE ниже верха поверхности (запас
            // всплытия), так что поверхность ставим на RISE выше
            Some(c) => {
                let (x, y) = place(c, (w, h), scr);
                (x, (y - RISE).max(0))
            }
            None => (((scr.0 - w) / 2).max(0), ((scr.1 - h) / 2).max(0)),
        };
        let id = self.mk(
            SKind::Modal,
            &out,
            Layer::Overlay,
            "hikari-emoji",
            Anchor::TOP | Anchor::LEFT,
            // запас под всплытие при открытии, как у лаунчера
            (w, h + RISE),
            (y, 0, 0, x),
            -1,
            KeyboardInteractivity::Exclusive,
        );
        if let Some(s) = self.surfs.get_mut(&id) {
            s.margin = (x, y);
            s.applied = (x, y);
        }
    }

    pub fn emoji_closed(&mut self) {
        self.st.emoji = Picker::default();
    }

    fn emoji_refilter(&mut self) {
        let p = &mut self.st.emoji;
        p.hits = search(p.field.text(), p.cat);
        p.sel = 0;
        p.rsel = None;
        p.scroll = 0;
    }

    /// категория по номеру; щелчок или Ctrl+Tab. Запрос остаётся
    pub fn emoji_cat(&mut self, k: usize) {
        if k < CATS.len() && self.st.emoji.cat != k {
            self.st.emoji.cat = k;
            self.emoji_refilter();
            self.dirty(&SKind::Modal);
        }
    }

    fn emoji_cat_step(&mut self, d: isize) {
        let n = CATS.len() as isize;
        let k = (self.st.emoji.cat as isize + d).rem_euclid(n) as usize;
        self.emoji_cat(k);
    }

    pub fn emoji_recent_hover(&mut self, k: usize) {
        if self.st.emoji.rsel != Some(k) {
            self.st.emoji.rsel = Some(k);
            self.dirty(&SKind::Modal);
        }
    }

    /// щелчок по недавнему
    pub fn emoji_recent_pick(&mut self, k: usize, copy_only: bool) {
        if let Some(ch) = self.st.emoji.recent.get(k).copied() {
            self.emoji_put(ch, copy_only);
        }
    }

    /// ход клавиатурой внутри строки недавних; вниз — в сетку
    fn emoji_move_recent(&mut self, k: usize, d: isize) {
        let p = &mut self.st.emoji;
        let n = p.recent.len() as isize;
        if d >= COLS as isize {
            p.rsel = None;
            p.sel = k.min(p.hits.len().saturating_sub(1));
            p.scroll = 0;
        } else if d.abs() < COLS as isize && n > 0 {
            p.rsel = Some((k as isize + d).clamp(0, n - 1) as usize);
        }
    }

    fn emoji_move(&mut self, d: isize) {
        if let Some(k) = self.st.emoji.rsel {
            self.emoji_move_recent(k, d);
            return;
        }
        let p = &mut self.st.emoji;
        // вверх из первого ряда сетки — в строку недавних
        if d == -(COLS as isize) && p.sel < COLS && !p.recent.is_empty() {
            p.rsel = Some(p.sel.min(p.recent.len() - 1));
            return;
        }
        if p.hits.is_empty() {
            return;
        }
        let n = p.hits.len() as isize;
        p.sel = (p.sel as isize + d).clamp(0, n - 1) as usize;
        let row = p.sel / COLS;
        if row < p.scroll {
            p.scroll = row;
        } else if row >= p.scroll + ROWS {
            p.scroll = row + 1 - ROWS;
        }
    }

    pub fn emoji_scroll(&mut self, up: bool) {
        let p = &mut self.st.emoji;
        let max = p.hits.len().div_ceil(COLS).saturating_sub(ROWS);
        p.scroll = if up {
            p.scroll.saturating_sub(1)
        } else {
            (p.scroll + 1).min(max)
        };
        self.dirty(&SKind::Modal);
    }

    pub fn emoji_hover(&mut self, i: usize) {
        if self.st.emoji.sel != i || self.st.emoji.rsel.is_some() {
            self.st.emoji.sel = i;
            self.st.emoji.rsel = None;
            self.dirty(&SKind::Modal);
        }
    }

    /// выбрать: окно закрыть, фокус вернётся окну под ним — туда и напечатать; не вышло — в буфер
    pub fn emoji_pick(&mut self, i: usize, copy_only: bool) {
        let Some(&k) = self.st.emoji.hits.get(i) else {
            return;
        };
        self.emoji_put(all()[k].ch, copy_only);
    }

    fn emoji_put(&mut self, ch: &'static str, copy_only: bool) {
        remember(ch);
        self.st.emoji.leaving = true;
        self.close_modal();
        if copy_only || !crate::proc::which("wtype") {
            self.emoji_copied(ch);
            return;
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            // окно уходит с анимацией, клавиатура вернётся программе чуть погодя
            std::thread::sleep(Duration::from_millis(250));
            let ok = std::process::Command::new("wtype")
                .arg("--")
                .arg(ch)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if !ok {
                let _ = tx.send(crate::app::Msg::EmojiCopy(ch));
            }
        });
    }

    pub fn emoji_copied(&mut self, ch: &str) {
        crate::launcher::copy_later(self.tx.clone(),ch.into(),crate::launcher::CopyDone::Emoji(ch.into()));
    }

    pub fn emoji_key(&mut self, e: &KeyEvent) {
        if self.st.emoji.leaving {
            return;
        }
        let m = self.mods;
        if m.ctrl && matches!(e.keysym, Keysym::Tab | Keysym::ISO_Left_Tab) {
            let back = m.shift || e.keysym == Keysym::ISO_Left_Tab;
            self.emoji_cat_step(if back { -1 } else { 1 });
            return;
        }
        let step = match e.keysym {
            Keysym::Left => Some(-1),
            Keysym::Right => Some(1),
            Keysym::Up => Some(-(COLS as isize)),
            Keysym::Down => Some(COLS as isize),
            Keysym::Tab => Some(1),
            Keysym::ISO_Left_Tab => Some(-1),
            Keysym::Page_Up => Some(-((COLS * ROWS) as isize)),
            Keysym::Page_Down => Some((COLS * ROWS) as isize),
            _ => None,
        };
        // стрелки влево-вправо в непустом поле — по сетке, а не по тексту: так быстрее выбирать
        if let Some(d) = step {
            self.emoji_move(d);
            self.dirty(&SKind::Modal);
            return;
        }
        match e.keysym {
            Keysym::Escape => {
                self.close_modal();
                return;
            }
            Keysym::Return | Keysym::KP_Enter => {
                match self.st.emoji.rsel {
                    Some(k) => self.emoji_recent_pick(k, m.shift),
                    None => {
                        let i = self.st.emoji.sel;
                        self.emoji_pick(i, m.shift);
                    }
                }
                return;
            }
            _ => {}
        }
        let q = &mut self.st.emoji.field;
        match e.keysym {
            Keysym::BackSpace if m.ctrl => q.delete_word_back(),
            Keysym::BackSpace => q.backspace(),
            Keysym::Delete => q.delete(),
            Keysym::Home => q.home(false),
            Keysym::End => q.end(false),
            _ if m.ctrl => match crate::keys::latin_letter(e) {
                Some('A') => q.select_all(),
                Some('U') => q.delete_to_start(),
                Some('W') => q.delete_word_back(),
                Some('V') => {
                    if let Some(t) = hikari_px::ui::paste() {
                        q.insert(t.trim());
                    }
                }
                _ => return,
            },
            _ => match e.utf8.as_deref() {
                Some(t) if !t.is_empty() && !t.chars().any(char::is_control) => q.insert(t),
                _ => return,
            },
        }
        self.emoji_refilter();
        self.dirty(&SKind::Modal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_is_single_glyphs() {
        assert!(all().len() > 1300);
        assert!(all()
            .iter()
            .all(|e| e.ch.chars().filter(|&c| c != '\u{fe0f}').count() == 1));
    }

    #[test]
    fn finds_by_name_and_layout() {
        let first = |q: &str| search(q, 0).first().map(|&i| all()[i].ch);
        assert_eq!(first("red heart"), Some("❤️"));
        assert!(search("cat", 0).iter().any(|&i| all()[i].ch == "🐱"));
        // «ыьшду» на русской раскладке — это smile
        assert_eq!(search("ыьшду", 0), search("smile", 0));
        assert!(search("zzzqqq", 0).is_empty());
        // «smile» — лица с smiling в имени, а не вся группа Smileys по порядку
        let top = &all()[search("smile", 0)[0]];
        assert!(top.name.contains("smil") || top.keys.split(';').any(|k| k == "smile"));
        let has = |q: &str, ch: &str| search(q, 0).iter().any(|&i| all()[i].ch == ch);
        // по-русски и по ассоциациям
        assert!(has("кот", "🐱"));
        assert!(has("любовь", "❤️"));
        assert!(has("love", "❤️"));
        assert!(has("kitty", "🐱"));
        // с середины и с конца слова
        assert!(has("itte", "🐱"));
        assert!(has("ерд", "❤️"));
        assert!(has("eart", "❤️"));
    }

    #[test]
    fn categories_filter() {
        assert_eq!(search("", 0).len(), all().len());
        // у каждой категории есть эмодзи, и все они из её группы
        for (k, (_, g)) in CATS.iter().enumerate().skip(1) {
            let r = search("", k);
            assert!(!r.is_empty(), "{g}");
            assert!(r.iter().all(|&i| all()[i].group == *g));
        }
        // поиск внутри категории: кот среди животных есть, среди еды — нет
        let has = |q: &str, k: usize, ch: &str| search(q, k).iter().any(|&i| all()[i].ch == ch);
        assert!(has("cat", 3, "🐱"));
        assert!(!has("cat", 4, "🐱"));
    }

    #[test]
    fn placement_flips_at_edges() {
        let win = (380, 400);
        let scr = (1920, 1080);
        // посреди экрана: курсор — левый верхний угол
        assert_eq!(place((500, 300), win, scr), (500, 300));
        // у правого края — окно слева от курсора (курсор в правом верхнем)
        assert_eq!(place((1800, 300), win, scr), (1420, 300));
        // у нижнего — выше курсора (левый нижний)
        assert_eq!(place((500, 1000), win, scr), (500, 600));
        // в правом нижнем углу — правый нижний угол окна под курсором
        assert_eq!(place((1900, 1050), win, scr), (1520, 650));
        // экран меньше окна — к краю
        assert_eq!(place((10, 10), win, (300, 300)), (0, 0));
    }
}
