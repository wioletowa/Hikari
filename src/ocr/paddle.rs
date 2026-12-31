// Русский и английский текст со снимка — моделями PaddleOCR (PP-OCRv5 mobile, Apache-2.0) через
// системный onnxruntime. Одна сеть находит строки, две читают их: славянская (кириллица и латиница)
// и английская. Славянская в смешанной строке путает двойников («docker» → «доскег»), поэтому слово,
// в котором она не уверена, перечитывается отдельно, без соседей, и сверяется с английской.
// Считает отдельный процесс (`hikari ocr-words`), как у вырезки обоев: шелл не держит модели в памяти,
// а сбой библиотеки его не роняет — тогда текст читает tesseract. Наружу — та же таблица, что у него.
// i18n: inline pairs

use crate::app::{App, Msg, SKind};
use crate::cutout::{models_dir, File};

pub const FILES: [File; 3] = [
    File { name: "ppocr5-det.onnx", url: "https://huggingface.co/PaddlePaddle/PP-OCRv5_mobile_det_onnx/resolve/main/inference.onnx", size: 4_826_518 },
    File { name: "ppocr5-eslav.onnx", url: "https://huggingface.co/PaddlePaddle/eslav_PP-OCRv5_mobile_rec_onnx/resolve/main/inference.onnx", size: 7_887_627 },
    File { name: "ppocr5-en.onnx", url: "https://huggingface.co/PaddlePaddle/en_PP-OCRv5_mobile_rec_onnx/resolve/main/inference.onnx", size: 7_848_423 },
];

pub fn have() -> bool {
    FILES
        .iter()
        .all(|f| std::fs::metadata(models_dir().join(f.name)).is_ok_and(|m| m.len() == f.size))
}

/// есть чем читать: модели скачаны и onnxruntime стоит
pub fn ready() -> bool {
    cfg!(feature = "snap") && have() && crate::cutout::runtime().is_some()
}

pub fn size() -> u64 {
    FILES.iter().map(|f| f.size).sum()
}

impl App {
    /// кнопки вкладки «скриншоты»: скачать и удалить модели
    pub fn ocr_click(&mut self, k: &str) {
        match k {
            "ocr_dl" if self.st.ocr_dl.is_none() => {
                self.st.ocr_dl = Some(0);
                self.st.ocr_err.clear();
                crate::cutout::fetch(self.tx.clone(), &FILES, Msg::OcrDl);
            }
            "ocr_del" => {
                for f in &FILES {
                    let _ = std::fs::remove_file(models_dir().join(f.name));
                }
            }
            _ => {}
        }
        self.dirty(&SKind::Settings);
    }

    pub fn ocr_dl(&mut self, got: Option<u64>, r: Result<(), String>) {
        self.st.ocr_dl = got;
        if let Err(e) = r {
            self.st.ocr_err = e;
        }
        self.dirty(&SKind::Settings);
    }
}

/// слово строки: текст, уверенность, начало и конец (доли ширины входа сети)
#[derive(Clone, Debug, PartialEq)]
struct Read {
    text: String,
    conf: f32,
    a: f32,
    b: f32,
}

fn cyr(c: char) -> bool {
    matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё') || foreign(c)
}
/// славянские, но не русские: в русском тексте — почти всегда испорченная латиница
fn foreign(c: char) -> bool {
    "іІїЇєЄґҐ".contains(c)
}
/// кириллица, которую с латиницей не спутать
fn strong(c: char) -> bool {
    "бджзйлфцчшщъыьэюяёБДЖЗИЙЛФЦЧШЩЪЫЬЭЮЯЁ".contains(c)
}
/// (есть кириллица, есть латиница, есть однозначная кириллица)
fn kind(t: &str) -> (bool, bool, bool) {
    (t.chars().any(cyr), t.chars().any(|c| c.is_ascii_alphabetic()), t.chars().any(strong))
}
fn swap(c: char, from: &str, to: &str) -> Option<char> {
    from.chars().position(|x| x == c).and_then(|i| to.chars().nth(i))
}
fn to_cyr(c: char) -> Option<char> {
    swap(c, "ABCEHKMOPTXaceopxykitbunrm", "АВСЕНКМОРТХасеорхукітьипгм") // i18n-ok
}
fn to_lat(c: char) -> Option<char> {
    swap(c, "АВСЕНКМОРТХасеорху", "ABCEHKMOPTXaceopxy") // i18n-ok
}
fn cyrillic(t: &str) -> String {
    t.chars().map(|c| to_cyr(c).unwrap_or(c)).collect()
}
/// каша регистра или цифра внутри слова: так английская сеть читает кириллицу («Own6ka», «ecTb»)
fn weird(t: &str) -> bool {
    let c: Vec<char> = t.chars().collect();
    let low = |i: usize| c.get(i).is_some_and(char::is_ascii_lowercase);
    let alpha = |i: usize| c.get(i).is_some_and(char::is_ascii_alphabetic);
    (0..c.len()).any(|i| {
        (low(i) && c.get(i + 1).is_some_and(char::is_ascii_uppercase) && !(low(i + 2) && low(i + 3)))
            || (alpha(i) && c.get(i + 1).is_some_and(char::is_ascii_digit) && alpha(i + 2))
    }) || (c.first().is_some_and(char::is_ascii_digit) && low(1) && low(2))
}
/// короткие русские слова из одних двойников: «на» → «Ha», «нет» → «HeT»
const SHORT: &str = " на не он но то от со во к в с о а у и нет она оно как так тот там вот нас вам мы ты вы ну та те мне все еще "; // i18n-ok
fn is_short(t: &str) -> bool {
    SHORT.contains(&format!(" {} ", t.to_lowercase()))
}

/// настоящее русское слово сеть читает почти без сомнений; ниже — похоже на двойников
const SURE: f32 = 0.97;

fn odd(t: &str) -> bool {
    let (c, l, _) = kind(t);
    (c && l) || t.chars().any(foreign)
}
fn doubtful(w: &Read) -> bool {
    odd(&w.text) || w.conf < SURE
}

fn pick(w: &Read, o: Option<&Read>) -> String {
    let (c, _, st) = kind(&w.text);
    if !c {
        return o.filter(|o| o.conf >= w.conf - 0.05).unwrap_or(w).text.clone();
    }
    if !doubtful(w) {
        return w.text.clone();
    }
    // латинская буква без кириллического двойника: слово английское
    let alien = w.text.chars().any(|c| c.is_ascii_alphabetic() && to_cyr(c).is_none());
    let lat: String = w.text.chars().map(|c| to_lat(c).unwrap_or(c)).collect();
    if alien && !kind(&lat).0 {
        return lat;
    }
    let need = if alien { 0.6 } else if st { 0.9 } else { 0.8 };
    if let Some(o) = o.filter(|o| !weird(&o.text) && o.conf >= need) {
        return o.text.clone();
    }
    if odd(&w.text) { cyrillic(&w.text) } else { w.text.clone() }
}

/// solo — то же слово, прочитанное славянской сетью отдельно от строки
fn fix(w: &Read, o: Option<&Read>, solo: impl FnOnce() -> Option<Read>) -> String {
    let (c, _, st) = kind(&w.text);
    if !c || !doubtful(w) {
        return pick(w, o);
    }
    if let Some(r) = solo() {
        let (rc, rl, rs) = kind(&r.text);
        let same = r.text.chars().count().abs_diff(w.text.chars().count()) <= 1;
        if rc != rl && !r.text.chars().any(foreign) && r.conf >= 0.9 && same {
            if let Some(o) = o {
                let lead = if rl { 0.0 } else { 0.02 };
                if o.conf > r.conf + lead && (rl || (!rs && !weird(&o.text) && !is_short(&r.text))) {
                    return o.text.clone();
                }
            }
            return r.text;
        }
    }
    if st && !odd(&w.text) { w.text.clone() } else { pick(w, o) }
}

/// короткое слово из двойников рядом с русским — русское
fn short(ws: &mut [String]) {
    let kinds: Vec<_> = ws.iter().map(|t| kind(t)).collect();
    for i in 0..ws.len() {
        let near = (i > 0 && kinds[i - 1].0) || kinds.get(i + 1).is_some_and(|k| k.0);
        let core = ws[i].trim_matches(|c: char| ".,:;!?()\"'".contains(c)).to_string();
        let n = core.chars().count();
        if kinds[i].0 || !kinds[i].1 || !near || n > 3 || core.chars().any(|c| to_cyr(c).is_none()) {
            continue;
        }
        let ru = cyrillic(&core);
        if is_short(&ru) {
            let ru = if i > 0 { ru.to_lowercase() } else { ru };
            ws[i] = ws[i].replace(&core, &ru);
        }
    }
}

/// слова строки из двух прочтений
fn join(a: &[Read], b: &[Read], mut solo: impl FnMut(&Read) -> Option<Read>) -> Vec<Read> {
    let mean = |v: &[Read]| v.iter().map(|w| w.conf).sum::<f32>() / v.len().max(1) as f32;
    if !b.is_empty() && !a.iter().any(|w| kind(&w.text).0) && mean(b) >= mean(a) - 0.05 {
        return b.to_vec();
    }
    let over = |v: &Read, w: &Read| {
        v.b.min(w.b) - v.a.max(w.a) >= 0.5 * (v.b - v.a).min(w.b - w.a).max(1e-6)
    };
    let mut t: Vec<String> = a
        .iter()
        .map(|w| {
            let mut hits = b.iter().filter(|v| over(v, w));
            let o = hits
                .next()
                .filter(|v| hits.next().is_none() && a.iter().filter(|x| over(v, x)).count() == 1);
            fix(w, o, || solo(w))
        })
        .collect();
    short(&mut t);
    a.iter().zip(t).map(|(w, text)| Read { text, ..w.clone() }).collect()
}

/// слово на снимке: у наклонной строки рамка каждого слова своя
struct Spot {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    conf: f32,
    text: String,
}

/// найденная строка: рамка на снимке, высота текста, слова
struct Line {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    h: f32,
    words: Vec<Spot>,
}
impl Line {
    fn cy(&self) -> f32 {
        (self.y0 + self.y1) / 2.0
    }
}

fn median(mut v: Vec<f32>) -> f32 {
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

/// порядок чтения: блоки (колонки), в блоке — ряды, в ряду — куски слева направо. Колонки режутся по
/// просвету, только если строки сторон не стоят вровень: иначе это таблица
fn order(mut v: Vec<Line>, out: &mut Vec<Vec<Vec<Line>>>) {
    if v.is_empty() {
        return;
    }
    let h = median(v.iter().map(|l| l.h).collect());
    v.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let mut right = v[0].x1;
    let mut gaps = vec![];
    for k in 1..v.len() {
        let g = v[k].x0 - right;
        if g > 1.2 * h && k >= 2 && v.len() - k >= 2 {
            gaps.push((g, k));
        }
        right = right.max(v[k].x1);
    }
    gaps.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, k) in gaps {
        let (l, r) = v.split_at(k);
        let (few, many) = if l.len() <= r.len() { (l, r) } else { (r, l) };
        let level = few
            .iter()
            .filter(|i| many.iter().any(|j| (i.cy() - j.cy()).abs() < 0.2 * h))
            .count();
        if (level as f32) < 0.75 * few.len() as f32 {
            let r = v.split_off(k);
            order(v, out);
            order(r, out);
            return;
        }
    }
    v.sort_by(|a, b| a.cy().total_cmp(&b.cy()));
    let mut rows: Vec<(f32, Vec<Line>)> = vec![];
    for l in v {
        match rows.last_mut() {
            Some((c, r)) if (l.cy() - *c).abs() < h * 0.5 => r.push(l),
            _ => rows.push((l.cy(), vec![l])),
        }
    }
    out.push(
        rows.into_iter()
            .map(|(_, mut r)| {
                r.sort_by(|a, b| a.x0.total_cmp(&b.x0));
                r
            })
            .collect(),
    );
}

/// моноширинный текст: ширина знака во всех длинных строках почти одна
fn mono(lines: &[Line]) -> bool {
    let w: Vec<f32> = lines
        .iter()
        .filter_map(|l| {
            let n = l.words.iter().map(|w| w.text.chars().count() + 1).sum::<usize>() - 1;
            let (a, b) = (l.words.first()?, l.words.last()?);
            (n >= 8).then(|| (b.x + b.w - a.x) / n as f32)
        })
        .collect();
    let m = median(w.clone());
    w.len() >= 2 && w.iter().all(|x| (x - m).abs() < 0.08 * m)
}

/// первая строка таблицы у моноширинного текста: отступы и пробелы — по расстоянию
pub const MONO: &str = "mono";

/// таблица слов, как у tesseract (parse_tsv): поля PAD, масштаб 1; par = 0 — признак этого чтения
fn tsv(lines: Vec<Line>) -> String {
    let mut s = format!("{}\n", if mono(&lines) { MONO } else { "text" });
    let mut blocks = vec![];
    order(lines, &mut blocks);
    let p = super::PAD as f32;
    for (b, rows) in blocks.iter().enumerate() {
        for (r, row) in rows.iter().enumerate() {
            for l in row {
                for w in &l.words {
                    s += &format!(
                        "5\t1\t{}\t0\t{}\t1\t{}\t{}\t{}\t{}\t{:.1}\t{}\n",
                        b + 1,
                        r + 1,
                        (w.x + p).round() as i32,
                        (w.y + p).round() as i32,
                        w.w.round().max(1.0) as i32,
                        w.h.round().max(1.0) as i32,
                        w.conf * 100.0,
                        w.text.replace(['\t', '\n'], " ")
                    );
                }
            }
        }
    }
    s
}

/// `hikari ocr-words КАРТИНКА ТАБЛИЦА`: таблица слов в файл (зовёт сам шелл)
pub fn cli(args: &[String]) -> i32 {
    let [f, out, ..] = args else { return 2 };
    #[cfg(feature = "snap")]
    match infer::run(std::path::Path::new(f)) {
        Ok(l) => i32::from(std::fs::write(out, tsv(l)).is_err()),
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
    #[cfg(not(feature = "snap"))]
    {
        let _ = (f, out, tsv as fn(Vec<Line>) -> String);
        1
    }
}

#[cfg(feature = "snap")]
mod infer {
    use super::{join, kind, models_dir, Line, Read, Spot, FILES, SURE};
    use image::{imageops, RgbImage};
    use ort::environment::Environment;
    use ort::session::Session;
    use ort::value::TensorRef;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};

    type P = (f32, f32);
    /// строки ищутся на уменьшенном снимке: крупнее — только дольше
    const SIDE: f32 = 1280.0;
    const ROW: u32 = 48;
    const ESLAV: &str = include_str!("../../assets/ocr/eslav.txt");
    const EN: &str = include_str!("../../assets/ocr/en.txt");

    fn e<E: std::fmt::Display>(x: E) -> String {
        x.to_string()
    }

    fn session(env: &Environment, i: usize, threads: usize) -> Result<Session, String> {
        Session::builder(env)
            .map_err(e)?
            .with_intra_threads(threads)
            .map_err(e)?
            .with_intra_op_spinning(false)
            .map_err(e)?
            .commit_from_file(models_dir().join(FILES[i].name))
            .map_err(e)
    }

    /// выход сети: размеры и числа
    fn eval(s: &mut Session, w: usize, h: usize, data: &[f32]) -> Result<(Vec<usize>, Vec<f32>), String> {
        let name = s.inputs()[0].name().to_string();
        let input = TensorRef::from_array_view((vec![1, 3, h, w], data)).map_err(e)?;
        let out = s.run(ort::inputs![name => input]).map_err(e)?;
        let (shape, v) = out[0].try_extract_tensor::<f32>().map_err(e)?;
        Ok((shape.iter().map(|d| *d as usize).collect(), v.to_vec()))
    }

    /// выпуклая оболочка (обход по кругу)
    fn hull(mut p: Vec<P>) -> Vec<P> {
        p.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        p.dedup();
        if p.len() < 3 {
            return p;
        }
        let cross = |o: P, a: P, b: P| (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0);
        let half = |it: &mut dyn Iterator<Item = P>| {
            let mut h: Vec<P> = vec![];
            for q in it {
                while h.len() >= 2 && cross(h[h.len() - 2], h[h.len() - 1], q) <= 0.0 {
                    h.pop();
                }
                h.push(q);
            }
            h.pop();
            h
        };
        let mut h = half(&mut p.iter().copied());
        h.extend(half(&mut p.iter().rev().copied()));
        h
    }

    /// строка на снимке: левый верхний угол, ось текста, ось вниз (единичные), длина, высота
    #[derive(Clone, Copy)]
    pub struct Quad {
        o: P,
        u: P,
        v: P,
        len: f32,
        h: f32,
    }
    impl Quad {
        fn at(&self, x: f32, y: f32) -> P {
            (self.o.0 + self.u.0 * x + self.v.0 * y, self.o.1 + self.u.1 * x + self.v.1 * y)
        }
        /// рамка части строки от a до b; trim — сколько высоты срезать сверху и снизу
        fn bounds(&self, a: f32, b: f32, trim: f32) -> (f32, f32, f32, f32) {
            let (t, m) = (self.h * trim, self.h * (1.0 - trim));
            let c = [self.at(a, t), self.at(b, t), self.at(b, m), self.at(a, m)];
            let f = |g: fn(f32, f32) -> f32, k: fn(&P) -> f32| c.iter().map(k).reduce(g).unwrap_or(0.0);
            (f(f32::min, |p| p.0), f(f32::min, |p| p.1), f(f32::max, |p| p.0), f(f32::max, |p| p.1))
        }
        fn upright(&self) -> bool {
            self.u.0.abs() > self.u.1.abs()
        }
    }

    /// наименьший повёрнутый прямоугольник вокруг пятна: центр, ось длинной стороны, стороны
    fn min_rect(pts: Vec<P>) -> Option<(P, P, f32, f32)> {
        let h = hull(pts);
        let mut best: Option<(f32, (P, P, f32, f32))> = None;
        for i in 0..h.len() {
            let (a, b) = (h[i], h[(i + 1) % h.len()]);
            let d = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
            if d < 1e-3 {
                continue;
            }
            let u = ((b.0 - a.0) / d, (b.1 - a.1) / d);
            let v = (-u.1, u.0);
            let (mut l, mut r, mut t, mut m) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
            for p in &h {
                let (x, y) = (p.0 * u.0 + p.1 * u.1, p.0 * v.0 + p.1 * v.1);
                (l, r, t, m) = (l.min(x), r.max(x), t.min(y), m.max(y));
            }
            let (w, k) = (r - l, m - t);
            if best.as_ref().is_none_or(|b| w * k < b.0 - 1e-3) {
                let (x, y) = ((l + r) / 2.0, (t + m) / 2.0);
                let c = (x * u.0 + y * v.0, x * u.1 + y * v.1);
                best = Some((w * k, if w >= k { (c, u, w, k) } else { (c, v, k, w) }));
            }
        }
        best.map(|b| b.1)
    }

    fn find(s: &mut Session, img: &RgbImage) -> Result<Vec<Quad>, String> {
        let (iw, ih) = img.dimensions();
        let up = (SIDE / iw.max(ih) as f32).min(1.0);
        let dim = |x: u32| (((x as f32 * up / 32.0).round() as u32) * 32).max(32);
        let (w, h) = (dim(iw), dim(ih));
        let small = imageops::resize(img, w, h, imageops::FilterType::Triangle);
        let n = (w * h) as usize;
        let mut data = vec![0f32; 3 * n];
        // порядок каналов у этих сетей — BGR
        for (i, p) in small.pixels().enumerate() {
            for (c, (m, d)) in [(0.485, 0.229), (0.456, 0.224), (0.406, 0.225)].into_iter().enumerate() {
                data[c * n + i] = (p[2 - c] as f32 / 255.0 - m) / d;
            }
        }
        let (_, map) = eval(s, w as usize, h as usize, &data)?;
        if map.len() < n {
            return Err("ocr: unexpected detector output".into());
        }
        let (kx, ky) = (iw as f32 / w as f32, ih as f32 / h as f32);
        let mut seen = vec![false; n];
        let mut out = vec![];
        for start in 0..n {
            if seen[start] || map[start] <= 0.3 {
                continue;
            }
            seen[start] = true;
            let (mut stack, mut pts, mut sum) = (vec![start], vec![], 0f32);
            while let Some(i) = stack.pop() {
                let (x, y) = ((i % w as usize) as i32, (i / w as usize) as i32);
                sum += map[i];
                pts.push((x as f32, y as f32));
                for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                    let (a, b) = (x + dx, y + dy);
                    if a < 0 || b < 0 || a >= w as i32 || b >= h as i32 {
                        continue;
                    }
                    let j = (b * w as i32 + a) as usize;
                    if !seen[j] && map[j] > 0.3 {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
            if sum / (pts.len() as f32) < 0.6 {
                continue;
            }
            let Some((c, mut u, mut a, mut b)) = min_rect(pts) else { continue };
            if b < 3.0 {
                continue;
            }
            // почти квадрат ставим горизонтально; длинное вертикальное читаем снизу вверх
            if u.0.abs() < u.1.abs() && a / b < 1.5 {
                u = (-u.1, u.0);
                std::mem::swap(&mut a, &mut b);
            }
            if (u.0.abs() >= u.1.abs() && u.0 < 0.0) || (u.0.abs() < u.1.abs() && u.1 > 0.0) {
                u = (-u.0, -u.1);
            }
            // сеть отдаёт сердцевину строки: расширить до полного роста букв
            let g = a * b * 1.6 / (2.0 * (a + b));
            (a, b) = (a + 2.0 * g, b + 2.0 * g);
            let v = (-u.1, u.0);
            let corner = |x: f32, y: f32| {
                ((c.0 + u.0 * x * a + v.0 * y * b) * kx, (c.1 + u.1 * x * a + v.1 * y * b) * ky)
            };
            let (o, r, d) = (corner(-0.5, -0.5), corner(0.5, -0.5), corner(-0.5, 0.5));
            let side = |p: P, q: P| ((q.0 - p.0).powi(2) + (q.1 - p.1).powi(2)).sqrt().max(1.0);
            let (len, hh) = (side(o, r), side(o, d));
            out.push(Quad { o, u: ((r.0 - o.0) / len, (r.1 - o.1) / len), v: ((d.0 - o.0) / hh, (d.1 - o.1) / hh), len, h: hh });
        }
        // одиночный узкий знак («}», «1») — не вертикальная строка
        let flat: Vec<f32> = out.iter().filter(|q| q.upright()).map(|q| q.h).collect();
        let m = if flat.is_empty() { f32::MAX } else { super::median(flat) };
        for q in &mut out {
            if !q.upright() && q.len < 1.8 * m {
                let (x0, y0, x1, y1) = q.bounds(0.0, q.len, 0.0);
                *q = Quad { o: (x0, y0), u: (1.0, 0.0), v: (0.0, 1.0), len: x1 - x0, h: y1 - y0 };
            }
        }
        Ok(out)
    }

    fn cubic(t: f32) -> f32 {
        let (t, a) = (t.abs(), -0.75);
        if t < 1.0 {
            ((a + 2.0) * t - (a + 3.0)) * t * t + 1.0
        } else if t < 2.0 {
            (((t - 5.0) * t + 8.0) * t - 4.0) * a
        } else {
            0.0
        }
    }

    /// строка, выровненная по горизонтали, в своём размере
    fn crop(img: &RgbImage, q: &Quad) -> RgbImage {
        let (iw, ih) = (img.width() as i32, img.height() as i32);
        RgbImage::from_fn((q.len as u32).max(2), (q.h as u32).max(2), |x, y| {
            let (sx, sy) = q.at(x as f32, y as f32);
            let (fx, fy) = (sx.floor(), sy.floor());
            let mut c = [0f32; 3];
            for j in -1..3 {
                for i in -1..3 {
                    let k = cubic(sx - fx - i as f32) * cubic(sy - fy - j as f32);
                    let p = img.get_pixel((fx as i32 + i).clamp(0, iw - 1) as u32, (fy as i32 + j).clamp(0, ih - 1) as u32);
                    for (c, p) in c.iter_mut().zip(p.0) {
                        *c += k * p as f32;
                    }
                }
            }
            image::Rgb(c.map(|v| v.round().clamp(0.0, 255.0) as u8))
        })
    }

    /// ширина входа сети для вырезки w×h: не уже 320
    fn width(w: u32, h: u32) -> usize {
        ((ROW as f32 * w as f32 / h as f32) as usize + 1).max(320)
    }

    fn read(s: &mut Session, dict: &[char], c: &RgbImage) -> Result<Vec<Read>, String> {
        let w = width(c.width(), c.height());
        let cw = ((ROW as f32 * c.width() as f32 / c.height() as f32).ceil() as u32).clamp(1, w as u32);
        let r = imageops::resize(c, cw, ROW, imageops::FilterType::Triangle);
        let n = w * ROW as usize;
        let mut data = vec![0f32; 3 * n];
        for (x, y, p) in r.enumerate_pixels() {
            for k in 0..3 {
                data[k * n + y as usize * w + x as usize] = p[2 - k] as f32 / 127.5 - 1.0;
            }
        }
        let (d, v) = eval(s, w, ROW as usize, &data)?;
        let (Some(&classes), true) = (d.last(), d.len() == 3) else { return Err("ocr: unexpected output".into()) };
        // классы: 0 — пусто, дальше словарь, последний — пробел
        if classes != dict.len() + 2 {
            return Err("ocr: model and dictionary differ".into());
        }
        let steps = d[1] as f32;
        let mut out: Vec<Read> = vec![];
        let (mut cur, mut prev) = (None::<(Read, u32)>, 0);
        for (t, p) in v.chunks_exact(classes).enumerate() {
            let (k, &conf) = p.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap_or((0, &0.0));
            let fresh = k != 0 && k != prev;
            prev = k;
            if !fresh {
                continue;
            }
            let at = t as f32 / steps;
            match dict.get(k - 1).filter(|c| !c.is_whitespace()) {
                Some(&ch) => {
                    let (r, n) = cur.get_or_insert((Read { text: String::new(), conf: 0.0, a: at, b: at }, 0));
                    r.text.push(ch);
                    r.conf += conf;
                    r.b = at;
                    *n += 1;
                }
                None => out.extend(cur.take().map(|(r, n)| Read { conf: r.conf / n as f32, ..r })),
            }
        }
        out.extend(cur.take().map(|(r, n)| Read { conf: r.conf / n as f32, ..r }));
        Ok(out)
    }

    /// слово, вырезанное из строки с небольшим полем
    fn solo(c: &RgbImage, w: &Read) -> Option<RgbImage> {
        let h = c.height() as f32;
        let k = width(c.width(), c.height()) as f32 * h / ROW as f32;
        let a = (w.a * k - 0.12 * h).max(0.0) as u32;
        let b = ((w.b * k + 0.47 * h) as u32).min(c.width());
        (b > a + 4).then(|| imageops::crop_imm(c, a, 0, b - a, c.height()).to_image())
    }

    fn line(q: &Quad, c: &RgbImage, ru: &mut Session, en: &mut dyn FnMut(&RgbImage) -> Result<Vec<Read>, String>, dict: &[char]) -> Result<Option<Line>, String> {
        let a = read(ru, dict, c)?;
        let sus = |w: &Read| { let k = kind(&w.text); (k.0 && k.1) || w.conf < SURE };
        let b = if a.is_empty() || a.iter().any(sus) { en(c)? } else { vec![] };
        let mean = |v: &[Read]| v.iter().map(|w| w.conf).sum::<f32>() / v.len().max(1) as f32;
        // значки и узоры сеть «читает» без уверенности
        if mean(&a).max(mean(&b)) < 0.75 {
            return Ok(None);
        }
        let mut words = join(&a, &b, |w| {
            let r = read(ru, dict, &solo(c, w)?).ok()?;
            (r.len() == 1).then(|| r[0].clone())
        });
        words.retain(|w| !w.text.is_empty());
        if words.is_empty() {
            return Ok(None);
        }
        // метка знака — у его левой половины: слово кончается примерно через знак после последней
        let k = width(c.width(), c.height()) as f32 * q.h / ROW as f32;
        let (n, span) = words.iter().fold((0f32, 0f32), |s, w| {
            let n = w.text.chars().count() as f32 - 1.0;
            (s.0 + n, s.1 + (w.b - w.a) * k)
        });
        let ch = if n > 0.0 { span / n } else { q.h * 0.4 };
        let boxes = words
            .iter()
            .map(|w| {
                let a = (w.a * k - 0.3 * ch).max(0.0);
                let b = (w.b * k + 0.7 * ch).min(q.len).max(a + 1.0);
                // поле, добавленное при поиске строки, — не буквы
                let r = q.bounds(a, b, 0.12);
                Spot { x: r.0, y: r.1, w: r.2 - r.0, h: r.3 - r.1, conf: w.conf, text: w.text.clone() }
            })
            .collect();
        let (x0, y0, x1, y1) = q.bounds(0.0, q.len, 0.0);
        Ok(Some(Line { x0, y0, x1, y1, h: q.h, words: boxes }))
    }

    pub fn run(src: &Path) -> Result<Vec<Line>, String> {
        let lib = crate::cutout::runtime().ok_or("onnxruntime not found")?;
        let env = ort::init_from(&lib).map_err(e)?.with_name("hikari-ocr").build().map_err(e)?;
        let img = image::open(src).map_err(e)?.into_rgb8();
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        let quads = find(&mut session(&env, 0, (cores / 2).clamp(1, 6))?, &img)?;
        let dict = |s: &str| s.split('\n').filter_map(|l| l.chars().next()).collect::<Vec<_>>();
        let (ru, en) = (dict(ESLAV), dict(EN));
        let next = AtomicUsize::new(0);
        // не больше двух третей ядер: рабочий стол не должен вставать
        let workers = (cores / 3).clamp(1, 4).min(quads.len());
        let done: Vec<Result<Vec<Line>, String>> = std::thread::scope(|sc| {
            let hs: Vec<_> = (0..workers)
                .map(|_| {
                    sc.spawn(|| {
                        let mut s = session(&env, 1, 2)?;
                        let mut second: Option<Session> = None;
                        let mut out = vec![];
                        while let Some(q) = quads.get(next.fetch_add(1, Ordering::Relaxed)) {
                            let c = crop(&img, q);
                            let mut eng = |c: &RgbImage| {
                                if second.is_none() {
                                    second = Some(session(&env, 2, 2)?);
                                }
                                second.as_mut().map_or(Ok(vec![]), |s| read(s, &en, c))
                            };
                            out.extend(line(q, &c, &mut s, &mut eng, &ru)?);
                        }
                        Ok(out)
                    })
                })
                .collect();
            hs.into_iter().map(|h| h.join().unwrap_or_else(|_| Err("ocr: thread failed".into()))).collect()
        });
        let mut all = vec![];
        for r in done {
            all.extend(r?);
        }
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(text: &str, conf: f32) -> Read {
        Read { text: text.into(), conf, a: 0.0, b: 1.0 }
    }

    #[test]
    fn lookalikes_go_to_the_right_alphabet() {
        // i18n-ok: образцы чтения
        assert_eq!(pick(&r("пакет", 1.0), Some(&r("naKeT", 0.99))), "пакет"); // i18n-ok
        assert_eq!(pick(&r("Oшибкa", 0.8), Some(&r("Own6ka", 0.99))), "Ошибка"); // i18n-ok
        assert_eq!(pick(&r("оппхгипtіте", 0.98), Some(&r("onnxruntime", 0.98))), "onnxruntime"); // i18n-ok
        assert_eq!(pick(&r("ир", 0.87), Some(&r("up", 0.98))), "up"); // i18n-ok
        // отдельно от строки слово читается уверенно — ему и верить
        assert_eq!(fix(&r("Папка", 0.9), Some(&r("anka", 0.95)), || Some(r("Папка", 1.0))), "Папка"); // i18n-ok
        assert_eq!(fix(&r("доскег", 0.8), Some(&r("docker", 0.9)), || Some(r("docker", 0.99))), "docker"); // i18n-ok
        assert!(weird("ecTb") && weird("Own6ka") && !weird("GitHub") && !weird("README.md"));
        let mut w: Vec<String> = ["ссылку", "Ha", "Google"].map(String::from).to_vec(); // i18n-ok
        short(&mut w);
        assert_eq!(w[1], "на"); // i18n-ok
        let mut w: Vec<String> = ["He", "said"].map(String::from).to_vec();
        short(&mut w);
        assert_eq!(w[0], "He");
    }

    fn l(x: f32, y: f32, w: f32, t: &str) -> Line {
        Line { x0: x, y0: y, x1: x + w, y1: y + 20.0, h: 20.0, words: vec![Spot { x, y, w, h: 20.0, conf: 1.0, text: t.into() }] }
    }

    #[test]
    fn columns_split_but_tables_stay() {
        let text = |v| tsv(v).lines().skip(1).map(|l| { let c: Vec<_> = l.split('\t').collect(); format!("{}{}{}", c[2], c[4], c[11]) }).collect::<Vec<_>>();
        assert_eq!(
            text(vec![l(300.0, 10.0, 90.0, "c"), l(0.0, 0.0, 90.0, "a"), l(0.0, 30.0, 90.0, "b"), l(300.0, 47.0, 90.0, "d")]),
            ["11a", "12b", "21c", "22d"]
        );
        assert_eq!(
            text(vec![l(300.0, 0.0, 90.0, "b"), l(0.0, 0.0, 90.0, "a"), l(0.0, 30.0, 90.0, "c"), l(300.0, 30.0, 90.0, "d")]),
            ["11a", "11b", "12c", "12d"]
        );
        assert_eq!(super::super::parse_tsv(&tsv(vec![l(5.0, 5.0, 40.0, "x")]))[0].x, 5 + super::super::PAD as i32);
    }
}
