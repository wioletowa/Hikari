// Вырезка объектов на обоях: маска главного объекта и карта глубины — один раз на картинку, для
// эффектов обоев (снег за объектами, шапки на контурах, часы за объектом, ореол).
//
// Считают две нейросети ONNX: сегментация (U²-Net-p / BiRefNet-lite) и глубина (Depth
// Anything V2 / V3). Три уровня — от слабого ПК до качества; модели качаются кнопкой в настройки
// (~/.local/share/hikari/models). onnxruntime — системный (пакет onnxruntime-cpu / -cuda / -rocm),
// подгружается на лету: бинарь не растёт, а видеокарта работает, если её умеет стоящий пакет.
//
// Сам расчёт идёт отдельным процессом (`hikari cutout КАРТИНКА ПРЕФИКС [уровень]`): CUDA и сотни
// мегабайт библиотек не остаются в памяти шелла навсегда, а падение модели не роняет бар. Итог —
// два PNG в ~/.cache/hikari/walls (ключ — путь, время и размер файла, уровень); шелл читает их.

use crate::app::{App, Msg, SKind, State};
use crate::gfx::R;
use crate::ui::{Act, Tone, Ui};
use std::path::{Path, PathBuf};

/// длинная сторона маски и глубины: эффектам больше не нужно
#[cfg_attr(not(feature = "weather"), allow(dead_code))]
pub const SIDE: u32 = 1024;

pub struct File {
    pub name: &'static str,
    pub url: &'static str,
    pub size: u64,
}

/// как готовить картинку для сети сегментации
#[derive(Clone, Copy)]
pub enum Seg {
    /// BiRefNet: 1024², ImageNet, выход — логиты (сигмоида)
    Biref,
    /// U²-Net-p: 320², нормировка ImageNet, выход растянуть по min–max
    U2,
}

#[cfg_attr(not(feature = "weather"), allow(dead_code))]
pub struct Tier {
    pub id: &'static str,
    pub name: &'static str,
    pub seg: Seg,
    /// сегментация, глубина; дальше — внешние веса моделей (model.onnx_data), если есть
    pub files: &'static [File],
    /// короткая сторона картинки для глубины (кратно 14)
    pub depth_side: u32,
    /// сеть отдаёт расстояние (дальше — больше), а не обратную глубину, как DA2: перевернуть 1/d
    pub depth_far: bool,
}

pub const TIERS: [Tier; 3] = [
    Tier {
        id: "potato",
        name: "Низкое качество",
        seg: Seg::U2,
        files: &[
            File { name: "u2netp.onnx", url: "https://github.com/danielgatis/rembg/releases/download/v0.0.0/u2netp.onnx", size: 4_574_861 },
            File { name: "da2-small-q8.onnx", url: "https://huggingface.co/onnx-community/depth-anything-v2-small/resolve/main/onnx/model_quantized.onnx", size: 27_258_801 },
        ],
        depth_side: 392,
        depth_far: false,
    },
    Tier {
        id: "normal",
        name: "Среднее качество",
        seg: Seg::Biref,
        files: &[
            File { name: "birefnet-lite-fp16.onnx", url: "https://huggingface.co/onnx-community/BiRefNet_lite-ONNX/resolve/main/onnx/model_fp16.onnx", size: 114_538_221 },
            File { name: "da2-small-q8.onnx", url: "https://huggingface.co/onnx-community/depth-anything-v2-small/resolve/main/onnx/model_quantized.onnx", size: 27_258_801 },
        ],
        depth_side: 392,
        depth_far: false,
    },
    // у DA3 веса — отдельный model.onnx_data с зашитым именем: каждой модели своя папка
    Tier {
        id: "quality",
        name: "Высокое качество",
        seg: Seg::Biref,
        files: &[
            File { name: "birefnet-lite.onnx", url: "https://github.com/danielgatis/rembg/releases/download/v0.0.0/BiRefNet-general-bb_swin_v1_tiny-epoch_232.onnx", size: 224_005_088 },
            File { name: "da3-small/model.onnx", url: "https://huggingface.co/onnx-community/depth-anything-v3-small/resolve/main/onnx/model.onnx", size: 640_691 },
            File { name: "da3-small/model.onnx_data", url: "https://huggingface.co/onnx-community/depth-anything-v3-small/resolve/main/onnx/model.onnx_data", size: 104_702_464 },
        ],
        depth_side: 504,
        depth_far: DA3_FAR,
    },
];


/// DA3 отдаёт расстояние, а не обратную глубину
const DA3_FAR: bool = true;

pub fn tier(id: &str) -> &'static Tier {
    TIERS.iter().find(|t| t.id == id).unwrap_or(&TIERS[1])
}

/// подпись уровня с размером: «Среднее качество — 278 МБ»
pub fn tier_label(t: &Tier) -> String {
    format!(
        "{} — {}",
        crate::i18n::tr(t.name),
        mb(t.files.iter().map(|f| f.size).sum())
    )
}

pub fn mb(b: u64) -> String {
    crate::tf!("{} МБ", "{} MB", (b + 500_000) / 1_000_000)
}

pub fn models_dir() -> PathBuf {
    crate::config::data_dir().join("hikari/models")
}

fn cache_dir() -> PathBuf {
    hikari_px::paths::cache_dir().join("hikari/walls")
}

/// модели уровня на месте (размер совпал — не обрывок)
pub fn have(t: &Tier) -> bool {
    t.files
        .iter()
        .all(|f| std::fs::metadata(models_dir().join(f.name)).is_ok_and(|m| m.len() == f.size))
}

/// системный onnxruntime: ORT_DYLIB_PATH или обычные места
pub fn runtime() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("ORT_DYLIB_PATH")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
    {
        return Some(p);
    }
    [
        "/usr/lib",
        "/usr/lib64",
        "/usr/local/lib",
        "/usr/lib/x86_64-linux-gnu",
        "/usr/lib/aarch64-linux-gnu",
    ]
    .iter()
    .flat_map(|d| {
        [
            Path::new(d).join("libonnxruntime.so"),
            Path::new(d).join("libonnxruntime.so.1"),
        ]
    })
    .find(|p| p.is_file())
}

/// префикс файлов кэша для картинки и уровня; None — файла нет
fn cache_prefix(src: &Path, t: &Tier) -> Option<PathBuf> {
    let m = std::fs::metadata(src).ok()?;
    let mt = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    // и модели уровня: поменялись — старая вырезка не годится
    let models: Vec<&str> = t.files.iter().map(|f| f.name).collect();
    let h = hikari_px::fnv(
        hikari_px::FNV0,
        format!("{}|{}|{}|{}|{}", src.display(), mt, m.len(), t.id, models.join(",")).as_bytes(),
    );
    Some(cache_dir().join(format!("{h:016x}")))
}

fn with_ext(p: &Path, ext: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(ext);
    PathBuf::from(s)
}

/// маска объекта и глубина (255 — ближе), w×h, одна байт-плоскость каждая
pub struct Cut {
    pub w: i32,
    pub h: i32,
    pub mask: Vec<u8>,
    pub depth: Vec<u8>,
    /// вырезка неудачная — почему (quality); None — годная
    pub bad: Option<&'static str>,
}

impl Cut {
    fn load(prefix: &Path) -> Option<Cut> {
        let m = image::open(with_ext(prefix, ".mask.png"))
            .ok()?
            .into_luma8();
        let d = image::open(with_ext(prefix, ".depth.png"))
            .ok()?
            .into_luma8();
        if m.dimensions() != d.dimensions() {
            return None;
        }
        let (w, h) = m.dimensions();
        Some(Cut {
            w: w as i32,
            h: h as i32,
            mask: m.into_raw(),
            depth: d.into_raw(),
            bad: None,
        })
    }
}

/// маска ближнего плана по глубине: порог Оцу (лучше всего делит гистограмму на «близко» и
/// «далеко»), край — плавный на ±10 уровней
#[cfg_attr(not(feature = "weather"), allow(dead_code))]
pub fn depth_mask(depth: &[u8]) -> Vec<u8> {
    let mut hist = [0u64; 256];
    for &d in depth {
        hist[d as usize] += 1;
    }
    let n = depth.len().max(1) as f64;
    let sum: f64 = hist.iter().enumerate().map(|(i, &c)| i as f64 * c as f64).sum();
    let (mut wb, mut sb, mut best, mut t) = (0f64, 0f64, -1f64, 128usize);
    for (i, &c) in hist.iter().enumerate() {
        wb += c as f64;
        sb += i as f64 * c as f64;
        let wf = n - wb;
        if wb == 0.0 || wf == 0.0 {
            continue;
        }
        let d = sb / wb - (sum - sb) / wf;
        let v = wb * wf * d * d;
        if v > best {
            best = v;
            t = i;
        }
    }
    let t = t as f32;
    depth
        .iter()
        .map(|&d| ((d as f32 - t + 10.0) / 20.0).clamp(0.0, 1.0))
        .map(|k| (k * k * (3.0 - 2.0 * k) * 255.0).round() as u8)
        .collect()
}

/// край маски по ползункам: r > 0 — расширить, r < 0 — сжать (min/max по квадрату r), затем
/// размыть на soft px. Ореол из неба у края убирается сжатием
pub fn refine(m: &mut [u8], w: usize, h: usize, r: i32, soft: usize) {
    if w == 0 || h == 0 {
        return;
    }
    // проход по строкам и по столбцам: f — min/max или среднее по окну k
    let pass = |m: &mut [u8], k: usize, f: &dyn Fn(&[u8]) -> u8| {
        let mut line = Vec::new();
        for y in 0..h {
            line.clear();
            line.extend_from_slice(&m[y * w..(y + 1) * w]);
            for x in 0..w {
                m[y * w + x] = f(&line[x.saturating_sub(k)..(x + k + 1).min(w)]);
            }
        }
        for x in 0..w {
            line.clear();
            line.extend((0..h).map(|y| m[y * w + x]));
            for y in 0..h {
                m[y * w + x] = f(&line[y.saturating_sub(k)..(y + k + 1).min(h)]);
            }
        }
    };
    let k = r.unsigned_abs() as usize;
    if r > 0 {
        pass(m, k, &|s| s.iter().copied().max().unwrap_or(0));
    } else if r < 0 {
        pass(m, k, &|s| s.iter().copied().min().unwrap_or(0));
    }
    if soft > 0 {
        let avg = |s: &[u8]| (s.iter().map(|&v| v as u32).sum::<u32>() / s.len().max(1) as u32) as u8;
        // два прохода коробкой — почти гаусс
        pass(m, soft, &avg);
        pass(m, soft, &avg);
    }
}

/// годится ли вырезка: None — да, иначе почему нет. Мерки — на уменьшенной до 256 px копии:
/// - маска пустая или почти вся картинка;
/// - нейросеть не уверена: большая часть маски полупрозрачная;
/// - края маски не на перепадах глубины и объект не ближе того, что вокруг, — узор или полоса,
///   а не предмет (подобрано на живых обоях: у годных align + 4·sep от 2, у неудачных до 1.8)
pub fn quality(c: &Cut) -> Option<&'static str> {
    if c.w < 8 || c.h < 8 {
        return Some("объект не найден");
    }
    let w = 256usize;
    let h = ((c.h as usize * w) / c.w as usize).max(8);
    // среднее по клеткам
    let down = |src: &[u8]| -> Vec<f32> {
        let mut out = vec![0f32; w * h];
        for y in 0..h {
            let (y0, y1) = (
                y * c.h as usize / h,
                ((y + 1) * c.h as usize / h).max(y * c.h as usize / h + 1),
            );
            for x in 0..w {
                let (x0, x1) = (
                    x * c.w as usize / w,
                    ((x + 1) * c.w as usize / w).max(x * c.w as usize / w + 1),
                );
                let mut s = 0u32;
                for sy in y0..y1 {
                    let row = sy * c.w as usize;
                    s += src[row + x0..row + x1]
                        .iter()
                        .map(|&v| v as u32)
                        .sum::<u32>();
                }
                out[y * w + x] = s as f32 / (((y1 - y0) * (x1 - x0)) as f32 * 255.0);
            }
        }
        out
    };
    let (m, z) = (down(&c.mask), down(&c.depth));
    let on: Vec<bool> = m.iter().map(|&v| v > 0.5).collect();
    let n = (w * h) as f32;
    let cov = on.iter().filter(|&&v| v).count() as f32 / n;
    if cov < 0.01 {
        return Some("объект не найден");
    }
    if cov > 0.8 {
        return Some("объектом вышла почти вся картинка");
    }
    let any = m.iter().filter(|&&v| v > 0.12).count().max(1) as f32;
    let soft = m.iter().filter(|&&v| v > 0.12 && v < 0.88).count() as f32 / any;
    if soft > 0.8 {
        return Some("нейросеть не уверена в объекте");
    }
    let dil = |a: &[bool], k: usize| -> Vec<bool> {
        let mut a = a.to_vec();
        for _ in 0..k {
            let mut b = a.clone();
            for y in 0..h {
                for x in 0..w {
                    let i = y * w + x;
                    if a[i] {
                        continue;
                    }
                    b[i] = (x > 0 && a[i - 1])
                        || (x + 1 < w && a[i + 1])
                        || (y > 0 && a[i - w])
                        || (y + 1 < h && a[i + w]);
                }
            }
            a = b;
        }
        a
    };
    // глубина объекта против кольца вокруг него
    let ring = dil(&on, (w.max(h) / 20).max(3));
    let (mut si, mut ni, mut so, mut no) = (0f32, 0f32, 0f32, 0f32);
    for i in 0..w * h {
        if on[i] {
            si += z[i];
            ni += 1.0;
        } else if ring[i] {
            so += z[i];
            no += 1.0;
        }
    }
    let sep = if ni > 0.0 && no > 0.0 {
        si / ni - so / no
    } else {
        0.0
    };
    // перепад глубины на кромке маски против среднего по картинке
    let g = |i: usize, x: usize, y: usize| -> f32 {
        let gx = if x == 0 {
            z[i + 1] - z[i]
        } else if x + 1 == w {
            z[i] - z[i - 1]
        } else {
            (z[i + 1] - z[i - 1]) / 2.0
        };
        let gy = if y == 0 {
            z[i + w] - z[i]
        } else if y + 1 == h {
            z[i] - z[i - w]
        } else {
            (z[i + w] - z[i - w]) / 2.0
        };
        gx.hypot(gy)
    };
    let inv: Vec<bool> = on.iter().map(|v| !v).collect();
    let near_out = dil(&inv, 1);
    let (mut gs, mut gb, mut nb) = (0f32, 0f32, 0f32);
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let v = g(i, x, y);
            gs += v;
            if on[i] && near_out[i] {
                gb += v;
                nb += 1.0;
            }
        }
    }
    let align = if nb > 0.0 {
        (gb / nb) / (gs / n + 1e-6)
    } else {
        0.0
    };
    if align + 4.0 * sep < 1.9 {
        return Some("похоже на узор, а не на предмет");
    }
    None
}

/// имя вырезки этих обоев в кэше: ключ ручного решения
fn cut_name(st: &State) -> String {
    Path::new(&st.cut.key)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// решение само: годна ли вырезка (или проверка выключена)
fn auto_use(st: &State) -> bool {
    !st.set.cut_auto || st.cut.held.as_ref().is_some_and(|c| c.bad.is_none())
}

/// использовать вырезку: ручное решение для этих обоев, иначе — само
fn cut_use(st: &State) -> bool {
    st.set
        .cut_over
        .get(&cut_name(st))
        .copied()
        .unwrap_or_else(|| auto_use(st))
}

/// что показывать в настройках
#[derive(Default)]
pub struct CutState {
    pub job: u64,
    pub key: String,
    pub busy: bool,
    /// ползунки края: перечитывание из кэша идёт; и ползунок сдвинули ещё раз, пока шло
    pub refining: bool,
    pub refine_again: bool,
    /// идёт скачивание: сколько есть, сколько всего
    pub dl: Option<(u64, u64)>,
    pub err: String,
    pub data: Option<std::rc::Rc<Cut>>,
    /// посчитанная вырезка, даже отвергнутая (data — она же, если её решили использовать)
    pub held: Option<std::rc::Rc<Cut>>,
    /// чем считалось (CUDA / CPU) — из вывода процесса
    pub device: String,
    /// задание, чей расчёт идёт сейчас (процесс один за раз), и ждёт ли следующее
    pub run_job: Option<u64>,
    pub pending: bool,
}

// ── заслон для снега ────────────────────────────────────────────────────────

/// клетка карты заслона, логические px
pub const OCC_CELL: i32 = 2;
/// глубина «ближе горизонта»: за таким прячется дальний снег (255 — у самого глаза)
const NEAR: u8 = 110;

/// перевод точки монитора в точку маски — тем же путём, что и обои: подгонка картинки под экран
/// (обложка или целиком с полями), потом «как обложка» на этот монитор
pub struct ScreenMap {
    k: f32,
    ox: f32,
    oy: f32,
    a: f32,
    bx: f32,
    by: f32,
    pub cw: i32,
    pub ch: i32,
}

impl ScreenMap {
    pub fn new(st: &State, w: i32, h: i32) -> Option<ScreenMap> {
        // на столе атмосфера: объекта там нет, прятать за ним нечего
        if st.set.wall_air {
            return None;
        }
        Self::with(st, st.cut.data.as_ref()?, w, h)
    }

    /// то же для любой вырезки этих обоев (и отвергнутой — для показа в превью)
    pub fn with(st: &State, c: &Cut, w: i32, h: i32) -> Option<ScreenMap> {
        let img = st.wall.as_ref()?;
        if c.w <= 0 || c.h <= 0 || img.w <= 0 || img.h <= 0 || w <= 0 || h <= 0 {
            return None;
        }
        let (iw, ih) = (img.w as f32, img.h as f32);
        let (cw, ch) = (c.w as f32, c.h as f32);
        let k = (w as f32 / iw).max(h as f32 / ih);
        let (ox, oy) = ((w as f32 - iw * k) / 2.0, (h as f32 - ih * k) / 2.0);
        let (a, bx, by) = if st.set.wall_fit == "fit" {
            let kf = (iw / cw).min(ih / ch);
            (1.0 / kf, (iw - cw * kf) / 2.0, (ih - ch * kf) / 2.0)
        } else {
            let (rx, ry, rw, _) =
                crate::wall::cover_rect(c.w as u32, c.h as u32, img.w as u32, img.h as u32);
            let s = rw as f32 / iw;
            // u = rx + x·s  ⇔  u = (x − bx)·a при a = s, bx = −rx/s
            (s, -(rx as f32) / s, -(ry as f32) / s)
        };
        Some(ScreenMap {
            k,
            ox,
            oy,
            a,
            bx,
            by,
            cw: c.w,
            ch: c.h,
        })
    }

    /// точка маски (дробная) для точки монитора; None — мимо картинки (поля)
    pub fn uv(&self, sx: f32, sy: f32) -> Option<(f32, f32)> {
        let u = (((sx - self.ox) / self.k) - self.bx) * self.a;
        let v = (((sy - self.oy) / self.k) - self.by) * self.a;
        (u >= 0.0 && v >= 0.0 && u < self.cw as f32 && v < self.ch as f32).then_some((u, v))
    }
}

/// маска объекта в дробной точке — с плавной кромкой (между соседними точками)
pub fn mask_at(c: &Cut, u: f32, v: f32) -> u8 {
    let (x0, y0) = ((u - 0.5).max(0.0), (v - 0.5).max(0.0));
    let (xi, yi) = (x0 as i32, y0 as i32);
    let (fx, fy) = (x0 - xi as f32, y0 - yi as f32);
    let at = |x: i32, y: i32| c.mask[(y.min(c.h - 1) * c.w + x.min(c.w - 1)) as usize] as f32;
    let top = at(xi, yi) * (1.0 - fx) + at(xi + 1, yi) * fx;
    let bot = at(xi, yi + 1) * (1.0 - fx) + at(xi + 1, yi + 1) * fx;
    (top * (1.0 - fy) + bot * fy).round() as u8
}

/// карта заслона монитора w×h: на клетку OCC_CELL — сколько слоёв снега прячется за обоями
/// (0 — ни один, 1 — дальний, 2 — дальний и средний; ближний всегда спереди). Пусто — заслона нет
pub fn occlusion(st: &State, w: i32, h: i32) -> (Vec<u8>, i32) {
    let (Some(m), Some(c)) = (ScreenMap::new(st, w, h), st.cut.data.as_ref()) else {
        return (vec![], 0);
    };
    let cols = (w + OCC_CELL - 1) / OCC_CELL;
    let rows = (h + OCC_CELL - 1) / OCC_CELL;
    let mut lv = vec![0u8; (cols * rows) as usize];
    let half = OCC_CELL as f32 / 2.0;
    for j in 0..rows {
        for i in 0..cols {
            let Some((u, v)) = m.uv((i * OCC_CELL) as f32 + half, (j * OCC_CELL) as f32 + half)
            else {
                continue;
            };
            let p = (v as i32 * c.w + u as i32) as usize;
            lv[(j * cols + i) as usize] = if c.mask[p] > 127 {
                2
            } else if c.depth[p] >= NEAR {
                1
            } else {
                0
            };
        }
    }
    (lv, cols)
}

// ── шелл: когда считать, скачивание, вкладка ────────────────────────────────

impl App {
    /// маска для текущих обоев: из кэша, иначе посчитать отдельным процессом
    /// ползунки края: та же вырезка из кэша с новой обработкой. Старая маска и превью остаются на
    /// месте, пока новая не готова, — без плашки «ищу объекты» и прыжков вкладки
    #[cfg_attr(not(feature = "weather"), allow(dead_code))]
    pub fn cut_refine(&mut self) {
        let (Some(_), false, true) = (
            crate::wall::source(&self.st),
            self.st.cut.key.is_empty(),
            self.st.cut.held.is_some(),
        ) else {
            return;
        };
        // одна за раз: пока идёт, запомнить, что надо ещё раз с последними значениями
        if self.st.cut.refining {
            self.st.cut.refine_again = true;
            return;
        }
        self.st.cut.refining = true;
        let prefix = PathBuf::from(&self.st.cut.key);
        let (edge, soft) = (self.st.set.cut_edge as i32, self.st.set.cut_soft as usize);
        // номер задачи не меняется до готовности: по нему слои эффектов пересобираются
        let (n, tx) = (self.st.cut.job, self.tx.clone());
        std::thread::spawn(move || {
            let r = (|| {
                let mut c = Cut::load(&prefix)
                    .ok_or_else(|| crate::i18n::tr("кэш не читается").to_string())?;
                c.bad = quality(&c);
                refine(&mut c.mask, c.w as usize, c.h as usize, edge, soft);
                Ok((c, String::new()))
            })();
            let _ = tx.send(Msg::Cut(n, r));
        });
    }

    pub fn sync_cut(&mut self) {
        if !crate::features::WEATHER {
            return;
        }
        let s = &self.st.set;
        let src = crate::wall::source(&self.st);
        let t = tier(&s.cut_tier);
        let key = match (&src, s.cut_on) {
            (Some(p), true) => cache_prefix(p, t)
                .map(|c| c.display().to_string())
                .unwrap_or_default(),
            _ => String::new(),
        };
        if key == self.st.cut.key {
            return;
        }
        self.st.cut.key = key.clone();
        self.st.cut.job += 1;
        self.st.cut.data = None;
        self.st.cut.held = None;
        self.st.cut.err.clear();
        self.st.cut.busy = false;
        self.st.cut.refining = false;
        self.st.cut.refine_again = false;
        let (Some(src), false) = (src, key.is_empty()) else {
            self.dirty(&SKind::Settings);
            return;
        };
        let prefix = PathBuf::from(&key);
        let ready =
            with_ext(&prefix, ".mask.png").is_file() && with_ext(&prefix, ".depth.png").is_file();
        if !ready && (runtime().is_none() || !have(t)) {
            self.dirty(&SKind::Settings);
            return;
        }
        self.st.cut.busy = true;
        // нейросети — по одной: пока считаются прошлые обои, эти ждут; ждущие сменились —
        // считаются только последние
        if self.st.cut.run_job.is_some() {
            self.st.cut.pending = true;
            self.dirty(&SKind::Settings);
            return;
        }
        self.cut_start(src, prefix, ready, t.id);
    }

    /// расчёт вырезки отдельным процессом (или чтение из кэша) для нынешнего задания
    fn cut_start(&mut self, src: PathBuf, prefix: PathBuf, ready: bool, tid: &'static str) {
        self.st.cut.run_job = Some(self.st.cut.job);
        let (edge, soft) = (self.st.set.cut_edge as i32, self.st.set.cut_soft as usize);
        let (n, tx) = (self.st.cut.job, self.tx.clone());
        std::thread::spawn(move || {
            let r = (|| {
                let mut dev = String::new();
                if !ready {
                    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
                    let _ = std::fs::create_dir_all(cache_dir());
                    let mut cmd = std::process::Command::new(exe);
                    cmd.arg("cutout")
                        .arg(&src)
                        .arg(&prefix)
                        .arg(tid)
                        .stdin(std::process::Stdio::null());
                    let out = crate::proc::owned(&mut cmd)
                        .output()
                        .map_err(|e| e.to_string())?;
                    let text = String::from_utf8_lossy(&out.stdout);
                    dev = text
                        .lines()
                        .find_map(|l| l.strip_prefix("device "))
                        .unwrap_or("")
                        .to_string();
                    if !out.status.success() {
                        let e = String::from_utf8_lossy(&out.stderr);
                        return Err(e
                            .lines()
                            .rev()
                            .find(|l| !l.trim().is_empty())
                            .unwrap_or("сбой")
                            .trim()
                            .to_string());
                    }
                }
                let mut c = Cut::load(&prefix)
                    .ok_or_else(|| crate::i18n::tr("кэш не читается").to_string())?;
                c.bad = quality(&c);
                refine(&mut c.mask, c.w as usize, c.h as usize, edge, soft);
                Ok((c, dev))
            })();
            let _ = tx.send(Msg::Cut(n, r));
        });
        self.dirty(&SKind::Settings);
    }

    pub fn cut_ready(&mut self, n: u64, r: Result<(Cut, String), String>) {
        // кончился расчёт: ждут другие обои — за них
        if self.st.cut.run_job == Some(n) {
            self.st.cut.run_job = None;
            if std::mem::take(&mut self.st.cut.pending) && n != self.st.cut.job {
                self.cut_resume();
            }
        }
        let refined = std::mem::take(&mut self.st.cut.refining);
        let again = std::mem::take(&mut self.st.cut.refine_again);
        if n != self.st.cut.job {
            return;
        }
        if refined {
            if let Ok((c, _)) = r {
                self.st.cut.held = Some(std::rc::Rc::new(c));
                // новая маска — слои эффектов один раз заново
                self.st.cut.job += 1;
                self.apply_cut(true);
                self.dirty(&SKind::Settings);
            }
            if again {
                self.cut_refine();
            }
            return;
        }
        self.st.cut.busy = false;
        match r {
            Ok((c, dev)) => {
                self.st.cut.held = Some(std::rc::Rc::new(c));
                if !dev.is_empty() {
                    self.st.cut.device = dev;
                }
            }
            Err(e) => self.st.cut.err = e,
        }
        self.apply_cut(true);
        self.dirty(&SKind::Settings);
    }

    /// запустить отложенный расчёт для нынешних обоев
    fn cut_resume(&mut self) {
        let src = crate::wall::source(&self.st);
        let t = tier(&self.st.set.cut_tier);
        let (Some(src), false) = (src, self.st.cut.key.is_empty()) else {
            self.st.cut.busy = false;
            return;
        };
        let prefix = PathBuf::from(&self.st.cut.key);
        let ready =
            with_ext(&prefix, ".mask.png").is_file() && with_ext(&prefix, ".depth.png").is_file();
        self.cut_start(src, prefix, ready, t.id);
    }

    /// использовать ли посчитанную вырезку: решение вручную для этих обоев, иначе — годна ли она
    /// (если включено «сам отключать»). Сменилось — эффекты по объекту пересобираются
    pub fn apply_cut(&mut self, force: bool) {
        let want = self.st.cut.held.clone().filter(|_| cut_use(&self.st));
        if !force && want.is_some() == self.st.cut.data.is_some() {
            return;
        }
        if want.is_some() != self.st.cut.data.is_some() {
            // ключи слоёв (снег, туман, объект, ореол) — по номеру задачи: заново
            self.st.cut.job += 1;
        }
        self.st.cut.data = want;
        self.sync_wallclock();
    }

    /// скачать модели выбранного уровня (curl, по файлу; ход — по размеру обрывка)
    fn cut_download(&mut self) {
        if self.st.cut.dl.is_some() {
            return;
        }
        let t = tier(&self.st.set.cut_tier);
        let total: u64 = t.files.iter().map(|f| f.size).sum();
        self.st.cut.dl = Some((0, total));
        self.st.cut.err.clear();
        let tx = self.tx.clone();
        let files: Vec<(&'static str, &'static str, u64)> =
            t.files.iter().map(|f| (f.name, f.url, f.size)).collect();
        std::thread::spawn(move || {
            let dir = models_dir();
            let _ = std::fs::create_dir_all(&dir);
            let mut done = 0u64;
            for (name, url, size) in files {
                let p = dir.join(name);
                if let Some(d) = p.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                if std::fs::metadata(&p).is_ok_and(|m| m.len() == size) {
                    done += size;
                    continue;
                }
                let tmp = p.with_extension("part");
                let child = crate::proc::curl(3600, size + (1 << 20))
                    .args(["-f", "-L", "--retry", "3", "-o"])
                    .arg(&tmp)
                    .arg(url)
                    .stdin(std::process::Stdio::null())
                    .spawn();
                let Ok(mut child) = child else {
                    let _ = tx.send(Msg::CutDl(
                        None,
                        Err(crate::i18n::tr("нужен curl").to_string()),
                    ));
                    return;
                };
                let ok = loop {
                    if let Ok(Some(st)) = child.try_wait() {
                        break st.success();
                    }
                    let got = std::fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0);
                    let _ = tx.send(Msg::CutDl(Some(done + got), Ok(())));
                    std::thread::sleep(std::time::Duration::from_millis(400));
                };
                if !ok
                    || std::fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0) != size
                    || std::fs::rename(&tmp, &p).is_err()
                {
                    let _ = std::fs::remove_file(&tmp);
                    let _ = tx.send(Msg::CutDl(
                        None,
                        Err(crate::tf!("не скачалось: {}", "download failed: {}", name)),
                    ));
                    return;
                }
                done += size;
            }
            let _ = tx.send(Msg::CutDl(None, Ok(())));
        });
        self.dirty(&SKind::Settings);
    }

    pub fn cut_dl(&mut self, got: Option<u64>, r: Result<(), String>) {
        match (got, r) {
            (Some(g), _) => {
                if let Some(d) = &mut self.st.cut.dl {
                    d.0 = g;
                }
            }
            (None, r) => {
                self.st.cut.dl = None;
                if let Err(e) = r {
                    self.st.cut.err = e;
                }
                self.st.cut.key.clear();
                self.sync_cut();
            }
        }
        self.dirty(&SKind::Settings);
    }

    /// кнопки вкладки; true — обработано
    pub fn cut_click(&mut self, k: &str) -> bool {
        match k {
            "cut_dl" => self.cut_download(),
            "cut_del" => {
                for f in tier(&self.st.set.cut_tier).files {
                    let _ = std::fs::remove_file(models_dir().join(f.name));
                }
                self.st.cut.key.clear();
                self.sync_cut();
            }
            "cut_redo" => {
                let p = PathBuf::from(&self.st.cut.key);
                let _ = std::fs::remove_file(with_ext(&p, ".mask.png"));
                let _ = std::fs::remove_file(with_ext(&p, ".depth.png"));
                self.st.cut.key.clear();
                self.sync_cut();
            }
            // вручную наоборот тому, что сейчас; совпало с решением само — запись не нужна
            "cut_toggle" => {
                let name = cut_name(&self.st);
                let now = self.st.cut.data.is_some();
                let auto = auto_use(&self.st);
                if !now == auto {
                    self.st.set.cut_over.remove(&name);
                } else {
                    self.st.set.cut_over.insert(name, !now);
                }
                self.apply_cut(false);
            }
            _ => return false,
        }
        self.dirty(&SKind::Settings);
        true
    }
}

/// что с поиском объектов сейчас и плохо ли это; пусто — сказать нечего
pub fn status(st: &State) -> (String, bool) {
    let (s, c) = (&st.set, &st.cut);
    let got = have(tier(&s.cut_tier));
    // что сейчас: нет движка / нет модели / считает / готово / ошибка
    let src = crate::wall::source(st);
    if runtime().is_none() {
        (
            crate::i18n::tr(
                "нет onnxruntime: поставь пакет onnxruntime-cpu (или -cuda / -rocm для видеокарты)",
            )
            .to_string(),
            true,
        )
    } else if !c.err.is_empty() {
        (c.err.clone(), true)
    } else if src.is_none() {
        (
            crate::i18n::tr("обои из палитры — объекты не нужны").to_string(),
            false,
        )
    } else if !s.cut_on {
        (String::new(), false)
    } else if !got {
        (
            crate::i18n::tr("скачай модель — без неё эффекты работают без объектов").to_string(),
            false,
        )
    } else if c.busy {
        (crate::i18n::tr("ищу объекты…").to_string(), false)
    } else if c.data.is_some() {
        let d = if c.device.is_empty() {
            String::new()
        } else {
            format!(" · {}", c.device)
        };
        (format!("{}{d}", crate::i18n::tr("объекты найдены")), false)
    } else if let Some(h) = &c.held {
        // посчитано, но не используется: само (неудачная) или вручную
        match (h.bad, s.cut_over.contains_key(&cut_name(st))) {
            (Some(why), false) => (
                crate::tf!(
                    "вырезка неудачная: {} — эффекты по объекту на этих обоях выключены",
                    "bad cutout: {} — object effects are off for this wallpaper",
                    crate::i18n::tr(why)
                ),
                true,
            ),
            _ => (
                crate::i18n::tr("на этих обоях объект не используется").to_string(),
                false,
            ),
        }
    } else {
        (String::new(), false)
    }
}

/// раздел «объекты на обоях»; возвращает низ
pub fn tab(ui: &mut Ui, st: &State, b: R) -> i32 {
    use crate::settings::opt_btn;
    let s = &st.set;
    let c = &st.cut;
    let t = ui.t;
    let half = (b.w - 20) / 2;
    let (lx, rx) = (b.x, b.x + half + 20);
    let mut y = crate::settings::title(ui, b.x, b.y, b.w, "объекты на обоях");
    let faint = t.text_faint;
    if !crate::features::WEATHER {
        ui.text_in(
            crate::font::PX,
            R::new(b.x, y, b.w, 20),
            &crate::i18n::tr("модуль не собран: install.sh --weather"),
            faint,
        );
        return y + 20;
    }
    ui.toggle(
        R::new(b.x, y, b.w, 26),
        "искать объекты",
        "",
        s.cut_on,
        Act::SBool("cut_on"),
    );
    y += 36;
    let tr = tier(&s.cut_tier);
    opt_btn(
        ui,
        R::new(lx, y, half, 26),
        "модель",
        &tier_label(tr),
        Act::Drop("cut_tier"),
    );
    let got = have(tr);
    match c.dl {
        Some((d, all)) => {
            let k = d as f32 / all.max(1) as f32;
            let r = R::new(rx, y + 9, half, 8);
            ui.cv.fill(r, t.border.alpha(0.6));
            ui.cv
                .fill(R::new(r.x, r.y, (r.w as f32 * k) as i32, r.h), t.red);
            ui.text_in(
                crate::font::PX,
                R::new(rx, y - 8, half, 16),
                &format!("{} / {}", mb(d), mb(all)),
                faint,
            );
        }
        None if got => {
            ui.button(
                R::new(rx, y, half, 26),
                "удалить модель",
                "trash",
                Tone::Plain,
                false,
                true,
                Act::SCycle("cut_del"),
            );
        }
        None => {
            ui.button(
                R::new(rx, y, half, 26),
                "скачать",
                "down",
                Tone::Primary,
                false,
                true,
                Act::SCycle("cut_dl"),
            );
        }
    }
    y += 36;
    let (msg, bad) = status(st);
    if !msg.is_empty() {
        ui.text_in(
            crate::font::PX,
            R::new(b.x, y, b.w, 18),
            &msg,
            if bad { t.ember } else { faint },
        );
        y += 24;
    }
    if c.held.is_some() {
        // сам объект и глубина — в превью над панелью (кнопка «объект», wallfx.rs); пересчёт,
        // ручное решение и край — редкое, под «ещё»
        let (yy, open) = crate::wallfx::more(ui, st, b.x, y - 6, b.w);
        if !open {
            return yy;
        }
        y = yy;
        let _ = ui.button(
            R::new(lx, y, half, 26),
            "пересчитать",
            "redo",
            Tone::Plain,
            false,
            !c.busy,
            Act::SCycle("cut_redo"),
        );
        if c.held.is_some() {
            let (label, icon) = if c.data.is_some() {
                ("не использовать на этих обоях", "close")
            } else {
                ("всё равно использовать", "check")
            };
            let _ = ui.button(
                R::new(rx, y, half, 26),
                label,
                icon,
                Tone::Plain,
                false,
                true,
                Act::SCycle("cut_toggle"),
            );
        }
        y += 34;
        ui.toggle(R::new(b.x, y, b.w, 26), "сам отключать неудачную вырезку", "", s.cut_auto, Act::SBool("cut_auto"));
        y += 34;
        // край маски: светлый ореол из неба — сжать, рваный край — смягчить
        ui.slider(
            R::new(lx, y, half, 40),
            "край объекта",
            (s.cut_edge + 6.0) / 12.0,
            &if s.cut_edge > 0.0 {
                format!("+{} px", s.cut_edge)
            } else {
                format!("{} px", s.cut_edge)
            },
            12,
            Act::SSlider("cut_edge", -6.0, 6.0, 12),
        );
        ui.slider(
            R::new(rx, y, half, 40),
            "мягкость края",
            s.cut_soft / 6.0,
            &format!("{} px", s.cut_soft),
            12,
            Act::SSlider("cut_soft", 0.0, 6.0, 6),
        );
        y += 40;
    }
    y
}


// ── процесс расчёта ─────────────────────────────────────────────────────────

/// `hikari cutout КАРТИНКА ПРЕФИКС [уровень]` → ПРЕФИКС.mask.png, ПРЕФИКС.depth.png
pub fn cli(a: &[&str]) -> i32 {
    let (Some(src), Some(out)) = (a.first(), a.get(1)) else {
        eprintln!(
            "{}",
            crate::tf!(
                "как: hikari cutout КАРТИНКА ПРЕФИКС [potato|normal|quality]",
                "usage: hikari cutout IMAGE PREFIX [potato|normal|quality]"
            )
        );
        return 2;
    };
    let t = tier(a.get(2).copied().unwrap_or("normal"));
    #[cfg(feature = "weather")]
    {
        // расчёт фоновый: ниже по приоритету всего остального, шелл и окна не тормозят
        unsafe {
            libc::setpriority(libc::PRIO_PROCESS, 0, 15);
        }
        match infer::run(Path::new(src), t) {
            Ok((c, dev, ms)) => {
                let out = Path::new(out);
                let save = |ext: &str, v: &[u8]| {
                    image::save_buffer(
                        with_ext(out, ext),
                        v,
                        c.w as u32,
                        c.h as u32,
                        image::ExtendedColorType::L8,
                    )
                };
                if let Err(e) =
                    save(".mask.png", &c.mask).and_then(|_| save(".depth.png", &c.depth))
                {
                    eprintln!("{e}");
                    return 1;
                }
                println!("device {dev}");
                println!("time {ms} ms");
                0
            }
            Err(e) => {
                eprintln!("{e}");
                1
            }
        }
    }
    #[cfg(not(feature = "weather"))]
    {
        let _ = (src, out, t);
        eprintln!(
            "{}",
            crate::tf!(
                "модуль weather не собран",
                "the weather module is not built"
            )
        );
        1
    }
}

#[cfg(feature = "weather")]
mod infer {
    use super::{runtime, Cut, Seg, Tier, SIDE};
    use image::{imageops::FilterType, RgbImage};
    use ort::ep;
    use ort::session::Session;
    use ort::value::TensorRef;
    use std::path::Path;

    const IMAGENET: ([f32; 3], [f32; 3]) = ([0.485, 0.456, 0.406], [0.229, 0.224, 0.225]);

    fn e<E: std::fmt::Display>(x: E) -> String {
        x.to_string()
    }

    /// NCHW float: (пиксель/255 − среднее) / разброс
    fn tensor(img: &RgbImage, norm: ([f32; 3], [f32; 3])) -> Vec<f32> {
        let (w, h) = img.dimensions();
        let n = (w * h) as usize;
        let mut v = vec![0f32; 3 * n];
        for (i, p) in img.pixels().enumerate() {
            for c in 0..3 {
                v[c * n + i] = (p[c] as f32 / 255.0 - norm.0[c]) / norm.1[c];
            }
        }
        v
    }

    /// плоскость w×h float → u8 нужного размера (растяжение по min–max, бережно к выбросам)
    fn plane(v: &[f32], w: u32, h: u32, ow: u32, oh: u32, sigmoid: bool) -> Vec<u8> {
        let v: Vec<f32> = if sigmoid {
            v.iter().map(|x| 1.0 / (1.0 + (-x).exp())).collect()
        } else {
            v.to_vec()
        };
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for &x in &v {
            if x.is_finite() {
                lo = lo.min(x);
                hi = hi.max(x);
            }
        }
        let k = if sigmoid { 1.0 } else { (hi - lo).max(1e-6) };
        let lo = if sigmoid { 0.0 } else { lo };
        let g = image::GrayImage::from_fn(w, h, |x, y| {
            let t = ((v[(y * w + x) as usize] - lo) / k).clamp(0.0, 1.0);
            image::Luma([(t * 255.0).round() as u8])
        });
        image::imageops::resize(&g, ow, oh, FilterType::Triangle).into_raw()
    }

    /// сессия на видеокарте, если выйдет (CUDA, ROCm, OpenVINO — по очереди, каждая с ошибкой
    /// при отказе, а не молча на процессоре), иначе на процессоре; и чем она считает
    fn session(
        env: &ort::environment::Environment,
        p: &Path,
        gpu: bool,
    ) -> Result<(Session, &'static str), String> {
        let name = || {
            p.file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        if gpu {
            // память видеокарты бережно: 4 ГБ хватает только без жадного арены и рабочих буферов
            let cuda = ep::CUDA::default()
                .with_arena_extend_strategy(ep::ArenaExtendStrategy::SameAsRequested)
                .with_conv_max_workspace(false)
                .with_conv_algorithm_search(ep::cuda::ConvAlgorithmSearch::Heuristic)
                .build()
                .error_on_failure();
            let tries = [
                ("CUDA", cuda),
                ("ROCm", ep::ROCm::default().build().error_on_failure()),
                (
                    "OpenVINO",
                    ep::OpenVINO::default().build().error_on_failure(),
                ),
            ];
            for (dev, prov) in tries {
                let Ok(mut b) = Session::builder(env)
                    .map_err(e)?
                    .with_execution_providers([prov])
                else {
                    continue;
                };
                if let Ok(s) = b.commit_from_file(p) {
                    return Ok((s, dev));
                }
            }
        }
        // на процессоре — половина ядер: рабочий стол не должен вставать, пока считается
        let threads = (std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            / 2)
        .clamp(1, 4);
        let s = Session::builder(env)
            .map_err(e)?
            .with_intra_threads(threads)
            .map_err(e)?
            .commit_from_file(p)
            .map_err(|x| format!("{}: {x}", name()))?;
        Ok((s, "CPU"))
    }

    /// модель на картинке: на видеокарте, а не влезла (мало памяти) — заново на процессоре
    fn run_model(
        env: &ort::environment::Environment,
        p: &Path,
        img: &RgbImage,
        norm: ([f32; 3], [f32; 3]),
    ) -> Result<((Vec<f32>, u32, u32), &'static str), String> {
        let (mut s, dev) = session(env, p, true)?;
        match infer(&mut s, img, norm) {
            Ok(r) => Ok((r, dev)),
            Err(_) if dev != "CPU" => {
                drop(s);
                let (mut s, dev) = session(env, p, false)?;
                Ok((infer(&mut s, img, norm)?, dev))
            }
            Err(x) => Err(x),
        }
    }

    /// cuDNN 9.2x не отдаёт старые функции (…_v7) через libcudnn.so, а модуль CUDA onnxruntime
    /// собран под прежнюю раскладку: без них он не грузится и всё молча считается на процессоре.
    /// Подгрузить части cuDNN заранее и глобально — символы найдутся
    fn preload_cudnn() {
        for lib in [
            "libcudnn_graph.so.9",
            "libcudnn_ops.so.9",
            "libcudnn_cnn.so.9",
            "libcudnn_adv.so.9",
        ] {
            let c = std::ffi::CString::new(lib).unwrap_or_default();
            unsafe {
                libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL);
            }
        }
    }

    /// один прогон: картинка w×h → первая выходная плоскость (её w, h)
    fn infer(
        s: &mut Session,
        img: &RgbImage,
        norm: ([f32; 3], [f32; 3]),
    ) -> Result<(Vec<f32>, u32, u32), String> {
        let (w, h) = img.dimensions();
        let data = tensor(img, norm);
        let name = s.inputs()[0].name().to_string();
        // DA3 ждёт ещё ось видов: [1,1,3,H,W]
        let rank = s.inputs()[0].dtype().tensor_shape().map_or(4, |d| d.len());
        let dims: Vec<usize> = if rank == 5 {
            vec![1, 1, 3, h as usize, w as usize]
        } else {
            vec![1, 3, h as usize, w as usize]
        };
        let input = TensorRef::from_array_view((dims, &data[..])).map_err(e)?;
        let out = s.run(ort::inputs![name => input]).map_err(e)?;
        let (shape, v) = out[0].try_extract_tensor::<f32>().map_err(e)?;
        // [1,1,H,W] или [1,H,W]: две последние оси — размер
        let d: Vec<i64> = shape.iter().copied().collect();
        let (oh, ow) = (d[d.len() - 2] as u32, d[d.len() - 1] as u32);
        let v = &v[..(ow * oh) as usize];
        // fp16-сеть на видеокарте переполняется: одни NaN — ошибка, run_model пересчитает на процессоре
        if !v.iter().any(|x| x.is_finite()) {
            return Err("сеть вернула NaN".into());
        }
        Ok((v.to_vec(), ow, oh))
    }

    /// ort говорит только «dlopen failed» — спросить у самого dlopen, чего не хватает (часто
    /// библиотеки другой версии после неполного обновления системы)
    fn why_not(lib: &Path) -> Result<(), String> {
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(lib.as_os_str().as_bytes()).map_err(e)?;
        unsafe {
            let h = libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
            if h.is_null() {
                let m = libc::dlerror();
                let m = if m.is_null() {
                    String::new()
                } else {
                    std::ffi::CStr::from_ptr(m).to_string_lossy().into_owned()
                };
                let m = m
                    .split(": ")
                    .next()
                    .filter(|x| x.starts_with("lib") && !x.contains("onnxruntime"))
                    .map(|x| format!("onnxruntime не грузится: нет {x} — обнови систему"))
                    .unwrap_or(m);
                return Err(m);
            }
            libc::dlclose(h);
        }
        Ok(())
    }

    pub fn run(src: &Path, t: &Tier) -> Result<(Cut, String, u128), String> {
        let t0 = std::time::Instant::now();
        let lib = runtime().ok_or_else(|| "onnxruntime не найден".to_string())?;
        why_not(&lib)?;
        preload_cudnn();
        let env = ort::init_from(&lib)
            .map_err(e)?
            .with_name("hikari")
            .build()
            .map_err(e)?;
        let img = image::open(src).map_err(e)?.into_rgb8();
        let (iw, ih) = img.dimensions();
        let k = SIDE as f32 / iw.max(ih) as f32;
        let (ow, oh) = (
            ((iw as f32 * k).round() as u32).max(1),
            ((ih as f32 * k).round() as u32).max(1),
        );
        let dir = super::models_dir();

        // объект
        let (side, norm, sig) = match t.seg {
            Seg::Biref => (1024, IMAGENET, true),
            Seg::U2 => (320, IMAGENET, false),
        };
        let (mask, dev0) = {
            let x = image::imageops::resize(&img, side, side, FilterType::Triangle);
            let ((v, w, h), dev) = run_model(&env, &dir.join(t.files[0].name), &x, norm)?;
            (plane(&v, w, h, ow, oh, sig), dev)
        };

        // глубина: короткая сторона depth_side, обе кратны 14
        let (depth, dev1) = {
            let k = t.depth_side as f32 / iw.min(ih) as f32;
            let r14 = |v: f32| ((v / 14.0).round() as u32).max(1) * 14;
            let x = image::imageops::resize(
                &img,
                r14(iw as f32 * k),
                r14(ih as f32 * k),
                FilterType::Triangle,
            );
            let ((v, w, h), dev) = run_model(&env, &dir.join(t.files[1].name), &x, IMAGENET)?;
            let v = if t.depth_far {
                v.iter().map(|d| 1.0 / d.max(1e-3)).collect()
            } else {
                v
            };
            (plane(&v, w, h, ow, oh, false), dev)
        };
        // чем считалось на самом деле: объект и глубина могут разойтись (не влезло в видеокарту)
        let dev = if dev0 == dev1 {
            dev0.to_string()
        } else {
            format!("{dev0} + {dev1}")
        };
        let mut c = Cut {
            w: ow as i32,
            h: oh as i32,
            mask,
            depth,
            bad: None,
        };
        // нейросеть объекта не нашла (мост, здание во весь кадр) — ближний план из глубины
        if super::quality(&c).is_some() {
            let old = std::mem::replace(&mut c.mask, super::depth_mask(&c.depth));
            if super::quality(&c).is_some() {
                c.mask = old;
            } else {
                eprintln!("маска из глубины");
            }
        }
        Ok((
            c,
            dev,
            t0.elapsed().as_millis(),
        ))
    }
}

#[cfg(test)]
mod quality_tests {
    use super::*;

    fn cut(w: i32, h: i32, f: impl Fn(i32, i32) -> (u8, u8)) -> Cut {
        let (mut mask, mut depth) = (vec![], vec![]);
        for y in 0..h {
            for x in 0..w {
                let (m, d) = f(x, y);
                mask.push(m);
                depth.push(d);
            }
        }
        Cut {
            w,
            h,
            mask,
            depth,
            bad: None,
        }
    }

    #[test]
    fn subject_in_front_passes_pattern_and_empty_fail() {
        // фигура посередине и ближе фона
        let fig = |x: i32, y: i32| (x - 256).pow(2) + (y - 200).pow(2) < 90 * 90;
        let good = cut(
            512,
            320,
            |x, y| if fig(x, y) { (255, 220) } else { (0, 60) },
        );
        assert_eq!(quality(&good), None);
        assert!(quality(&cut(512, 320, |_, _| (0, 128))).is_some());
        // полоса во всю ширину, а глубина её не видит
        let band = cut(512, 320, |_, y| {
            (if (150..190).contains(&y) { 255 } else { 0 }, (y / 2) as u8)
        });
        assert!(quality(&band).is_some());
        // размытая неуверенная маска
        assert!(quality(&cut(512, 320, |x, _| ((x % 120) as u8 + 60, 100))).is_some());
    }

    /// вердикты по живому кэшу: cargo test -- --ignored quality_on_cache --nocapture
    #[test]
    #[ignore]
    fn quality_on_cache() {
        let mut names: Vec<_> = std::fs::read_dir(cache_dir())
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".mask.png"))
            .collect();
        names.sort();
        for n in names {
            let p = cache_dir().join(n.trim_end_matches(".mask.png"));
            if let Some(c) = Cut::load(&p) {
                println!("{} {:?}", &n[..6], quality(&c));
            }
        }
    }
}
