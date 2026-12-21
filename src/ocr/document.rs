// Смысловые блоки для перевода. Здесь остаётся геометрия: провайдер получит только текст блоков.
mod column_order;
mod vertical;
use super::{Word, PAD};
use crate::gfx::R;
mod script_geometry;

#[derive(Clone, Debug)]
pub struct WordBox {
    pub text: String,
    pub bounds: R,
}
#[derive(Clone, Debug, Default)]
pub struct Section {
    pub text: String,
    pub spans: Vec<R>,
    pub words: Vec<Vec<WordBox>>,
    reflow: bool,
}
impl Section {
    pub fn request_text(&self) -> std::borrow::Cow<'_, str> {
        if self.reflow {
            // Сервис иначе может перевести визуальные строки плаката отдельно, даже в одном запросе.
            self.text.replace('\n', " ").into()
        } else {
            self.text.as_str().into()
        }
    }
}
#[derive(Clone, Debug)]
struct Token {
    ordinal: usize,
    text: String,
    bbox: R,
    conf: f32,
}
struct Row {
    words: Vec<Token>,
    block: (u32, u32),
}
impl Row {
    fn bounds(&self) -> R {
        self.words
            .iter()
            .map(|w| w.bbox)
            .reduce(union)
            .unwrap_or_default()
    }

    fn header(&self, x: i32, tolerance: i32) -> bool {
        let start = self
            .words
            .iter()
            .position(|w| (w.bbox.x - x).abs() <= tolerance && letters(&w.text));
        let Some(start) = start else { return false };
        let tail = self.words.iter().rposition(|w| timestamp(&w.text));
        tail.is_some_and(|last| {
            last > start
                && self.words[last + 1..]
                    .iter()
                    .all(|w| w.conf < 48. || matches!(w.text.as_str(), "AM" | "PM" | "am" | "pm"))
        })
    }
}
fn union(a: R, b: R) -> R {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    R::new(
        x,
        y,
        a.right().max(b.right()) - x,
        a.bottom().max(b.bottom()) - y,
    )
}
fn letters(s: &str) -> bool {
    s.chars().any(char::is_alphabetic)
}
fn link(s: &str) -> bool {
    let s = s.trim_matches(|c: char| {
        matches!(
            c,
            '<' | '>' | '[' | ']' | '(' | ')' | ',' | '.' | '“' | '”' | '«' | '»'
        )
    });
    s.starts_with("https://")
        || s.starts_with("http://")
        || s.starts_with("www.")
        || s.contains("://")
        || s.split_once('@')
            .is_some_and(|(a, b)| !a.is_empty() && b.contains('.'))
}
fn timestamp(s: &str) -> bool {
    // В тёмной теме время часто сливается с бейджем: [BOT]16:35.
    let bytes = s.as_bytes();
    if bytes.len() > 24 || link(s) {
        return false;
    }
    bytes.windows(5).enumerate().any(|(i, p)| {
        (i == 0 || !bytes[i - 1].is_ascii_digit())
            && p[0].is_ascii_digit()
            && p[1].is_ascii_digit()
            && p[2] == b':'
            && p[3].is_ascii_digit()
            && p[4].is_ascii_digit()
            && (p[0] - b'0') * 10 + p[1] - b'0' < 24
            && p[3] < b'6'
    }) || bytes.windows(4).enumerate().any(|(i, p)| {
        p[0].is_ascii_digit()
            && (i == 0 || !bytes[i - 1].is_ascii_digit())
            && p[1] == b':'
            && p[2].is_ascii_digit()
            && p[2] < b'6'
            && p[3].is_ascii_digit()
    })
}
fn norm(s: &str) -> String {
    // Декоративный шрифт иногда мешает OCR имени. Сравнение только для границы цитаты.
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .map(|c| match c {
            'а' => 'a',
            'е' => 'e',
            'о' => 'o',
            'р' => 'p',
            'с' => 'c',
            'у' => 'y',
            'х' => 'x',
            'к' => 'k',
            'т' => 't',
            'м' => 'm',
            'в' => 'b',
            'н' => 'h',
            c => c,
        })
        .collect()
}
fn akin(a: &str, b: &str) -> bool {
    let (a, b) = (norm(a), norm(b));
    if a == b && !a.is_empty() {
        return true;
    }
    let (a, b): (Vec<_>, Vec<_>) = (a.chars().collect(), b.chars().collect());
    a.len() >= 4 && a.len() == b.len() && a.iter().zip(b).filter(|(x, y)| **x != *y).count() <= 1
}
fn median(mut v: Vec<i32>, default: i32) -> i32 {
    v.sort_unstable();
    v.get(v.len() / 2).copied().unwrap_or(default)
}
fn rows(raw: &[Vec<(Word, String)>], scale: i32, w: i32, h: i32) -> Vec<Row> {
    let rows: Vec<_> = raw
        .iter()
        .filter_map(|line| {
            let p = PAD as i32;
            let mut words: Vec<_> = line
                .iter()
                .enumerate().filter_map(|(ordinal, (t, s))| {
                    let x = (t.x - p).div_euclid(scale);
                    let y = (t.y - p).div_euclid(scale);
                    let x2 = (t.x + t.w - p + scale - 1).div_euclid(scale);
                    let y2 = (t.y + t.h - p + scale - 1).div_euclid(scale);
                    let bbox = R::new(x, y, x2 - x, y2 - y).inter(&R::new(0, 0, w, h));
                    (!bbox.empty()).then(|| Token {
                        ordinal,
                        text: s.into(),
                        bbox,
                        conf: t.conf,
                    })
                })
                .collect();
            script_geometry::repair(&mut words);
            words.sort_by_key(|w| w.bbox.x);
            (!words.is_empty()).then(|| Row {
                words,
                block: (line[0].0.line.0, line[0].0.line.1),
            })
        })
        .collect();

    vertical::restore(column_order::restore(rows))
}

/// Chat layout is positively identified only by repeated author+time rows aligned with
/// natural text immediately below. A lone clock, appointment or paragraph won't activate it.
pub(super) fn local_words(raw: &[Vec<(Word,String)>], scale: i32, w: i32, h: i32) -> Vec<Vec<WordBox>> {
    rows(raw, scale, w, h).into_iter().map(|mut r| { r.words.sort_by_key(|t| t.ordinal); r.words } ).map(|words| words.into_iter()
        .filter(|t| t.conf >= 65. && !t.text.trim().is_empty())
        .map(|t| WordBox { text: t.text, bounds: t.bbox }).take(512).collect::<Vec<_>>())
        .filter(|r| !r.is_empty()).take(2048).collect()
}
fn baseline(r: &Row) -> i32 {
    // Не привязываемся к высоте аватарки, ошибочно OCR-енной как слово.
    median(
        r.words
            .iter()
            .filter(|w| letters(&w.text) && w.conf >= 53.)
            .map(|w| w.bbox.bottom())
            .collect(),
        r.bounds().bottom(),
    )
}
fn chat(rows: &[&Row], height: i32) -> Option<(i32, Vec<bool>)> {
    let tolerance = (height / 3).clamp(3, 14);
    let mut pairs = Vec::new();
    for p in rows.windows(2) {
        let (a, b) = (p[0], p[1]);
        if !a.words.iter().any(|w| timestamp(&w.text)) {
            continue;
        }
        for lead in b.words.iter().filter(|w| letters(&w.text) && w.conf >= 48.) {
            let x = lead.bbox.x;
            let compact_time = a
                .words
                .iter()
                .rev()
                .find(|t| timestamp(&t.text))
                .is_some_and(|t| {
                    let word_height = median(
                        a.words
                            .iter()
                            .filter(|n| {
                                n.bbox.x >= x - tolerance
                                    && n.bbox.right() < t.bbox.x
                                    && letters(&n.text)
                                    && n.conf >= 48.
                            })
                            .map(|w| w.bbox.h)
                            .collect(),
                        height,
                    );
                    t.bbox.h * 10 <= word_height * 9
                        || a.words
                            .iter()
                            .any(|g| g.bbox.right() < x - height && g.bbox.h >= height)
                });
            if compact_time
                && a.header(x, tolerance)
                && a.words
                    .iter()
                    .filter(|w| w.bbox.x >= x - tolerance && w.bbox.x < x + tolerance)
                    .any(|w| {
                        let dy = lead.bbox.y - w.bbox.y;
                        (height / 2..=height * 3).contains(&dy)
                    })
            {
                pairs.push(x);
                break;
            }
        }
    }
    let (_, x) = pairs
        .iter()
        .map(|&x| {
            (
                pairs
                    .iter()
                    .filter(|&&other| (other - x).abs() <= tolerance)
                    .count(),
                x,
            )
        })
        .max()?;
    let supporting: Vec<_> = pairs
        .into_iter()
        .filter(|p| (p - x).abs() <= tolerance)
        .collect();
    if supporting.len() < 2 {
        return None;
    }
    let x = median(supporting, x);
    let headers = rows.iter().map(|row| row.header(x, tolerance)).collect();
    Some((x, headers))
}
fn quote_start(words: &[Token], names: &[Vec<String>]) -> Option<usize> {
    let mark = words.iter().take(3).position(|w| {
        w.text.starts_with('@') && w.text.chars().skip(1).any(char::is_alphanumeric)
    })?;
    let after = &words[mark..];
    let best = names
        .iter()
        .filter(|n| after.len() >= n.len())
        .filter(|n| n.iter().zip(after).all(|(a, b)| akin(a, &b.text)))
        .map(Vec::len)
        .max()?;
    Some(mark + best)
}
// В общем режиме ни большой отдельный символ, ни отдалённый слабый фрагмент не задают
// геометрию строки. Это проверка рамок/уверенности OCR, не распознавание объектов на снимке.
fn cjk(c: char) -> bool {
    matches!(c as u32,0x3040..=0x30ff|0x3400..=0x4dbf|0x4e00..=0x9fff|0xf900..=0xfaff|0x20000..=0x2fa1f)
}
fn cjk_mark(c: char) -> bool {
    cjk(c) || "。、！？「」『』（）・，．：；?!".contains(c)
}
fn join_source(chunk: &[&Token]) -> String {
    let mut s = String::new();
    for (i, w) in chunk.iter().enumerate() {
        if i > 0 {
            let prev = chunk[i - 1];
            let continuous = prev.text.chars().last().is_some_and(cjk_mark)
                && w.text.chars().next().is_some_and(cjk_mark)
                && (w.bbox.x - prev.bbox.right()) <= prev.bbox.h.max(w.bbox.h).max(4);
            if !continuous {
                s.push(' ')
            }
        }
        s.push_str(&w.text)
    }
    s
}

mod amount;
fn plain_chunks(words: &[Token], typical: i32, contextual: &[bool]) -> Vec<Vec<Token>> {
    let count = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).count();
    let is_cjk = |t: &Token| t.text.chars().any(cjk);
    let solid = |t: &Token| t.conf >= 58. && letters(&t.text) && (count(&t.text) >= 2 || is_cjk(t));
    let h = median(
        words
            .iter()
            .filter(|w| solid(w))
            .map(|w| w.bbox.h)
            .collect(),
        typical,
    )
    .max(4);
    let aligned = |t: &Token| {
        let n = count(&t.text);
        let body = solid(t) && n >= 3;
        let limit = if body { h } else { h.min(typical * 5 / 4) };
        let height = t.bbox.h;
        // Кандзи и кана могут составлять слово из единственного знака, включая короткий штрих.
        if is_cjk(t) {
            return height <= h.max(typical) * 2 && t.bbox.w <= h.max(typical) * (n as i32 + 3);
        }
        // Высота пустых знаков (точка/тире) естественно мала. Для слова или цифры это не так.
        height <= limit * 7 / 4
            && (n == 0 || height * 2 >= h)
            && (n < 2 || t.bbox.w * 2 >= height
                || (t.conf >= 80. && t.bbox.w * 3 >= height && script_geometry::arabic(t)))
            && (n <= 2 || t.bbox.w <= height * (n as i32 + 3))
    };
    let close = |a: &Token, b: &Token| {
        let gap = (a.bbox.x - b.bbox.right()).max(b.bbox.x - a.bbox.right());
        let overlap = (a.bbox.bottom().min(b.bbox.bottom()) - a.bbox.y.max(b.bbox.y)).max(0);
        gap <= h * 5 / 4 && overlap * 4 >= a.bbox.h.min(b.bbox.h)
    };
    let mut groups = Vec::new();
    let mut current: Vec<Token> = vec![];
    let complete = |words: &[Token]| words.iter().any(solid)
        || (!contextual.is_empty() && amount::valid(words));
    for (i, t) in words.iter().enumerate() {
        let before = i.checked_sub(1).and_then(|j| words.get(j));
        let next = words.get(i + 1);
        let adjacent = before
            .into_iter()
            .chain(next)
            .any(|p| solid(p) && aligned(p) && close(p, t));
        let between = before.is_some_and(|p| solid(p) && aligned(p) && close(p, t))
            && next.is_some_and(|p| solid(p) && aligned(p) && close(p, t));
        let n = count(&t.text);
        let punctuation = t
            .text
            .chars()
            .all(|c| " .,!?;:—–-'’()«»№。、！？「」『』".contains(c));
        let connector = t.text.chars().all(|c| {
            c.is_ascii_digit()
                || matches!(c, ':' | '%' | '.' | ',' | '-' | '–' | '(' | ')' | '[' | ']')
        }) && n > 0;
        // Время или номер часто идут ПОСЛЕ односимвольного слова или знака №, а не
        // непосредственно рядом с «надёжным словом». Не теряем их на краю фразы.
        let numeric = connector
            && t.conf >= 65.
            && current.iter().any(solid)
            && current.last().is_some_and(|p| close(p, t));
        // Два уверенно прочитанных слова по обе стороны поддерживают небольшое,
        // чуть менее уверенное слово в том же алфавите («ждём ещё две»).
        let supported = between
            && t.conf >= 30.
            && n >= 3
            && t.text.chars().all(char::is_alphabetic)
            && [before, next].into_iter().flatten().all(|p| {
                p.conf >= 80.
                    && [super::Script::Cyr, super::Script::Lat]
                        .into_iter()
                        .any(|k| super::clean(&p.text, k) && super::clean(&t.text, k))
            });
        // Первое слово абзаца иногда прочитано верно, но имеет низкую уверенность:
        // у него есть поддержка только справа. Не принимать это за автономный чип/значок.
        let weak_start = current.is_empty()
            && i == 0
            && t.conf >= 17.
            && (3..=16).contains(&n)
            && t.text.chars().all(char::is_alphabetic)
            && t.text.chars().skip(1).all(char::is_lowercase)
            && t.bbox.h * 3 >= h * 2
            && t.bbox.h * 4 <= h * 5
            && t.bbox.w * 3 >= h * n as i32
            && next.zip(words.get(i + 2)).is_some_and(|(a, b)| {
                [a, b]
                    .into_iter()
                    .all(|p| p.conf >= 80. && solid(p) && aligned(p))
                    && close(t, a)
                    && close(a, b)
                    && [super::Script::Cyr, super::Script::Lat]
                        .into_iter()
                        .any(|k| [t, a, b].into_iter().all(|p| super::clean(&p.text, k)))
            });
        let keep = contextual.get(i).copied().unwrap_or(false)
            || !link(&t.text)
            && aligned(t)
            && (solid(t)
                || numeric
                || supported
                || weak_start
                || (adjacent && t.conf >= 44. && (n == 1 || connector || punctuation))
                || (between && t.conf >= 38. && n >= 2 && letters(&t.text)));
        let gap = current.last().is_some_and(|p| !close(p, t));
        if (!keep || gap) && !current.is_empty() {
            if complete(&current) {
                groups.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
        }
        if keep {
            current.push(t.clone());
        }
    }
    if complete(&current) {
        groups.push(current);
    }
    groups
}

// Разрыв строки внутри надписи на плакате — не граница предложения. Объединяем только
// минимум три целые соседние строки одной высоты с общим центром или полем,
// когда следующие строки явно продолжаются со строчной буквы. Чипы не объединяем.
fn continuation_rows(rows: &[Row], typical: i32) -> Vec<bool> {
    let span = |r: &Row| {
        let chunks = plain_chunks(&r.words, typical, &[]);
        if chunks.len() != 1 {
            return None;
        }
        let words = &chunks[0];
        let first = words.iter().min_by_key(|t| t.ordinal)?;
        let last = words.iter().max_by_key(|t| t.ordinal)?;
        let bounds = words.iter().map(|t| t.bbox).reduce(union)?;
        let n = words
            .iter()
            .flat_map(|t| t.text.chars())
            .filter(|c| c.is_alphabetic())
            .count();
        (n >= 5
            && words.len() >= 2
            && words.len() == r.words.len()
            && words
                .iter()
                .all(|t| !link(&t.text) && !t.text.starts_with(['@', '!', '#'])))
        .then(|| {
            (
                bounds,
                first.text.chars().find(|c| c.is_alphabetic()),
                last.text.chars().last(),
            )
        })
    };
    let spans: Vec<_> = rows.iter().map(span).collect();
    let candidate = |pair: &[Option<(R, Option<char>, Option<char>)>]| {
        let (Some((a, _, last)), Some((b, first, _))) = (pair[0], pair[1]) else {
            return false;
        };
        let gap = b.y - a.bottom();
        let same_height = a.h.min(b.h) * 3 >= a.h.max(b.h) * 2;
        let h = a.h.max(b.h);
        let same_column =
            (a.x - b.x).abs() <= h / 3 || ((a.x + a.right()) - (b.x + b.right())).abs() <= h;
        let overlap = a.right().min(b.right()) - a.x.max(b.x);
        let line_finished = last.is_none_or(|c| ".!?…。！？:;".contains(c));
        same_height
            && same_column
            && gap >= -(h / 5)
            && gap <= h
            && overlap * 4 >= a.w.min(b.w) * 3
            && !line_finished
            && first.is_some_and(char::is_lowercase)
    };
    let mut breaks = vec![false; rows.len()];
    let pair: Vec<_> = spans.windows(2).map(candidate).collect();
    for i in 0..pair.len().saturating_sub(1) {
        if pair[i] && pair[i + 1] {
            breaks[i + 1] = true;
            breaks[i + 2] = true;
        }
    }
    breaks
}
pub(super) fn split(
    raw: &[Vec<(Word, String)>],
    scale: i32,
    w: i32,
    h: i32,
) -> (Vec<Section>, Vec<R>) {
    let mut rows = rows(raw, scale, w, h);
    let guards = rows
        .iter()
        .flat_map(|r| r.words.iter().map(|t| t.bbox))
        .collect();
    let height = median(
        rows.iter()
            .flat_map(|r| r.words.iter())
            .filter(|t| t.conf >= 65. && letters(&t.text))
            .map(|t| t.bbox.h)
            .collect(),
        14,
    )
    .max(4);
    let tol = (height / 3).clamp(3, 14);
    let mut sorted: Vec<_> = (0..rows.len()).collect();
    sorted.sort_by_key(|&i| baseline(&rows[i]));
    let in_order: Vec<_> = sorted.iter().map(|&i| &rows[i]).collect();
    let chat = chat(&in_order, height);
    if chat.is_some() {
        // Только чат читаем по визуальному порядку. Для обычных колонок сохраняем порядок OCR.
        let mut owned: Vec<_> = rows.drain(..).map(Some).collect();
        rows = sorted.into_iter().filter_map(|i| owned[i].take()).collect();
    }

    let names = chat
        .as_ref()
        .map(|(x, headers)| {
            rows.iter()
                .zip(headers)
                .filter(|(_, is)| **is)
                .map(|(row, _)| {
                    row.words
                        .iter()
                        .skip_while(|t| t.bbox.x < x - tol)
                        .take_while(|t| !timestamp(&t.text) && letters(&t.text) && t.conf > 48.)
                        .map(|t| t.text.clone())
                        .collect::<Vec<_>>()
                })
                .filter(|n| !n.is_empty())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let continuation = chat.is_none().then(|| continuation_rows(&rows,height));
    let mut sections: Vec<Section> = vec![];
    let mut last: Option<(R, (u32, u32))> = None;
    for (i, row) in rows.iter().enumerate() {
        if let Some((words, continuous)) = vertical::words(row) {
            // Вертикальная реплика — это один текстовый блок; геометрия каждого слова
            // остаётся доступна для выделения, а неровный фон не склеивает соседей.
            let text = if continuous {
                words.iter().map(|t| t.text.as_str()).collect::<String>()
            } else {
                join_source(&words)
            };
            let bounds = words.iter().map(|t| t.bbox).reduce(union).unwrap();
            sections.push(Section {
                text,
                spans: vec![bounds],
                words: vec![words.iter().map(|w| WordBox {
                    text: w.text.clone(),
                    bounds: w.bbox,
                }).collect()],
                reflow: false,
            });
            last = None;
            continue;
        }
        if chat.as_ref().is_some_and(|(_, h)| h[i]) {
            last = None;
            continue;
        }
        let row_words: Vec<_> = row
            .words
            .iter()
            .filter(|t| chat.as_ref().is_none_or(|(x, _)| t.bbox.x >= x - tol))
            .cloned()
            .collect();
        if row_words.is_empty() {
            continue;
        }
        let following_header = chat
            .as_ref()
            .is_some_and(|(_, h)| h.get(i + 1) == Some(&true));
        let is_quote = following_header
            && (baseline(&rows[i + 1]) - baseline(row)) <= height * 5 / 2
            && row_words.iter().take(3).any(|t| t.text.starts_with('@'));
        let mut words = row_words.as_slice();
        if is_quote {
            last = None;
            // Если имя автора цитаты не встречается в видимых заголовках,
            // не угадываем его длину и не выбрасываем весь текст вслед за ним.
            // Отдельная ссылка по-прежнему не включается в запрос перевода.
            let start = quote_start(words, &names).or_else(|| {
                words.iter().take(3).position(|w| {
                    w.text.starts_with('@') && w.text.chars().skip(1).any(char::is_alphanumeric)
                })
            });
            if let Some(start) = start {
                words = &words[start..];
            }
        }
        let generic;
        let mut chunks: Vec<&[Token]> = if chat.is_none() {
            let nearby = [
                i.checked_sub(1).and_then(|i| rows.get(i)),
                rows.get(i + 1),
            ];
            generic = plain_chunks(words, height, &amount::contextual(words, nearby, height));
            generic.iter().map(Vec::as_slice).collect()
        } else {
            words
                .split(|t| {
                    link(&t.text)
                        || (is_quote
                            && (t.conf < 38.
                                || !letters(&t.text)
                                    && t.text.chars().all(|c| !c.is_alphanumeric())))
                })
                .collect()
        };
        if chat.is_none() && script_geometry::ordered_arabic(words) {
            chunks.sort_by_key(|c| c.iter().map(|t| t.ordinal).min());
        }
        let mut new_fragment = false;
        for chunk in chunks {
            if !(chunk.iter().any(|t| letters(&t.text)) || (chat.is_none() && amount::valid(chunk)))
                || !chunk.iter().any(|t| t.conf >= 45.) {
                new_fragment = true;
                continue;
            }
            // Tiny detached reply-preview fragments are typically an attachment icon or role
            // chip read as one or two letters. Preserve an actual short quoted reply of normal
            // text size immediately after its author, as well as short main messages.
            let glyphs = chunk
                .iter()
                .flat_map(|w| w.text.chars())
                .filter(|c| c.is_alphanumeric())
                .count();
            if is_quote
                && glyphs <= 2
                && (new_fragment
                    || chunk
                        .iter()
                        .all(|w| w.bbox.h * 5 < height * 4 || w.conf < 60.))
            {
                new_fragment = true;
                continue;
            }
            let bounds = chunk.iter().map(|t| t.bbox).reduce(union).unwrap();
            let linked = !new_fragment
                && continuation.as_ref().is_some_and(|c| c[i])
                && last.is_some();
            let cont = linked || last.is_some_and(|(r, b)| {
                let gap = bounds.y - r.bottom();
                let similar = bounds.h.min(r.h) * 3 >= bounds.h.max(r.h) * 2;
                let aligned = (bounds.x - r.x).abs()
                    <= if chat.is_some() {
                        height * 2
                    } else {
                        (height / 3).max(4)
                    };
                let clipped = sections
                    .last()
                    .is_some_and(|s| s.text.ends_with("...") || s.text.ends_with('…'));
                let paragraph_next = chat.is_none()
                        && b.0 == row.block.0
                        && chunk.len() >= 3
                        && chunk.iter().min_by_key(|t| t.ordinal).is_some_and(|t| {
                            t.text
                                .chars()
                                .find(|c| c.is_alphabetic())
                                .is_some_and(char::is_lowercase)
                        })
                        && sections.last().is_some_and(|s| {
                            s.text.split_whitespace().count() >= 4
                                && s.text.ends_with(|c| !".!?…。！？:;".contains(c))
                        })
                        && gap <= height;
                    !is_quote
                        && !new_fragment
                        && gap >= -height / 4
                        && (paragraph_next
                            || gap
                                <= if chat.is_some() {
                                    height * 3 / 2
                                } else {
                                    height * 3 / 4
                                })
                        && aligned
                        && (chat.is_some()
                            || (!clipped
                                && similar
                                && (paragraph_next || b == row.block || gap <= height / 2)))
                });
            if !cont {
                sections.push(Section::default());
            }
            // Geometry processing uses physical x; TSV word order preserves RTL and mixed runs.
            let mut chunk = chunk.iter().collect::<Vec<_>>();
            chunk.sort_by_key(|t| t.ordinal);
            let out = sections.last_mut().expect("previous fragment");
            let wraps = cont
                && chat.is_none()
                && out.text.ends_with(|c| !".!?…。！？:;".contains(c))
                && chunk[0]
                    .text
                    .chars()
                    .find(|c| c.is_alphabetic())
                    .is_some_and(char::is_lowercase);
            if !out.text.is_empty() {
                out.text.push('\n');
            }
            out.text.push_str(&join_source(&chunk));
            out.reflow |= linked || wraps;
            out.spans.push(bounds);
            out.words.push(
                chunk
                    .iter()
                    .filter(|w| w.conf >= 60.)
                    .map(|w| WordBox {
                        text: w.text.clone(),
                        bounds: w.bbox,
                    })
                    .collect(),
            );
            new_fragment = true;
            last = Some((bounds, row.block));
        }
        if is_quote || words.iter().any(|t| link(&t.text)) {
            last = None;
        }
    }
    (sections, guards)
}

/// Длинный абзац режем только по строкам OCR, вместе с их координатами; за лимитом
/// остальное остаётся оригиналом. Обычные абзацы не дробим.
pub(super) fn bounded(
    input: Vec<Section>,
    max_blocks: usize,
    max_total: usize,
    max_piece: usize,
) -> (Vec<Section>, bool) {
    let mut pieces = vec![];
    let mut limited = false;
    for block in input {
        if block.text.chars().count() <= max_piece {
            pieces.push(block);
            continue;
        }
        let mut current = Section::default();
        let mut size = 0;
        for ((line, span), words) in block.text.lines().zip(block.spans).zip(block.words) {
            let chars = line.chars().count();
            if chars > max_piece {
                if !current.text.is_empty() {
                    pieces.push(std::mem::take(&mut current));
                }
                size = 0;
                limited = true;
                continue;
            }
            if size + 1 + chars > max_piece && !current.text.is_empty() {
                pieces.push(std::mem::take(&mut current));
                size = 0;
            }
            if !current.text.is_empty() {
                current.text.push('\n');
                size += 1;
            }
            current.text.push_str(line);
            current.reflow = block.reflow;
            size += chars;
            current.spans.push(span);
            current.words.push(words);
        }
        if !current.text.is_empty() {
            pieces.push(current);
        }
    }
    let mut out = vec![];
    let mut size = 0;
    for part in pieces {
        let chars = part.text.chars().count();
        if out.len() >= max_blocks || size + chars > max_total {
            limited = true;
            break;
        }
        size += chars;
        out.push(part);
    }
    (out, limited)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn line(id: u32, y: i32, values: &[(i32, &str)]) -> Vec<(Word, String)> {
        values
            .iter()
            .map(|(x, s)| {
                let w = s.chars().count() as i32 * 7;
                let word = Word {
                    line: (1, 1, id),
                    x: PAD as i32 + x,
                    y: PAD as i32 + y,
                    w,
                    h: if timestamp(s) { 9 } else { 14 },
                    conf: 89.,
                    text: (*s).into(),
                };
                (word, (*s).into())
            })
            .collect()
    }
    #[test]
    fn local_ocr_keeps_numbers_links_and_tsv_order_for_rtl() {
        let raw = vec![line(1,40,&[(140,"שלום"),(40,"123")]), line(2,80,&[(40,"https://example.test/a")])];
        let got = local_words(&raw,1,600,300);
        let text = got.iter().flatten().map(|w| w.text.as_str()).collect::<Vec<_>>();
        assert_eq!(text,["שלום","123","https://example.test/a"]);
    }
    #[test]
    fn large_paragraph_splits_with_its_aligned_lines_and_keeps_prefix_within_budget() {
        let block = Section {
            text: "uno\ndos\ntres".into(),
            spans: vec![
                R::new(1, 2, 70, 10),
                R::new(1, 20, 70, 10),
                R::new(1, 40, 70, 10),
            ],
            words: vec![vec![], vec![], vec![]],
            reflow: false,
        };
        let (p, limited) = bounded(vec![block.clone()], 8, 24, 7);
        assert!(!limited);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].text, "uno\ndos");
        assert_eq!(p[1].spans[0].y, 40);
        let (p, limited) = bounded(vec![block], 1, 24, 7);
        assert!(limited);
        assert_eq!(p.len(), 1);
    }
    #[test]
    fn chat_preserves_headers_gutter_links_and_pins_quote_and_reply_geometry() {
        let text = [
            line(
                1,
                20,
                &[(12, "No."), (85, "Nova"), (124, "Cloud"), (171, "16:28")],
            ),
            line(
                2,
                45,
                &[
                    (18, "O+"),
                    (85, "a"),
                    (100, "line"),
                    (139, "from"),
                    (175, "Nova"),
                ],
            ),
            line(3, 68, &[(85, "continued"), (154, "paragraph")]),
            line(
                4,
                110,
                &[
                    (85, "icon"),
                    (111, "@Nova"),
                    (160, "Cloud"),
                    (207, "short"),
                    (252, "quote"),
                ],
            ),
            line(5, 134, &[(85, "Harbor"), (149, "[BOT]16:35")]),
            line(
                6,
                158,
                &[
                    (15, "!?"),
                    (85, "my"),
                    (113, "reply"),
                    (155, "https://demo.invalid/reference"),
                ],
            ),
            line(7, 209, &[(85, "Harbor"), (150, "16:41")]),
            line(8, 234, &[(85, "last"), (126, "message")]),
        ];
        let mut text = text.to_vec();
        let mut badge = line(20, 82, &[(85, "@Nova"), (136, "Cloud"), (187, "UI")]);
        badge[2].0.h = 8;
        let mut quote = vec![line(
            21,
            190,
            &[
                (85, "@Nova"),
                (136, "Cloud"),
                (187, "https://demo.invalid/attached"),
                (470, "O"),
            ],
        )];
        text[1][0].0.conf = 70.;
        text[3][0].0.conf = 31.;
        quote[0][3].0.conf = 69.;
        // The metadata samples are checked separately so the earlier wrapped paragraph is not reflowed.
        let mut symbols = text.clone();
        symbols[3] = badge;
        symbols[3].iter_mut().for_each(|(w, _)| w.y += 28);
        symbols.splice(6..6, quote);
        let (got, _) = split(&symbols, 1, 600, 300);
        assert!(got.iter().all(|s| !matches!(s.text.as_str(), "UI" | "O")));
        let (out, _) = split(&text, 1, 600, 300);
        let got: Vec<_> = out.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(
            got,
            [
                "a line from Nova\ncontinued paragraph",
                "short quote",
                "my reply",
                "last message"
            ]
        );
        assert_eq!(out[1].spans[0], R::new(207, 110, 80, 14));
        assert!(out.iter().flat_map(|s| &s.spans).all(|s| s.x >= 85));
    }

    #[test]
    fn fallback_does_not_inflate_or_merge_text_from_noise() {
        let mut contaminated = line(
            1,
            30,
            &[(8, "OO"), (72, "Good"), (109, "text"), (250, "Badge")],
        );
        contaminated[0].0.h = 43;
        contaminated[0].0.y -= 12;
        contaminated[0].0.conf = 39.;
        contaminated[3].0.conf = 27.;
        let mut isolated = line(
            2,
            61,
            &[(9, "Q"), (72, "Clean"), (115, "phrase"), (250, "X")],
        );
        isolated[0].0.h = 29;
        let (found, _) = split(&[contaminated, isolated], 1, 320, 120);
        let names = found.iter().map(|s| s.text.as_str()).collect::<Vec<_>>();
        assert_eq!(names, ["Good text", "Clean phrase"]);
        assert!(found
            .iter()
            .flat_map(|s| &s.spans)
            .all(|r| r.x == 72 && r.h == 14 && r.right() < 180));
    }
    #[test]
    fn visually_separate_status_and_heading_do_not_share_a_slot() {
        let status = line(1, 20, &[(12, "Ready"), (55, "today")]);
        let heading = line(2, 47, &[(12, "Next"), (55, "heading")]);
        let (found, _) = split(&[status, heading], 1, 320, 120);
        assert_eq!(found.len(), 2);
    }

    #[test]
    fn clipped_title_and_caption_keep_separate_rows() {
        let title = line(1, 20, &[(12, "A"), (29, "truncated"), (101, "heading...")]);
        let caption = line(2, 40, &[(12, "caption"), (68, "here")]);
        let (found, _) = split(&[title, caption], 1, 320, 120);
        assert_eq!(found.len(), 2);
        assert_eq!(found[1].text, "caption here");
    }

    #[test]
    fn preserves_data_after_a_short_word_and_cjk_short_tokens() {
        let (got, _) = split(
            &[
                line(1, 20, &[(12, "Звук"), (48, "в"), (59, "19:30.")]),
                line(2, 70, &[(12, "Билет"), (55, "№"), (68, "42.")]),
                line(3, 110, &[(12, "Names"), (53, "(RFC"), (88, "6761)")]),
                line(
                    4,
                    150,
                    &[
                        (12, "図書"),
                        (30, "館"),
                        (41, "は"),
                        (51, "六"),
                        (62, "時"),
                        (72, "。"),
                    ],
                ),
            ],
            1,
            500,
            220,
        );
        assert_eq!(
            got.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(),
            [
                "Звук в 19:30.",
                "Билет № 42.",
                "Names (RFC 6761)",
                "図書館は六時。"
            ]
        );
    }
    #[test]
    fn keeps_weak_word_between_high_confidence_neighbors_only() {
        let mut a = line(
            1,
            20,
            &[(12, "ждём"), (49, "ещё"), (77, "две"), (106, "минуты.")],
        );
        a[1].0.conf = 36.;
        let (out, _) = split(&[a], 1, 400, 80);
        assert_eq!(out[0].text, "ждём ещё две минуты.");
    }
    #[test]
    fn centered_continuations_keep_five_drawable_lines_in_one_request() {
        let text = [
            line(1, 20, &[(75, "Use"), (103, "the"), (131, "light")]),
            line(2, 39, &[(65, "you"), (93, "already"), (149, "have")]),
            line(3, 58, &[(71, "to"), (92, "show"), (127, "others")]),
            line(4, 77, &[(72, "where"), (113, "the"), (141, "next")]),
            line(5, 96, &[(78, "step"), (112, "begins.")]),
        ];
        let (found, _) = split(&text, 1, 320, 120);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].spans.len(), 5);
        assert_eq!(
            found[0].request_text(),
            "Use the light you already have to show others where the next step begins."
        );
        assert_eq!(
            found[0].text,
            "Use the light\nyou already have\nto show others\nwhere the next\nstep begins."
        );
    }

    #[test]
    fn keeps_weak_opening_word_with_two_aligned_neighbors_not_an_icon() {
        let mut a = line(
            1,
            20,
            &[
                (12, "Item"),
                (45, "price"),
                (83, "and"),
                (108, "fees"),
                (141, "convert"),
            ],
        );
        a[0].0.conf = 18.5;
        let b = line(
            2,
            40,
            &[
                (12, "to"),
                (33, "your"),
                (64, "currency."),
                (178, "Learn"),
                (220, "more."),
            ],
        );
        let (found, _) = split(&[a.clone(), b.clone()], 1, 320, 120);
        assert_eq!(
            found[0].request_text(),
            "Item price and fees convert to your currency."
        );
        a[0].0.text = "ICO".into();
        a[0].1 = "ICO".into();
        let (found, _) = split(&[a, b], 1, 320, 120);
        assert!(found.iter().all(|s| !s.text.contains("ICO")));
    }
    #[test]
    fn detached_chips_headers_and_urls_are_not_centered_continuations() {
        let chips = [
            line(
                1,
                20,
                &[(55, "live"), (86, "show"), (193, "tiny"), (225, "settings")],
            ),
            line(2, 39, &[(65, "start"), (104, "here")]),
            line(3, 58, &[(52, "more"), (88, "options")]),
            line(
                4,
                77,
                &[(54, "go"), (73, "to"), (105, "https://demo.invalid/a")],
            ),
        ];
        let (found, _) = split(&chips, 1, 320, 120);
        assert_eq!(found[0].text, "live show");
        assert_eq!(found[1].text, "tiny settings");
        assert!(found.iter().all(|s| !s.text.contains("https://")));
        let complete = [
            line(5, 20, &[(70, "We"), (90, "wait.")]),
            line(6, 39, &[(46, "Getting"), (100, "ready now")]),
            line(7, 58, &[(54, "Talks"), (91, "start soon")]),
        ];
        assert!(continuation_rows(&rows(&complete, 1, 320, 120), 14)
            .iter()
            .all(|b| !b));
    }

    #[test]
    fn ordinary_prose_and_one_time_fall_back_to_paragraphs() {
        let text = [
            line(1, 20, &[(10, "Arrive"), (65, "at"), (91, "18:20")]),
            line(
                2,
                42,
                &[
                    (10, "This"),
                    (48, "line"),
                    (83, "continues"),
                    (150, "a paragraph."),
                ],
            ),
            line(3, 92, &[(10, "Second paragraph.")]),
        ];
        let (out, _) = split(&text, 1, 600, 300);
        assert_eq!(out.len(), 2);
        assert_eq!(
            out[0].text,
            "Arrive at 18:20\nThis line continues a paragraph."
        );
        assert_eq!(out[1].text, "Second paragraph.");
    }
    #[test]
    fn unknown_quoted_author_does_not_discard_real_reply_text() {
        let raw = [
            line(1, 16, &[(80,"Nova"),(140,"12:00")]),
            line(2, 34, &[(80,"first"),(121,"message")]),
            line(3, 69, &[(80,"@Unseen"),(145,"keep"),(184,"this"),(224,"reply")]),
            line(4, 90, &[(80,"Comet"),(139,"12:01")]),
            line(5, 108, &[(80,"next"),(120,"message")]),
        ];
        let (s,_) = split(&raw,1,400,240);
        assert!(s.iter().any(|b|b.text=="@Unseen keep this reply"));
        assert!(s.iter().any(|b|b.text=="next message"));
    }

    #[test]
    fn prose_columns_read_as_streams_including_local_original() {
        let merged = [
            line(1,12,&[(6,"Article"),(60,"heading")]),
            line(2,42,&[(6,"Amber"),(48,"gardens"),(190,"Silver"),(239,"river")]),
            line(3,62,&[(6,"grow"),(41,"today."),(190,"flows"),(232,"slowly.")]),
            line(4,82,&[(6,"Birds"),(48,"sing."),(190,"Stars"),(232,"shine.")]),
            line(5,112,&[(6,"After"),(48,"both"),(84,"columns.")])
        ];
        let expected = ["Article heading","Amber gardens","grow today.","Birds sing.","Silver river","flows slowly.","Stars shine.","After both columns."];
        for separate in [false,true] {
            let raw = merged.iter().enumerate().flat_map(|(i,r)| {
                if separate && (1..=3).contains(&i) { vec![r[..2].to_vec(),r[2..].to_vec()] } else {vec![r.clone()]}
            }).collect::<Vec<_>>();
            let local = local_words(&raw,1,400,220).into_iter().map(|r|r.into_iter().map(|w|w.text).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>();
            assert_eq!(local,expected);
            let req = split(&raw,1,400,220).0.iter().map(|s|s.request_text().replace('\n'," ")).collect::<Vec<_>>().join(" ");
            assert_eq!(req,expected.join(" "));
        }
    }

    #[test]
    fn label_value_table_stays_in_row_order() {
        let raw=[
            line(1,20,&[(12,"Power"),(54,"source"),(190,"Wall"),(225,"adapter")]),
            line(2,40,&[(12,"Audio"),(54,"source"),(190,"Built"),(232,"in")]),
            line(3,60,&[(12,"Media"),(54,"player"),(190,"Open"),(225,"tab")]),
        ];
        let got=local_words(&raw,1,400,110);
        assert_eq!(got.len(),3);
        assert_eq!(got[0][2].text,"Wall");
        assert_eq!(got[2][0].text,"Media");
    }

    #[test]
    fn headings_and_separate_sentences_stay_with_their_column() {
        let raw=[
            line(1,20,&[(12,"News"),(190,"Art")]),
            line(2,40,&[(12,"The"),(40,"rain"),(75,"stopped."),(190,"Her"),(218,"art"),(246,"won.")]),
            line(3,60,&[(12,"Ben"),(40,"went"),(75,"home."),(190,"Mai"),(218,"sold"),(253,"prints.")]),
        ];
        let got=local_words(&raw,1,400,110).into_iter().map(|r|r[0].text.clone()).collect::<Vec<_>>();
        assert_eq!(got,["News","The","Ben","Art","Her","Mai"]);
    }

    #[test]
    fn lowercase_settings_in_two_columns_are_not_a_paragraph() {
        let raw=[
            line(1,20,&[(12,"power"),(54,"source"),(190,"wall"),(225,"adapter")]),
            line(2,40,&[(12,"audio"),(54,"source"),(190,"built"),(232,"in")]),
            line(3,60,&[(12,"media"),(54,"player"),(190,"open"),(225,"tab")]),
        ];
        assert_eq!(local_words(&raw,1,400,110).len(),3);
    }

    #[test]
    fn rotated_complete_line_survives_without_reversing_upwards_tsv_order() {
        let mut raw = [
            line(1, 21, &[(80, "ОСТОРОЖНО:"), (80, "НИЗКАЯ"), (80, "БАЛКА")]),
            line(2, 20, &[(170, "Проход"), (221, "справа.")]),
        ];
        for ((w, _), (y, h)) in raw[0].iter_mut().zip([(124, 66), (70, 46), (26, 36)]) {
            w.y = y + PAD as i32;
            w.h = h;
            w.w = 14;
        }
        let (found, guards) = split(&raw, 1, 300, 240);
        assert_eq!(found.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(),
            ["ОСТОРОЖНО: НИЗКАЯ БАЛКА", "Проход справа."]);
        assert_eq!(found[0].spans, [R::new(80, 26, 14, 164)]);
        assert_eq!(guards.len(), 5);
        // Пара вытянутых низкоуверенных пятен не считается прочитанной строкой.
        for (w, _) in &mut raw[0] { w.conf = 55.0; }
        assert_eq!(split(&raw, 1, 300, 240).0.len(), 1);
    }

    fn japanese_cells(table: bool) -> Vec<Vec<(Word, String)>> {
        let left = ["次", "は", "橋", "を", "渡", "ろ", "う"];
        let right = ["朝", "の", "港", "へ", "行", "こ", "う"];
        left.iter().zip(right).enumerate().map(|(i, (&a,b))| {
            let mut cells = vec![(36, a), (150, b)];
            if table { cells.push((245, "2024")); }
            let mut raw = line(i as u32+1, 28 + i as i32 * 15, &cells);
            for (w,_) in &mut raw[..2] { w.w=14; }
            raw
        }).collect()
    }

    #[test]
    fn stacked_ja_glyphs_make_right_to_left_bubbles_without_guessing_noise() {
        let mut raw = japanese_cells(false);
        raw.push(line(9, 133, &[(36,"O"), (150,"O")]));
        let (found, guards) = split(&raw, 1, 300, 220);
        assert_eq!(found.iter().map(|s| s.request_text()).collect::<Vec<_>>(),
            ["朝の港へ行こう", "次は橋を渡ろう"]);
        assert_eq!(found[0].words[0].len(), 7);
        assert_eq!(guards.len(), 16);
        assert_eq!(found[0].spans, [R::new(150, 28, 14, 104)]);
    }

    #[test]
    fn japanese_cells_with_numeric_column_stay_in_table_rows() {
        let raw = japanese_cells(true);
        let got = local_words(&raw, 1, 300, 220);
        assert_eq!(got.len(), 7);
        assert_eq!(got[0].iter().map(|w| w.text.as_str()).collect::<Vec<_>>(),
            ["次", "朝", "2024"]);
        assert_eq!(got[6][2].text, "2024");
    }

    #[test]
    fn oversized_ja_word_preserves_script_order_without_absorbing_neighbors() {
        let mut r = line(1, 25, &[(10, "青い"), (40, "切符"), (73, "を"),
            (83, "二枚"), (108, "お願い"), (146, "します。")]);
        r[0].0.w = 22;
        r[4].0.w = 30;
        r[1].0.w = 106;
        let (found, _) = split(&[r], 1, 300, 100);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].text, "青い切符を二枚お願いします。");
        assert_eq!(found[0].words[0][1].bounds.right(), 73);
    }

    #[test]
    fn oversized_rtl_word_and_narrow_preposition_stay_in_their_tsv_order() {
        let mut r = line(1, 25, &[(161, "تصل"), (120, "الكتب"), (75, "الجديدة"),
            (61, "في"), (28, "نهاية"), (0, "الأسبوع.")]);
        for ((w,_), width) in r.iter_mut().zip([23, 35, 40, 8, 92, 26]) {
            w.w = width;
        }
        r[3].0.h = 22;
        let (found, _) = split(&[r], 1, 300, 100);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].text, "تصل الكتب الجديدة في نهاية الأسبوع.");
        assert_eq!(found[0].words[0][4].bounds.right(), 61);
    }

    #[test]
    fn strongly_grounded_prices_and_units_survive_as_distinct_fields() {
        let raw = [
            line(1, 21, &[(20, "Battery"), (78, "capacity"), (196, "€"), (207, "12,50"), (365, "3.5"), (393, "kg")]),
            line(2, 60, &[(20, "Solar"), (62, "controller"), (196, "89%"), (365, "19.2"), (399, "kWh")]),
            line(3, 104, &[(20, "Catalogue"), (93, "price")]),
            line(4, 125, &[(20, "€12.25")]),
        ];
        let (found, _) = split(&raw, 1, 500, 220);
        let matches = found.iter().map(|s| s.text.as_str()).collect::<Vec<_>>();
        assert_eq!(matches, ["Battery capacity", "€ 12,50", "3.5 kg",
            "Solar controller", "19.2 kWh", "Catalogue price\n€12.25"]);
        assert_eq!(found[1].spans[0].x, 196);
        assert!(found[1].spans[0].right() < found[2].spans[0].x);
    }

    #[test]
    fn false_numeric_badges_and_isolated_weak_symbols_are_not_promoted() {
        let raw = [
            line(1, 20, &[(20, "27"), (170, "82%"), (320, "3")]),
            line(2, 90, &[(20, "System"), (75, "status")]),
            line(3, 150, &[(20, "€13.50")]),
        ];
        let (found, _) = split(&raw, 1, 500, 220);
        assert_eq!(found.iter().map(|s|s.text.as_str()).collect::<Vec<_>>(), ["System status"]);
        let mut weak = line(4, 112, &[(20, "€13.50")]);
        weak[0].0.conf = 55.;
        let (found, _) = split(&[raw[1].clone(), weak], 1, 500, 220);
        assert_eq!(found.len(), 1);
        assert!(split(&[], 1, 500, 220).0.is_empty());
    }

}
