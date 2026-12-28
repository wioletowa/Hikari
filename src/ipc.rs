// Команды шеллу: `hikari msg power` → сокет $XDG_RUNTIME_DIR/hikari.sock.
// Ими пользуются бинды niri. Второй экземпляр шелла сюда же и упирается — и выходит.
// Безопасность: сокет 0600, говорим только с процессами своего пользователя (SO_PEERCRED),
// строка не длиннее 4 КБ и ждём её не дольше 2 с — зависший клиент не заткнёт шелл.

use crate::app::{Modal, Msg, SKind};
use calloop::channel::Sender;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

pub fn path() -> PathBuf {
    let dir = std::env::var("XDG_RUNTIME_DIR")
        .unwrap_or_else(|_| format!("/run/user/{}", unsafe { libc::getuid() }));
    PathBuf::from(dir).join("hikari.sock")
}

/// команда шеллу; true — шелл её принял (ответил). Ответа ждём не дольше 5 с: зависший шелл
/// не должен вешать терминал
pub fn send(cmd: &str) -> bool {
    match UnixStream::connect(path()) {
        Ok(mut s) => {
            let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(5)));
            let _ = s.set_write_timeout(Some(std::time::Duration::from_secs(5)));
            if writeln!(s, "{cmd}").is_err() {
                return false;
            }
            let mut r = String::new();
            BufReader::new(s)
                .read_line(&mut r)
                .map(|n| n > 0)
                .unwrap_or(false)
        }
        Err(_) => false,
    }
}

pub fn serve(tx: Sender<Msg>) {
    let p = path();
    if UnixStream::connect(&p).is_ok() {
        hikari_px::logln!(
            "{}",
            crate::tf!("hikari уже запущен", "hikari is already running")
        );
        std::process::exit(0);
    }
    let _ = std::fs::remove_file(&p);
    let Ok(l) = UnixListener::bind(&p) else {
        hikari_px::logln!(
            "{}",
            crate::tf!("ipc: не создать {}", "ipc: cannot create {}", p.display())
        );
        return;
    };
    let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
    std::thread::Builder::new()
        .name("ipc".into())
        .spawn(move || {
            for s in l.incoming().flatten() {
                if !same_user(&s) {
                    continue;
                }
                let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                let mut line = String::new();
                if BufReader::new((&s).take(4096))
                    .read_line(&mut line)
                    .is_err()
                {
                    continue;
                }
                let _ = s.set_read_timeout(None);
                let line = line.trim();
                if !line.is_empty() {
                    let _ = tx.send(Msg::Ipc(line.to_string()));
                }
                let _ = (&s).write_all(b"ok\n");
            }
        })
        .ok();
}

/// собеседник — процесс того же пользователя
fn same_user(s: &UnixStream) -> bool {
    let mut cred = libc::ucred {
        pid: 0,
        uid: u32::MAX,
        gid: 0,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: getsockopt пишет не больше len байт в cred
    let r = unsafe {
        libc::getsockopt(
            s.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            &mut cred as *mut _ as *mut libc::c_void,
            &mut len,
        )
    };
    r == 0 && cred.uid == unsafe { libc::getuid() }
}

/// При повреждённых настройках лаунчер использует последний рабочий снимок.
/// Это не разрешает менять settings.json и не снимает ограничения активного теста.
fn ipc_allowed_during_config_conflict(cmd: &str) -> bool {
    matches!(
        cmd,
        "settings"
            | "settings config"
            | "ping"
            | "lock"
            | "quit"
            | "restart"
            | "launcher"
            | "launcher --emoji"
            | "emoji"
            | "launcher key up"
            | "launcher key down"
            | "launcher key enter"
            | "launcher key esc"
    ) || cmd.starts_with("launcher query ")
}

/// Идентификатор сохранённого правила, не имя, путь или команда.
pub(crate) fn flow_manual_id(cmd: &str) -> Option<u32> {
    let id = cmd.strip_prefix("flow-run ")?;
    if id.is_empty() || id.len() > 10 || id.starts_with('0') || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    id.parse().ok()
}

impl crate::app::App {
    // ── команды (IPC) ───────────────────────────────────────────────────────
    pub fn ipc(&mut self, cmd: &str) {
        if cmd.trim() == "config-test-end" {
            self.config_end_test();
            return;
        }
        if self.config_save_blocked {
            if cmd.trim() == "reload" {
                self.config_reload_external();
                return;
            }
            if !ipc_allowed_during_config_conflict(cmd.trim()) {
                return;
            }
        }
        if self.st.config_test.is_some()
            && !matches!(
                cmd.trim(),
                "settings" | "settings config" | "ping" | "lock" | "quit" | "restart" | "reload"
            )
            && !cmd.starts_with("click ")
        {
            return;
        }
        if matches!(cmd.trim(), "quit" | "restart" | "reload") {
            self.config_end_test();
        }
        match cmd.trim() {
            "night" => self.night_toggle(),
            "caffeine" => self.toggle_caffeine(),
            c @ ("touchpad on" | "touchpad off") => {
                self.st.touchpad_on = c == "touchpad on";
                self.show_osd("touchpad");
            }
            "power" => self.toggle_modal(Modal::Power),
            "launcher" => self.launcher_toggle(),
            "shelf" => self.shelf_ipc(""),
            c if c.starts_with("shelf ") => self.shelf_ipc(&c["shelf ".len()..]),
            // скриншот: snap [area|window|screen] [--delay N]; открыт — закрыть
            c @ ("annotate" | "annotate press" | "annotate release" | "annotate clear")
                if crate::features::SNAP => self.annotate_cmd(c),
            "snap" if crate::features::SNAP => self.snap_ipc(""),
            c if crate::features::SNAP && c.starts_with("snap ") => {
                self.snap_ipc(&c["snap ".len()..])
            }
            "clipboard" => self.clip_toggle(),
            c if c.starts_with("clipboard ") => self.clip_ipc(&c["clipboard ".len()..]),
            // проверка без клавиатуры (nest.sh): запрос в открытый лаунчер, клавиша
            "launcher center" => self.launcher_center(),
            "launcher --emoji" | "emoji" => self.emoji_toggle(),
            c if c.starts_with("launcher query ") => {
                self.launcher_test_query(&c["launcher query ".len()..])
            }
            c if c.starts_with("launcher key ") => {
                self.launcher_test_key(&c["launcher key ".len()..])
            }
            "settings" => self.toggle_settings(),
            "walls" => self.walls_open(false, false),
            // калькулятор: под баром посередине экрана; открыт — закрыть
            "calculator" => {
                let out = self.focus_out();
                let (ow, oh) = self.output_size(&out);
                self.open_popup("calc", &out, (ow / 2, oh / 2));
            }
            "lock" => self.lock_now(),
            // приватность окна: прицел niri, щелчок прячет приложение из трансляции (или возвращает)
            "hide" if crate::features::PRIVACY => self.hide_pick(),
            "bar" => self.toggle_bar(),
            // проверка без мыши: как будто курсор продержали у края над полноэкранным (peek.rs)
            "peek" => self.peek_edge(true),
            // проверка без мыши (nest.sh): щелчок в точку экрана — по верхней поверхности шелла там
            c if c.starts_with("click ") => {
                let v: Vec<i32> = c[6..]
                    .split_whitespace()
                    .filter_map(|x| x.parse().ok())
                    .collect();
                if let [x, y, ..] = v[..] {
                    let button = if v.get(2) == Some(&3) {
                        crate::click::RMB
                    } else {
                        0x110
                    };
                    self.test_click(x, y, button);
                }
            }
            // раскрыть или свернуть островок (бар островком)
            "island" if crate::island::on(&self.st.set) => {
                let out = self.focus_out();
                self.open_popup("island", &out, (0, 0));
            }
            // сразу большой вид плитки: календарь, музыка, нагрузка
            c if c.starts_with("island ") && crate::island::on(&self.st.set) => {
                let Some(k) = crate::island::big_kind(c[7..].trim()) else {
                    return;
                };
                if !self.st.popup_is("island") {
                    let out = self.focus_out();
                    self.open_popup("island", &out, (0, 0));
                }
                self.island_click(&crate::ui::Act::IslBig(k));
            }
            "edit" => {
                self.close_all();
                // выход любым путём сохраняет
                if self.st.editing {
                    self.widget_editor_finish();
                } else {
                    self.set_editing(true);
                }
            }
            "reload" => {
                if self.save_now().is_err() {
                    return;
                }
                let mtime = crate::config::settings_path()
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok();
                match crate::config::Settings::read() {
                    Ok(s) => {
                        // Reload/backup restore replaces the entire live configuration.
                        // A draft from the previous configuration cannot survive that boundary.
                        if self.st.editing {
                            self.widget_editor_abandon();
                        }
                        self.set_mtime = mtime;
                        self.set_saved = s.clone();
                        self.st.set = s;
                    }
                    Err(e) => {
                        self.toast_note("не вышло", &e.to_string());
                        return;
                    }
                }
                self.st.apps = crate::icons::load_apps();
                self.settings_changed();
            }
            "quit" => self.quit = true,
            // «жив ли шелл»: ответ сокета, ничего не делает
            "ping" => {}
            "restart" => self.restart = true,
            // медиаклавиши и бар: команда показанному плееру; player — другой плеер (#24)
            c if c.starts_with("media ") => match c[6..].trim() {
                "player" => self.media_step(1),
                a @ ("play-pause" | "play" | "pause" | "stop" | "next" | "previous") => {
                    self.media_ctl(a)
                }
                _ => {}
            },
            c if c.starts_with("flow-run ") => {
                if !self.st.locked && !self.st.screen_time.suspended && self.st.config_test.is_none() {
                    if let Some(id) = flow_manual_id(c) {
                        let _ = self.flow_run_manual(id);
                    }
                }
            }
            c if c.starts_with("settings ") => self.open_settings_tab(c[9..].trim()),
            c if c.starts_with("popup ") => {
                let kind = crate::popups::KINDS
                    .iter()
                    .copied()
                    .find(|k| *k == &c[6..])
                    .unwrap_or("sys");
                // из терминала или хоткея: под правым краем бара
                let out = self.focus_out();
                // у бокового бара — у его низа, где правые модули
                let (ow, oh) = self.output_size(&out);
                let side = crate::bar::geo_on(&self.st.set, ow, oh).1;
                self.open_popup(kind, &out, (ow - side - 260, oh - side - 120));
            }
            c if c.starts_with("wallpapers ") => self.set_wall_set(&c["wallpapers ".len()..]),
            c if c.starts_with("wallpaper-output ") => self.set_wall_output(&c["wallpaper-output ".len()..]),
            // свои обои: путь; без пути — пиксельные из палитры
            c if c == "wallpaper" || c.starts_with("wallpaper ") => {
                self.set_wall(&c["wallpaper".len()..])
            }
            _ => {}
        }
    }

    /// щелчок в точку экрана (msg click): поверхность сверху (всплывашка, меню, бар), её зона
    fn test_click(&mut self, x: i32, y: i32, button: u32) {
        let out = self.focus_out();
        // окно настроек (xdg) — последним: где оно на экране, шелл не знает, координаты — внутри окна
        // виджеты рабочего стола — под баром (SKind::Widget(0) — «любой виджет»)
        let order = [
            SKind::ConfigTest,
            SKind::Menu,
            SKind::Popup,
            SKind::Bar,
            SKind::Catcher,
            SKind::Widget(0),
            SKind::Settings,
        ];
        let same = |a: &SKind, b: &SKind| {
            a == b || (matches!(a, SKind::Widget(_)) && matches!(b, SKind::Widget(_)))
        };
        let hit = order.iter().find_map(|k| {
            self.surfs
                .iter()
                .filter(|(_, s)| {
                    same(&s.kind, k) && !s.closing && (s.output == out || s.kind == SKind::Settings)
                })
                .find_map(|(id, s)| {
                    let (lx, ly) = ((x - s.margin.0) as f64, (y - s.margin.1) as f64);
                    (lx >= 0.0 && ly >= 0.0 && lx < s.w as f64 && ly < s.h as f64)
                        .then_some((*id, lx, ly))
                })
        });
        let Some((sid, lx, ly)) = hit else { return };
        // настоящий курсор сперва входит на поверхность — как если бы он там был
        if matches!(
            self.surf_kind(sid),
            Some(SKind::Bar | SKind::Popup | SKind::Menu)
        ) {
            self.peek_bar(true);
        }
        self.ptr = Some((sid, lx, ly));
        if let Some(z) = self.zone_at(sid, lx, ly) {
            // Для Flow используем явный идентификатор через flow-run, а не попадание в координаты.
            #[cfg(all(feature = "connect-preview", target_os = "linux"))]
            if matches!(&z.act, crate::ui::Act::Connect(_)) {
                return;
            }
            if matches!(&z.act, crate::ui::Act::FlowBarRun(_)) {
                return;
            }
            self.on_click(z.act.clone(), button, sid, z.r);
        }
    }

    /// настройки на вкладке (`hikari msg settings color`)
    pub fn open_settings_tab(&mut self, tab: &str) {
        // у полки своей вкладки нет: её настройки — страница «бара»
        let shelf = tab == "shelf";
        // чего в новом окне ещё нет, открывается в прежнем
        let own = crate::setnew::all().find(|x| x.id == tab).map(|x| x.id);
        let old = || crate::settings::find(if shelf { "bar" } else { tab }).map(|x| x.id);
        let Some(t) = own.or_else(old) else {
            return;
        };
        self.st.set_new = own.is_some();
        self.st.bar_ed.shelf = shelf;
        self.st.stab = t;
        #[cfg(all(feature = "connect-preview", target_os = "linux"))]
        if t != "connect" && self.st.stab == "connect" {
            self.connect_discovery_reset();
        }
        if !self.st.settings_shown {
            self.open_settings();
        } else {
            self.tab_probe();
        }
        self.dirty_panels();
    }
}

#[cfg(test)]
mod tests {
    use super::{flow_manual_id, ipc_allowed_during_config_conflict};

    #[test]
    fn manual_flow_ipc_accepts_only_positive_canonical_ids() {
        assert_eq!(flow_manual_id("flow-run 1"), Some(1));
        assert_eq!(flow_manual_id("flow-run 4294967295"), Some(u32::MAX));
        for cmd in [
            "flow-run", "flow-run ", "flow-run 0", "flow-run 01", "flow-run -1",
            "flow-run +1", "flow-run 4294967296", "flow-run 1 2", "flow-run  1",
            "flow-run 1\nquit", "flow-run spotify", "flow-run ١", "flow-run 1; true",
        ] {
            assert_eq!(flow_manual_id(cmd), None, "{cmd:?}");
        }
    }

    #[test]
    fn launcher_still_routes_ipc_while_settings_saves_are_blocked() {
        for cmd in [
            "launcher",
            "launcher query 2+2",
            "launcher key up",
            "launcher key down",
            "launcher key enter",
            "launcher key esc",
            "launcher --emoji",
            "emoji",
            "settings config",
            "ping",
        ] {
            assert!(ipc_allowed_during_config_conflict(cmd), "{cmd}");
        }
    }

    #[test]
    fn config_conflict_does_not_allow_settings_changes_or_arbitrary_clicks() {
        for cmd in [
            "night",
            "wallpaper",
            "wallpaper /tmp/example.png",
            "hide",
            "edit",
            "click 5 5",
            "launcher center",
            "launcher key shift-enter",
            "launcher unknown",
            "flow-run 42",
        ] {
            assert!(!ipc_allowed_during_config_conflict(cmd), "{cmd}");
        }
    }
}
