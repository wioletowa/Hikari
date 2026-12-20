// Ночной свет: вечером цвета теплее через wlsunset (wlr-gamma-control, он у niri есть). От заката
// до восхода по координатам или по часам, если координат нет. Процесс принадлежит шеллу и
// умирает вместе с ним. Модуль бара `night` показывает и переключает.
// i18n: inline pairs

use crate::app::{App, SKind};
use std::process::{Child, Command, Stdio};

#[derive(Default)]
pub struct Night {
    /// работал при последней проверке (по этому рисует бар, обновляет tick)
    pub on: bool,
    /// Объявлена компоновщиком в реестре Wayland; отдельный вывод всё ещё может не поддерживать гамму.
    pub(crate) gamma_available: bool,
    child: Option<Child>,
    args: Vec<String>,
}

impl Night {
    pub fn running(&mut self) -> bool {
        match &mut self.child {
            Some(c) => matches!(c.try_wait(), Ok(None)),
            None => false,
        }
    }
    fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            // Только собственный Child. При разрыве соединения Wayland оригинальная
            // гамма восстанавливается протоколом; зависший помощник не держит переключение.
            if matches!(c.try_wait(), Ok(None)) {
                let _ = c.kill();
            }
            let _ = c.wait();
        }
    }
}

impl Drop for Night {
    fn drop(&mut self) {
        self.stop();
    }
}

/// «55.75, 37.62», «55.75 37.62», «55.75 ,37.62» → (широта, долгота)
pub fn geo(s: &str) -> Option<(f64, f64)> {
    let mut it = s
        .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter(|x| !x.is_empty());
    let (a, b) = (it.next()?, it.next()?);
    if it.next().is_some() {
        return None;
    }
    let (lat, lon) = (a.parse::<f64>().ok()?, b.parse::<f64>().ok()?);
    ((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)).then_some((lat, lon))
}

/// аргументы wlsunset по настройкам
pub fn args(set: &crate::config::Settings) -> Vec<String> {
    // ночная температура всегда ниже дневной (6500): иначе wlsunset не запустится
    let mut a = vec![
        "-t".to_string(),
        set.num("night_temp").to_string(),
        "-T".into(),
        "6500".into(),
    ];
    match geo(&set.night_geo) {
        Some((lat, lon)) => {
            a.extend(["-l".into(), format!("{lat}"), "-L".into(), format!("{lon}")])
        }
        None => {
            let (on, off) = (set.num("night_on_h"), set.num("night_off_h"));
            // одинаковые часы — ночь в один час: включить на час позже, чем выключить
            let on = if on == off { (off + 1) % 24 } else { on };
            let h = |x: i32| format!("{x:02}:00");
            a.extend(["-S".into(), h(off), "-s".into(), h(on)]);
        }
    }
    a
}

fn desired_args(
    set: &crate::config::Settings,
    flow: bool,
    gamma_available: bool,
) -> Option<Vec<String>> {
    if !(set.night || flow && gamma_available) {
        return None;
    }
    let mut a = args(set);
    if flow && gamma_available {
        // Время включения определяет граф. wlsunset требует -T > -t; разница
        // в 1 K даёт заданную температуру без второго расписания или сигналов.
        a[3] = (set.num("night_temp") + 1).to_string();
    }
    Some(a)
}

impl App {
    pub fn night_sync(&mut self) {
        if self.st.config_test.is_some() {
            return;
        }
        let args = desired_args(
            self.st.runtime_settings(),
            self.st.flow_platform.night_light,
            self.st.night.gamma_available,
        );
        let Some(a) = args.filter(|_| crate::proc::which("wlsunset")) else {
            let was_on = self.st.night.on;
            self.st.night.stop();
            self.st.night.on = false;
            if was_on {
                self.dirty(&SKind::Bar);
            }
            return;
        };
        if self.st.night.running() && self.st.night.args == a {
            return;
        }
        self.st.night.stop();
        let mut cmd = Command::new("wlsunset");
        cmd.args(&a)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        self.st.night.child = crate::proc::owned(&mut cmd).spawn().ok();
        self.st.night.on = self.st.night.child.is_some();
        self.st.night.args = a;
        self.dirty(&SKind::Bar);
    }

    pub fn night_toggle(&mut self) {
        if !crate::proc::which("wlsunset") {
            self.toast_note(
                "ночной свет",
                "нужен wlsunset: поставь его из своего дистрибутива",
            );
            return;
        }
        self.st.set.night = !self.st.set.night;
        self.settings_changed();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn coords() {
        assert_eq!(super::geo("55.75, 37.62"), Some((55.75, 37.62)));
        assert_eq!(super::geo("55.75 37.62"), Some((55.75, 37.62)));
        assert_eq!(super::geo("55.75 ,37.62"), Some((55.75, 37.62)));
        assert_eq!(super::geo("-33.9,18.4"), Some((-33.9, 18.4)));
        assert_eq!(super::geo("1, 2, 3"), None);
        assert_eq!(super::geo("95, 0"), None);
        assert_eq!(super::geo(""), None);
    }

    #[test]
    fn flow_night_light_restores_current_manual_setting_and_needs_gamma() {
        let mut s = crate::config::Settings {
            night: false,
            night_temp: 3500,
            ..Default::default()
        };
        assert_eq!(super::desired_args(&s, false, true), None);
        assert_eq!(super::desired_args(&s, true, false), None);
        let original = s.clone();
        let warm = super::desired_args(&s, true, true).unwrap();
        assert_eq!(&warm[..4], ["-t", "3500", "-T", "3501"]);
        assert_eq!(&warm[4..], &super::args(&s)[4..]);
        assert!(s == original);
        s.night = true;
        s.night_on_h = 13;
        s.night_off_h = 23;
        s.night_temp = 4250;
        let warm = super::desired_args(&s, true, true).unwrap();
        assert_eq!(&warm[..4], ["-t", "4250", "-T", "4251"]);
        let restored = super::desired_args(&s, false, true).unwrap();
        assert_eq!(&restored[..4], ["-t", "4250", "-T", "6500"]);
        assert_eq!(&restored[4..], ["-S", "23:00", "-s", "13:00"]);
        assert_eq!(super::desired_args(&s, true, false), Some(restored));
    }

    #[test]
    fn wlsunset_args() {
        let mut s = crate::config::Settings {
            night_temp: 6500,
            ..Default::default()
        };
        let a = super::args(&s);
        assert_eq!(&a[..4], ["-t", "6000", "-T", "6500"]);
        s.night_on_h = 7;
        s.night_off_h = 7;
        let a = super::args(&s);
        assert_eq!(&a[4..], ["-S", "07:00", "-s", "08:00"]);
    }
}
