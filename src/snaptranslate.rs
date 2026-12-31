// Перевод выделения: изображение не покидает локального OCR. Языки и серверы — те же,
// что у переводчика лаунчера; текст не становится запросом лаунчера и не попадает в историю.
// i18n: inline pairs
mod overlay;
mod selection;
use crate::app::{App, Msg, SKind};
use crate::font::PX;
use crate::gfx::R;
use crate::i18n::select as l;
use crate::ui::{Act, Cur, Tone, Ui};
use hikari_launch::translate::{
    self,
    languages::{self, Lang, LANGS},
};
use overlay::Preview;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

pub const ACTIONS: &[&str] = &[
    "tr-from",
    "tr-to",
    "tr-auto",
    "tr-run",
    "tr-copy",
    "tr-back",
    "tr-prev",
    "tr-next",
    "tr-dismiss",
    "tr-original",
    "tr-full",
    "tr-up",
    "tr-down",
];
const PAGE: usize = 6;
const MAX_CHARS: usize = 36_000;
const MAX_SECTION_CHARS: usize = 3_000;
const MAX_RESULT_BYTES: usize = 24 * 1024;
const MAX_SECTIONS: usize = 128;
const NETWORK_BUDGET: Duration = Duration::from_secs(20);
const CONCURRENT_REQUESTS: usize = 3;
#[derive(Clone, Copy, PartialEq)]
enum Picker {
    From,
    To,
}
struct OcrSlot;
static OCR_SLOTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
impl OcrSlot {
    fn acquire() -> Option<Self> {
        let mut n = OCR_SLOTS.load(Ordering::Acquire);
        while n < 2 {
            match OCR_SLOTS.compare_exchange_weak(n,n+1,Ordering::AcqRel,Ordering::Acquire) {
                Ok(_) => return Some(Self), Err(now) => n=now,
            }
        }
        None
    }
}
impl Drop for OcrSlot {
    fn drop(&mut self) { OCR_SLOTS.fetch_sub(1, Ordering::AcqRel); }
}
#[derive(Default)]
enum Phase {
    #[default]
    Ready,
    Ocr,
    Sending,
    Done,
    Failed(String),
}
#[derive(Default)]
pub struct Panel {
    from: Option<&'static Lang>,
    to: Option<&'static Lang>,
    detected: Option<String>,
    used: Option<&'static Lang>,
    original: Vec<String>,
    original_full: String,
    source: Source,
    selection: selection::Selection,
    hits: std::cell::RefCell<(u64, Option<R>, Vec<selection::Row>)>,
    epoch: u64,
    limited: bool,
    answers: Vec<Option<String>>,
    /// пришло, но ещё ждёт кусков выше; None — кусок не перевёлся, ждать его не нужно
    held: std::collections::BTreeMap<usize, Option<String>>,
    missing: usize,
    translated: String,
    show_original: bool,
    full: bool,
    previews: Vec<Preview>,
    picker: Option<Picker>,
    page: usize,
    line: usize,
    max_line: std::cell::Cell<usize>,
    wrapped: std::cell::RefCell<Option<(i32, Vec<String>)>>,
    phase: Phase,
    active: Option<Arc<AtomicBool>>,
    // Положение только для текущего переводчика. Выделение и исходный снимок отдельны.
    pos: Option<(i32, i32)>,
    grip: Option<(i32, i32)>,
    rect: std::cell::Cell<Option<R>>,
    copied: Option<bool>,
    copy_id: Arc<()>,
    wheel: f64,
}
#[derive(Default)]
struct Source {
    size: (u32, u32),
    local: Vec<Vec<crate::ocr::WordBox>>,
    words: Vec<Vec<Vec<crate::ocr::WordBox>>>,
}

impl Source {
    fn full_text(&self) -> String {
        self.local.iter()
            .map(|r| r.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" "))
            .collect::<Vec<_>>().join("\n")
    }

    fn rows(&self, sel: R, out: &mut Vec<selection::Row>, single: Option<usize>) {
        let map =
            |v: i32, from: u32, to: i32| (v as f64 * to as f64 / from.max(1) as f64).round() as i32;
        let all;
        let source = if single.is_none() {
            all = std::slice::from_ref(&self.local);
            all
        } else { self.words.as_slice() };
        for (i, lines) in source.iter()
            .enumerate()
            .filter(|(i, _)| single.is_none_or(|j| *i == j))
        {
            for (j, words) in lines.iter().enumerate() {
                let mut row = selection::Row::new(i, j);
                for w in words {
                    let b = w.bounds;
                    let x = sel.x + map(b.x, self.size.0, sel.w);
                    let y = sel.y + map(b.y, self.size.1, sel.h);
                    let r = R::new(
                        x,
                        y,
                        sel.x + map(b.right(), self.size.0, sel.w) - x,
                        sel.y + map(b.bottom(), self.size.1, sel.h) - y,
                    )
                    .inter(&sel);
                    row.original_word(&w.text, r);
                }
                if !row.empty() {
                    out.push(row);
                }
            }
        }
    }
}

impl Panel {
    pub fn picking(&self) -> bool {
        self.picker.is_some()
    }
    pub fn start_grip(&mut self, x: f64, y: f64) {
        if let Some(r) = self.rect.get() {
            self.grip = Some((x.round() as i32 - r.x, y.round() as i32 - r.y));
        }
    }
    pub fn gripping(&self) -> bool {
        self.grip.is_some()
    }
    pub fn move_grip(&mut self, x: f64, y: f64) {
        if let Some((dx, dy)) = self.grip {
            self.pos = Some((
                (x.round() as i32).saturating_sub(dx),
                (y.round() as i32).saturating_sub(dy),
            ));
        }
    }
    pub fn end_grip(&mut self) {
        self.grip = None;
    }
    pub fn hit_text(&self, x: f64, y: f64) -> bool {
        selection::hit(&self.hits.borrow().2, x, y, false).is_some()
    }
    pub fn text_dragging(&self) -> bool {
        self.selection.dragging
    }
    pub fn start_text(&mut self, x: f64, y: f64) {
        let point = selection::hit(&self.hits.borrow().2, x, y, false);
        self.selection.start(point);
        self.selection.freeze(&self.hits.borrow().2);
        self.copied = None;
    }
    pub fn move_text(&mut self, x: f64, y: f64) {
        self.selection
            .move_to(selection::hit(&self.hits.borrow().2, x, y, true));
    }
    pub fn end_text(&mut self) {
        self.selection.dragging = false;
    }
    fn invalidate_text(&mut self) {
        self.copy_id = Arc::new(());
        self.selection.clear();
        self.epoch = self.epoch.wrapping_add(1);
        self.hits.get_mut().2.clear();
        self.copied = None;
        self.wrapped.take();
    }
    fn full_text(&self) -> &str {
        if self.show_original { &self.original_full } else { &self.translated }
    }
    fn copy_text(&self) -> Option<String> {
        if self.selection.has_range() {
            return self.selection.copy(&self.hits.borrow().2);
        }
        let text = self.full_text();
        (!text.is_empty()).then(|| text.to_owned())
    }
    /// ответы приходят вразнобой, а открываются по порядку чтения: сверху вниз, без дыр.
    /// all — ждать больше нечего, открыть всё
    fn release(&mut self, all: bool) {
        for (i, slot) in self.answers.iter_mut().enumerate() {
            if slot.is_some() {
                continue;
            }
            match self.held.get_mut(&i) {
                Some(text) => *slot = text.take(),
                None if all => {}
                None => break,
            }
        }
        self.collect_ready();
    }
    fn collect_ready(&mut self) {
        self.missing = self.answers.iter().filter(|v| v.is_none()).count();
        self.translated.clear();
        // В частичном результате сохраняем место блока и явно отличаем исходник от перевода.
        if self.missing < self.answers.len() {
            for (i, answer) in self.answers.iter().enumerate() {
                let part = match answer.as_deref() {
                    Some(text) => text,
                    None => {
                        let Some(original) = self.original.get(i) else { continue };
                        if !self.translated.is_empty() { self.translated.push_str("\n\n"); }
                        self.translated.push_str(if matches!(self.phase, Phase::Done) {
                            l("[Без перевода]\n", "[Untranslated]\n")
                        } else {
                            l("[Ожидает перевода]\n", "[Translation pending]\n")
                        });
                        self.translated.push_str(original);
                        continue;
                    }
                };
                if !self.translated.is_empty() { self.translated.push_str("\n\n"); }
                self.translated.push_str(part);
            }
        }
        self.wrapped.take();
    }
    fn cancel(&mut self) {
        if let Some(flag) = self.active.take() {
            flag.store(false, Ordering::Release);
        }
    }
    fn clear_answer(&mut self) {
        self.cancel();
        self.invalidate_text();
        self.phase = Phase::Ready;
        self.translated.clear();
        self.detected = None;
        self.used = None;
        self.show_original = false;
        self.full = false;
        self.wrapped.take();
        for v in &self.previews {
            v.invalidate();
        }
        self.answers.clear();
        self.held.clear();
        self.missing = 0;
        self.copied = None;
        self.line = 0;
    }
    fn begin(&mut self, keep: bool) -> Arc<AtomicBool> {
        self.held.clear();
        if keep {
            self.cancel();
            self.copied = None;
        } else {
            self.clear_answer();
            // При новом целевом языке OCR может остаться в памяти, но ни одного
            // старого ответа быть не должно. Места для новых результатов создаём сразу.
            self.answers.resize(self.original.len(), None);
            self.missing = self.answers.len();
        }
        let flag = Arc::new(AtomicBool::new(true));
        self.active = Some(flag.clone());
        self.phase = if self.original.is_empty() {
            Phase::Ocr
        } else {
            Phase::Sending
        };
        if keep { self.collect_ready(); }
        flag
    }
    pub fn wheel_delta(&mut self, delta: f64) -> i32 {
        if !delta.is_finite() { return 0; }
        self.wheel += delta;
        let n = (self.wheel / 15.).trunc() as i32;
        self.wheel -= f64::from(n) * 15.;
        n.clamp(-20, 20)
    }
    pub fn scroll(&mut self, d: i32) {
        if self.picking() {
            self.page = self
                .page
                .saturating_add_signed(d.signum() as isize)
                .min(LANGS.len().saturating_sub(1) / PAGE);
        } else {
            self.line = self
                .line
                .saturating_add_signed(d as isize)
                .min(self.max_line.get());
        }
    }
    fn current(&self, flag: &Arc<AtomicBool>) -> bool {
        self.active.as_ref().is_some_and(|x| Arc::ptr_eq(x, flag)) && flag.load(Ordering::Acquire)
    }
}
impl Drop for Panel {
    fn drop(&mut self) {
        self.cancel();
    }
}
pub struct Update {
    token: Arc<AtomicBool>,
    result: Message,
}
enum Message {
    Read(Vec<String>, Vec<Preview>, Source, bool),
    /// кусок переведён; None — не вышло
    Part(usize, Option<String>, &'static Lang),
    Finished(Option<String>, bool),
    Error(String),
}

type Answers = (Vec<Option<String>>, Option<String>, &'static Lang);

fn translate_sections(
    service: &translate::Translate,
    texts: &[String],
    from: Option<&Lang>,
    to: Option<&'static Lang>,
    active: impl Fn() -> bool + Sync,
    already: &[bool],
    part: impl Fn(usize, Option<&str>, &'static Lang) + Sync,
) -> Option<Answers> {
    let deadline = Instant::now()
        + NETWORK_BUDGET
        + Duration::from_millis((texts.len() as u64 * 700).min(70_000));
    let valid_source = |s: &String| {
        !s.is_empty()
            && s.len() <= 40
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    };
    // Probe the main script (and most representative block) once, fixing target for all blocks.
    let script = |s: &str| {
        let c = s
            .chars()
            .filter(|c| matches!(c,'а'..='я'|'А'..='Я'|'ё'|'Ё'))
            .count();
        let other = s
            .chars()
            .filter(|c| c.is_alphabetic())
            .count()
            .saturating_sub(c);
        (c, other)
    };
    let (a, b) = texts
        .iter()
        .map(|s| script(s))
        .fold((0, 0), |(a, b), (x, y)| (a + x, b + y));
    let probe = texts
        .iter()
        .enumerate()
        .max_by_key(|(_, s)| {
            let (c, o) = script(s);
            if a >= b {
                (c >= o, c + o)
            } else {
                (o > c, c + o)
            }
        })?
        .0;
    let mut answers = vec![None; texts.len()];
    let mut source = None;
    let target = if let Some(to) = to {
        to
    } else {
        match service.selection(&texts[probe], from, None, &active, deadline) {
            Ok((answer, dst)) if answer.text.len() <= MAX_RESULT_BYTES => {
                source = answer.source.filter(valid_source);
                if active() {
                    part(probe, Some(&answer.text), dst);
                }
                answers[probe] = Some(answer.text);
                dst
            }
            _ => service.selection_target(&texts[probe], from),
        }
    };
    let index = std::sync::atomic::AtomicUsize::new(0);
    let known = answers[probe].is_some().then_some(probe);
    let replies = std::thread::scope(|s| {
        let workers: Vec<_> = (0..CONCURRENT_REQUESTS.min(texts.len()))
            .map(|_| {
                s.spawn(|| {
                    let mut out = vec![];
                    while active() && Instant::now() < deadline {
                        let i = index.fetch_add(1, Ordering::Relaxed);
                        let Some(text) = texts.get(i) else {
                            break;
                        };
                        if known == Some(i) || already.get(i) == Some(&true) {
                            continue;
                        }
                        let reply = service
                            .selection(text, from, Some(target), &active, deadline)
                            .ok()
                            .map(|r| r.0)
                            .filter(|a| a.text.len() <= MAX_RESULT_BYTES);
                        if active() {
                            part(i, reply.as_ref().map(|a| a.text.as_str()), target);
                            out.extend(reply.map(|a| (i, a)));
                        }
                    }
                    out
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap_or_default())
            .collect::<Vec<_>>()
    });
    let mut sources = std::collections::BTreeMap::<String, usize>::new();
    if let Some(s) = source {
        saturating_add_source(&mut sources, s, texts[probe].len());
    }
    for (i, answer) in replies {
        if let Some(s) = answer.source.filter(valid_source) {
            saturating_add_source(&mut sources, s, texts[i].len());
        }
        answers[i] = Some(answer.text);
    }
    let source = sources.into_iter().max_by_key(|(_, n)| *n).map(|(s, _)| s);
    answers
        .iter()
        .any(Option::is_some)
        .then_some((answers, source, target))
}
fn saturating_add_source(
    map: &mut std::collections::BTreeMap<String, usize>,
    source: String,
    len: usize,
) {
    let n = map.entry(source).or_default();
    *n = n.saturating_add(len);
}

impl App {
    pub(crate) fn run_translation(&mut self) {
        let Some(p) = self.st.snap.as_mut().and_then(|s| s.translation.as_mut()) else {
            return;
        };
        if matches!(p.phase, Phase::Ocr | Phase::Sending) {
            return;
        }
        let retry = !p.answers.is_empty();
        if retry && p.missing == 0 {
            return;
        }
        let (from, to, cached) = (
            p.from,
            if retry { p.used.or(p.to) } else { p.to },
            p.original.clone(),
        );
        let already = if retry {
            p.answers.iter().map(Option::is_some).collect()
        } else {
            Vec::new()
        };
        let token = p.begin(retry);
        let slot = if cached.is_empty() {
            match OcrSlot::acquire() {
                Some(s) => Some(s),
                None => {
                    self.on_snap_translation(Update { token, result: Message::Error(l("предыдущее OCR останавливается · повтори", "previous OCR stopping · retry").into()) });
                    return;
                }
            }
        } else { None };
        let img = if cached.is_empty() {
            match self.snap_pixels() {
                Some(i) => Some(i),
                None => {
                    self.on_snap_translation(Update {
                        token,
                        result: Message::Error(
                            l(
                                "не удалось прочитать выделение",
                                "could not read the selection",
                            )
                            .into(),
                        ),
                    });
                    return;
                }
            }
        } else {
            None
        };
        // Не клонируем посторонние настройки и не открываем историю.
        let mut cfg = hikari_launch::Config::default();
        if let Some(v) = self.st.set.launcher.get("translate") {
            cfg.providers.insert("translate".into(), v.clone());
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let active = || token.load(Ordering::Acquire);
            let send = |result| {
                if active() {
                    let _ = tx.send(Msg::SnapTranslation(Update {
                        token: token.clone(),
                        result,
                    }));
                }
            };
            let texts = if let Some(img) = img {
                if !active() {
                    return;
                }
                let img = image::DynamicImage::ImageRgba8(img);
                let mut recognized = match crate::ocr::recognize_with(&img, from.map(|f| f.code), &active) {
                    Ok(Some(s)) if !s.local.is_empty() || !s.sections.is_empty() => s,
                    Ok(_) => {
                        send(Message::Error(
                            l(
                                "нет текста для перевода · попробуй другую область или язык",
                                "no text to translate · try another region or language",
                            )
                            .into(),
                        ));
                        return;
                    }
                    Err(pack) => {
                        send(Message::Error(crate::tf!("нет языка OCR: {} · выбери другой или установи пакет Tesseract","missing OCR language: {} · select another or install the Tesseract pack",pack)));
                        return;
                    }
                };
                if !active() {
                    return;
                }
                let limited = recognized.bound_sections(MAX_SECTIONS, MAX_CHARS, MAX_SECTION_CHARS);
                if recognized.sections.is_empty() {
                    send(Message::Read(vec![], vec![], Source { size: (img.width(), img.height()), local: recognized.local, words: vec![] }, limited));
                    send(Message::Error(
                        l(
                            "текста для перевода нет · оригинал можно выделить и скопировать",
                            "no translatable text · select or copy the original",
                        )
                        .into(),
                    ));
                    return;
                }
                let src = img.as_rgba8().unwrap();
                // One memory budget for all runs across the selection, independent of how many replies.
                let pixels: usize = recognized
                    .sections
                    .iter()
                    .flat_map(|s| &s.spans)
                    .map(|r| (r.w as usize + 14) * (r.h as usize + 14))
                    .sum();
                let scale = (1_200_000. / pixels.max(1) as f64).sqrt().min(1.0);
                let previews = recognized
                    .sections
                    .iter()
                    .map(|s| Preview::with_scale(src, &s.spans, &recognized.guards, scale))
                    .collect();
                let mut texts = vec![];
                let mut words = vec![];
                for section in recognized.sections {
                    texts.push(section.request_text().into_owned());
                    words.push(section.words);
                }
                send(Message::Read(
                    texts.clone(),
                    previews,
                    Source {
                        local: recognized.local,
                        size: src.dimensions(),
                        words,
                    },
                    limited,
                ));
                texts
            } else {
                cached
            };
            drop(slot);
            if !active() {
                return;
            }
            let service = match translate::configured(&cfg) {
                Ok(Some(s)) => s,
                Ok(None) => {
                    send(Message::Error(
                        l(
                            "переводчик выключен в настройках лаунчера",
                            "translator disabled in launcher settings",
                        )
                        .into(),
                    ));
                    return;
                }
                Err(_) => {
                    send(Message::Error(
                        l(
                            "проверь настройки сервиса перевода",
                            "check translation service settings",
                        )
                        .into(),
                    ));
                    return;
                }
            };
            let done = translate_sections(
                &service,
                &texts,
                from,
                to,
                active,
                &already,
                |i, text, dst| {
                    send(Message::Part(i, text.map(str::to_owned), dst));
                },
            );
            match done {
                Some((_, src, _)) => send(Message::Finished(src, true)),
                None => send(Message::Finished(None, false)),
            }
        });
        self.dirty(&SKind::Snap);
    }

    pub(crate) fn on_snap_translation(&mut self, u: Update) {
        let Some(p) = self
            .st
            .snap
            .as_mut()
            .and_then(|s| s.translation.as_mut())
            .filter(|p| p.current(&u.token))
        else {
            return;
        };
        match u.result {
            Message::Read(t, previews, source, limited) => {
                p.previews = previews;
                p.original_full = source.full_text();
                p.source = source;
                p.invalidate_text();
                p.answers = vec![None; t.len()];
                p.held.clear();
                p.show_original = t.is_empty();
                p.original = t;
                p.limited = limited;
                p.collect_ready();
                p.phase = Phase::Sending;
            }
            Message::Part(i, text, dst) => {
                if p.answers.get(i).is_some_and(Option::is_none) {
                    if text.is_some() {
                        p.used = Some(dst);
                    }
                    p.held.insert(i, text);
                    p.epoch = p.epoch.wrapping_add(1);
                    p.release(false);
                }
            }
            Message::Finished(src, new) => {
                p.release(true);
                if new || !p.translated.is_empty() {
                    // При повторе сервис видит только пропуски, а не весь документ.
                    p.detected = p.detected.take().or(src);
                    p.phase = Phase::Done;
                    p.epoch = p.epoch.wrapping_add(1);
                    p.collect_ready();
                } else {
                    p.phase = Phase::Failed(
                        l(
                            "сервис не вернул перевод · попробуй ещё раз",
                            "no translation returned · try again",
                        )
                        .into(),
                    );
                }
                p.cancel();
            }
            Message::Error(e) => {
                p.release(true);
                p.phase = Phase::Failed(e);
                p.cancel();
            }
        }
        self.dirty(&SKind::Snap);
    }

    pub(crate) fn on_snap_copied(&mut self, id: Arc<()>, ok:bool) {
        if let Some(p) = self.st.snap.as_mut().and_then(|s| s.translation.as_mut()).filter(|p| Arc::ptr_eq(&p.copy_id, &id)) {
            p.copied = Some(ok); self.dirty(&SKind::Snap);
        }
    }
    pub(crate) fn translate_btn(&mut self, a: &str) {
        let Some(sn) = self.st.snap.as_mut() else {
            return;
        };
        let Some(p) = sn.translation.as_mut() else {
            return;
        };
        match a {
            "tr-back" => {
                sn.translation = None;
            }
            "tr-run" => {
                p.picker = None;
                self.run_translation();
            }
            "tr-from" | "tr-to" => {
                let pick = if a == "tr-from" {
                    Picker::From
                } else {
                    Picker::To
                };
                p.picker = if p.picker == Some(pick) {
                    None
                } else {
                    Some(pick)
                };
                let lang = if pick == Picker::From { p.from } else { p.to };
                p.page = lang
                    .and_then(|lang| LANGS.iter().position(|k| k == lang))
                    .unwrap_or(0)
                    / PAGE;
            }
            "tr-dismiss" => p.picker = None,
            "tr-prev" => p.scroll(-1),
            "tr-next" => p.scroll(1),
            "tr-up" => p.scroll(-3),
            "tr-down" => p.scroll(3),
            "tr-copy" => {
                if let Some(text) = p.copy_text() {
                    p.copy_id = Arc::new(()); let id = p.copy_id.clone(); let tx = self.tx.clone();
                    std::thread::spawn(move || { let _ = tx.send(Msg::SnapCopied(id, crate::launcher::copy_text(&text))); });
                }
            }
            "tr-full" if !p.full_text().is_empty() => {
                p.full = !p.full;
                p.line = 0;
            }
            "tr-original" if !p.original_full.is_empty() && !p.original.is_empty() => {
                p.show_original = !p.show_original;
                p.invalidate_text();
                p.line = 0;
            }
            _ if p.picking() && (a == "tr-auto" || LANGS.iter().any(|k| k.code == a)) => {
                let lang = languages::by_code(a);
                let changed = if p.picker == Some(Picker::From) {
                    if p.from != lang {
                        p.from = lang;
                        p.original.clear();
                        p.original_full.clear();
                        p.source = Default::default();
                        p.previews.clear();
                        true
                    } else {
                        false
                    }
                } else if p.to != lang {
                    p.to = lang;
                    true
                } else {
                    false
                };
                if changed {
                    p.clear_answer();
                }
                p.picker = None;
            }
            _ => {}
        }
        self.dirty(&SKind::Snap);
    }
}

fn lang_name(lang: &Lang) -> &str {
    l(lang.ru, lang.en)
}

/// Prefer below, then above; if the selection covers the monitor, overlay its bottom edge.
fn place(sel: R, w: i32, h: i32, height: i32) -> R {
    let width = (w - 12).clamp(1, 604);
    let height = height.min((h - 12).max(1));
    let x = (sel.x + (sel.w - width) / 2).clamp(6, (w - width - 6).max(6));
    let y = if sel.bottom() + 8 + height <= h - 6 {
        sel.bottom() + 8
    } else if sel.y - 8 - height >= 6 {
        sel.y - 8 - height
    } else {
        (sel.bottom() - height - 8).clamp(6, (h - height - 6).max(6))
    };
    R::new(x, y, width, height)
}

fn panel_rect(anchor: R, pos: Option<(i32, i32)>, w: i32, h: i32) -> R {
    let Some((x, y)) = pos else {
        return anchor;
    };
    R::new(
        x.clamp(6, (w - anchor.w - 6).max(6)),
        y.clamp(6, (h - anchor.h - 6).max(6)),
        anchor.w,
        anchor.h,
    )
}

pub fn draw(ui: &mut Ui, p: &Panel, sel: R, w: i32, h: i32) {
    let t = ui.t;
    let compact = w < 510;
    let toolbar = if compact { 72 } else { 38 };
    let progress;
    let status = match &p.phase {
        Phase::Ready => l(
            "нажми «Перевести», чтобы применить языки",
            "press Translate to apply the selected languages",
        ),
        Phase::Ocr => l(
            "распознаю текст… (авто: английский/русский; для остальных выбери язык)",
            "recognising text… (auto: English/Russian; choose other languages manually)",
        ),
        Phase::Sending => {
            progress = crate::tf!(
                "перевожу блоки · {}/{}",
                "translating blocks · {}/{}",
                p.answers.len().saturating_sub(p.missing),
                p.answers.len()
            );
            progress.as_str()
        }
        Phase::Failed(e) => e.as_str(),
        Phase::Done if p.missing > 0 => l(
            "часть блоков не переведена · можно повторить",
            "some blocks were not translated · retry available",
        ),
        Phase::Done if p.limited => l(
            "показана часть текста · остальное выдели отдельно",
            "partial text shown · select the rest separately",
        ),
        Phase::Done => "",
    };
    let ready = !p.translated.is_empty();
    let can_read = !p.full_text().is_empty();
    let mut overflow = false;
    let mut hits = p.hits.borrow_mut();
    let build_hits = hits.0 != p.epoch || hits.1 != Some(sel);
    if build_hits {
        hits.0 = p.epoch;
        hits.1 = Some(sel);
        hits.2.clear();
    }
    if p.show_original {
        if build_hits {
            p.source.rows(sel, &mut hits.2, None);
        }
    } else {
        for (i, ((v, answer), source)) in p
            .previews
            .iter()
            .zip(&p.answers)
            .zip(&p.original)
            .enumerate()
        {
            if let Some(answer) = answer {
                if answer.trim() == source.trim() {
                    if build_hits {
                        p.source.rows(sel, &mut hits.2, Some(i));
                    }
                } else {
                    overflow |= v.draw(ui, sel, answer, i, build_hits.then_some(&mut hits.2));
                }
            } else if build_hits {
                p.source.rows(sel, &mut hits.2, Some(i));
            }
        }
    }
    for r in p.selection.boxes(&hits.2) {
        ui.cv.fill(r.inter(&sel), t.ember.alpha(0.39));
    }
    drop(hits);
    let body = if can_read && p.full {
        p.full_text()
    } else {
        status
    };
    let width = (w - 12).clamp(1, 604);
    let line_h = (ui.f.line(PX) + 2).max(15);
    let mut wrapped = p.wrapped.borrow_mut();
    let transient;
    let lines: &[String] = if p.picking() || body.is_empty() {
        &[]
    } else if can_read && p.full {
        if wrapped.as_ref().is_none_or(|(w, _)| *w != width) {
            *wrapped = Some((width, ui.f.wrap(PX, body, (width - 48).max(1), usize::MAX)));
        }
        &wrapped.as_ref().unwrap().1
    } else {
        transient = ui.f.wrap(PX, body, (width - 48).max(1), 8);
        &transient
    };
    let capacity = ((h - toolbar - 48) / line_h).clamp(1, 7) as usize;
    let visible = lines.len().min(capacity);
    p.max_line.set(lines.len().saturating_sub(visible));
    let skip = p.line.min(p.max_line.get());
    let picker_rows = 3;
    let body_h = if p.picking() {
        42 + picker_rows * 30
    } else {
        if status.is_empty() && !p.full {
            32
        } else {
            36 + line_h * visible.max(1) as i32
        }
    };
    let r = panel_rect(place(sel, w, h, toolbar + body_h + 4), p.pos, w, h);
    p.rect.set(Some(r));
    crate::soft::float(ui, r, 20);
    ui.cv.push_clip(r);
    ui.zone(r, Act::SnapBtn("none"), Cur::Default);
    let button = |ui: &mut Ui,
                  x: i32,
                  y: i32,
                  width: i32,
                  name: &str,
                  icon: &str,
                  action: &'static str,
                  tone: Tone,
                  on: bool| {
        let b = R::new(x, y, width.max(1), 26);
        ui.cv.push_clip(b);
        ui.button(b, name, icon, tone, false, on, Act::SnapBtn(action));
        ui.cv.pop_clip();
    };
    let x = r.x + 6;
    let y = r.y + 6;
    let inner = r.w - 12;
    let grip = R::new(x, y, 18, 26);
    let hot = ui.hover(grip) || p.gripping();
    crate::soft::grip(ui, grip, hot);
    ui.zone(grip, Act::SnapBtn("tr-grip"), Cur::Grab);
    let first = grip.right() + 3;
    let langs_width = inner - (first - x);

    let source = if let Some(lang) = p.from {
        lang_name(lang)
    } else if compact {
        l("Авто", "Auto")
    } else {
        l("Определить язык", "Detect language")
    };
    let target =
        p.to.or(p.used)
            .map(lang_name)
            .unwrap_or(l("По тексту", "Automatic"));
    let picker_width = if compact {
        (langs_width - 24).max(2)
    } else {
        (langs_width - 265).max(60)
    };
    let a = if compact {
        picker_width / 2
    } else {
        (ui.w(PX, source) + 29).clamp(picker_width / 2, picker_width * 3 / 5)
    };
    let b = picker_width - a;
    button(
        ui,
        first,
        y,
        a,
        source,
        "down",
        "tr-from",
        Tone::Plain,
        true,
    );
    ui.text_center(PX, R::new(first + a, y, 24, 26), "→", t.text_dim);
    button(
        ui,
        first + a + 24,
        y,
        b,
        target,
        "down",
        "tr-to",
        Tone::Plain,
        true,
    );
    let (ax, ay, aw) = if compact {
        (x, y + 34, inner)
    } else {
        (first + a + 24 + b + 5, y, langs_width - a - 24 - b - 5)
    };
    let back = 26;
    let gap = 4;
    let copy = (aw - back - 2 * gap) * 46 / 100;
    let run = aw - back - copy - 2 * gap;
    let busy = matches!(p.phase, Phase::Ocr | Phase::Sending);
    button(
        ui,
        ax,
        ay,
        run,
        if !busy && p.missing > 0 {
            l("Повторить", "Retry")
        } else {
            l("Перевести", "Translate")
        },
        "",
        "tr-run",
        Tone::Primary,
        !busy && (!ready || p.missing > 0),
    );
    let copied = match p.copied {
        Some(true) => l("Скопировано", "Copied"),
        Some(false) => l("Ошибка", "Failed"),
        None => l("Копировать", "Copy"),
    };
    button(
        ui,
        ax + run + gap,
        ay,
        copy,
        copied,
        "",
        "tr-copy",
        Tone::Plain,
        can_read || p.selection.has_range(),
    );
    button(
        ui,
        ax + aw - back,
        ay,
        back,
        "",
        "left",
        "tr-back",
        Tone::Plain,
        true,
    );
    let y = r.y + toolbar + 4;
    if let Some(pick) = p.picker {
        let page = p.page;
        let half = (inner - 4) / 2;
        let auto = if pick == Picker::From {
            l("Авто · OCR рус/англ", "Auto · OCR EN/RU")
        } else {
            l("По тексту", "Automatic")
        };
        button(
            ui,
            x,
            y + 3,
            (inner - 104).max(10),
            auto,
            "",
            "tr-auto",
            Tone::Plain,
            true,
        );
        button(
            ui,
            x + inner - 96,
            y + 3,
            28,
            "",
            "left",
            "tr-prev",
            Tone::Ghost,
            page > 0,
        );
        ui.text_center(
            PX,
            R::new(x + inner - 70, y + 3, 42, 26),
            &format!("{}/{}", page + 1, LANGS.len().div_ceil(PAGE)),
            t.text_dim,
        );
        button(
            ui,
            x + inner - 28,
            y + 3,
            28,
            "",
            "right",
            "tr-next",
            Tone::Ghost,
            (page + 1) * PAGE < LANGS.len(),
        );
        let chosen = if pick == Picker::From { p.from } else { p.to };
        for (i, lang) in LANGS.iter().skip(page * PAGE).take(PAGE).enumerate() {
            let xx = x + (i % 2) as i32 * (half + 4);
            button(
                ui,
                xx,
                y + 34 + (i / 2) as i32 * 30,
                half,
                lang_name(lang),
                if chosen == Some(lang) { "check" } else { "" },
                lang.code,
                Tone::Plain,
                true,
            );
        }
    } else {
        let title = if p.show_original {
            l("Оригинал", "Original")
        } else {
            l("Перевод", "Translation")
        };
        let meta = if overflow && !p.full && matches!(p.phase, Phase::Done) {
            l("не всё уместилось", "not all text fits").into()
        } else if p.from.is_none() {
            p.detected
                .as_deref()
                .map(|s| {
                    format!(
                        "{title} · {}: {}",
                        l("определён", "detected"),
                        languages::by_code(s).map(lang_name).unwrap_or(s)
                    )
                })
                .unwrap_or_else(|| title.into())
        } else {
            title.into()
        };
        ui.text_in(
            PX,
            R::new(
                x + 5,
                y + 3,
                (inner
                    - if can_read {
                        230
                    } else if !p.original.is_empty() {
                        115
                    } else {
                        10
                    })
                .max(8),
                23,
            ),
            &meta,
            t.ember,
        );
        if !p.original.is_empty() {
            button(
                ui,
                x + inner - 110,
                y,
                110,
                if p.show_original {
                    l("К переводу", "Translation")
                } else {
                    l("Оригинал", "Original")
                },
                "",
                "tr-original",
                Tone::Ghost,
                true,
            );
        }
        if can_read {
            button(
                ui,
                x + inner - 224,
                y,
                110,
                if p.full {
                    l("Свернуть", "Collapse")
                } else {
                    l("Весь текст", "Full text")
                },
                "",
                "tr-full",
                if overflow && !p.full {
                    Tone::Primary
                } else {
                    Tone::Ghost
                },
                true,
            );
        }
        let fg = if matches!(p.phase, Phase::Failed(_)) && !p.show_original {
            t.ember
        } else {
            t.text
        };
        for (i, s) in lines.iter().skip(skip).take(visible).enumerate() {
            // Raw OCR / provider content is not a shell label for i18n substitution.
            if overlay::draw_complex(ui, R::new(x+5,y+29+i as i32*line_h,inner-28,line_h),s,fg) { continue; }
            ui.cv.text_in(
                ui.f,
                PX,
                R::new(x + 5, y + 29 + i as i32 * line_h, inner - 28, line_h),
                s,
                fg,
            );
        }
        if p.max_line.get() > 0 {
            button(
                ui,
                x + inner - 22,
                y + 26,
                22,
                "",
                "up",
                "tr-up",
                Tone::Ghost,
                skip > 0,
            );
            button(
                ui,
                x + inner - 22,
                (r.bottom() - 32).max(y + 51),
                22,
                "",
                "down",
                "tr-down",
                Tone::Ghost,
                skip < p.max_line.get(),
            );
        }
    }
    ui.cv.pop_clip();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn answers_open_from_top_to_bottom() {
        let mut p = Panel::default();
        p.original = vec!["x".into(); 4];
        p.answers = vec![None; 4];
        let mut got = |i: usize, t: Option<&str>| {
            p.held.insert(i, t.map(str::to_owned));
            p.release(false);
            p.answers.iter().map(|a| a.as_deref().unwrap_or("-")).collect::<String>()
        };
        // середина пришла первой — ждёт верха
        assert_eq!(got(2, Some("c")), "----");
        assert_eq!(got(0, Some("a")), "a---");
        // второй кусок не перевёлся: остальных он не держит
        assert_eq!(got(1, None), "a-c-");
        assert_eq!(got(3, Some("d")), "a-cd");
        let mut p = Panel::default();
        p.original = vec!["x".into(); 2];
        p.answers = vec![None; 2];
        p.held.insert(1, Some("b".into()));
        p.release(true);
        assert_eq!(p.answers, [None, Some("b".to_owned())]);
    }
    #[test]
    fn replies_keep_section_indices_and_the_same_target_even_out_of_order() {
        use std::{
            io::{BufRead, BufReader, Read, Write},
            net::TcpListener,
        };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let provider = std::thread::spawn(move || {
            std::thread::scope(|s| {
                for _ in 0..3 {
                    let (mut client, _) = listener.accept().unwrap();
                    s.spawn(move || {
                        client.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                        let mut r=BufReader::new(&mut client);
                        let mut size=0;
                        loop {
                            let mut line=String::new();
                            assert_ne!(0,r.read_line(&mut line).unwrap());
                            if line=="\r\n" {break;}
                            if let Some((key,value))=line.split_once(':') {
                                if key.eq_ignore_ascii_case("content-length"){size=value.trim().parse().unwrap();}
                            }
                        }
                        let mut body=vec![0;size];
                        r.read_exact(&mut body).unwrap();
                        let v:serde_json::Value=serde_json::from_slice(&body).unwrap();
                        assert_eq!(v["target"],"en");
                        let (status,response)=match v["q"].as_str().unwrap() {
                            "Первый длинный абзац для проверки авто" =>("200 OK",r#"{"translatedText":"First, now with another line\nSecond line","detectedLanguage":{"language":"ru"}}"#),
                            "short English" => ("503 Unavailable","unavailable"),
                            "коротко" => ("200 OK",r#"{"translatedText":"Third section","detectedLanguage":{"language":"ru"}}"#),
                            unknown=>panic!("unexpected fixture {unknown:?}"),
                        };
                        if status.starts_with("503"){std::thread::sleep(Duration::from_millis(100));}
                        write!(client,"HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{response}",response.len()).unwrap();
                    });
                }
            });
        });
        let cfg=hikari_launch::Config::from_json(&serde_json::json!({"translate":{"backends":["libretranslate"],"libretranslate":{"url":url}}})).unwrap();
        let service = translate::configured(&cfg).unwrap().unwrap();
        let texts = [
            "Первый длинный абзац для проверки авто",
            "short English",
            "коротко",
        ]
        .map(str::to_owned); // i18n-ok: OCR fixture
        let (answers, src, target) =
            translate_sections(&service, &texts, None, None, || true, &[], |_, _, _| {}).unwrap();
        assert_eq!(target.code, "en");
        assert_eq!(src.as_deref(), Some("ru"));
        assert_eq!(
            answers.iter().map(Option::as_deref).collect::<Vec<_>>(),
            [
                Some("First, now with another line\nSecond line"),
                None,
                Some("Third section")
            ]
        );
        provider.join().unwrap();
    }

    #[test]
    fn diverse_semantic_blocks_survive_failures_reordering_and_retry() {
        use std::{io::{BufRead, BufReader, Read, Write}, net::TcpListener, sync::mpsc};

        #[derive(serde::Deserialize)]
        struct Example {
            id: String,
            lang: String,
            source: String,
            russian: String,
            anchors: Vec<Anchor>,
        }
        #[derive(serde::Deserialize)]
        struct Anchor {
            source: String,
            russian: String,
        }

        let examples: Vec<Example> =
            serde_json::from_str(include_str!("snaptranslate/semantic_fixtures.json")).unwrap();
        let texts: Vec<String> = examples.iter().map(|e| e.source.clone()).collect();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let cfg = hikari_launch::Config::from_json(&serde_json::json!({"translate":{
            "backends":["libretranslate"],
            "libretranslate":{"url":url},
            "timeout_ms":5000
        }})).unwrap();
        let service = translate::configured(&cfg).unwrap().unwrap();
        let (unblock, blocked) = mpsc::channel::<()>();
        let blocked = std::sync::Mutex::new(blocked);
        let deliveries = std::sync::Mutex::new(Vec::new());
        let target = languages::by_code("ru");
        let (first, retry) = std::thread::scope(|scope| {
            let mock = scope.spawn(|| {
                let failures = std::sync::atomic::AtomicUsize::new(0);
                std::thread::scope(|servers| {
                    for _ in 0..=examples.len() {
                        let until = Instant::now() + Duration::from_secs(8);
                        let mut client = loop {
                            match listener.accept() {
                                Ok((stream, _)) => break stream,
                                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock
                                    && Instant::now() < until => {
                                    std::thread::sleep(Duration::from_millis(5));
                                }
                                Err(e) => panic!("missing request: {e}"),
                            }
                        };
                        client.set_nonblocking(false).unwrap();
                        let (examples, blocked, failures) = (&examples, &blocked, &failures);
                        servers.spawn(move || {
                            client.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                            let mut reader = BufReader::new(&mut client);
                            let mut size = None;
                            loop {
                                let mut line = String::new();
                                assert_ne!(0, reader.read_line(&mut line).unwrap());
                                if line == "\r\n" { break; }
                                if let Some((key, value)) = line.split_once(':') {
                                    if key.eq_ignore_ascii_case("content-length") {
                                        size = Some(value.trim().parse::<usize>().unwrap());
                                    }
                                }
                            }
                            let mut bytes = vec![0; size.unwrap()];
                            reader.read_exact(&mut bytes).unwrap();
                            let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                            assert_eq!(body["target"], "ru");
                            assert_eq!(body["source"], "auto");
                            assert_eq!(body.as_object().unwrap().len(), 5);
                            let request = body["q"].as_str().unwrap();
                            let index = examples.iter().position(|e| e.source == request).unwrap();
                            if index == 0 {
                                blocked.lock().unwrap().recv_timeout(Duration::from_secs(3)).unwrap();
                            }
                            let (status, data) = if index == 1 && failures.fetch_add(1, Ordering::Relaxed) == 0 {
                                ("503 Unavailable", "temporary failure".to_owned())
                            } else {
                                ("200 OK", serde_json::json!({
                                    "translatedText": examples[index].russian,
                                    "detectedLanguage": {"language": examples[index].lang}
                                }).to_string())
                            };
                            write!(client, "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{data}", data.len()).unwrap();
                        });
                    }
                });
            });
            let first = translate_sections(&service, &texts, None, target, || true, &[], |i, _, _| {
                deliveries.lock().unwrap().push(i);
                if i == 2 { unblock.send(()).unwrap(); }
            }).unwrap().0;
            assert_eq!(first[0].as_deref(), Some(examples[0].russian.as_str()));
            assert!(first[1].is_none());
            let already: Vec<_> = first.iter().map(Option::is_some).collect();
            let retry = translate_sections(&service, &texts, None, target, || true, &already, |i, _, _| {
                assert_eq!(i, 1, "retry must only send the failed block");
            }).unwrap().0;
            mock.join().unwrap();
            (first, retry)
        });
        let deliveries = deliveries.into_inner().unwrap();
        assert!(deliveries.iter().position(|i| *i == 2).unwrap() <
            deliveries.iter().position(|i| *i == 0).unwrap());

        let mut panel = Panel::default();
        panel.original = texts;
        panel.answers = first;
        panel.phase = Phase::Done;
        panel.collect_ready();
        let partial = panel.copy_text().unwrap();
        assert!(partial.contains(&examples[1].source));
        assert!(partial.contains(l("[Без перевода]", "[Untranslated]")));
        panel.answers[1] = retry[1].clone();
        panel.collect_ready();
        let got = panel.copy_text().unwrap();
        assert_eq!(got, examples.iter().map(|e| e.russian.as_str()).collect::<Vec<_>>().join("\n\n"));
        for e in examples {
            for a in e.anchors {
                assert!(e.source.contains(&a.source), "{}: missing source anchor", e.id);
                assert!(got.contains(&a.russian), "{}: missing target anchor", e.id);
            }
        }
    }

    #[test]
    fn drag_preserves_pointer_offset_and_clamps_taller_menus() {
        let sel = R::new(89, 101, 93, 76);
        let mut p = Panel::default();
        p.rect.set(Some(R::new(80, 120, 308, 90)));
        p.start_grip(96., 132.);
        p.move_grip(500., 415.);
        assert_eq!(p.pos, Some((484, 403)));
        let normal = panel_rect(place(sel, 640, 480, 108), p.pos, 640, 480);
        let picker = panel_rect(place(sel, 640, 480, 220), p.pos, 640, 480);
        assert!(normal.right() <= 634 && normal.bottom() <= 474);
        assert_eq!(normal.x, picker.x);
        assert_eq!(normal.bottom(), picker.bottom());
        p.end_grip();
        p.move_grip(40., 40.);
        assert_eq!(p.pos, Some((484, 403)));
    }
    #[test]
    fn full_copy_uses_provider_answer_not_abbreviated_overlay() {
        let a = "Подарочные подписки на неделю";
        let b = "Первые участники…"; // Многоточие реально прислал провайдер.
        let mut p = Panel::default();
        p.answers = vec![Some(a.into()), Some(b.into())];
        p.collect_ready();
        assert_eq!(
            p.copy_text().as_deref(),
            Some("Подарочные подписки на неделю\n\nПервые участники…")
        );
    }

    #[test]
    fn changing_languages_clears_all_answers_but_can_reuse_geometry() {
        let mut p = Panel::default();
        p.original = vec!["one".into(), "two".into()];
        p.answers = vec![Some("old translation".into()), None];
        p.used = languages::by_code("fr");
        p.collect_ready();
        p.begin(true);
        assert!(p.answers[0].is_some());
        p.begin(false);
        assert!(p.translated.is_empty() && p.used.is_none());
        assert_eq!(p.answers, vec![None, None]);
        assert_eq!(p.missing, 2);
    }
    #[test]
    fn partial_copy_keeps_missing_block_in_order_until_retry_succeeds() {
        let mut p = Panel::default();
        p.original = ["un", "Nick 17:45: 9 €", "trois"].map(str::to_owned).into();
        p.answers = vec![Some("one".into()), None, Some("three".into())];
        p.phase = Phase::Done;
        p.collect_ready();
        let marker = l("[Без перевода]", "[Untranslated]");
        assert_eq!(p.copy_text().unwrap(), format!("one\n\n{marker}\nNick 17:45: 9 €\n\nthree"));
        assert_eq!(p.missing, 1);
        p.answers[1] = Some("Nick 17:45: €9".into());
        p.collect_ready();
        assert_eq!(p.missing, 0);
        assert_eq!(p.copy_text().unwrap(), "one\n\nNick 17:45: €9\n\nthree");
        p.answers.fill(None);
        p.collect_ready();
        assert!(p.copy_text().is_none()); // ошибку всего запроса не выдаём за перевод
    }

    #[test]
    fn full_original_and_copy_share_same_ocr_text_even_after_provider_fails() {
        let mut p = Panel::default();
        let word = |s: &str| crate::ocr::WordBox {
            text:s.to_owned(), bounds: R::new(0, 0, 10, 10),
        };
        p.source.local = vec![vec![word("Nick"), word("18:07")], vec![word("Hola")]];
        p.original_full = p.source.full_text();
        p.translated = "Hello".into();
        p.full = true;
        assert_eq!(p.full_text(), "Hello");
        p.show_original = true;
        p.wrapped.replace(Some((400, vec!["Hello".into()])));
        p.invalidate_text();
        assert!(p.wrapped.borrow().is_none());
        assert_eq!(p.full_text(), "Nick 18:07\nHola");
        assert_eq!(p.copy_text().unwrap(), p.full_text());
        p.translated.clear();
        assert_eq!(p.copy_text().unwrap(), p.full_text());
    }

    #[test]
    fn closing_or_restarting_rejects_late_answers() {
        let mut p = Panel::default();
        let a = p.begin(false);
        assert!(p.current(&a));
        let b = p.begin(false);
        assert!(!p.current(&a));
        assert!(p.current(&b));
        drop(p);
        assert!(!b.load(Ordering::Acquire));
        let mut next = Panel::default();
        next.begin(false);
        assert!(!next.current(&a));
    }
    #[test]
    fn layout_is_within_monitor_even_at_corners_and_for_fullscreen() {
        for (w, h) in [(320, 240), (640, 480), (1920, 1080)] {
            for s in [
                R::new(0, 0, w, h),
                R::new(w - 82, h - 41, 81, 40),
                R::new(2, 2, 60, 30),
            ] {
                let r = place(s, w, h, 176);
                assert!(r.x >= 0 && r.right() <= w && r.y >= 0 && r.bottom() <= h);
            }
        }
        let s = R::new(60, 710, 400, 80);
        assert!(place(s, 1200, 820, 170).bottom() < s.y);
    }
}
