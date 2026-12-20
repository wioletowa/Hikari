use super::*;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::sync::{Arc, Mutex};
use tempfile::{tempdir, TempDir};
fn row(id: &str) -> Value {
    json!({"id":id,"name":"Pixel 8","paired":true,"online":true,"pairing":"","code":"","battery":{"charge":0,"charging":true},"can":{"ring":true,"share":true}})
}
fn state(ds: Vec<Value>) -> Value {
    json!({"ok":true,"state":{"v":1,"devices":ds,"transfers":[]}})
}
struct Mock {
    _dir: TempDir,
    sock: PathBuf,
    requests: Arc<Mutex<Vec<Value>>>,
    worker: std::thread::JoinHandle<()>,
}
impl Mock {
    fn new(replies: Vec<Value>) -> Self {
        let dir = tempdir().unwrap();
        let sock = dir.path().join("hikari-connect.sock");
        let listener = UnixListener::bind(&sock).unwrap();
        fs::set_permissions(&sock, fs::Permissions::from_mode(0o600)).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let history = Arc::clone(&requests);
        let worker = std::thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            let mut rd = BufReader::new(client.try_clone().unwrap());
            for a in replies {
                let mut s = String::new();
                rd.read_line(&mut s).unwrap();
                if s.is_empty() {
                    break;
                }
                history
                    .lock()
                    .unwrap()
                    .push(serde_json::from_str(&s).unwrap());
                writeln!(client, "{a}").unwrap()
            }
        });
        Self {
            _dir: dir,
            sock,
            requests,
            worker,
        }
    }
    fn done(self) -> Vec<Value> {
        self.worker.join().unwrap();
        Arc::try_unwrap(self.requests)
            .unwrap()
            .into_inner()
            .unwrap()
    }
}
#[test]
fn refresh_reads_only_state_and_preserves_zero() {
    let mock = Mock::new(vec![state(vec![row("second"), row("first")])]);
    let ds = Peer::open(&mock.sock).unwrap().devices().unwrap();
    assert_eq!(ds[0].id, "first");
    assert_eq!(ds[0].battery.as_ref().unwrap().charge, 0);
    assert_eq!(mock.done(), vec![json!({"cmd":"state"})]);
}
#[test]
fn missing_and_untrusted_socket_are_inert() {
    let d = tempdir().unwrap();
    let p = d.path().join("dummy");
    assert!(matches!(Peer::open(&p), Err(MISSING)));
    fs::write(&p, b"test").unwrap();
    assert!(matches!(Peer::open(&p), Err(MISSING)));
    let sock = d.path().join("world");
    let _l = UnixListener::bind(&sock).unwrap();
    fs::set_permissions(&sock, fs::Permissions::from_mode(0o666)).unwrap();
    assert!(matches!(Peer::open(&sock), Err(MISSING)));
}
#[test]
fn updates_never_fall_back_to_another_phone() {
    for bad in [
        "missing",
        "offline",
        "not-paired",
        "no-ring",
        "bad-id",
        "duplicate-id",
        "different-version",
        "ambiguous",
    ] {
        let mut d = row("a");
        match bad {
            "missing" => d["id"] = json!("c"),
            "offline" => d["online"] = json!(false),
            "not-paired" => d["paired"] = json!(false),
            "no-ring" => d["can"]["ring"] = json!(false),
            "bad-id" => d["id"] = json!(" a "),
            _ => {}
        }
        let mut ds = vec![d, row("b")];
        if bad == "ambiguous" {
            ds[1]["name"] = json!("Camera A");
        }
        if bad == "duplicate-id" {
            ds.push(row("b"))
        };
        let mut v = state(ds);
        if bad == "different-version" {
            v["state"]["v"] = json!(4)
        }
        let mock = Mock::new(vec![v]);
        assert!(Peer::open(&mock.sock)
            .unwrap()
            .action(Click::Ring("a".into()), None)
            .is_err());
        assert_eq!(mock.done().len(), 1);
    }
}
#[test]
fn ring_uses_the_second_selected_id_not_the_name() {
    let m = Mock::new(vec![
        state(vec![row("one"), row("two")]),
        json!({"ok":true}),
    ]);
    Peer::open(&m.sock)
        .unwrap()
        .action(Click::Ring("two".into()), None)
        .unwrap();
    assert_eq!(m.done()[1], json!({"cmd":"ring","dev":"two"}));
}
#[test]
fn accept_requires_same_explicit_incoming_code() {
    for (incoming, approved, ok) in [
        ("incoming", "0247", true),
        ("incoming", "9421", false),
        ("asked", "0247", false),
        ("", "", false),
    ] {
        let mut d = row("mock");
        d["paired"] = json!(false);
        d["pairing"] = json!(incoming);
        d["code"] = json!("0247");
        let mut res = vec![state(vec![d])];
        if ok {
            res.push(json!({"ok":true}))
        }
        let m = Mock::new(res);
        let r = Peer::open(&m.sock)
            .unwrap()
            .action(Click::Accept("mock".into(), approved.into()), None);
        assert_eq!(r.is_ok(), ok);
        let sent = m.done();
        if ok {
            assert_eq!(sent[1], json!({"cmd":"accept","dev":"mock"}))
        } else {
            assert_eq!(sent.len(), 1)
        }
    }
}
#[test]
fn send_requires_an_unchanged_regular_file_and_fresh_recipient() {
    let d = tempdir().unwrap();
    let p = d.path().join("file with spaces.txt");
    fs::write(&p, b"mock").unwrap();
    let f = Chosen::new(p.clone()).unwrap();
    let s = d.path().join("link");
    std::os::unix::fs::symlink(&p, &s).unwrap();
    assert!(Chosen::new(s).is_err());
    assert!(Chosen::new(d.path().into()).is_err());
    let m = Mock::new(vec![state(vec![row("abc")]), json!({"ok":true})]);
    Peer::open(&m.sock)
        .unwrap()
        .action(Click::Confirm("abc".into()), Some(f.clone()))
        .unwrap();
    assert_eq!(m.done()[1], json!({"cmd":"send","dev":"abc","files":[p]}));
    fs::write(&p, b"modified mock").unwrap();
    let m = Mock::new(vec![state(vec![row("abc")])]);
    assert_eq!(
        Peer::open(&m.sock)
            .unwrap()
            .action(Click::Confirm("abc".into()), Some(f)),
        Err(FILE_BAD)
    );
    assert_eq!(m.done().len(), 1);
}
#[test]
fn conservative_example_turns_off_both_clipboard_directions() {
    let v: Value =
        serde_json::from_str(include_str!("../../examples/connect/private.json")).unwrap();
    for k in [
        "clipIn",
        "clipOut",
        "openReceived",
        "notifications",
        "calls",
        "mediaRemote",
        "volumeRemote",
        "findMe",
    ] {
        assert_eq!(v[k], false, "{k}")
    }
    assert!(v.get("commands").is_none());
}
#[test]
fn native_settings() {
    use crate::{config::Settings, gfx::Canvas, icons::Icons};
    let mut st = State::with_sys(Settings::default(), Default::default(), Default::default());
    assert!(st.phone.devices.is_empty() && !st.phone.busy);
    st.stab = "phone";
    assert!(crate::settings::find("phone").is_some());
    let mut ds: Device = serde_json::from_value(row("test_pixel_8")).unwrap();
    ds.battery.as_mut().unwrap().charge = 76;
    let mut off: Device = serde_json::from_value(row("test_tablet")).unwrap();
    off.name = "Планшет".into();
    off.online = false;
    st.phone.devices = vec![ds, off];
    st.phone.selected = Some("test_pixel_8".into());
    st.phone.notice = "Список обновлён.".into();
    for (w, h) in [(800, 600), (960, 640)] {
        let mut pixels = vec![0; (w * h) as usize];
        let mut fonts = crate::font::Fonts::new();
        let mut icons = Icons::new("hicolor");
        let mut ui = Ui {
            cv: Canvas::new(&mut pixels, w, h),
            f: &mut fonts,
            ic: &mut icons,
            t: st.t,
            zones: vec![],
            ptr: None,
            down: false,
            anim: false,
            blink: false,
            tr: crate::i18n::tr,
        };
        crate::settings::draw(&mut ui, &st, w, h);
        let has = |a: Click| {
            ui.zones
                .iter()
                .any(|z| z.act == Act::Phone(a.clone()) && z.r.x >= 0 && z.r.right() <= w)
        };
        assert!(
            has(Click::Refresh)
                && has(Click::Ring("test_pixel_8".into()))
                && has(Click::Choose("test_pixel_8".into()))
                && !has(Click::Confirm("test_pixel_8".into()))
        );
        drop(ui);
        if w == 960 {
            if let Some(dir) = std::env::var_os("HIKARI_CONNECT_TEST_PNG_DIR") {
                let rgb: Vec<_> = pixels
                    .into_iter()
                    .flat_map(|p| {
                        let [_, r, g, b] = p.to_be_bytes();
                        [r, g, b]
                    })
                    .collect();
                image::RgbImage::from_raw(w as u32, h as u32, rgb)
                    .unwrap()
                    .save(PathBuf::from(dir).join("hikari-connect.png"))
                    .unwrap();
            }
        }
    }
}
