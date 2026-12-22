// Подсветка экрана и клавиатуры, Caps Lock и Num Lock для OSD: sysfs не шлёт событий, поэтому
// нить читает несколько маленьких файлов раз в 150 мс и сообщает только об изменениях.

use crate::app::Msg;
use calloop::channel::Sender;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Leds {
    /// яркость 0..1; None — подсветки нет (стационарный монитор)
    pub bright: Option<f32>,
    /// Число уже перечисленных экранных устройств; не добавляет опросов при выключенном Flow.
    pub(crate) screen_devices: usize,
    /// Последнее изменение для OSD. Ползунок панели по-прежнему управляет первым экраном.
    pub screen_osd: Option<f32>,
    pub kbd: f32,
    pub caps: bool,
    pub num: bool,
}

fn read_num(p: &Path) -> Option<u64> {
    std::fs::read_to_string(p).ok()?.trim().parse().ok()
}

struct Backlight {
    path: PathBuf,
    max: u64,
    last: Option<u64>,
}

impl Backlight {
    fn level(&self) -> Option<f32> {
        self.last.map(|v| v.min(self.max) as f32 / self.max as f32)
    }
}

fn keyboard(name: &str) -> bool {
    let f = name.rsplit(':').next().unwrap_or_default();
    f == "kbd_backlight"
        || f.starts_with("kbd_backlight-")
        || f.starts_with("kbd_zoned_backlight-")
        || f.strip_prefix("kbd_backlight_")
            .is_some_and(|n| n.parse::<u32>().is_ok())
}

/// Первое чтение нового устройства — исходный уровень, а не событие.
fn scan(dir: &Path, accept: fn(&str) -> bool, old: &[Backlight]) -> Vec<Backlight> {
    let mut devices: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| accept(&e.file_name().to_string_lossy()))
        .filter_map(|e| {
            let path = e.path().join("brightness");
            let max = read_num(&e.path().join("max_brightness")).filter(|m| *m > 0)?;
            let last = old
                .iter()
                .find(|b| b.path == path && b.max == max)
                .and_then(|b| b.last);
            Some(Backlight { path, max, last })
        })
        .collect();
    devices.sort_by(|a, b| a.path.cmp(&b.path));
    devices
}

#[derive(Clone, Copy, Debug)]
pub struct Changes {
    screen: bool,
    keyboard: bool,
}

impl Changes {
    pub fn events(self, old: Leds, new: Leds) -> impl Iterator<Item = &'static str> {
        [
            (old.caps != new.caps, "caps"),
            (old.num != new.num, "num"),
            (self.keyboard, "kbd"),
            (self.screen, "bright"),
        ]
        .into_iter()
        .filter_map(|(changed, k)| changed.then_some(k))
    }
}

/// Отслеживаем каждую клавиатуру отдельно: у них могут отличаться и уровни, и шкалы.
fn changed(devices: &mut [Backlight]) -> Option<f32> {
    let mut level = None;
    for b in devices {
        let before = b.last;
        b.last = read_num(&b.path);
        if before.is_some() && b.last.is_some() && before != b.last {
            level = b.level();
        }
    }
    level
}

const SCREENS: &str = "/sys/class/backlight";
const LEDS: &str = "/sys/class/leds";

/// лампочки клавиатур с этим суффиксом (input3::capslock…): горит хоть одна
fn leds(suffix: &str) -> Vec<PathBuf> {
    std::fs::read_dir(LEDS)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().ends_with(suffix))
        })
        .map(|p| p.join("brightness"))
        .collect()
}

fn any_on(l: &[PathBuf]) -> bool {
    l.iter().any(|p| read_num(p).is_some_and(|v| v > 0))
}

pub fn spawn(tx: Sender<Msg>) {
    let _ = std::thread::Builder::new()
        .name("leds".into())
        .spawn(move || {
            let (mut screens, mut keyboards) = (vec![], vec![]);
            let (mut caps, mut num) = (vec![], vec![]);
            let mut last = Leds::default();
            for n in 0u64.. {
                // Устройства могут подключить позже: обновляем список раз в ~5 с.
                if n % 33 == 0 {
                    screens = scan(Path::new(SCREENS), |_| true, &screens);
                    keyboards = scan(Path::new(LEDS), keyboard, &keyboards);
                    (caps, num) = (leds("::capslock"), leds("::numlock"));
                }
                let screen = changed(&mut screens);
                let kbd = changed(&mut keyboards);
                let now = Leds {
                    bright: screens.first().and_then(Backlight::level),
                    screen_devices: screens.len(),
                    screen_osd: screen.or(last.screen_osd),
                    kbd: kbd.unwrap_or(last.kbd),
                    caps: any_on(&caps),
                    num: any_on(&num),
                };
                // Два устройства могут подряд перейти на один и тот же процент.
                let event = Changes {
                    screen: screen.is_some(),
                    keyboard: kbd.is_some(),
                };
                if now != last || event.screen || event.keyboard {
                    if tx.send(Msg::Leds(now, event)).is_err() {
                        return;
                    }
                    last = now;
                }
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
        });
}

/// яркость экрана 0..1 через logind (SetBrightness сессии): без прав на /sys и без brightnessctl.
/// Одна нить на всё время: ползунок шлёт значения пачкой, уходит последнее
pub fn set_brightness(v: f32) {
    static TX: std::sync::OnceLock<std::sync::mpsc::Sender<f32>> = std::sync::OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<f32>();
        let _ = std::thread::Builder::new()
            .name("brightness".into())
            .spawn(move || {
                let mut connection = None;
                while let Ok(mut v) = rx.recv() {
                    while let Ok(n) = rx.try_recv() {
                        v = n;
                    }
                    // Устройство и шкала могли смениться после подключения монитора.
                    let Some(Backlight { path, max, .. }) =
                        scan(Path::new(SCREENS), |_| true, &[]).into_iter().next()
                    else {
                        continue;
                    };
                    let Some(name) = path
                        .parent()
                        .and_then(Path::file_name)
                        .and_then(|n| n.to_str())
                    else {
                        continue;
                    };
                    if connection.is_none() {
                        connection = zbus::blocking::Connection::system().ok();
                    }
                    let Some(c) = connection.as_ref() else {
                        continue;
                    };
                    let val = ((v.clamp(0.01, 1.0) * max as f32).round() as u32).max(1);
                    if let Err(e) = c.call_method(
                        Some("org.freedesktop.login1"),
                        "/org/freedesktop/login1/session/auto",
                        Some("org.freedesktop.login1.Session"),
                        "SetBrightness",
                        &("backlight", name, val),
                    ) {
                        hikari_px::logln!("hikari: {e}");
                        connection = None;
                    }
                }
            });
        tx
    });
    let _ = tx.send(v);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simultaneous_changes() {
        let changes = Changes {
            screen: true,
            keyboard: true,
        };
        let events: Vec<_> = changes.events(Leds::default(), Leds::default()).collect();
        assert_eq!(events, ["kbd", "bright"]);
    }

    #[test]
    fn keyboard_names() {
        for name in [
            "asus::kbd_backlight",
            "input5:white:kbd_backlight",
            "input5::kbd_backlight_1",
            "usb:rgb:kbd_zoned_backlight-left",
        ] {
            assert!(keyboard(name));
        }
        for name in [
            "input5::capslock",
            "platform::micmute",
            "usb::kbd_backlight_test",
        ] {
            assert!(!keyboard(name));
        }
    }

    #[test]
    fn backlight_hotplug_and_independent_ranges() {
        let dir = std::env::temp_dir().join(format!("hikari-leds-{}", std::process::id()));
        let add = |name: &str, max: &str| {
            let d = dir.join(name);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("max_brightness"), max).unwrap();
            let path = d.join("brightness");
            std::fs::write(&path, "1").unwrap();
            path
        };
        let a = add("asus::kbd_backlight", "3");
        add("bad::kbd_backlight", "0");
        let mut dev = scan(&dir, keyboard, &[]);
        assert_eq!(dev.len(), 1);
        assert_eq!(changed(&mut dev), None);
        let b = add("usb::kbd_backlight", "255");
        std::fs::write(&a, "2").unwrap();
        dev = scan(&dir, keyboard, &dev);
        assert_eq!(changed(&mut dev), Some(2.0 / 3.0));
        assert_eq!(changed(&mut dev), None);
        std::fs::write(&b, "170").unwrap();
        assert_eq!(changed(&mut dev), Some(2.0 / 3.0));
        std::fs::write(&a, "0").unwrap();
        assert_eq!(changed(&mut dev), Some(0.0));
        std::fs::remove_file(&b).unwrap();
        assert_eq!(changed(&mut dev), None);
        std::fs::write(&b, "42").unwrap();
        assert_eq!(changed(&mut dev), None);
        std::fs::write(&b, "300").unwrap();
        assert_eq!(changed(&mut dev), Some(1.0));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
