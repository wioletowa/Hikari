// Предел заряда батареи (как «80%» в Windows и macOS): ноутбук, который почти всегда от сети,
// перестаёт заряжаться на пороге — батарея меньше изнашивается. Порог — файл драйвера в sysfs
// (charge_control_end_threshold, у части ноутбуков charge_stop_threshold); его нет — строки во
// всплывашке батареи тоже нет. Писать в него обычно может только root: сначала напрямую, иначе —
// через pkexec (окно пароля polkit). Готово — нить сообщает, что на самом деле стоит в файле:
// отменили пароль — выбор возвращается к прежнему, а не показывает несуществующий порог.

use crate::app::{App, Msg, SKind};
use std::path::PathBuf;

/// пороги-кнопки во всплывашке
pub const STEPS: [u8; 4] = [60, 80, 90, 100];

/// файл порога батареи системы (не мышки: у тех scope=Device)
fn path() -> Option<PathBuf> {
    let dir = std::fs::read_dir("/sys/class/power_supply").ok()?;
    for e in dir.flatten() {
        let p = e.path();
        let read = |f: &str| std::fs::read_to_string(p.join(f)).unwrap_or_default();
        if read("type").trim() != "Battery" || read("scope").trim() == "Device" {
            continue;
        }
        for f in ["charge_control_end_threshold", "charge_stop_threshold"] {
            if p.join(f).is_file() {
                return Some(p.join(f));
            }
        }
    }
    None
}

/// порог сейчас, %; None — ноутбук его не умеет
pub fn read() -> Option<u8> {
    let s = std::fs::read_to_string(path()?).ok()?;
    s.trim().parse::<u8>().ok().filter(|v| (1..=100).contains(v))
}

impl App {
    /// всплывашка батареи открылась: какой порог (и есть ли он вообще)
    pub fn bat_limit_read(&mut self) {
        if self.st.sys.bat.is_some() && !self.st.bat_limit_busy {
            self.st.bat_limit = read();
        }
    }

    /// выбрали порог: подсветить сразу, записать в фоне
    pub fn bat_limit_set(&mut self, v: u8) {
        if self.st.sys.bat.is_none() {
            return;
        }
        let Some(p) = path() else { return };
        if self.st.bat_limit == Some(v) || self.st.bat_limit_busy {
            return;
        }
        self.st.bat_limit = Some(v);
        self.st.bat_limit_busy = true;
        self.dirty(&SKind::Popup);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let text = format!("{v}\n");
            if std::fs::write(&p, &text).is_err() {
                // root-only: pkexec tee — пароль спросит polkit
                use std::io::Write;
                let child = std::process::Command::new("pkexec")
                    .arg("tee")
                    .arg(&p)
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn();
                if let Ok(mut c) = child {
                    if let Some(mut i) = c.stdin.take() {
                        let _ = i.write_all(text.as_bytes());
                    }
                    let _ = c.wait();
                }
            }
            let now = read();
            let _ = tx.send(Msg::BatLimit(now, now != Some(v)));
        });
    }

    /// записали (или нет): в файле — то, что показываем
    pub fn bat_limit_done(&mut self, now: Option<u8>, failed: bool) {
        self.st.bat_limit_busy = false;
        self.st.bat_limit = now;
        if failed {
            self.toast_note(
                crate::i18n::tr("батарея"),
                crate::i18n::tr("предел заряда не изменён"),
            );
        }
        if crate::quick::battery_open(&self.st) {
            self.dirty(&SKind::Popup);
        }
    }
}
