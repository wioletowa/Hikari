use crate::app::{App, SKind};
use crate::font::PX;
use crate::gfx::R;
use crate::ui::{Act, Cur, Tone, Ui};
use hikari_connect_core::discovery::linux::{ipv4_choices, Ipv4Choice, PassiveDiscovery};
use std::time::Instant;
use std::{fs, io, path::Path};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Action {
    AutoStart,
    Adapters,
    Select(Ipv4Choice),
    Start(Ipv4Choice),
    Stop,
}

#[derive(Default)]
pub(crate) struct Session {
    manual: bool,
    choices: Vec<Ipv4Choice>,
    chosen: Option<Ipv4Choice>,
    route: Option<PassiveDiscovery>,
    names: Vec<String>,
    status: Option<&'static str>,
}

impl Session {
    fn stop(&mut self) {
        if let Some(mut route) = self.route.take() {
            route.stop();
        }
        self.names.clear();
    }

    fn fail(&mut self, error: io::Error) {
        self.stop();
        self.status = Some(match error.kind() {
            io::ErrorKind::AddrInUse => "Порт UDP 1716 занят другой службой.",
            io::ErrorKind::PermissionDenied => "Система запретила поиск на этом интерфейсе.",
            _ => "Интерфейс недоступен. Обновите список сетей.",
        });
    }

    fn show_adapters(&mut self, choices: Vec<Ipv4Choice>, status: Option<&'static str>) {
        self.manual = true;
        self.chosen = None;
        self.choices = choices;
        self.status = status;
    }

    fn start_listener(&mut self, choice: Ipv4Choice) {
        self.status = None;
        match PassiveDiscovery::start(choice, Instant::now()) {
            Ok(route) => self.route = Some(route),
            Err(e) => self.fail(e),
        }
    }

    #[cfg(test)]
    pub(crate) fn idle(&self) -> bool {
        !self.manual && self.route.is_none() && self.chosen.is_none() && self.choices.is_empty()
    }

    fn allowed(&self, choice: &Ipv4Choice) -> bool {
        self.route.is_none()
            && self.chosen.as_ref() == Some(choice)
            && self.choices.contains(choice)
    }
}

// Only a single eligible address and a confirmed kernel-backed net device
// may bypass the manual picker. Never guess based on interface names/routes.
fn single_auto_choice(
    choices: &[Ipv4Choice],
    is_physical: impl FnOnce(&Ipv4Choice) -> bool,
) -> Option<Ipv4Choice> {
    let [choice] = choices else { return None };
    is_physical(choice).then(|| choice.clone())
}

fn physical_interface(choice: &Ipv4Choice) -> bool {
    if choice.name.is_empty()
        || matches!(choice.name.as_str(), "." | "..")
        || !choice
            .name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return false;
    }
    let Ok(path) = Path::new("/sys/class/net")
        .join(&choice.name)
        .canonicalize()
    else {
        return false;
    };
    path.starts_with("/sys/devices")
        && !path.starts_with("/sys/devices/virtual")
        && path.join("device").canonicalize().is_ok_and(|device| {
            device.starts_with("/sys/devices") && !device.starts_with("/sys/devices/virtual")
        })
        && fs::read_to_string(path.join("type")).is_ok_and(|value| value.trim() == "1")
        && fs::read_to_string(path.join("ifindex"))
            .is_ok_and(|value| value.trim().parse::<u32>().ok() == Some(choice.interface.get()))
}

impl App {
    fn connect_discovery_visible(&self) -> bool {
        self.st.settings_shown
            && self.st.stab == "connect"
            && !self.st.locked
            && !self.st.screen_time.suspended
            && self.st.config_test.is_none()
    }

    pub(crate) fn connect_discovery_click(&mut self, action: Action) {
        if !self.connect_discovery_visible() {
            return;
        }
        let c = &mut self.st.connect_discovery;
        match action {
            Action::AutoStart if c.route.is_none() => match ipv4_choices() {
                Ok(choices) => match single_auto_choice(&choices, physical_interface) {
                    Some(choice) => c.start_listener(choice),
                    None => {
                        let status = if choices.is_empty() {
                            "Нет подходящих локальных сетей IPv4."
                        } else {
                            "Нет однозначной локальной сети. Выберите сеть вручную."
                        };
                        c.show_adapters(choices, Some(status));
                    }
                },
                Err(e) => c.fail(e),
            },
            Action::Adapters if c.route.is_none() => match ipv4_choices() {
                Ok(choices) => {
                    let status = choices
                        .is_empty()
                        .then_some("Нет подходящих локальных сетей IPv4.");
                    c.show_adapters(choices, status);
                }
                Err(e) => c.fail(e),
            },
            Action::Select(choice) if c.route.is_none() && c.choices.contains(&choice) => {
                c.chosen = Some(choice);
                c.status = None;
            }
            Action::Start(choice) if c.allowed(&choice) => c.start_listener(choice),
            Action::Stop => {
                c.stop();
                c.status = Some("Поиск остановлен.");
            }
            _ => return,
        }
        self.dirty(&SKind::Settings);
    }

    pub(crate) fn connect_discovery_reset(&mut self) {
        let c = &mut self.st.connect_discovery;
        c.stop();
        *c = Session::default();
    }

    pub(crate) fn connect_discovery_tick(&mut self) {
        if !self.connect_discovery_visible() {
            self.connect_discovery_reset();
            return;
        }
        let c = &mut self.st.connect_discovery;
        let Some(route) = &mut c.route else { return };
        let now = Instant::now();
        if let Err(e) = route.tick(now) {
            c.fail(e);
        } else if !route.is_active(now) {
            c.stop();
            c.status = Some("Время поиска истекло.");
        } else {
            let names: Vec<String> = route
                .candidates(now)
                .map(|row| row.identity().device_name().to_owned())
                .collect();
            if names == c.names {
                return;
            }
            c.names = names;
        }
        self.dirty(&SKind::Settings);
    }
}

fn line(ui: &mut Ui, b: R, y: i32, text: &str, rows: i32) -> i32 {
    let r = R::new(b.x, y, b.w, rows * 24);
    ui.wrap(PX, r, text, ui.t.text_dim, rows as usize);
    ui.zone(r, Act::Block, Cur::Default);
    r.bottom() + 6
}

pub(super) fn draw(ui: &mut Ui, b: R, c: &Session) {
    let mut y = line(
        ui,
        b,
        b.y,
        "Предпросмотр: Hikari слушает объявления KDE Connect. Телефон пока не видит этот ПК, сопряжение ещё недоступно.",
        4,
    );
    if c.route.is_some() {
        let r = R::new(b.x, y, b.w, 32);
        ui.button(
            r,
            "Остановить поиск",
            "",
            Tone::Plain,
            false,
            true,
            Act::Connect(Action::Stop),
        );
        y = r.bottom() + 12;
        if c.names.is_empty() {
            line(
                ui,
                b,
                y,
                "Откройте KDE Connect на телефоне и обновите список устройств.",
                2,
            );
        } else {
            y = line(ui, b, y, "Обнаруженные устройства · не сопряжены", 2);
            for name in &c.names {
                let r = R::new(b.x + 8, y, (b.w - 8).max(0), 26);
                // Это данные от незнакомого устройства, не ключ локализации.
                ui.cv.text_in(ui.f, PX, r, name, ui.t.text_hi);
                ui.zone(r, Act::Block, Cur::Default);
                y = r.bottom();
            }
        }
        return;
    }
    let r = R::new(b.x, y, b.w, 32);
    ui.button(
        r,
        "Начать поиск",
        "",
        Tone::Primary,
        false,
        true,
        Act::Connect(Action::AutoStart),
    );
    let r = R::new(b.x, r.bottom() + 8, b.w, 32);
    ui.button(
        r,
        if c.manual {
            "Обновить список сетей"
        } else {
            "Выбрать сеть вручную"
        },
        "",
        Tone::Plain,
        false,
        true,
        Act::Connect(Action::Adapters),
    );
    y = r.bottom() + 8;
    for choice in &c.choices {
        let r = R::new(b.x, y, b.w, 32);
        let name: String = choice
            .name
            .chars()
            .filter(|c| c.is_ascii_graphic())
            .collect();
        let label = format!("{} · {}/{}", name, choice.local, choice.prefix);
        ui.button(
            r,
            &label,
            "",
            Tone::Plain,
            c.chosen.as_ref() == Some(choice),
            true,
            Act::Connect(Action::Select(choice.clone())),
        );
        y = r.bottom() + 4;
    }
    if let Some(choice) = &c.chosen {
        let r = R::new(b.x, y + 6, b.w, 32);
        ui.button(
            r,
            "Начать поиск в выбранной сети",
            "",
            Tone::Primary,
            false,
            c.allowed(choice),
            Act::Connect(Action::Start(choice.clone())),
        );
        y = r.bottom() + 8;
    }
    if let Some(status) = c.status {
        line(ui, b, y, status, 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{net::Ipv4Addr, num::NonZeroU32};

    fn choice(index: u32) -> Ipv4Choice {
        Ipv4Choice {
            interface: NonZeroU32::new(index).unwrap(),
            name: format!("eth{index}"),
            local: Ipv4Addr::new(192, 168, 1, index as u8),
            prefix: 24,
        }
    }

    #[test]
    fn auto_listener_requires_exactly_one_locally_verified_adapter() {
        let a = choice(1);
        let b = choice(2);
        assert_eq!(single_auto_choice(&[], |_| true), None);
        assert_eq!(
            single_auto_choice(std::slice::from_ref(&a), |_| false),
            None
        );
        assert_eq!(
            single_auto_choice(std::slice::from_ref(&a), |_| true),
            Some(a.clone())
        );
        assert_eq!(
            single_auto_choice(&[a, b], |_| panic!("ambiguous choices must not match")),
            None
        );
    }

    #[test]
    fn exact_listed_adapter_must_be_selected_before_start() {
        let a = choice(1);
        let b = choice(2);
        let mut c = Session::default();
        c.choices = vec![a.clone(), b.clone()];
        assert!(!c.allowed(&a));
        c.chosen = Some(a.clone());
        assert!(c.allowed(&a));
        assert!(!c.allowed(&b));
        c.choices.remove(0);
        assert!(!c.allowed(&a));
    }
}
