// Смысловые блоки для перевода. Здесь остаётся геометрия: провайдер получит только текст блоков.
use super::{Word, PAD};
use crate::gfx::R;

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
            words.sort_by_key(|w| w.bbox.x);
            (!words.is_empty()).then(|| Row {
                words,
                block: (line[0].0.line.0, line[0].0.line.1),
            })
        })
        .collect();

    rows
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
fn plain_chunks(words: &[Token], typical: i32) -> Vec<Vec<Token>> {
    let count = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).count();
    let solid = |t: &Token| t.conf >= 58. && letters(&t.text) && count(&t.text) >= 2;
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
        // Высота пустых знаков (точка/тире) естественно мала. Для слова или цифры это не так.
        height <= limit * 7 / 4
            && (n == 0 || height * 2 >= h)
            && (n < 2 || t.bbox.w * 2 >= height)
            && (n <= 2 || t.bbox.w <= height * (n as i32 + 3))
    };
    let close = |a: &Token, b: &Token| {
        let gap = (a.bbox.x - b.bbox.right()).max(b.bbox.x - a.bbox.right());
        let overlap = (a.bbox.bottom().min(b.bbox.bottom()) - a.bbox.y.max(b.bbox.y)).max(0);
        gap <= h * 5 / 4 && overlap * 4 >= a.bbox.h.min(b.bbox.h)
    };
    let mut groups = Vec::new();
    let mut current: Vec<Token> = vec![];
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
        let punctuation = t.text.chars().all(|c| " .,!?;:—–-'’()«»".contains(c));
        let connector = t
            .text
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, ':' | '%' | '.' | ',' | '-'))
            && n > 0;
        let keep = !link(&t.text)
            && aligned(t)
            && (solid(t)
                || (adjacent && t.conf >= 44. && (n == 1 || connector || punctuation))
                || (between && t.conf >= 38. && n >= 2 && letters(&t.text)));
        let gap = current.last().is_some_and(|p| !close(p, t));
        if (!keep || gap) && !current.is_empty() {
            if current.iter().any(solid) {
                groups.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
        }
        if keep {
            current.push(t.clone());
        }
    }
    if current.iter().any(solid) {
        groups.push(current);
    }
    groups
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

    let mut sections: Vec<Section> = vec![];
    let mut last: Option<(R, (u32, u32))> = None;
    for (i, row) in rows.iter().enumerate() {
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
            // Unknown reply author: do not guess where their name ends.
            let Some(start) = quote_start(words, &names) else {
                continue;
            };
            words = &words[start..];
        }
        let generic;
        let chunks: Vec<&[Token]> = if chat.is_none() {
            generic = plain_chunks(words, height);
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
        let mut new_fragment = false;
        for chunk in chunks {
            if !chunk.iter().any(|t| letters(&t.text)) || !chunk.iter().any(|t| t.conf >= 45.) {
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
            let cont = last.is_some_and(|(r, b)| {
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
                !is_quote
                    && !new_fragment
                    && gap >= -height / 4
                    && gap
                        <= if chat.is_some() {
                            height * 3 / 2
                        } else {
                            height * 3 / 4
                        }
                    && aligned
                    && (chat.is_some()
                        || (!clipped && similar && (b == row.block || gap <= height / 2)))
            });
            if !cont {
                sections.push(Section {
                    text: String::new(),
                    spans: vec![],
                    words: vec![],
                });
            }
            // Geometry processing uses physical x; TSV word order preserves RTL and mixed runs.
            let mut chunk = chunk.iter().collect::<Vec<_>>();
            chunk.sort_by_key(|t| t.ordinal);
            let out = sections.last_mut().expect("previous fragment");
            if !out.text.is_empty() {
                out.text.push('\n');
            }
            out.text.push_str(
                &chunk
                    .iter()
                    .map(|w| w.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
            );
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
}
