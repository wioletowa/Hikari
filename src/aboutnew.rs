// «О шелле» нового окна настроек — по странице «О телефоне» Nothing OS: сцепленные перемычками
// плитки (версия, компьютер, логотип), под ними железо и сам шелл. Вместо телефона — круглая
// точечная матрица, на ней загорается 光, «свет»: логотип hikari теми же клетками, что в
// assets/hikari.svg.

use crate::app::{App, State};
use crate::font::{px, PX};
use crate::gfx::{BoxStyle, C, R};
use crate::theme::CLEAR;
use crate::ui::{Act, Cur, Ui};
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::time::Instant;

/// 光 клетками, как в assets/hikari.svg
const LOGO: [&str; 7] = ["#..#..#", ".#.#.#.", "#######", "..#.#..", "..#.#..", ".#..#.#", "#...###"];
/// точек на клетку логотипа и на диаметр матрицы
const CELL: i32 = 3;
const DOTS: i32 = 31;
/// за сколько свет доходит до края
const SPREAD: f32 = 1.1;
/// сколько живёт волна от щелчка и сколько их разом
const RIPPLE: f32 = 0.9;
const RIPPLES: usize = 8;

#[derive(Default)]
pub struct About {
    /// когда загорелся логотип; None — загорится в первом же кадре
    pub lit: Cell<Option<Instant>>,
    /// волны от щелчков: когда и из какой точки матрицы
    ripples: RefCell<Vec<(Instant, f32, f32)>>,
    /// точка матрицы под курсором
    at: Cell<Option<(f32, f32)>>,
    loading: bool,
    /// вкладка «отладка» спрятана: её открывают и прячут три щелчка подряд правой кнопкой по логотипу
    pub debug: bool,
    taps: Vec<Instant>,
    pub specs: Vec<Spec>,
    /// модель компьютера
    pub machine: String,
}

/// строка о железе: значок, название, значение
pub struct Spec {
    pub icon: &'static str,
    pub name: &'static str,
    pub text: String,
}

fn read(p: &str) -> String {
    std::fs::read_to_string(p).unwrap_or_default().trim().to_string()
}

/// имя процессора без торгового мусора
fn cpu_name(info: &str) -> Option<String> {
    let l = info.lines().find(|l| l.starts_with("model name"))?;
    let s = l.split_once(':')?.1.replace("(R)", "").replace("(TM)", "").replace(" CPU", "");
    let s = s.split(" @").next().unwrap_or("").replace(" Processor", "");
    Some(s.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|s| !s.is_empty())
}

/// имя видеокарты без лишнего: в скобках — то, под которым её продают
fn gpu_name(vendor: &str, device: &str) -> String {
    let maker = ["NVIDIA", "AMD", "Intel"].into_iter().find(|m| vendor.contains(m)).unwrap_or("");
    let own = device.rsplit_once('[').and_then(|x| x.1.split(']').next()).unwrap_or(device);
    let own = own.split(" / Max-Q").next().unwrap_or(own).trim();
    if own.contains(maker) { own.to_string() } else { format!("{maker} {own}") }
}

/// имена производителя и устройства из pci.ids
fn pci_names(ids: &str, vendor: &str, device: &str) -> Option<(String, String)> {
    let mut lines = ids.lines().skip_while(|l| !l.starts_with(vendor) || !l[vendor.len()..].starts_with("  "));
    let maker = lines.next()?[vendor.len()..].trim().to_string();
    let own = lines
        .take_while(|l| l.starts_with('\t') || l.starts_with('#'))
        .find_map(|l| l.strip_prefix('\t').filter(|l| !l.starts_with('\t'))?.strip_prefix(device))?;
    Some((maker, own.trim().to_string()))
}

/// Видеокарты. Не lspci: он читает сами устройства и будит спящую карту — на ноутбуке это две
/// секунды. Номера в /sys система помнит и так
fn gpus(root: &Path) -> Vec<String> {
    let mut dirs: Vec<_> = std::fs::read_dir(root).into_iter().flatten().flatten().map(|e| e.path()).collect();
    dirs.sort();
    let get = |d: &Path, f: &str| std::fs::read_to_string(d.join(f)).unwrap_or_default().trim().to_string();
    let cards: Vec<_> = dirs.iter().filter(|d| get(d, "class").starts_with("0x03")).collect();
    if cards.is_empty() {
        return vec![];
    }
    let ids = ["/usr/share/hwdata/pci.ids", "/usr/share/misc/pci.ids"]
        .iter()
        .find_map(|p| std::fs::read(p).ok())
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    cards
        .into_iter()
        .filter_map(|d| {
            let id = |f| get(d, f).trim_start_matches("0x").to_string();
            pci_names(&ids, &id("vendor"), &id("device")).map(|(v, n)| gpu_name(&v, &n))
        })
        .collect()
}

fn gib(bytes: f64) -> String {
    let g = bytes / 1024.0 / 1024.0 / 1024.0;
    crate::tf!("{:.0} ГБ", "{:.0} GB", g)
}

/// ёмкость батареи, Вт·ч, и сколько её осталось от новой
fn battery() -> Option<String> {
    let dir = std::fs::read_dir("/sys/class/power_supply").ok()?;
    let bat = dir.flatten().map(|e| e.path()).find(|p| {
        p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("BAT"))
    })?;
    let num = |f: &str| read(&bat.join(f).display().to_string()).parse::<f64>().ok().filter(|v| *v > 0.0);
    let (now, new) = match (num("energy_full"), num("energy_full_design")) {
        (Some(a), Some(b)) => (a / 1e6, b / 1e6),
        _ => {
            let v = num("voltage_min_design")? / 1e6;
            (num("charge_full")? / 1e6 * v, num("charge_full_design")? / 1e6 * v)
        }
    };
    let part = (now / new * 100.0).min(100.0);
    Some(crate::tf!("{:.0} Вт·ч, {:.0} % от новой", "{:.0} Wh, {:.0} % of new", now, part))
}

fn machine() -> String {
    let dmi = |f: &str| read(&format!("/sys/devices/virtual/dmi/id/{f}"));
    // у Lenovo в product_name номер, а имя — в product_family
    let v = if dmi("sys_vendor").eq_ignore_ascii_case("lenovo") { dmi("product_family") } else { dmi("product_name") };
    let junk = ["", "System Product Name", "To Be Filled By O.E.M.", "Default string"];
    if junk.contains(&v.as_str()) {
        let board = dmi("board_name");
        if junk.contains(&board.as_str()) { read("/etc/hostname") } else { board }
    } else {
        v
    }
}

/// всё о железе; читается в своей нити: окно в это время живёт
fn load(screens: String) -> (Vec<Spec>, String) {
    let mut v = vec![];
    let mut add = |icon, name, text: Option<String>| {
        if let Some(text) = text.filter(|t| !t.is_empty()) {
            v.push(Spec { icon, name, text });
        }
    };
    add("cpu", "процессор", cpu_name(&read("/proc/cpuinfo")));
    add("chart", "видеокарта", Some(gpus(Path::new("/sys/bus/pci/devices")).join("\n")));
    let info = read("/proc/meminfo");
    let kb = info.lines().find_map(|l| l.strip_prefix("MemTotal:")?.split_whitespace().next()?.parse::<f64>().ok());
    add("ram", "память", kb.map(|k| gib(k * 1024.0)));
    // SAFETY: statvfs пишет в свою структуру, путь — строка с нулём на конце
    let disk = unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        (libc::statvfs(c"/".as_ptr(), &mut s) == 0).then(|| {
            let b = s.f_frsize as f64;
            let (all, free) = (gib(s.f_blocks as f64 * b), gib(s.f_bavail as f64 * b));
            crate::tf!("{}, свободно {}", "{}, {} free", all, free)
        })
    };
    add("save", "хранилище", disk);
    add("screen", "экран", Some(screens));
    add("bolt", "батарея", battery());
    let os = read("/etc/os-release");
    let os = os.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).map(|s| s.trim_matches('"').to_string());
    add("term", "система", os);
    add("gear", "ядро", Some(read("/proc/sys/kernel/osrelease")));
    (v, machine())
}

impl App {
    /// прочитать железо, если ещё не читали
    pub(crate) fn about_load(&mut self) {
        if std::mem::replace(&mut self.st.about.loading, true) {
            return;
        }
        let screens: Vec<String> = self
            .outputs
            .outputs()
            .filter_map(|o| self.outputs.info(&o))
            .filter_map(|i| {
                let m = i.modes.iter().find(|m| m.current)?;
                let hz = (m.refresh_rate as f32 / 1000.0).round();
                Some(crate::tf!("{}×{}, {} Гц", "{}×{}, {} Hz", m.dimensions.0, m.dimensions.1, hz))
            })
            .collect();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let (specs, machine) = load(screens.join("\n"));
            let _ = tx.send(crate::app::Msg::About(specs, machine));
        });
    }

    /// страницу открыли: логотип загорится заново
    pub(crate) fn about_opened(&mut self) {
        self.st.about.lit.set(None);
        self.st.about.ripples.borrow_mut().clear();
        self.about_load();
    }
}

/// знак точечного шрифта 5×7: строки сверху вниз, старший бит слева
fn sign(ch: char) -> [u8; 7] {
    match ch {
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'B' => [30, 17, 17, 30, 17, 17, 30],
        'D' => [30, 17, 17, 17, 17, 17, 30],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14],
        'K' => [17, 18, 20, 24, 20, 18, 17],
        'L' => [16, 16, 16, 16, 16, 16, 31],
        'M' => [17, 27, 21, 21, 17, 17, 17],
        'N' => [17, 25, 21, 19, 17, 17, 17],
        'P' => [30, 17, 17, 30, 16, 16, 16],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'W' => [17, 17, 17, 21, 21, 27, 17],
        'Y' => [17, 17, 10, 4, 4, 4, 4],
        'C' => [14, 17, 16, 16, 16, 17, 14],
        '0' => [14, 17, 17, 17, 17, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 6, 8, 16, 31],
        '3' => [30, 1, 1, 14, 1, 1, 30],
        '4' => [17, 17, 17, 31, 1, 1, 1],
        '5' => [31, 16, 30, 1, 1, 17, 14],
        '6' => [14, 16, 30, 17, 17, 17, 14],
        '7' => [31, 1, 2, 4, 4, 4, 4],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 17, 15, 1, 14],
        '.' => [0, 0, 0, 0, 0, 0, 4],
        _ => [0; 7],
    }
}

fn dot(ui: &mut Ui, x: f32, y: f32, d: f32, c: C) {
    ui.cv.smooth_dot(x, y, d, c);
}

/// строка точками; step — расстояние между ними. Возвращает высоту
fn dotted(ui: &mut Ui, x: i32, y: i32, step: f32, s: &str, c: C) -> i32 {
    let mut cx = x as f32;
    for ch in s.chars() {
        for (j, row) in sign(ch).iter().enumerate() {
            for i in (0..5).filter(|i| row & (16 >> i) != 0) {
                dot(ui, cx + i as f32 * step, y as f32 + j as f32 * step, step * 0.8, c);
            }
        }
        cx += step * if ch == '.' { 5.0 } else { 6.0 };
    }
    (7.0 * step) as i32
}

/// за столько надо успеть три щелчка
const TAPS: f32 = 1.5;

impl About {
    /// щелчок правой кнопкой по логотипу; true — третий подряд, отладка открылась или спряталась
    pub fn tap(&mut self) -> bool {
        self.taps.retain(|t| t.elapsed().as_secs_f32() < TAPS);
        self.taps.push(Instant::now());
        if self.taps.len() < 3 {
            return false;
        }
        self.taps.clear();
        self.debug = !self.debug;
        true
    }

    /// щелчок по матрице: ещё одна волна из-под курсора поверх уже бегущих, знак не гаснет
    pub fn ripple(&self) {
        let mid = (DOTS - 1) as f32 / 2.0;
        let (x, y) = self.at.get().unwrap_or((mid, mid));
        let mut v = self.ripples.borrow_mut();
        if v.len() >= RIPPLES {
            v.remove(0);
        }
        v.push((Instant::now(), x, y));
    }
}

/// высота волн в точке, 0..1; ages — сколько идёт каждая и откуда
fn swell(x: i32, y: i32, ages: &[(f32, f32, f32)]) -> f32 {
    let one = |&(t, ox, oy): &(f32, f32, f32)| {
        let far = ((x as f32 - ox).powi(2) + (y as f32 - oy).powi(2)).sqrt();
        let crest = (1.0 - (t / RIPPLE * DOTS as f32 - far).abs() / 3.0).max(0.0);
        crest * (1.0 - t / RIPPLE).max(0.0)
    };
    ages.iter().map(one).sum::<f32>().min(1.0)
}

/// яркость точки (x, y) матрицы: 0 — погашена. t — сколько свет уже идёт из середины
fn glow(x: i32, y: i32, t: f32) -> f32 {
    let mid = (DOTS - 1) as f32 / 2.0;
    let far = ((x as f32 - mid).powi(2) + (y as f32 - mid).powi(2)).sqrt() / mid;
    let first = (DOTS - 7 * CELL) / 2;
    let (cx, cy) = ((x - first).div_euclid(CELL), (y - first).div_euclid(CELL));
    let on = (0..7).contains(&cx) && (0..7).contains(&cy) && LOGO[cy as usize].as_bytes()[cx as usize] == b'#';
    // волна: гребень бежит наружу, за ним остаётся гореть сам знак
    let run = t / SPREAD * 1.35;
    let crest = (1.0 - ((run - far) * 5.0).abs()).max(0.0) * (1.0 - t / SPREAD).clamp(0.0, 1.0);
    let lit = ((run - far) * 5.0).clamp(0.0, 1.0);
    if on { lit.max(crest) } else { crest * 0.55 }
}

fn matrix(ui: &mut Ui, st: &State, r: R) {
    let t = ui.t;
    let d = (r.w.min(r.h) - 40).max(40);
    let step = d as f32 / DOTS as f32;
    let (x0, y0) = (r.x as f32 + (r.w - d) as f32 / 2.0, r.y as f32 + (r.h - d) as f32 / 2.0);
    // отсчёт — от кадра, который видно, а не от нажатия
    let from = st.about.lit.get().unwrap_or_else(Instant::now);
    st.about.lit.set(Some(from));
    let at = if st.animations() { from.elapsed().as_secs_f32().min(SPREAD) } else { SPREAD };
    ui.anim |= at < SPREAD;
    let mid = (DOTS - 1) as f32 / 2.0;
    let off = t.surface_hi.alpha(1.0);
    st.about.at.set(ui.ptr.filter(|_| ui.hover(r)).map(|(px, py)| {
        let at = |p: f64, o: i32, z: f32| (p as f32 - o as f32 - z) / step - 0.5;
        (at(px, ui.cv.ox, x0), at(py, ui.cv.oy, y0))
    }));
    let mut ripples = st.about.ripples.borrow_mut();
    ripples.retain(|w| st.animations() && w.0.elapsed().as_secs_f32() < RIPPLE);
    ui.anim |= !ripples.is_empty();
    let ages: Vec<_> = ripples.iter().map(|w| (w.0.elapsed().as_secs_f32(), w.1, w.2)).collect();
    drop(ripples);
    for y in 0..DOTS {
        for x in 0..DOTS {
            if (x as f32 - mid).powi(2) + (y as f32 - mid).powi(2) > (mid + 0.4).powi(2) {
                continue;
            }
            let k = glow(x, y, at);
            let w = swell(x, y, &ages);
            let size = step * (0.62 + 0.2 * k + 0.25 * w);
            let pad = (step - size) / 2.0;
            let c = off.lerp(t.text_hi, k.max(w * 0.6));
            dot(ui, x0 + x as f32 * step + pad, y0 + y as f32 * step + pad, size, c);
        }
    }
    // нажать — пустить волну
    ui.zone(r, Act::SCycle("about_light"), Cur::Pointer);
}

/// перемычка в зазоре между плитками: зазор закрыт, а концы вырезаны полукругом
fn bridge(ui: &mut Ui, r: R, c: C) {
    let tall = r.h > r.w;
    let (long, wide) = if tall { (r.h, r.w) } else { (r.w, r.h) };
    let rad = wide as f32 / 2.0;
    for i in 0..long {
        let end = (i.min(long - 1 - i) as f32 + 0.5).min(rad);
        // у края перемычки видна вырезка от круглого конца щели
        let cut = (rad * rad - end * end).max(0.0).sqrt();
        let side = (rad - cut).round() as i32;
        let parts = if end >= rad { [(0, wide), (0, 0)] } else { [(0, side), (wide - side, side)] };
        for (o, n) in parts.into_iter().filter(|p| p.1 > 0) {
            let p = if tall { R::new(r.x + o, r.y + i, n, 1) } else { R::new(r.x + i, r.y + o, 1, n) };
            ui.cv.fill(p, c);
        }
    }
}

const GAP: i32 = 6;
const RAD: i32 = 26;

/// плитки сверху; возвращает низ
fn tiles(ui: &mut Ui, st: &State, b: R) -> i32 {
    let t = ui.t;
    let w = (b.w - GAP) / 2;
    let h = (w * 48 / 100).clamp(130, 180);
    let tile = t.surface.alpha(1.0);
    let top = R::new(b.x, b.y, w, h);
    let low = R::new(b.x, top.bottom() + GAP, w, h);
    let tall = R::new(top.right() + GAP, b.y, b.right() - top.right() - GAP, 2 * h + GAP);
    let hot = ui.hover(top);
    for (r, c) in [(top, if hot { t.surface_hi.alpha(1.0) } else { tile }), (low, tile), (tall, tile)] {
        ui.cv.pxbox(r, &BoxStyle::new(c, CLEAR).radius(RAD));
    }
    // версия слева сверху держится за логотип, компьютер — за версию
    bridge(ui, R::new(top.right(), top.y + h / 3, GAP, h / 3), tile);
    bridge(ui, R::new(top.x + w / 3, top.bottom(), w / 3, GAP), tile);

    let step = if w > 240 { 4.0 } else { 3.2 };
    let y = top.y + 22;
    let dh = dotted(ui, top.x + 22, y, step, "HIKARI", t.text_hi);
    dotted(ui, top.x + 22, y + dh + 10, step, env!("CARGO_PKG_VERSION"), t.text_dim);
    let u = &st.upd;
    let status = if crate::update::from_nix() {
        crate::i18n::tr("обновляется через nix").to_string()
    } else if u.building() {
        crate::i18n::tr("идёт сборка").to_string()
    } else if let Some(v) = &u.avail {
        crate::tf!("есть обновление: {}", "Update available: {}", v)
    } else if u.status.is_empty() {
        crate::i18n::tr("проверить обновления").to_string()
    } else {
        u.status.clone()
    };
    let line = R::new(top.x + 22, top.bottom() - 38, w - 44, 22);
    ui.text_in(PX, line, &status, t.text_dim);
    ui.zone(top, Act::STab("update"), Cur::Pointer);

    let wm = crate::update::built_wm();
    dotted(ui, low.x + 22, low.y + 22, step, &wm.to_uppercase(), t.text_dim);
    let name = if st.about.machine.is_empty() { "hikari" } else { &st.about.machine };
    ui.cv
        .text_in(ui.f, px(19), R::new(low.x + 22, low.bottom() - 42, w - 44, 26), name, t.text);
    matrix(ui, st, tall);
    tall.bottom()
}

/// железо по два в ряд, ряды — одной карточкой; возвращает низ
fn specs(ui: &mut Ui, st: &State, b: R) -> i32 {
    let t = ui.t;
    // ещё читается — те же места с прочерками, чтобы страница не прыгнула
    let wait: Vec<Spec>;
    let list = if st.about.specs.is_empty() {
        wait = [
            ("cpu", "процессор"), ("chart", "видеокарта"), ("ram", "память"), ("save", "хранилище"),
            ("screen", "экран"), ("bolt", "батарея"), ("term", "система"), ("gear", "ядро"),
        ]
        .into_iter()
        .map(|(icon, name)| Spec { icon, name, text: "…".into() })
        .collect();
        &wait
    } else {
        &st.about.specs
    };
    let rows = list.len().div_ceil(2);
    let w = b.w / 2;
    let mut y = b.y;
    for (i, pair) in list.chunks(2).enumerate() {
        let tw = w - 36;
        let lines = pair.iter().map(|s| ui.f.wrap_height(px(15), &s.text, tw, 4)).max().unwrap_or(20);
        let r = R::new(b.x, y, b.w, 66 + lines + 14);
        crate::setnew::plate(ui, r, i == 0, i + 1 == rows, t.surface);
        for (j, s) in pair.iter().enumerate() {
            let x = r.x + 20 + j as i32 * w;
            ui.cv.icon_px(s.icon, x, r.y + 14, 22, t.text_dim);
            ui.text_in(PX, R::new(x, r.y + 42, tw, 20), s.name, t.text_hi);
            // названия железа — как есть
            ui.cv.text_wrap(ui.f, px(15), R::new(x, r.y + 64, tw, lines), &s.text, t.text_dim, 4);
        }
        y = r.bottom() + 2;
    }
    y + 10
}

pub(crate) fn tab(ui: &mut Ui, st: &State, b: R) {
    let y = tiles(ui, st, b) + 14;
    let y = specs(ui, st, R::new(b.x, y, b.w, 0));
    let y = crate::setnew::shell_card(ui, st, R::new(b.x, y, b.w, 0));
    ui.cv.reach = ui.cv.reach.max(y);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardware_names_are_short_and_human() {
        let cpu = "processor : 0\nmodel name\t: Intel(R) Core(TM) i7-9850H CPU @ 2.60GHz\n";
        assert_eq!(cpu_name(cpu).unwrap(), "Intel Core i7-9850H");
        assert_eq!(cpu_name("model name : AMD Ryzen 7 5800X 8-Core Processor\n").unwrap(), "AMD Ryzen 7 5800X 8-Core");
        assert!(cpu_name("Hardware : BCM").is_none());
        let ids = "# список\n1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\t73ff  Navi 23 [Radeon RX 6600]\n\t\t1002 1fb9  не то\n\
            10de  NVIDIA Corporation\n\t1fb8  TU117GLM [Quadro T2000 Mobile / Max-Q]\n8086  Intel Corporation\n\t3e9b  CoffeeLake-H GT2 [UHD Graphics 630]\n";
        let name = |v, d| pci_names(ids, v, d).map(|(v, d)| gpu_name(&v, &d));
        assert_eq!(name("8086", "3e9b").unwrap(), "Intel UHD Graphics 630");
        assert_eq!(name("10de", "1fb8").unwrap(), "NVIDIA Quadro T2000 Mobile");
        assert_eq!(name("1002", "73ff").unwrap(), "AMD Radeon RX 6600");
        // чужое устройство того же номера у соседнего производителя не берём
        assert!(name("1002", "1fb8").is_none() && name("1002", "1fb9").is_none() && name("ffff", "1").is_none());
    }

    #[test]
    fn light_spreads_and_leaves_only_the_sign() {
        // клетки те же, что в файле логотипа
        let svg = include_str!("../assets/hikari.svg");
        for (y, row) in LOGO.iter().enumerate() {
            for (x, c) in row.bytes().enumerate() {
                let cell = format!("<rect x=\"{}\" y=\"{}\" width=\"24\"", 44 + 24 * x, 44 + 24 * y);
                assert_eq!(svg.contains(&cell), c == b'#', "{x} {y}");
            }
        }
        let sum = |t: f32| (0..DOTS * DOTS).map(|i| glow(i % DOTS, i / DOTS, t)).sum::<f32>();
        assert!(sum(0.0) < 12.0);
        assert!(sum(0.4) > sum(0.1));
        let full = LOGO.concat().bytes().filter(|c| *c == b'#').count() as i32 * CELL * CELL;
        assert!((sum(SPREAD) - full as f32).abs() < 0.5, "{}", sum(SPREAD));
        // знак целиком внутри круга
        let mid = (DOTS - 1) as f32 / 2.0;
        assert!((CELL as f32 * 3.5 - 0.5) * 2f32.sqrt() <= mid);
        for ch in "HIKARI0123456789.NIRISWAYHYPRLANDUMBRIELLABWC".chars() {
            assert_ne!(sign(ch), [0; 7], "{ch}");
        }
    }
}
