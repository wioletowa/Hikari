// Датчики: ЦП, память, температура, сеть, диск, батарея — раз в секунду прямо из /proc и /sys
// (никаких процессов; только видеокарта NVIDIA — через nvidia-smi, у AMD всё есть в /sys). История по 120 точек — для графиков бара, всплывашек и виджетов.

use std::collections::VecDeque;
use std::fs;

pub const HIST: usize = 120;

#[derive(Default, Clone)]
pub struct Series {
    pub v: VecDeque<f32>,
}

impl Series {
    pub fn push(&mut self, x: f32) {
        if self.v.len() >= HIST {
            self.v.pop_front();
        }
        self.v.push_back(x);
    }
    pub fn max(&self) -> f32 {
        self.v.iter().copied().fold(0.0, f32::max)
    }
    /// последние n точек (старые — слева); недостающие — нули
    pub fn tail(&self, n: usize) -> Vec<f32> {
        let mut out = vec![0.0; n.saturating_sub(self.v.len())];
        let skip = self.v.len().saturating_sub(n);
        out.extend(self.v.iter().skip(skip));
        out
    }
}

#[derive(Default)]
pub struct Sys {
    pub cpu: f32,
    /// когда был последний замер (для бегущих графиков)
    pub at: Option<std::time::Instant>,
    pub mem: f32,
    pub mem_used: f64,
    pub mem_total: f64,
    pub swap: f32,
    pub temp: f32,
    pub gpu_temp: f32,
    pub gpu_load: f32,
    pub rx: f64,
    pub tx: f64,
    pub disk: f32,
    pub iface: String,
    pub ip: String,
    pub h_cpu: Series,
    pub h_mem: Series,
    pub h_temp: Series,
    pub h_gpu: Series,
    /// загрузка видеокарты (модуль `gpu` в баре со стилем «график»)
    pub h_gpu_load: Series,
    /// видеокарту есть чем спросить: amdgpu в /sys или nvidia-smi
    pub has_gpu: bool,
    pub h_rx: Series,
    pub h_tx: Series,
    pub online: bool,
    /// маршрут по умолчанию идёт через Wi-Fi (значок модуля `net`)
    pub wifi: bool,
    prev_cpu: Option<(u64, u64)>,
    prev_net: Option<(u64, u64, std::time::Instant)>,
    temp_path: Option<String>,
    tick: u64,
    pub want_gpu: bool,
    gpu_query: NvidiaQuery,
    /// AMD (amdgpu): температура и загрузка из /sys, без процессов
    gpu_sys: Option<(String, Option<String>)>,
    /// power/runtime_status карты NVIDIA: на ноутбуке она спит (RTD3), а nvidia-smi её будит
    nv_pm: Option<String>,
    /// дискретная NVIDIA спит: датчики не спрашиваем
    pub gpu_sleep: bool,
    /// батарея ноутбука; None — батареи нет
    pub bat: Option<Bat>,
}

type GpuReading = (f32, f32);

const GPU_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);
const GPU_MAX_OUTPUT: usize = 64 * 1024;

#[derive(Default)]
struct NvidiaQuery {
    // Пока нить не закончила и не подобрала ребёнка, следующий запрос не запускаем.
    pending: Option<std::sync::mpsc::Receiver<Option<GpuReading>>>,
    accept: bool,
}

impl NvidiaQuery {
    fn poll(&mut self, active: bool) -> Option<GpuReading> {
        // Если за время запроса датчик скрыли или карта уснула, результат уже не нужен.
        self.accept &= active;
        let rx = self.pending.as_ref()?;
        match rx.try_recv() {
            Ok(result) => {
                self.pending = None;
                result.filter(|_| self.accept)
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.pending = None;
                None
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
        }
    }

    fn start(&mut self, mut cmd: std::process::Command, timeout: std::time::Duration) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        if std::thread::Builder::new()
            .name("nvidia-query".into())
            .spawn(move || {
                let result = query_nvidia(&mut cmd, timeout);
                let _ = tx.send(result);
            })
            .is_err()
        {
            return false;
        }
        self.pending = Some(rx);
        self.accept = true;
        true
    }
}

/// Читаем вывод с потолком размера и времени в рабочей нити, не задерживая Wayland.
/// Неблокирующий pipe нужен и на случай, если процесс ничего не пишет или не закрывает stdout.
fn query_nvidia(
    cmd: &mut std::process::Command,
    timeout: std::time::Duration,
) -> Option<GpuReading> {
    use std::process::Stdio;
    let mut child = crate::proc::owned(cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let output = collect_gpu_output(&mut child, timeout);
    if output.is_none() {
        let _ = child.kill();
    }
    // try_wait уже мог подобрать процесс; wait сохраняет его статус.
    let _ = child.wait();
    let output = output?;
    // На системе с несколькими картами берём первую строку.
    let line = std::str::from_utf8(&output).ok()?.lines().next()?;
    let (temp, load) = line.split_once(',')?;
    let temp: f32 = temp.trim().parse().ok()?;
    let load: f32 = load.trim().parse().ok()?;
    (temp.is_finite() && load.is_finite()).then(|| (temp, (load / 100.0).clamp(0.0, 1.0)))
}

fn collect_gpu_output(
    child: &mut std::process::Child,
    timeout: std::time::Duration,
) -> Option<Vec<u8>> {
    use rustix::fs::{fcntl_getfl, fcntl_setfl, OFlags};
    use std::io::{ErrorKind, Read};
    use std::time::{Duration, Instant};

    let mut pipe = child.stdout.take()?;
    let flags = fcntl_getfl(&pipe).ok()?;
    fcntl_setfl(&pipe, flags | OFlags::NONBLOCK).ok()?;
    let deadline = Instant::now() + timeout;
    let mut out = Vec::new();
    let mut buf = [0; 4096];
    loop {
        let status = child.try_wait().ok()?;
        loop {
            if Instant::now() >= deadline {
                return None;
            }
            match pipe.read(&mut buf) {
                Ok(0) => break,
                Ok(n) if out.len() + n <= GPU_MAX_OUTPUT => out.extend_from_slice(&buf[..n]),
                Ok(_) => return None,
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return None,
            }
        }
        if let Some(status) = status {
            return status.success().then_some(out);
        }
        std::thread::sleep(
            Duration::from_millis(25).min(deadline.saturating_duration_since(Instant::now())),
        );
    }
}

/// датчики amdgpu: hwmon temp1_input (edge) и gpu_busy_percent той же карты
fn find_gpu() -> Option<(String, Option<String>)> {
    for e in fs::read_dir("/sys/class/hwmon").ok()?.flatten() {
        let p = e.path();
        if fs::read_to_string(p.join("name"))
            .unwrap_or_default()
            .trim()
            != "amdgpu"
            || !p.join("temp1_input").exists()
        {
            continue;
        }
        let busy = p.join("device/gpu_busy_percent");
        return Some((
            p.join("temp1_input").to_string_lossy().into(),
            busy.exists().then(|| busy.to_string_lossy().into()),
        ));
    }
    None
}

/// батарея: заряд, от сети ли, сколько минут до пустой (или до полной при зарядке)
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bat {
    pub pct: u8,
    /// идёт зарядка
    pub charging: bool,
    /// от сети, но не заряжается: полная или держит порог (Full, Not charging)
    pub plugged: bool,
    pub mins: Option<u32>,
}

/// заряд батарей системы (не мышек и наушников: у них scope=Device); несколько — по энергии
fn read_bat() -> Option<Bat> {
    let (mut now, mut full, mut rate, mut any) = (0.0f64, 0.0f64, 0.0f64, false);
    let (mut charging, mut plugged, mut discharging) = (false, false, false);
    for e in fs::read_dir("/sys/class/power_supply").ok()?.flatten() {
        let p = e.path();
        let rd = |k: &str| {
            fs::read_to_string(p.join(k))
                .map(|s| s.trim().to_string())
                .unwrap_or_default()
        };
        if rd("type") != "Battery" || rd("scope") == "Device" || rd("present") == "0" {
            continue;
        }
        let num = |k: &str| rd(k).parse::<f64>().ok();
        let (n, f) = match (
            num("energy_now").or(num("charge_now")),
            num("energy_full").or(num("charge_full")),
        ) {
            (Some(n), Some(f)) if f > 0.0 => {
                // мощность в тех же единицах, что запас: µW к µWh, µA к µAh
                rate += if num("energy_now").is_some() {
                    num("power_now")
                } else {
                    num("current_now")
                }
                .unwrap_or(0.0)
                .abs();
                (n, f)
            }
            _ => match num("capacity") {
                Some(c) => (c, 100.0),
                None => continue,
            },
        };
        now += n;
        full += f;
        any = true;
        match rd("status").as_str() {
            "Charging" => charging = true,
            "Discharging" => discharging = true,
            "Full" | "Not charging" => plugged = true,
            _ => {}
        }
    }
    if !any {
        return None;
    }
    // одна батарея разряжается, другая полная — значит, от батареи
    let plugged = plugged && !discharging && !charging;
    let left = if charging { full - now } else { now };
    let mins = (rate > 0.0 && (charging || discharging))
        .then(|| (left / rate * 60.0).round() as u32)
        .filter(|m| *m > 0 && *m < 100 * 60);
    Some(Bat {
        pct: ((now / full.max(1e-9)) * 100.0).round().clamp(0.0, 100.0) as u8,
        charging,
        plugged,
        mins,
    })
}

fn find_temp() -> Option<String> {
    let mut best: Option<(i32, String)> = None;
    for e in fs::read_dir("/sys/class/hwmon").ok()?.flatten() {
        let p = e.path();
        let name = fs::read_to_string(p.join("name"))
            .unwrap_or_default()
            .trim()
            .to_string();
        let rank = match name.as_str() {
            "k10temp" | "zenpower" => 3,
            "coretemp" => 3,
            "cpu_thermal" | "acpitz" => 1,
            _ => 0,
        };
        if rank == 0 {
            continue;
        }
        let input = p.join("temp1_input");
        if input.exists() && best.as_ref().map(|b| b.0 < rank).unwrap_or(true) {
            best = Some((rank, input.to_string_lossy().to_string()));
        }
    }
    best.map(|b| b.1).or_else(|| {
        let p = "/sys/class/thermal/thermal_zone0/temp";
        std::path::Path::new(p).exists().then(|| p.to_string())
    })
}

/// число из строки «Ключ: N kB» файлов /proc (meminfo, status, smaps_rollup)
pub fn kv_num(text: &str, key: &str) -> Option<f64> {
    text.lines()
        .find(|l| l.starts_with(key))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

/// видеокарты: папки device у /sys/class/drm/cardN (разъёмы cardN-… — не карты)
pub fn drm_cards() -> Vec<std::path::PathBuf> {
    let Ok(rd) = fs::read_dir("/sys/class/drm") else {
        return vec![];
    };
    rd.flatten()
        .filter(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.starts_with("card") && !n.contains('-'))
        })
        .map(|e| e.path().join("device"))
        .collect()
}

/// карта NVIDIA: файл её состояния питания
fn find_nv_pm() -> Option<String> {
    for d in drm_cards() {
        if fs::read_to_string(d.join("vendor"))
            .unwrap_or_default()
            .trim()
            == "0x10de"
        {
            let p = d.join("power/runtime_status");
            return p.exists().then(|| p.to_string_lossy().to_string());
        }
    }
    None
}

impl Sys {
    pub fn new() -> Sys {
        let gpu_sys = find_gpu();
        let has_gpu = gpu_sys.is_some() || crate::proc::which("nvidia-smi");
        let mut s = Sys {
            temp_path: find_temp(),
            gpu_sys,
            has_gpu,
            nv_pm: find_nv_pm(),
            bat: read_bat(),
            online: true,
            ..Default::default()
        };
        s.sample();
        s
    }

    fn read_cpu() -> Option<(u64, u64)> {
        let t = fs::read_to_string("/proc/stat").ok()?;
        let line = t.lines().next()?;
        let f: Vec<u64> = line
            .split_whitespace()
            .skip(1)
            .filter_map(|x| x.parse().ok())
            .collect();
        let idle = f.get(3)? + f.get(4).unwrap_or(&0);
        Some((idle, f.iter().sum()))
    }

    fn read_net(&mut self, route: &str, dev: Option<&str>) -> Option<(u64, u64)> {
        // интерфейс маршрута по умолчанию
        let iface = route
            .lines()
            .skip(1)
            .find(|l| l.split_whitespace().nth(1) == Some("00000000"))
            .and_then(|l| l.split_whitespace().next());
        self.online = iface.is_some();
        if iface.unwrap_or("") != self.iface {
            self.wifi = iface.is_some_and(|i| {
                std::path::Path::new("/sys/class/net")
                    .join(i)
                    .join("wireless")
                    .exists()
            });
            self.iface = iface.unwrap_or_default().to_owned();
            // Счётчики разных интерфейсов нельзя сравнивать между собой.
            self.prev_net = None;
        }
        let t = dev?;
        let (mut rx, mut tx) = (0u64, 0u64);
        let mut found = false;
        for l in t.lines().skip(2) {
            let (name, rest) = l.split_once(':')?;
            let name = name.trim();
            let use_it = match iface {
                Some(i) => name == i,
                None => name != "lo",
            };
            if !use_it {
                continue;
            }
            found = true;
            let mut f = rest.split_whitespace();
            rx = rx.checked_add(f.next()?.parse().ok()?)?;
            tx = tx.checked_add(f.nth(7)?.parse().ok()?)?;
        }
        // Маршрут мог смениться между чтением двух файлов /proc.
        if iface.is_some() && !found {
            return None;
        }
        Some((rx, tx))
    }

    fn sample_net(&mut self, route: &str, dev: Option<&str>, now: std::time::Instant) {
        // Первый замер и разрыв серии — нулевая скорость, а не последняя скорость.
        self.rx = 0.0;
        self.tx = 0.0;
        if let Some((rx, tx)) = self.read_net(route, dev) {
            if let Some((prx, ptx, pt)) = self.prev_net {
                let dt = now.duration_since(pt).as_secs_f64().max(0.1);
                self.rx = rx.saturating_sub(prx) as f64 / dt;
                self.tx = tx.saturating_sub(ptx) as f64 / dt;
            }
            self.prev_net = Some((rx, tx, now));
        } else {
            self.prev_net = None;
        }
    }

    pub fn sample(&mut self) {
        self.tick += 1;
        self.at = Some(std::time::Instant::now());
        if let Some((idle, total)) = Self::read_cpu() {
            if let Some((pi, pt)) = self.prev_cpu {
                let dt = total.saturating_sub(pt) as f32;
                if dt > 0.0 {
                    self.cpu = 1.0 - idle.saturating_sub(pi) as f32 / dt;
                }
            }
            self.prev_cpu = Some((idle, total));
        }
        if let Ok(t) = fs::read_to_string("/proc/meminfo") {
            let get = |k: &str| kv_num(&t, k).unwrap_or(0.0);
            let total = get("MemTotal:");
            let avail = get("MemAvailable:");
            if total > 0.0 {
                self.mem = (1.0 - avail / total) as f32;
                self.mem_used = (total - avail) / 1048576.0;
                self.mem_total = total / 1048576.0;
            }
            let st = get("SwapTotal:");
            if st > 0.0 {
                self.swap = (1.0 - get("SwapFree:") / st) as f32;
            }
        }
        if let Some(p) = &self.temp_path {
            if let Ok(v) = fs::read_to_string(p) {
                self.temp = v.trim().parse::<f32>().unwrap_or(0.0) / 1000.0;
            }
        }
        self.sample_net(
            &fs::read_to_string("/proc/net/route").unwrap_or_default(),
            fs::read_to_string("/proc/net/dev").ok().as_deref(),
            std::time::Instant::now(),
        );
        // видеокарта: nvidia-smi — процесс, поэтому раз в 3 с и только если нужно
        if let (true, Some((tp, busy))) = (self.want_gpu, &self.gpu_sys) {
            self.gpu_temp = fs::read_to_string(tp)
                .ok()
                .and_then(|v| v.trim().parse::<f32>().ok())
                .unwrap_or(0.0)
                / 1000.0;
            self.gpu_load = busy
                .as_ref()
                .and_then(|b| fs::read_to_string(b).ok())
                .and_then(|v| v.trim().parse::<f32>().ok())
                .unwrap_or(0.0)
                / 100.0;
        } else if self.want_gpu && self.tick % 3 == 0 {
            // спящую дискретку (ноутбук, RTD3) не будим: nvidia-smi раз в 3 с не дал бы ей уснуть
            self.gpu_sleep = self
                .nv_pm
                .as_ref()
                .and_then(|p| fs::read_to_string(p).ok())
                .map(|v| v.trim() == "suspended")
                .unwrap_or(false);
        }
        let active = self.want_gpu && self.gpu_sys.is_none() && !self.gpu_sleep;
        if let Some((t, l)) = self.gpu_query.poll(active) {
            self.gpu_temp = t;
            self.gpu_load = l;
        }
        if self.gpu_sleep {
            self.gpu_temp = 0.0;
            self.gpu_load = 0.0;
        } else if active && self.tick % 3 == 0 {
            let mut cmd = std::process::Command::new("nvidia-smi");
            cmd.args([
                "--query-gpu=temperature.gpu,utilization.gpu",
                "--format=csv,noheader,nounits",
            ]);
            self.gpu_query.start(cmd, GPU_TIMEOUT);
        }
        // батарея меняется медленно: раз в 5 с (и сразу, если её вставили/вынули — тоже за 5 с)
        if self.tick % 5 == 0 {
            self.bat = read_bat();
        }
        if self.tick % 30 == 1 {
            if let Ok(st) = nix_statvfs("/") {
                self.disk = st;
            }
            self.ip = local_ip(&self.iface);
        }
        self.h_cpu.push(self.cpu);
        self.h_mem.push(self.mem);
        self.h_temp.push(self.temp);
        self.h_gpu.push(self.gpu_temp);
        if self.want_gpu {
            self.h_gpu_load.push(self.gpu_load);
        }
        self.h_rx.push(self.rx as f32);
        self.h_tx.push(self.tx as f32);
    }

    pub fn series(&self, src: &str) -> (&Series, f32) {
        // источник и «полная шкала» для графика
        match src {
            "ram" => (&self.h_mem, 1.0),
            "temp" => (&self.h_temp, 100.0),
            "gpu" => (&self.h_gpu, 100.0),
            "gpu_load" => (&self.h_gpu_load, 1.0),
            "rx" => (&self.h_rx, self.h_rx.max().max(64.0 * 1024.0)),
            "tx" => (&self.h_tx, self.h_tx.max().max(64.0 * 1024.0)),
            _ => (&self.h_cpu, 1.0),
        }
    }
}

fn nix_statvfs(path: &str) -> Result<f32, ()> {
    let c = std::ffi::CString::new(path).map_err(|_| ())?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return Err(());
    }
    let total = st.f_blocks as f64 * st.f_frsize as f64;
    let free = st.f_bavail as f64 * st.f_frsize as f64;
    Ok(if total > 0.0 {
        (1.0 - free / total) as f32
    } else {
        0.0
    })
}

/// IPv4 интерфейса — из getifaddrs (netlink), без процесса `ip` в нити Wayland
fn local_ip(iface: &str) -> String {
    if iface.is_empty() {
        return String::new();
    }
    let mut all: *mut libc::ifaddrs = std::ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut all) } != 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut p = all;
    while !p.is_null() {
        let a = unsafe { &*p };
        p = a.ifa_next;
        if a.ifa_addr.is_null()
            || a.ifa_name.is_null()
            || unsafe { (*a.ifa_addr).sa_family } as i32 != libc::AF_INET
        {
            continue;
        }
        if unsafe { std::ffi::CStr::from_ptr(a.ifa_name) }.to_bytes() == iface.as_bytes() {
            let sin = unsafe { &*(a.ifa_addr as *const libc::sockaddr_in) };
            out = std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr)).to_string();
            break;
        }
    }
    unsafe { libc::freeifaddrs(all) };
    out
}

/// 1536 → «1.5K», в байтах в секунду
pub fn rate(b: f64) -> String {
    if b < 1024.0 {
        format!("{:.0}B", b)
    } else if b < 1024.0 * 1024.0 {
        format!("{:.0}K", b / 1024.0)
    } else if b < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1}M", b / 1048576.0)
    } else {
        format!("{:.1}G", b / 1073741824.0)
    }
}

/// своя память, МБ (настройки: «о шелле» и подпись слева): PSS — честная доля общих страниц,
/// как её меряют в README; без smaps_rollup (старое ядро) — RSS
pub fn self_mem_mb() -> f32 {
    let get = |f: &str, k: &str| fs::read_to_string(f).ok().and_then(|t| kv_num(&t, k));
    get("/proc/self/smaps_rollup", "Pss:")
        .or_else(|| get("/proc/self/status", "VmRSS:"))
        .map(|kb| kb as f32 / 1024.0)
        .unwrap_or(0.0)
}

// ── процессы (вкладка «система» панели) ─────────────────────────────────────
/// процесс для мини-btop: имя, загрузка CPU (доля всего процессора) и память
#[derive(Clone, Debug, Default)]
pub struct Proc {
    pub name: String,
    pub cpu: f32,
    pub mem: f64,
}

/// топ процессов по CPU: /proc/*/stat (utime + stime) и statm, без процессов наружу. Опрашивается,
/// только пока открыта вкладка
#[derive(Default)]
pub struct Procs {
    prev: std::collections::HashMap<u32, u64>,
    at: Option<std::time::Instant>,
    pub top: Vec<Proc>,
}

impl Procs {
    pub fn sample(&mut self) {
        let now = std::time::Instant::now();
        let dt = self
            .at
            .map(|t| now.duration_since(t).as_secs_f32())
            .unwrap_or(0.0);
        // тактов в секунду у ядра — 100 почти везде; ядер — для доли всего процессора
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1) as f32;
        let page = 4096.0;
        let mut seen = std::collections::HashMap::new();
        let mut list = vec![];
        let Ok(dir) = fs::read_dir("/proc") else {
            return;
        };
        for e in dir.flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else {
                continue;
            };
            let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
                continue;
            };
            let Some((name, ticks)) = parse_stat(&stat) else {
                continue;
            };
            seen.insert(pid, ticks);
            let cpu = match self.prev.get(&pid) {
                Some(p) if dt > 0.0 => ticks.saturating_sub(*p) as f32 / 100.0 / dt / cores,
                _ => 0.0,
            };
            let mem = fs::read_to_string(format!("/proc/{pid}/statm"))
                .ok()
                .and_then(|m| m.split_whitespace().nth(1)?.parse::<f64>().ok())
                .unwrap_or(0.0)
                * page;
            if mem > 0.0 {
                list.push(Proc { name, cpu, mem });
            }
        }
        // одинаковые имена (вкладки браузера, воркеры) — одной строкой
        let mut by_name: std::collections::HashMap<String, Proc> = std::collections::HashMap::new();
        for p in list {
            match by_name.get_mut(&p.name) {
                Some(m) => {
                    m.cpu += p.cpu;
                    m.mem += p.mem;
                }
                None => {
                    by_name.insert(p.name.clone(), p);
                }
            }
        }
        let mut merged: Vec<Proc> = by_name.into_values().collect();
        // равные — по имени: порядок обхода HashMap от опроса к опросу разный, строки бы прыгали
        merged.sort_by(|a, b| {
            b.cpu
                .total_cmp(&a.cpu)
                .then(b.mem.total_cmp(&a.mem))
                .then_with(|| a.name.cmp(&b.name))
        });
        merged.truncate(12);
        self.top = merged;
        self.prev = seen;
        self.at = Some(now);
    }
}

/// из /proc/PID/stat: имя (в скобках, может содержать пробелы) и utime + stime в тактах
fn parse_stat(s: &str) -> Option<(String, u64)> {
    let (a, b) = (s.find('(')?, s.rfind(')')?);
    let name = s.get(a + 1..b)?.to_string();
    let f: Vec<&str> = s.get(b + 2..)?.split_whitespace().collect();
    // после «) »: state — 0-е, utime — 11-е, stime — 12-е
    Some((
        name,
        f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?,
    ))
}

#[cfg(test)]
mod proc_tests {
    #[test]
    fn stat_line() {
        let s = "1234 (Web Content) S 1 2 3 4 5 6 7 8 9 10 250 50 0 0 20 0";
        assert_eq!(super::parse_stat(s), Some(("Web Content".into(), 300)));
    }
}

#[cfg(test)]
mod net_tests {
    use super::Sys;
    use std::time::{Duration, Instant};

    fn route(iface: Option<&str>) -> String {
        let mut s = String::from("Iface Destination Gateway Flags RefCnt Use Metric Mask\n");
        if let Some(iface) = iface {
            s += &format!("{iface} 00000000 01020304 0003 0 0 100 00000000\n");
        }
        s
    }

    fn dev(rows: &[(&str, u64, u64)]) -> String {
        let mut s = String::from("Inter-| Receive | Transmit\n face |bytes packets errs drop fifo frame compressed multicast|bytes packets errs drop fifo colls carrier compressed\n");
        for (iface, rx, tx) in rows {
            s += &format!(" {iface}: {rx} 0 0 0 0 0 0 0 {tx} 0 0 0 0 0 0 0\n");
        }
        s
    }

    fn sample(
        sys: &mut Sys,
        start: Instant,
        second: u64,
        iface: Option<&str>,
        rows: &[(&str, u64, u64)],
    ) {
        sys.sample_net(
            &route(iface),
            Some(&dev(rows)),
            start + Duration::from_secs(second),
        );
    }

    fn rates(sys: &Sys, expected: (f64, f64), label: &str) {
        let actual = (sys.rx, sys.tx);
        println!("{label}: RX/TX {actual:?} B/s (expected {expected:?})");
        assert_eq!(actual, expected, "{label}");
    }

    #[test]
    fn first_sample_and_same_interface_rates() {
        let mut sys = Sys::default();
        let start = Instant::now();
        sample(
            &mut sys,
            start,
            0,
            Some("wlan0"),
            &[("wlan0", 1000, 2000), ("eth0", 999999, 888888)],
        );
        rates(&sys, (0.0, 0.0), "first sample");
        sample(
            &mut sys,
            start,
            2,
            Some("wlan0"),
            &[("wlan0", 1200, 2400), ("eth0", 1000000, 900000)],
        );
        rates(&sys, (100.0, 200.0), "same interface, two seconds");
    }

    #[test]
    fn default_interface_switch_resets_rate_and_baseline() {
        let mut sys = Sys::default();
        let start = Instant::now();
        sample(&mut sys, start, 0, Some("wlan0"), &[("wlan0", 1000, 2000)]);
        sample(&mut sys, start, 1, Some("wlan0"), &[("wlan0", 1100, 2200)]);
        rates(&sys, (100.0, 200.0), "Wi-Fi before switch");
        sample(
            &mut sys,
            start,
            2,
            Some("eth0"),
            &[("wlan0", 1200, 2400), ("eth0", 900000, 800000)],
        );
        rates(&sys, (0.0, 0.0), "switch to Ethernet");
        assert_eq!(sys.iface, "eth0");
        sample(
            &mut sys,
            start,
            3,
            Some("eth0"),
            &[("eth0", 900600, 800300)],
        );
        rates(&sys, (600.0, 300.0), "Ethernet after switch");
        sample(&mut sys, start, 4, Some("wlan0"), &[("wlan0", 900, 1000)]);
        rates(&sys, (0.0, 0.0), "switch back to a lower counter");
    }

    #[test]
    fn losing_and_restoring_default_route_resets_rate() {
        let mut sys = Sys::default();
        let start = Instant::now();
        sample(&mut sys, start, 0, Some("eth0"), &[("eth0", 1000, 2000)]);
        sample(&mut sys, start, 1, Some("eth0"), &[("eth0", 1100, 2100)]);
        sample(
            &mut sys,
            start,
            2,
            None,
            &[
                ("lo", 90000, 90000),
                ("eth0", 1200, 2200),
                ("wlan0", 100000, 200000),
            ],
        );
        rates(&sys, (0.0, 0.0), "route lost, switch to aggregate");
        assert!(!sys.online);
        assert!(sys.iface.is_empty());
        sample(
            &mut sys,
            start,
            3,
            None,
            &[
                ("lo", 999999, 999999),
                ("eth0", 1300, 2300),
                ("wlan0", 100200, 200400),
            ],
        );
        rates(&sys, (300.0, 500.0), "aggregate excluding loopback");
        sample(
            &mut sys,
            start,
            4,
            Some("wlan0"),
            &[("wlan0", 100300, 200600)],
        );
        rates(&sys, (0.0, 0.0), "route restored");
        assert!(sys.online);
        sample(
            &mut sys,
            start,
            5,
            Some("wlan0"),
            &[("wlan0", 100400, 200700)],
        );
        rates(&sys, (100.0, 100.0), "restored route next sample");
    }

    #[test]
    fn missing_or_unreadable_counters_start_a_fresh_sample() {
        let mut sys = Sys::default();
        let start = Instant::now();
        sample(&mut sys, start, 0, Some("eth0"), &[("eth0", 1000, 2000)]);
        sample(&mut sys, start, 1, Some("eth0"), &[("eth0", 1500, 2700)]);
        sys.sample_net(&route(Some("eth0")), None, start + Duration::from_secs(2));
        rates(&sys, (0.0, 0.0), "unreadable /proc/net/dev");
        sample(
            &mut sys,
            start,
            3,
            Some("eth0"),
            &[("eth0", 800000, 900000)],
        );
        rates(&sys, (0.0, 0.0), "first sample after failed read");
        sample(&mut sys, start, 4, Some("eth0"), &[("wlan0", 2000, 4000)]);
        rates(&sys, (0.0, 0.0), "default interface disappeared");
        sample(
            &mut sys,
            start,
            5,
            Some("eth0"),
            &[("eth0", 900000, 1000000)],
        );
        rates(&sys, (0.0, 0.0), "default interface reappeared");
        sample(
            &mut sys,
            start,
            6,
            Some("eth0"),
            &[("eth0", 900300, 1000200)],
        );
        rates(&sys, (300.0, 200.0), "normal rates resumed");
    }

    #[test]
    fn decreasing_counters_do_not_underflow() {
        let mut sys = Sys::default();
        let start = Instant::now();
        sample(&mut sys, start, 0, Some("eth0"), &[("eth0", 10000, 20000)]);
        sample(&mut sys, start, 1, Some("eth0"), &[("eth0", 100, 20100)]);
        rates(&sys, (0.0, 100.0), "RX counter reset, valid TX");
        sample(&mut sys, start, 2, Some("eth0"), &[("eth0", 300, 100)]);
        rates(&sys, (200.0, 0.0), "TX counter reset, valid RX");
        sample(&mut sys, start, 3, Some("eth0"), &[("eth0", 600, 700)]);
        rates(&sys, (300.0, 600.0), "counter reset rebased");
    }
}

#[cfg(test)]
mod gpu_tests {
    use super::{query_nvidia, GpuReading, NvidiaQuery, GPU_TIMEOUT};
    use std::fs;
    use std::process::Command;
    use std::time::{Duration, Instant};

    fn mock(script: &str) -> Command {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", script]);
        cmd
    }

    fn finish(query: &mut NvidiaQuery) -> Option<GpuReading> {
        let limit = Instant::now() + Duration::from_secs(5);
        while query.pending.is_some() {
            if let Some(result) = query.poll(true) {
                return Some(result);
            }
            assert!(Instant::now() < limit, "GPU worker did not finish");
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    }

    #[test]
    fn nvidia_parses_first_gpu_only_after_success() {
        assert_eq!(
            query_nvidia(&mut mock("printf '47, 23\n58, 87\n'"), GPU_TIMEOUT),
            Some((47.0, 0.23))
        );
        assert!(query_nvidia(&mut mock("printf '47, 23\n'; exit 1"), GPU_TIMEOUT).is_none());
        assert!(query_nvidia(&mut mock("printf 'NaN, 23\n'"), GPU_TIMEOUT).is_none());
        assert!(query_nvidia(&mut mock("printf '47, N/A\n'"), GPU_TIMEOUT).is_none());
    }

    #[test]
    fn nvidia_timeout_kills_and_reaps_child() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("pid");
        let mut cmd = mock(r#"printf '%s' "$$" > "$1"; exec sleep 30"#);
        cmd.arg("mock-nvidia").arg(&path);
        let started = Instant::now();
        assert!(query_nvidia(&mut cmd, Duration::from_millis(200)).is_none());
        let elapsed = started.elapsed();
        assert!(elapsed < Duration::from_secs(5), "{elapsed:?}");
        let pid: i32 = fs::read_to_string(path).unwrap().parse().unwrap();
        // SAFETY: waitpid for the child started by this test; WNOHANG does not block.
        assert_eq!(
            unsafe { libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG) },
            -1
        );
        assert_eq!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::ECHILD)
        );
        eprintln!("mock timeout: {elapsed:?}, child {pid} reaped (ECHILD)");
    }

    #[test]
    fn nvidia_bounds_output() {
        let started = Instant::now();
        assert!(query_nvidia(&mut Command::new("yes"), GPU_TIMEOUT).is_none());
        assert!(started.elapsed() < Duration::from_secs(5));
        eprintln!("oversized mock stdout rejected in {:?}", started.elapsed());
    }

    #[test]
    fn nvidia_single_flight_discard_and_retry() {
        let mut query = NvidiaQuery::default();
        assert!(query.start(mock("sleep 0.2; printf '47, 23\n'"), GPU_TIMEOUT));
        for _ in 0..3 {
            assert!(!query.start(mock("printf '60, 99\n'"), GPU_TIMEOUT));
        }
        // Visibility changed while the first request was pending.
        assert!(query.poll(false).is_none());
        assert_eq!(finish(&mut query), None);
        assert!(query.start(mock("printf '48, 24\n'"), GPU_TIMEOUT));
        assert_eq!(finish(&mut query), Some((48.0, 0.24)));
        eprintln!(
            "single-flight: 3 duplicate starts rejected; stale result ignored; retry succeeded"
        );
    }
}
