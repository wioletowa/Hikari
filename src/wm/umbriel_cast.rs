// Кто показывает экран под umbriel. Сам компоновщик сообщает только о показах с «изменяемой целью»;
// обычные (OBS, звонок в браузере) он не называет. Но каждый показ портала umbriel — узел PipeWire
// umbriel-screen-capture: `pw-dump --monitor` присылает узлы, связи и клиентов по мере изменений,
// опроса нет. По связям видно и программу, которая смотрит поток.

use serde_json::Value;
use std::collections::BTreeMap;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

const NODE: &str = "umbriel-screen-capture";

/// показы: pid смотрящей программы, если она уже подключилась
pub type Shares = Vec<Option<u32>>;

#[derive(Default)]
struct Graph {
    /// показы портала
    casts: BTreeMap<u64, ()>,
    /// узел: его процесс и клиент
    nodes: BTreeMap<u64, (Option<u32>, Option<u64>)>,
    clients: BTreeMap<u64, u32>,
    /// связь: от узла к узлу
    links: BTreeMap<u64, (u64, u64)>,
}

/// число: в свойствах PipeWire оно бывает и строкой
fn num(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}

impl Graph {
    fn apply(&mut self, objects: &[Value]) {
        for o in objects {
            let Some(id) = num(&o["id"]) else { continue };
            self.casts.remove(&id);
            self.nodes.remove(&id);
            self.clients.remove(&id);
            self.links.remove(&id);
            let info = &o["info"];
            // удалённый объект приходит с пустым info
            if !info.is_object() {
                continue;
            }
            let p = &info["props"];
            let pid = num(&p["application.process.id"]).and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0);
            match o["type"].as_str().unwrap_or("").rsplit(':').next().unwrap_or("") {
                "Node" => {
                    if p["node.name"] == NODE {
                        self.casts.insert(id, ());
                    }
                    self.nodes.insert(id, (pid, num(&p["client.id"])));
                }
                "Client" => {
                    if let Some(pid) = pid {
                        self.clients.insert(id, pid);
                    }
                }
                "Link" => {
                    if let (Some(a), Some(b)) = (num(&info["output-node-id"]), num(&info["input-node-id"])) {
                        self.links.insert(id, (a, b));
                    }
                }
                _ => {}
            }
        }
    }

    fn shares(&self) -> Shares {
        self.casts
            .keys()
            .map(|cast| {
                self.links.values().filter(|l| l.0 == *cast).find_map(|l| {
                    let (pid, client) = self.nodes.get(&l.1)?;
                    pid.or_else(|| self.clients.get(client.as_ref()?).copied())
                })
            })
            .collect()
    }
}

/// смотреть, пока alive; None — PipeWire не отвечает и сказать нечего
pub fn watch(alive: impl Fn() -> bool, send: impl Fn(Option<Shares>)) {
    while alive() {
        let mut cmd = Command::new("pw-dump");
        cmd.args(["--no-colors", "--monitor"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        // не пережить шелл
        unsafe {
            cmd.pre_exec(|| match libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) {
                0 => Ok(()),
                _ => Err(std::io::Error::last_os_error()),
            });
        }
        if let Ok(mut child) = cmd.spawn() {
            if let Some(out) = child.stdout.take() {
                let mut graph = Graph::default();
                let mut last = None;
                let batches = serde_json::Deserializer::from_reader(std::io::BufReader::new(out)).into_iter::<Vec<Value>>();
                for objects in batches.map_while(Result::ok) {
                    graph.apply(&objects);
                    let now = graph.shares();
                    if last.as_ref() != Some(&now) {
                        last = Some(now.clone());
                        send(Some(now));
                    }
                }
            }
            let _ = child.kill();
            let _ = child.wait();
        }
        send(None);
        std::thread::sleep(std::time::Duration::from_secs(5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_share_is_seen_with_the_program_that_watches_it() {
        let ty = |t: &str| format!("PipeWire:Interface:{t}");
        let mut g = Graph::default();
        g.apply(&[
            json!({"id": 5, "type": ty("Node"), "info": {"props": {"node.name": "speakers"}}}),
            json!({"id": 9, "type": ty("Client"), "info": {"props": {"application.process.id": "777"}}}),
        ]);
        assert!(g.shares().is_empty());
        g.apply(&[json!({"id": 93, "type": ty("Node"), "info": {"props": {"node.name": NODE}}})]);
        assert_eq!(g.shares(), [None], "показ открыт, но на него ещё никто не смотрит");
        g.apply(&[
            json!({"id": 40, "type": ty("Node"), "info": {"props": {"node.name": "obs", "client.id": 9}}}),
            json!({"id": 41, "type": ty("Link"), "info": {"output-node-id": 93, "input-node-id": 40, "props": {}}}),
        ]);
        assert_eq!(g.shares(), [Some(777)]);
        g.apply(&[json!({"id": 93, "info": null})]);
        assert!(g.shares().is_empty());
    }
}
