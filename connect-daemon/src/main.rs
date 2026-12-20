//! Hikari Connect: отдельная служба телефона. Локальный клиент не запускает её сам.

mod cfg;
mod hub;
mod i18n;
mod ipc;
mod lan;
mod link;
mod locale;
mod media;
mod notes;
mod notify;
mod plug;
mod proto;
mod share;
mod ssl;
mod trust;

use serde_json::{json, Value};

pub use i18n::tr;

const HELP: &str =
    "hikari-connect run                     explicitly start the service in this terminal
hikari-connect status [--json]         this computer, devices, battery, what plays, transfers
hikari-connect pair [DEVICE]           ask a device to pair (the code must match on both screens)
hikari-connect accept | reject [DEVICE]   answer a pairing request
hikari-connect unpair [DEVICE]         forget a device
hikari-connect send FILE… [--to DEVICE]   send files
hikari-connect text TEXT [--to DEVICE]    send text (a link opens on the phone)
hikari-connect clip [DEVICE]           this clipboard to the phone
hikari-connect ring [DEVICE]           make the phone ring, even when silent
hikari-connect ping [TEXT] [--to DEVICE]   a message, or just «ping!»
hikari-connect browse [DEVICE]         the phone's files in the file manager (needs sshfs)
hikari-connect media play-pause|next|previous|player [DEVICE]
hikari-connect connect ADDRESS         reach a device by its address when it is not found by itself
hikari-connect reload | quit

DEVICE: a name, part of it or the id; none: the first paired one.
On the phone: the KDE Connect app (F-Droid, Google Play), the same network.
settings: ~/.config/hikari/connect.json; keys and paired devices: ~/.local/share/hikari/connect";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    i18n::set("");
    let cmd = args.first().map_or("--help", String::as_str);
    let code = match cmd {
        "run" if args.len() == 1 => hub::run(),
        "-h" | "--help" | "help" => {
            println!("{HELP}");
            0
        }
        "--version" => {
            println!("hikari-connect {}", env!("CARGO_PKG_VERSION"));
            0
        }
        "status" => status(args.iter().any(|a| a == "--json")),
        _ => command(cmd, &args[1..]),
    };
    std::process::exit(code);
}

fn call(cmd: Value) -> i32 {
    match ipc::call(&cmd) {
        Some(a) if a["ok"].as_bool() == Some(true) => 0,
        Some(a) => {
            eprintln!("hikari-connect: {}", a["error"].as_str().unwrap_or("?"));
            1
        }
        None => {
            eprintln!(
                "hikari-connect: {}",
                tr("служба не запущена: hikari-connect run")
            );
            1
        }
    }
}

fn command(cmd: &str, rest: &[String]) -> i32 {
    // --to DEVICE в любом месте; остальное — по команде
    let mut dev = String::new();
    let mut words = vec![];
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        if a == "--to" {
            dev = it.next().cloned().unwrap_or_default();
        } else {
            words.push(a.clone());
        }
    }
    let first = words.first().cloned().unwrap_or_default();
    let target = if dev.is_empty() {
        first.clone()
    } else {
        dev.clone()
    };
    let v = match cmd {
        "pair" | "accept" | "reject" | "unpair" | "ring" | "clip" | "browse" | "unmount" => {
            json!({"cmd": cmd, "dev": target})
        }
        "ping" => json!({"cmd": "poke", "dev": dev, "text": words.join(" ")}),
        "send" => {
            let files: Vec<String> = words
                .iter()
                .map(|f| {
                    std::fs::canonicalize(f)
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|_| f.clone())
                })
                .collect();
            if files.is_empty() {
                eprintln!("hikari-connect send FILE… [--to DEVICE]");
                return 2;
            }
            json!({"cmd": "send", "dev": dev, "files": files})
        }
        "text" => json!({"cmd": "text", "dev": dev, "text": words.join(" ")}),
        "media" => {
            json!({"cmd": "media", "action": first, "dev": if dev.is_empty() { words.get(1).cloned().unwrap_or_default() } else { dev.clone() }})
        }
        "connect" => json!({"cmd": "connect", "addr": first}),
        // перечитать или выйти — только у запущенной службы
        "reload" | "quit" | "announce" => {
            if ipc::call(&json!({"cmd": "ping"})).is_none() {
                return 0;
            }
            json!({"cmd": cmd})
        }
        _ => {
            eprintln!(
                "hikari-connect: {}: {cmd}\n\n{HELP}",
                tr("неизвестная команда")
            );
            return 2;
        }
    };
    call(v)
}

fn status(raw: bool) -> i32 {
    let Some(a) = ipc::call(&json!({"cmd": "state"})) else {
        eprintln!(
            "hikari-connect: {}",
            tr("служба не запущена: hikari-connect run")
        );
        return 1;
    };
    let s = &a["state"];
    if raw {
        println!("{s}");
        return 0;
    }
    // всё, что пришло с телефона, — без управляющих знаков: это печать в терминал
    let q = |v: &Value| {
        v.as_str()
            .unwrap_or("")
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
    };
    println!("{} · id {} · TCP {}", q(&s["name"]), q(&s["id"]), s["port"]);
    let devs = s["devices"].as_array().cloned().unwrap_or_default();
    if devs.is_empty() {
        println!(
            "  {}",
            tr("никого: открой KDE Connect на телефоне в этой же сети")
        );
    }
    for d in devs {
        let code = q(&d["code"]);
        let state = if d["pairing"] == "incoming" {
            tf!(
                "просит сопряжения, код {}",
                "asks to pair, code {}",
                "pede pareamento, código {}",
                &code
            )
        } else if d["pairing"] == "asked" {
            tf!(
                "ждём ответа, код {}",
                "waiting for an answer, code {}",
                "aguardando resposta, código {}",
                &code
            )
        } else if d["paired"] == true && d["online"] == true {
            tr("на связи").to_string()
        } else if d["paired"] == true {
            tr("сопряжён, не на связи").to_string()
        } else {
            tr("рядом, не сопряжён").to_string()
        };
        let mut line = format!("  {} ({}) · {state}", q(&d["name"]), q(&d["type"]));
        if let Some(b) = d["battery"].as_object() {
            line += &format!(
                " · {}%{}",
                b["charge"],
                if b["charging"] == true { "+" } else { "" }
            );
        }
        if let Some(m) = d["media"].as_object() {
            if !m["title"].as_str().unwrap_or("").is_empty() {
                line += &format!(" · ♪ {} — {}", q(&m["artist"]), q(&m["title"]));
            }
        }
        println!("{line}");
    }
    if let Some(f) = s["firewall"].as_str() {
        println!(
            "\n  {}\n  {f}",
            tr("файрвол закрывает порты 1714–1764: телефон не достучится. Открой их:")
        );
    }
    for x in s["transfers"].as_array().cloned().unwrap_or_default() {
        println!(
            "  {} {} {}/{} {}",
            if x["incoming"] == true { "↓" } else { "↑" },
            q(&x["name"]),
            x["done"],
            x["total"],
            q(&x["state"])
        );
    }
    0
}
