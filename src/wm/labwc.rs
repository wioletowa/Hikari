// labwc: своего IPC у него нет, поэтому шелл говорит с ним по протоколам Wayland — окна по
// wlr-foreign-toplevel-management (заголовок, app-id, фокус, свернуть/развернуть/закрыть), столы
// по ext-workspace (labwc ≥ 0.9). Своё подключение и своя нить: события копятся в State, на
// каждое «done» шелл получает срез целиком (Wm::apply).
//
// Чего протоколы не дают: на каком столе окно (шелл помнит стол, где окно было в фокусе в
// последний раз), перенос окна на стол, плавание и раскладки клавиатуры. Сворачивание — родное.

use super::{Do, Ev, Kb, Layout, Snap, Win, Wm, Ws};
use std::collections::HashMap;
use std::sync::Mutex;
use wayland_client::protocol::{wl_output, wl_registry, wl_seat};
use wayland_client::{event_created_child, Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols::ext::workspace::v1::client::{
    ext_workspace_group_handle_v1::{self as wsg, ExtWorkspaceGroupHandleV1},
    ext_workspace_handle_v1::{self as wsh, ExtWorkspaceHandleV1},
    ext_workspace_manager_v1::{self as wsm, ExtWorkspaceManagerV1},
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{self as top, ZwlrForeignToplevelHandleV1},
    zwlr_foreign_toplevel_manager_v1::{self as topm, ZwlrForeignToplevelManagerV1},
};

pub const NAME: &str = "labwc";
/// где посмотреть app-id окна
pub const APPID_HINT: &str = "lswt (список окон по foreign-toplevel)";
pub type Raw = Snap;

#[derive(Default, Clone)]
struct Top {
    id: u64,
    title: String,
    app_id: String,
    activated: bool,
    maximized: bool,
    minimized: bool,
    fullscreen: bool,
    outputs: Vec<u32>,
    /// стол, где окно было в фокусе в последний раз
    ws: Option<u64>,
}

struct WsInfo {
    h: ExtWorkspaceHandleV1,
    id: u64,
    name: String,
    coord: Option<u32>,
    active: bool,
    urgent: bool,
    group: Option<u32>,
    /// порядок появления — запасной номер
    seq: u32,
}

/// то, чем действия трогают компоновщик из нити действий (прокси можно звать из любой нити)
struct Ctl {
    conn: Connection,
    seat: Option<wl_seat::WlSeat>,
    wsm: Option<ExtWorkspaceManagerV1>,
    tops: Vec<(ZwlrForeignToplevelHandleV1, Top)>,
    ws: Vec<(ExtWorkspaceHandleV1, Ws)>,
}

static CTL: Mutex<Option<Ctl>> = Mutex::new(None);

struct State {
    send: Box<dyn Fn(Snap) + Send>,
    seat: Option<wl_seat::WlSeat>,
    wsm: Option<ExtWorkspaceManagerV1>,
    outputs: HashMap<u32, String>,
    tops: Vec<(ZwlrForeignToplevelHandleV1, Top)>,
    /// окна, что ещё ждут первого done
    pending: HashMap<u32, Top>,
    groups: HashMap<u32, Vec<u32>>,
    ws: Vec<WsInfo>,
    next_id: u64,
    seq: u32,
}

impl State {
    fn out_name(&self, o: u32) -> String {
        self.outputs.get(&o).cloned().unwrap_or_default()
    }
    fn group_output(&self, g: Option<u32>) -> String {
        g.and_then(|g| self.groups.get(&g))
            .and_then(|o| o.first())
            .map(|o| self.out_name(*o))
            .unwrap_or_default()
    }

    fn build(&mut self) -> Snap {
        // монитор в фокусе — монитор окна в фокусе, иначе первый
        let focus_out = self
            .tops
            .iter()
            .find(|t| t.1.activated)
            .and_then(|t| t.1.outputs.first())
            .map(|o| self.out_name(*o));
        let mut ws: Vec<Ws> = self
            .ws
            .iter()
            .map(|w| {
                let num = w.name.parse::<u32>().ok();
                Ws {
                    id: w.id,
                    idx: w.coord.map(|c| c + 1).or(num).unwrap_or(w.seq),
                    name: num
                        .is_none()
                        .then(|| w.name.clone())
                        .filter(|n| !n.is_empty()),
                    output: self.group_output(w.group),
                    active: w.active,
                    focused: false,
                    urgent: w.urgent,
                }
            })
            .collect();
        let fo = focus_out
            .filter(|o| !o.is_empty())
            .or_else(|| ws.first().map(|w| w.output.clone()))
            .unwrap_or_default();
        for w in ws.iter_mut() {
            w.focused = w.active && w.output == fo;
        }
        ws.sort_by(|a, b| a.output.cmp(&b.output).then(a.idx.cmp(&b.idx)));
        // окно без памяти о столе (или в фокусе) — на активном столе своего монитора
        let active_on = |out: &str| {
            ws.iter()
                .find(|w| w.active && (out.is_empty() || w.output == out))
                .map(|w| w.id)
        };
        for (_, t) in self.tops.iter_mut() {
            let out = t
                .outputs
                .first()
                .and_then(|o| self.outputs.get(o))
                .cloned()
                .unwrap_or_default();
            if t.ws.is_none() || t.activated {
                if let Some(a) = active_on(&out) {
                    t.ws = Some(a);
                }
            }
        }
        let wins = self
            .tops
            .iter()
            .enumerate()
            .map(|(i, (_, t))| Win {
                id: t.id,
                title: t.title.clone(),
                app_id: t.app_id.clone(),
                ws: t.ws,
                floating: false,
                focused: t.activated,
                urgent: false,
                ts: 0.0,
                pid: 0,
                layout: Layout {
                    size: (0.0, 0.0),
                    col: Some((i as u32, 0)),
                },
            })
            .collect();
        if let Ok(mut c) = CTL.lock() {
            if let Some(c) = c.as_mut() {
                c.seat = self.seat.clone();
                c.wsm = self.wsm.clone();
                c.tops = self.tops.clone();
                c.ws = self
                    .ws
                    .iter()
                    .filter_map(|w| {
                        ws.iter()
                            .find(|x| x.id == w.id)
                            .map(|x| (w.h.clone(), x.clone()))
                    })
                    .collect();
            }
        }
        Snap {
            ws,
            wins,
            kb_names: vec![],
            kb_idx: 0,
        }
    }

    fn emit(&mut self) {
        let s = self.build();
        (self.send)(s);
    }
}

pub fn spawn_stream(send: impl Fn(Raw) + Send + 'static) {
    std::thread::Builder::new()
        .name("labwc".into())
        .spawn(move || {
            let Ok(conn) = Connection::connect_to_env() else {
                hikari_px::logln!("labwc: no wayland connection");
                return;
            };
            *CTL.lock().unwrap_or_else(|e| e.into_inner()) = Some(Ctl {
                conn: conn.clone(),
                seat: None,
                wsm: None,
                tops: vec![],
                ws: vec![],
            });
            let mut q = conn.new_event_queue();
            let qh = q.handle();
            conn.display().get_registry(&qh, ());
            let mut st = State {
                send: Box::new(send),
                seat: None,
                wsm: None,
                outputs: HashMap::new(),
                tops: vec![],
                pending: HashMap::new(),
                groups: HashMap::new(),
                ws: vec![],
                next_id: 1,
                seq: 0,
            };
            let _ = q.roundtrip(&mut st);
            let _ = q.roundtrip(&mut st);
            st.emit();
            while q.blocking_dispatch(&mut st).is_ok() {}
            hikari_px::logln!("labwc: wayland connection lost");
        })
        .ok();
}

pub fn layout_only(_: &Raw) -> bool {
    false
}

/// в фокусе игра или окно на весь экран
pub fn game_focused() -> bool {
    let c = CTL.lock().unwrap_or_else(|e| e.into_inner());
    let Some(t) = c
        .as_ref()
        .and_then(|c| c.tops.iter().find(|t| t.1.activated))
    else {
        return false;
    };
    let id = &t.1.app_id;
    id.starts_with("steam_app_") || id == "gamescope" || id.ends_with(".exe") || t.1.fullscreen
}

/// тема курсора: labwc берёт её из XCURSOR_* в ~/.config/labwc/environment (при запуске)
pub fn set_cursor(theme: &str, size: i32) {
    let Some(home) = std::env::var_os("HOME") else {
        return;
    };
    let dir = std::path::Path::new(&home).join(".config/labwc");
    let path = dir.join("environment");
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = old
        .lines()
        .filter(|l| !l.starts_with("XCURSOR_THEME=") && !l.starts_with("XCURSOR_SIZE="))
        .map(String::from)
        .collect();
    lines.push(format!("XCURSOR_THEME={theme}"));
    lines.push(format!("XCURSOR_SIZE={size}"));
    let new = lines.join("\n") + "\n";
    if new != old {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(&path, new);
    }
}

fn sh(args: &[&str]) {
    if let Some((c, rest)) = args.split_first() {
        let _ = std::process::Command::new(c).args(rest).status();
    }
}

/// действие шелла — запросами протоколов (зовётся из нити действий)
pub fn exec(a: &Do) {
    let c = CTL.lock().unwrap_or_else(|e| e.into_inner());
    let Some(c) = c.as_ref() else { return };
    let top = |id: &u64| c.tops.iter().find(|t| t.1.id == *id);
    let activate = |h: &ZwlrForeignToplevelHandleV1| {
        if let Some(s) = &c.seat {
            h.activate(s);
        }
    };
    let ws_go = |h: &ExtWorkspaceHandleV1| {
        h.activate();
        if let Some(m) = &c.wsm {
            m.commit();
        }
    };
    match a {
        Do::Focus(id) => {
            if let Some((h, t)) = top(id) {
                if t.minimized {
                    h.unset_minimized();
                }
                activate(h);
            }
        }
        Do::Close(id) => {
            if let Some((h, _)) = top(id) {
                h.close();
            }
        }
        Do::FocusOutput(_) => {}
        Do::FocusWs(ws) => {
            if let Some((h, _)) = c.ws.iter().find(|w| w.1.id == ws.id) {
                ws_go(h);
            }
        }
        Do::WsStep(up) => {
            let Some(cur) =
                c.ws.iter()
                    .find(|w| w.1.focused)
                    .or(c.ws.iter().find(|w| w.1.active))
            else {
                return;
            };
            let mut on: Vec<_> = c.ws.iter().filter(|w| w.1.output == cur.1.output).collect();
            on.sort_by_key(|w| w.1.idx);
            if let Some(i) = on.iter().position(|w| w.1.id == cur.1.id) {
                let j = if *up { i.checked_sub(1) } else { Some(i + 1) };
                if let Some(w) = j.and_then(|j| on.get(j)) {
                    ws_go(&w.0);
                }
            }
        }
        // переносить окна по столам протоколы не умеют
        Do::MoveToWs(..) => {}
        Do::Minimize { id, .. } => {
            if let Some((h, _)) = top(id) {
                h.set_minimized();
            }
        }
        Do::Restore { id, .. } => {
            if let Some((h, _)) = top(id) {
                h.unset_minimized();
                activate(h);
            }
        }
        Do::Maximize { id, .. } => {
            if let Some((h, t)) = top(id) {
                if t.maximized {
                    h.unset_maximized();
                } else {
                    h.set_maximized();
                }
            }
        }
        Do::Fullscreen(id) => {
            if let Some((h, t)) = top(id) {
                if t.fullscreen {
                    h.unset_fullscreen();
                } else {
                    h.set_fullscreen(None);
                }
            }
        }
        Do::ToggleFloat(_) | Do::Center(_) | Do::Kb(Kb::Next | Kb::Prev | Kb::Index(_)) => {}
        Do::Quit => sh(&["labwc", "--exit"]),
        Do::MonitorsOff => sh(&["wlopm", "--off", "*"]),
        Do::MonitorsOn => sh(&["wlopm", "--on", "*"]),
        Do::CloseOverview => {}
    }
    let _ = c.conn.flush();
}

impl Wm {
    pub fn handle(&mut self, s: Raw) -> Vec<Ev> {
        self.apply(s)
    }
}

// ── протоколы ───────────────────────────────────────────────────────────────

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        st: &mut Self,
        reg: &wl_registry::WlRegistry,
        ev: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = ev
        {
            match interface.as_str() {
                "wl_output" if version >= 4 => {
                    reg.bind::<wl_output::WlOutput, _, _>(name, 4, qh, ());
                }
                "wl_seat" if st.seat.is_none() => {
                    st.seat = Some(reg.bind(name, version.min(7), qh, ()));
                }
                "zwlr_foreign_toplevel_manager_v1" => {
                    reg.bind::<ZwlrForeignToplevelManagerV1, _, _>(name, version.min(3), qh, ());
                }
                "ext_workspace_manager_v1" => {
                    st.wsm = Some(reg.bind(name, 1, qh, ()));
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_output::WlOutput, ()> for State {
    fn event(
        st: &mut Self,
        o: &wl_output::WlOutput,
        ev: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Name { name } = ev {
            st.outputs.insert(o.id().protocol_id(), name);
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(
        _: &mut Self,
        _: &wl_seat::WlSeat,
        _: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for State {
    fn event(
        st: &mut Self,
        _: &ZwlrForeignToplevelManagerV1,
        ev: topm::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let topm::Event::Toplevel { toplevel } = ev {
            let id = st.next_id;
            st.next_id += 1;
            st.pending.insert(
                toplevel.id().protocol_id(),
                Top {
                    id,
                    ..Default::default()
                },
            );
        }
    }

    event_created_child!(State, ZwlrForeignToplevelManagerV1, [
        topm::EVT_TOPLEVEL_OPCODE => (ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for State {
    fn event(
        st: &mut Self,
        h: &ZwlrForeignToplevelHandleV1,
        ev: top::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let pid = h.id().protocol_id();
        if let top::Event::Closed = ev {
            st.pending.remove(&pid);
            st.tops.retain(|t| t.0.id().protocol_id() != pid);
            h.destroy();
            st.emit();
            return;
        }
        if let top::Event::Done = ev {
            if let Some(t) = st.pending.remove(&pid) {
                st.tops.push((h.clone(), t));
            }
            st.emit();
            return;
        }
        let t = match st.pending.get_mut(&pid) {
            Some(t) => t,
            None => match st.tops.iter_mut().find(|t| t.0.id().protocol_id() == pid) {
                Some(t) => &mut t.1,
                None => return,
            },
        };
        match ev {
            top::Event::Title { title } => t.title = title,
            top::Event::AppId { app_id } => t.app_id = app_id,
            top::Event::State { state } => {
                let s: Vec<u32> = state
                    .chunks_exact(4)
                    .map(|b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]]))
                    .collect();
                let has = |x: top::State| s.contains(&(x as u32));
                t.maximized = has(top::State::Maximized);
                t.minimized = has(top::State::Minimized);
                t.activated = has(top::State::Activated);
                t.fullscreen = has(top::State::Fullscreen);
            }
            top::Event::OutputEnter { output } => {
                let o = output.id().protocol_id();
                if !t.outputs.contains(&o) {
                    t.outputs.push(o);
                }
            }
            top::Event::OutputLeave { output } => {
                let o = output.id().protocol_id();
                t.outputs.retain(|x| *x != o);
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtWorkspaceManagerV1, ()> for State {
    fn event(
        st: &mut Self,
        _: &ExtWorkspaceManagerV1,
        ev: wsm::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match ev {
            wsm::Event::WorkspaceGroup { workspace_group } => {
                st.groups.insert(workspace_group.id().protocol_id(), vec![]);
            }
            wsm::Event::Workspace { workspace } => {
                let id = st.next_id;
                st.next_id += 1;
                st.seq += 1;
                st.ws.push(WsInfo {
                    h: workspace,
                    id,
                    name: String::new(),
                    coord: None,
                    active: false,
                    urgent: false,
                    group: None,
                    seq: st.seq,
                });
            }
            wsm::Event::Done => st.emit(),
            _ => {}
        }
    }

    event_created_child!(State, ExtWorkspaceManagerV1, [
        wsm::EVT_WORKSPACE_GROUP_OPCODE => (ExtWorkspaceGroupHandleV1, ()),
        wsm::EVT_WORKSPACE_OPCODE => (ExtWorkspaceHandleV1, ()),
    ]);
}

impl Dispatch<ExtWorkspaceGroupHandleV1, ()> for State {
    fn event(
        st: &mut Self,
        g: &ExtWorkspaceGroupHandleV1,
        ev: wsg::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let gid = g.id().protocol_id();
        match ev {
            wsg::Event::OutputEnter { output } => {
                let o = output.id().protocol_id();
                let v = st.groups.entry(gid).or_default();
                if !v.contains(&o) {
                    v.push(o);
                }
            }
            wsg::Event::OutputLeave { output } => {
                let o = output.id().protocol_id();
                st.groups.entry(gid).or_default().retain(|x| *x != o);
            }
            wsg::Event::WorkspaceEnter { workspace } => {
                let w = workspace.id().protocol_id();
                if let Some(x) = st.ws.iter_mut().find(|x| x.h.id().protocol_id() == w) {
                    x.group = Some(gid);
                }
            }
            wsg::Event::WorkspaceLeave { workspace } => {
                let w = workspace.id().protocol_id();
                if let Some(x) = st.ws.iter_mut().find(|x| x.h.id().protocol_id() == w) {
                    x.group = None;
                }
            }
            wsg::Event::Removed => {
                st.groups.remove(&gid);
                g.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtWorkspaceHandleV1, ()> for State {
    fn event(
        st: &mut Self,
        h: &ExtWorkspaceHandleV1,
        ev: wsh::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let pid = h.id().protocol_id();
        if let wsh::Event::Removed = ev {
            if let Some(w) = st.ws.iter().find(|x| x.h.id().protocol_id() == pid) {
                let id = w.id;
                for t in st.tops.iter_mut() {
                    if t.1.ws == Some(id) {
                        t.1.ws = None;
                    }
                }
            }
            st.ws.retain(|x| x.h.id().protocol_id() != pid);
            h.destroy();
            return;
        }
        let Some(w) = st.ws.iter_mut().find(|x| x.h.id().protocol_id() == pid) else {
            return;
        };
        match ev {
            wsh::Event::Name { name } => w.name = name,
            wsh::Event::Coordinates { coordinates } => {
                w.coord = coordinates
                    .chunks_exact(4)
                    .next()
                    .map(|b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]]));
            }
            wsh::Event::State { state } => {
                if let WEnum::Value(s) = state {
                    w.active = s.contains(wsh::State::Active);
                    w.urgent = s.contains(wsh::State::Urgent);
                }
            }
            _ => {}
        }
    }
}
