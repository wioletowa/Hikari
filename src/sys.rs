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
    /// последние n точек; чего ещё не намеряли — первым известным: линия начинается ровной, а не
    /// отвесной чертой от нуля
    pub fn line(&self, n: usize) -> Vec<f32> {
        let first = self.v.front().copied().unwrap_or(0.0);
        let mut out = vec![first; n.saturating_sub(self.v.len())];
        out.extend(self.v.iter().skip(self.v.len().saturating_sub(n)));
        out
    }
    /// последние n точек (старые — слева); недостающие — нули
    pub fn tail(&self, n: usize) -> Vec<f32> {
        let mut out = vec![0.0; n.saturating_sub(self.v.len())];
        let skip = self.v.len().saturating_sub(n);
        out.extend(self.v.iter().skip(skip));
        out
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct GpuReading {
    temp: Option<f32>,
    load: Option<f32>,
    used: Option<u64>, // MiB
    total: Option<u64>, // MiB
}

fn finite(raw: &str) -> Option<f32> {
    raw.trim().parse::<f32>().ok().filter(|v| v.is_finite())
}

/// nvidia-smi сообщает MiB без единиц; первая строка — одна видеокарта.
fn parse_nvidia_gpu(raw: &str) -> Option<GpuReading> {
    let mut it = raw.lines().next()?.split(',').map(str::trim);
    let temp = finite(it.next()?);
    let load = finite(it.next()?).map(|v| (v / 100.0).clamp(0.0, 1.0));
    let used = it.next()?.parse::<u64>().ok();
    let total = it.next()?.parse::<u64>().ok().filter(|n| *n > 0);
    Some(GpuReading { temp, load, used, total })
}

const GPU_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);
const GPU_MAX_OUTPUT: usize = 64 * 1024;

#[derive(Default)]
struct NvidiaQuery {
    // Не запускаем следующую нить, пока предыдущая не подобрала процесс.
    pending: Option<NvidiaPending>,
}

struct NvidiaPending {
    rx: std::sync::mpsc::Receiver<Option<GpuReading>>,
    deadline: std::time::Instant,
    accept: bool,
}

impl NvidiaQuery {
    // None — ещё ждём, Some(None) — показания больше не действительны.
    fn poll(&mut self, active: bool) -> Option<Option<GpuReading>> {
        use std::sync::mpsc::TryRecvError;
        let pending = self.pending.as_mut()?;
        pending.accept &= active;
        let result = match pending.rx.try_recv() {
            Ok(reading) => reading.filter(|_| pending.accept),
            Err(TryRecvError::Disconnected) => None,
            Err(TryRecvError::Empty) if std::time::Instant::now() >= pending.deadline => {
                // На случай, если ядро задержало уборку процесса: цифры сбрасываем
                // независимо от нити, а новый запрос пока не запускаем.
                pending.accept = false;
                return Some(None);
            }
            Err(TryRecvError::Empty) => return None,
        };
        self.pending = None;
        Some(result)
    }

    fn start(&mut self, mut cmd: std::process::Command, timeout: std::time::Duration) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let deadline = std::time::Instant::now() + timeout;
        let (tx, rx) = std::sync::mpsc::channel();
        if std::thread::Builder::new()
            .name("nvidia-query".into())
            .spawn(move || {
                let _ = tx.send(query_nvidia(&mut cmd, deadline));
            })
            .is_err()
        {
            return false;
        }
        self.pending = Some(NvidiaPending {
            rx,
            deadline,
            accept: true,
        });
        true
    }
}

/// Читаем ограниченный объём за ограниченное время в рабочей нити; не ждём в Wayland.
fn query_nvidia(
    cmd: &mut std::process::Command,
    deadline: std::time::Instant,
) -> Option<GpuReading> {
    use std::process::Stdio;
    if std::time::Instant::now() >= deadline {
        return None;
    }
    let mut child = crate::proc::owned(cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let output = collect_gpu_output(&mut child, deadline);
    if output.is_none() {
        let _ = child.kill();
    }
    // Даже при таймауте подбираем процесс. try_wait мог это уже сделать.
    let _ = child.wait();
    parse_nvidia_gpu(std::str::from_utf8(&output?).ok()?)
}

fn collect_gpu_output(
    child: &mut std::process::Child,
    deadline: std::time::Instant,
) -> Option<Vec<u8>> {
    use rustix::fs::{fcntl_getfl, fcntl_setfl, OFlags};
    use std::io::{ErrorKind, Read};
    use std::time::{Duration, Instant};

    let mut pipe = child.stdout.take()?;
    let flags = fcntl_getfl(&pipe).ok()?;
    fcntl_setfl(&pipe, flags | OFlags::NONBLOCK).ok()?;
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

/// Датчики одной карты AMD: температура (миллиградусы), загрузка (%), память (байты).
struct AmdGpu {
    temp: std::path::PathBuf,
    device: std::path::PathBuf,
}

fn read_num<T: std::str::FromStr>(p: &std::path::Path) -> Option<T> {
    fs::read_to_string(p).ok()?.trim().parse().ok()
}

impl AmdGpu {
    fn read(&self) -> GpuReading {
        let temp = read_num::<f32>(&self.temp).filter(|v| v.is_finite()).map(|v| v / 1000.0);
        let load = read_num::<f32>(&self.device.join("gpu_busy_percent"))
            .filter(|v| v.is_finite()).map(|v| (v / 100.0).clamp(0.0, 1.0));
        let used = read_num::<u64>(&self.device.join("mem_info_vram_used")).map(|v| v / 1048576);
        let total = read_num::<u64>(&self.device.join("mem_info_vram_total"))
            .map(|v| v / 1048576).filter(|v| *v > 0);
        GpuReading { temp, load, used, total }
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
    pub gpu_temp_valid: bool,
    pub gpu_load_valid: bool,
    pub gpu_vram_used: Option<u64>,
    pub gpu_vram_total: Option<u64>,
    /// Только ёмкость числовой ячейки, не прошлые показания. Переживает сбой/сон датчика.
    pub(crate) gpu_vram_width_digits: u32,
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
    /// маршрут по умолчанию идёт через модем (LTE и подобное)
    pub mobile: bool,
    /// сколько дуг у значка Wi-Fi яркие (0–2); None — ядро уровня не говорит
    pub wifi_bars: Option<u8>,
    prev_cpu: Option<(u64, u64)>,
    prev_net: Option<(u64, u64, std::time::Instant)>,
    temp_path: Option<String>,
    tick: u64,
    pub want_gpu: bool,
    gpu_query: NvidiaQuery,
    /// AMD (amdgpu): температура, загрузка и видеопамять из /sys, без процессов
    gpu_sys: Option<AmdGpu>,
    /// power/runtime_status карты NVIDIA: на ноутбуке она спит (RTD3), а nvidia-smi её будит
    nv_pm: Option<String>,
    /// дискретная NVIDIA спит: датчики не спрашиваем
    pub gpu_sleep: bool,
    /// батарея ноутбука; None — батареи нет
    pub bat: Option<Bat>,
}

/// датчики amdgpu: hwmon temp1_input (edge), загрузка и VRAM той же карты
fn find_gpu() -> Option<AmdGpu> {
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
        return Some(AmdGpu {
            temp: p.join("temp1_input"),
            device: p.join("device"),
        });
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
    // None означает отсутствие надёжного состояния источника, не «от батареи».
    pub(crate) ac: Option<bool>,
    /// сколько сейчас идёт в батарею или из неё, Вт (0 — нисколько или датчика нет)
    pub watts: f32,
}

/// заряд батарей системы (не мышек и наушников: у них scope=Device); несколько — по энергии
fn read_bat() -> Option<Bat> {
    read_bat_from(std::path::Path::new("/sys/class/power_supply"))
}

fn read_bat_from(root: &std::path::Path) -> Option<Bat> {
    let (mut now, mut full, mut rate, mut any) = (0.0f64, 0.0f64, 0.0f64, false);
    let (mut charging, mut plugged, mut discharging) = (false, false, false);
    let mut ac = None;
    let mut watts = 0.0f64;
    for e in fs::read_dir(root).ok()?.flatten() {
        let p = e.path();
        let rd = |k: &str| {
            fs::read_to_string(p.join(k))
                .map(|s| s.trim().to_string())
                .unwrap_or_default()
        };
        let kind = rd("type");
        if rd("scope") == "Device" {
            continue;
        }
        if kind != "Battery" {
            if matches!(kind.as_str(), "Mains" | "USB" | "USB_C" | "USB_PD" | "USB_PD_DRP" | "Wireless") {
                match rd("online").as_str() {
                    "1" => ac = Some(true),
                    "0" if ac.is_none() => ac = Some(false),
                    _ => {}
                }
            }
            continue;
        }
        if rd("present") == "0" { continue; }
        let num = |k: &str| rd(k).parse::<f64>().ok();
        let (n, f) = match (
            num("energy_now").or(num("charge_now")),
            num("energy_full").or(num("charge_full")),
        ) {
            (Some(n), Some(f)) if f > 0.0 => {
                watts += num("power_now")
                    .or_else(|| Some(num("current_now")? * num("voltage_now")? / 1e6))
                    .unwrap_or(0.0)
                    .abs()
                    / 1e6;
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
        watts: watts as f32,
        ac: ac.or_else(|| {
            if charging || plugged { Some(true) }
            else if discharging { Some(false) }
            else { None }
        }),
    })
}

#[cfg(test)]
mod flow_battery_tests {
    use super::*;
    use std::path::Path;

    fn supply(root: &Path, id: &str, data: &[(&str, &str)]) {
        let p = root.join(id);
        fs::create_dir_all(&p).unwrap();
        for (key, value) in data {
            fs::write(p.join(key), value).unwrap();
        }
    }

    #[test]
    fn online_adapter_and_unknown_power_are_distinguished() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        supply(p, "BAT0", &[("type","Battery"), ("capacity","18"), ("status","Unknown")]);
        assert_eq!(read_bat_from(p).unwrap().ac, None);
        supply(p, "USB-device", &[("type","USB"), ("scope","Device"), ("online","1")]);
        assert_eq!(read_bat_from(p).unwrap().ac, None);
        supply(p, "AC", &[("type","Mains"), ("online","1")]);
        let bat = read_bat_from(p).unwrap();
        assert_eq!((bat.pct,bat.ac),(18,Some(true)));
        supply(p, "USB-C", &[("type","USB_C"), ("online","0")]);
        assert_eq!(read_bat_from(p).unwrap().ac, Some(true));
        supply(p, "AC", &[("online","0")]);
        assert_eq!(read_bat_from(p).unwrap().ac, Some(false));
    }

    #[test]
    fn battery_status_is_fallback_but_not_for_hardware_absence() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        assert!(read_bat_from(p).is_none());
        for (status,ac) in [("Discharging",Some(false)), ("Charging",Some(true)), ("Full",Some(true)), ("Unknown",None)] {
            supply(p,"BAT0",&[("type","Battery"),("capacity","19"),("status",status)]);
            let bat=read_bat_from(p).unwrap();
            assert_eq!((bat.pct,bat.ac),(19,ac));
        }
    }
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

    fn apply_gpu(&mut self, reading: Option<GpuReading>) {
        let r = reading.unwrap_or_default();
        self.gpu_temp_valid = r.temp.is_some();
        self.gpu_load_valid = r.load.is_some();
        self.gpu_temp = r.temp.unwrap_or(0.0);
        self.gpu_load = r.load.unwrap_or(0.0);
        self.gpu_vram_used = r.used;
        self.gpu_vram_total = r.total;
        if let Some(max) = r.used.into_iter().chain(r.total).max() {
            let digits = max.checked_ilog10().unwrap_or(0) + 1;
            // Пока объём неизвестен, не сжимать ячейку до первых единиц MiB.
            let initial = if r.total.is_none() && self.gpu_vram_width_digits == 0 { 4 } else { 1 };
            self.gpu_vram_width_digits = self.gpu_vram_width_digits.max(digits.max(initial));
        }
    }

    fn update_nvidia(&mut self, sleeping: bool) -> bool {
        self.gpu_sleep = sleeping;
        let active = self.want_gpu && !sleeping;
        let reading = self.gpu_query.poll(active);
        if !active {
            self.apply_gpu(None);
        } else if let Some(reading) = reading {
            self.apply_gpu(reading);
        }
        active
    }

    fn sample_gpu(&mut self) {
        if let Some(amd) = &self.gpu_sys {
            let reading = self.want_gpu.then(|| amd.read());
            let _ = self.gpu_query.poll(false);
            self.gpu_sleep = false;
            self.apply_gpu(reading);
            return;
        }

        // Читаем runtime_status до приёма ответа: результат запроса, начатого
        // до сна дискретки, не должен перезаписать сброс показаний.
        let sleeping = self.want_gpu
            && self.nv_pm.as_ref()
                .and_then(|p| fs::read_to_string(p).ok())
                .is_some_and(|v| v.trim() == "suspended");
        if self.update_nvidia(sleeping) && self.tick % 3 == 0 && self.gpu_query.pending.is_none() {
            let mut cmd = std::process::Command::new("nvidia-smi");
            cmd.args([
                "--query-gpu=temperature.gpu,utilization.gpu,memory.used,memory.total",
                "--format=csv,noheader,nounits",
            ]);
            if !self.gpu_query.start(cmd, GPU_TIMEOUT) {
                self.apply_gpu(None);
            }
        }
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
            self.mobile = iface.is_some_and(is_mobile);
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
        self.wifi_bars = self
            .wifi
            .then(|| fs::read_to_string("/proc/net/wireless").ok())
            .flatten()
            .and_then(|t| wifi_quality(&t, &self.iface))
            .map(|q| bars(q, self.wifi_bars));
        // nvidia-smi запускаем раз в 3 с и только если нужны показания.
        self.sample_gpu();
        // батарея меняется медленно: раз в 5 с (и сразу, если её вставили/вынули — тоже за 5 с)
        if self.tick % 5 == 0 {
            self.bat = read_bat();
        }
        if self.tick % 30 == 1 {
            if let Ok(st) = nix_statvfs(&disk_dir(&hikari_px::paths::home())) {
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

/// модем: ядро само помечает его интерфейс (DEVTYPE=wwan), имя выручает, если пометки нет
fn is_mobile(iface: &str) -> bool {
    iface.starts_with("wwan")
        || fs::read_to_string(std::path::Path::new("/sys/class/net").join(iface).join("uevent"))
            .is_ok_and(|t| t.lines().any(|l| l == "DEVTYPE=wwan"))
}

/// качество связи, %: второе число строки интерфейса в /proc/net/wireless, у ядра оно до 70
fn wifi_quality(text: &str, iface: &str) -> Option<u8> {
    let row = text.lines().find_map(|l| l.trim().strip_prefix(iface)?.strip_prefix(':'))?;
    let q: f32 = row.split_whitespace().nth(1)?.trim_end_matches('.').parse().ok()?;
    Some((q / 70.0 * 100.0).clamp(0.0, 100.0) as u8)
}

/// Дуги по силе сигнала. Рядом с границей держится прежнее число (was), чтобы значок не мигал.
pub fn bars(pct: u8, was: Option<u8>) -> u8 {
    let level = |p: i32| u8::from(p >= 34) + u8::from(p >= 67);
    let p = i32::from(pct);
    match was {
        Some(w) if (level(p - 4)..=level(p + 4)).contains(&w) => w,
        _ => level(p),
    }
}

#[cfg(test)]
mod wifi_tests {
    use super::*;

    #[test]
    fn bars_follow_the_signal_and_do_not_flicker() {
        let t = "Inter-| sta-|   Quality\n face | tus | link level\nwlp82s0: 0000   38.  -72.  -256  0\n";
        assert_eq!(wifi_quality(t, "wlp82s0"), Some(54));
        assert_eq!(wifi_quality(t, "wlp8"), None);
        assert_eq!([10, 50, 90].map(|p| bars(p, None)), [0, 1, 2]);
        assert_eq!((bars(68, Some(1)), bars(65, Some(2)), bars(75, Some(1))), (1, 2, 2));
    }
}

/// Место на каком разделе показывать: домашняя папка на своём — она, иначе корень. Спрашиваем каждый
/// раз: раздел могут подключить уже при работающем шелле
fn disk_dir(home: &std::path::Path) -> std::path::PathBuf {
    use std::os::unix::fs::MetadataExt;
    let root = std::path::Path::new("/");
    let dev = |p: &std::path::Path| fs::metadata(p).ok().map(|m| m.dev());
    let own = dev(home).is_some_and(|d| Some(d) != dev(root));
    if own { home } else { root }.to_path_buf()
}

fn nix_statvfs(path: &std::path::Path) -> Result<f32, ()> {
    let c = std::ffi::CString::new(std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str())).map_err(|_| ())?;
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
mod gpu_tests {
    use super::*;
    use std::process::Command;
    use std::time::{Duration, Instant};

    fn mock(script: &str) -> Command {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", script]);
        cmd
    }

    fn finish(s: &mut Sys) {
        let end = Instant::now() + Duration::from_secs(5);
        while s.gpu_query.pending.is_some() {
            s.update_nvidia(false);
            assert!(Instant::now() < end, "работник GPU не завершился");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn nvidia_timeout_reaps_clears_and_recovers() {
        let dir = tempfile::tempdir().unwrap();
        let pidfile = dir.path().join("pid");
        let mut cmd = mock("printf '%s' \"$$\" > \"$1\"; exec sleep 30");
        cmd.arg("mock-nvidia").arg(&pidfile);
        let mut s = Sys {
            want_gpu: true,
            ..Default::default()
        };
        s.apply_gpu(parse_nvidia_gpu("42, 4, 500, 8192"));
        assert!(s.gpu_query.start(cmd, Duration::from_millis(500)));
        assert!(!s.gpu_query.start(mock("exit 0"), GPU_TIMEOUT));
        finish(&mut s);
        assert!(!s.gpu_temp_valid && !s.gpu_load_valid);
        assert_eq!((s.gpu_vram_used, s.gpu_vram_total), (None, None));
        let pid: libc::pid_t = fs::read_to_string(pidfile).unwrap().parse().unwrap();
        // SAFETY: PID ребёнка этого теста, WNOHANG не блокирует.
        assert_eq!(unsafe { libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG) }, -1);
        assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(libc::ECHILD));

        assert!(s.gpu_query.start(mock("printf '57, N/A, 4096, 8192\\n'"), GPU_TIMEOUT));
        finish(&mut s);
        assert!(s.gpu_temp_valid && !s.gpu_load_valid);
        assert_eq!(s.gpu_temp, 57.0);
        assert_eq!((s.gpu_vram_used, s.gpu_vram_total), (Some(4096), Some(8192)));
    }

    #[test]
    fn nvidia_ignores_reply_after_disable_or_sleep() {
        for sleeping in [false, true] {
            let mut s = Sys { want_gpu: true, ..Default::default() };
            s.apply_gpu(parse_nvidia_gpu("42, 4, 500, 8192"));
            assert!(s.gpu_query.start(mock("sleep 0.1; printf '99, 85, 6000, 8192\\n'"), GPU_TIMEOUT));
            s.want_gpu = sleeping;
            assert!(!s.update_nvidia(sleeping));
            s.want_gpu = true;
            finish(&mut s);
            assert!(!s.gpu_temp_valid && !s.gpu_load_valid);
            assert_eq!(s.gpu_vram_used, None);
        }
    }

    #[test]
    fn nvidia_expired_worker_clears_even_before_reap() {
        let mut s = Sys { want_gpu: true, ..Default::default() };
        s.apply_gpu(parse_nvidia_gpu("42, 4, 500, 8192"));
        let (tx, rx) = std::sync::mpsc::channel();
        s.gpu_query.pending = Some(NvidiaPending {
            rx,
            deadline: Instant::now(),
            accept: true,
        });
        s.update_nvidia(false);
        assert!(!s.gpu_temp_valid && !s.gpu_load_valid);
        assert!(s.gpu_query.pending.is_some());
        assert!(!s.gpu_query.start(mock("exit 0"), GPU_TIMEOUT));
        tx.send(parse_nvidia_gpu("99, 85, 6000, 8192")).unwrap();
        finish(&mut s);
        assert!(!s.gpu_temp_valid);
    }

    #[test]
    fn nvidia_rejects_oversized_output_and_failed_command() {
        assert!(query_nvidia(&mut Command::new("yes"), Instant::now() + GPU_TIMEOUT).is_none());
        let mut cmd = mock("printf '57, N/A, 4096, 8192\\n'; exit 1");
        assert!(query_nvidia(&mut cmd, Instant::now() + GPU_TIMEOUT).is_none());
    }

    #[test]
    fn gpu_vram_width_hint_survives_timeout_and_small_values() {
        let mut s = Sys::default();
        s.apply_gpu(parse_nvidia_gpu("42, 0, 7, 24576"));
        assert_eq!(s.gpu_vram_width_digits, 5);
        s.apply_gpu(None);
        assert_eq!((s.gpu_vram_used, s.gpu_vram_total), (None, None));
        assert_eq!(s.gpu_vram_width_digits, 5);
        s.apply_gpu(parse_nvidia_gpu("42, 0, 1, N/A"));
        assert_eq!(s.gpu_vram_width_digits, 5);
    }

    #[test]
    fn nvidia_first_row_and_missing_fields() {
        let r = parse_nvidia_gpu("51, 2, 802, 8188\n42, 7, 100, 4096").unwrap();
        assert_eq!(r.temp, Some(51.0));
        assert_eq!(r.load, Some(0.02));
        assert_eq!(r.used, Some(802));
        assert_eq!(r.total, Some(8188));
        let r = parse_nvidia_gpu("N/A, 0, N/A, 0").unwrap();
        assert_eq!(r.temp, None);
        assert_eq!(r.load, Some(0.0));
        assert_eq!(r.used, None);
        assert_eq!(r.total, None);
        assert!(parse_nvidia_gpu("").is_none());
    }

    #[test]
    fn amd_vram_bytes_to_mib() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        fs::write(p.join("temp1_input"), "54000").unwrap();
        fs::write(p.join("gpu_busy_percent"), "37").unwrap();
        fs::write(p.join("mem_info_vram_used"), "1073741824").unwrap();
        fs::write(p.join("mem_info_vram_total"), "8589934592").unwrap();
        let amd = AmdGpu { temp: p.join("temp1_input"), device: p.to_path_buf() };
        let r = amd.read();
        assert_eq!(r.temp, Some(54.0));
        assert_eq!(r.load, Some(0.37));
        assert_eq!(r.used, Some(1024));
        assert_eq!(r.total, Some(8192));
        fs::remove_file(p.join("mem_info_vram_used")).unwrap();
        assert_eq!(amd.read().used, None);
        let mut s = Sys::default();
        s.apply_gpu(Some(r));
        s.apply_gpu(None);
        assert!(!s.gpu_temp_valid && !s.gpu_load_valid);
        assert_eq!(s.gpu_vram_used, None);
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
mod disk_tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn separate_home_is_measured_instead_of_root() {
        // /proc — всегда отдельная файловая система, как вынесенный /home
        assert_eq!(disk_dir(Path::new("/proc")), Path::new("/proc"));
        assert_eq!(disk_dir(Path::new("/")), Path::new("/"));
        // папки нет — корень
        assert_eq!(disk_dir(Path::new("/no/such/home")), Path::new("/"));
        let used = nix_statvfs(&disk_dir(&hikari_px::paths::home())).unwrap();
        println!("DISK {:?} {:.0}%", disk_dir(&hikari_px::paths::home()), used * 100.0);
        assert!((0.0..=1.0).contains(&used));
    }
}
