use super::*;
use crate::{
    app::State,
    config::Settings,
    font::Fonts,
    gfx::{Canvas, C},
    icons::Icons,
    snap::{Mode, Snap, Tool},
    ui::{Act, Ui},
    wm::Wm,
};
fn blank(w: i32, h: i32) -> Img {
    Img {
        w,
        h,
        px: vec![0xffdee3df; (w * h) as usize],
    }
}
fn code(img: &mut Img, x: i32, y: i32, s: &str, mod_px: i32) -> R {
    let q = qrcode::QrCode::new(s.as_bytes()).unwrap();
    let side = (q.width() as i32 + 8) * mod_px;
    for yy in 0..side {
        for xx in 0..side {
            let i = xx / mod_px - 4;
            let j = yy / mod_px - 4;
            let dark = i >= 0
                && j >= 0
                && i < q.width() as i32
                && j < q.width() as i32
                && q[(i as usize, j as usize)] == qrcode::Color::Dark;
            img.px[((y + yy) * img.w + x + xx) as usize] =
                if dark { 0xff171b1b } else { 0xfffafafa };
        }
    }
    R::new(x, y, side, side)
}

#[test]
fn values_never_execute_and_hide_secrets_and_controls() {
    assert_eq!(
        describe(b"https://alice:secret@example.invalid/n").1,
        "https://example.invalid/n"
    );
    assert_eq!(
        describe(br"WIFI:T:WPA;P:private;S:Test\;Network;;").1,
        "Test;Network"
    );
    assert!(!describe(b"wifi:P:private;;").1.contains("private"));
    assert!(!describe(b"otpauth://totp/host?secret=hidden")
        .1
        .contains("hidden"));
    assert!(describe(b"wifi:T:WPA;S:Cafe;P:test;;").2);
    assert_eq!(describe(b"javascript:example").0, select("Текст", "Text")); // просто текст, нет action URL
    assert_eq!(describe(b"file:///tmp/sample").0, select("Текст", "Text"));
    assert!(!describe("a\u{202e}b\nc".as_bytes()).1.contains('\u{202e}'));
    assert!(describe(&vec![b'a'; 2400]).1.len() < 250);
    assert_eq!(describe(&[0xff]).0, select("Данные", "Data"));
}

#[test]
fn actual_decoder_empty_multiline_and_refined_coordinates() {
    if !crate::proc::which("zbarimg") {
        return;
    }
    let mut img = blank(980, 540);
    let full = R::new(0, 0, img.w, img.h);
    assert!(scan(&img, full, 1, &|| true).is_empty());
    let a = code(&mut img, 110, 92, "https://hikari.example/desktop", 4);
    let b = code(&mut img, 558, 186, "строка 1\nстрока 2", 3);
    let hits = scan(&img, full, 1, &|| true);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].raw.as_slice(), b"https://hikari.example/desktop");
    assert_eq!(hits[1].raw.as_slice(), "строка 1\nстрока 2".as_bytes());
    assert_eq!(hits[0].rect.inter(&a), hits[0].rect);
    let small = scan(&img, b, 2, &|| true);
    assert_eq!(small.len(), 1);
    assert_eq!(small[0].raw, hits[1].raw);
    assert!((small[0].rect.x - hits[1].rect.x).abs() <= 2);
    assert_eq!(
        scaled(R::new(20, 40, 120, 100), (800, 600), (1000, 750)),
        R::new(25, 50, 150, 125)
    );
    assert!(scan(&img, full, 1, &|| false).is_empty());
}

fn wait(rx: &calloop::channel::Channel<Msg>) -> Update {
    let t = Instant::now();
    loop {
        if let Ok(Msg::SnapQr(u)) = rx.try_recv() {
            return u;
        }
        assert!(
            t.elapsed() < Duration::from_secs(10),
            "QR decoder timed out"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn snap(img: Arc<Img>) -> Snap {
    Snap {
        outputs: Default::default(),
        imgs: std::collections::HashMap::from([("A".into(), img)]),
        mode: Mode::Area,
        sel: None,
        drag: None,
        tool: Tool::Select,
        color: 0,
        cur: C::hex(0x00b8bb),
        menu: None,
        blur: 4,
        zoom: 2,
        zoomed: None,
        picked: None,
        size: 4,
        marks: vec![],
        redo: vec![],
        ptr: None,
        flash: None,
        wins: vec![],
        busy: false,
        record_fps: 30,
        record_error: None,
        rec: false,
        hint: None,
        translation: None,
        ocr: true,
        qr: None,
        bar: None,
        bar_rect: Default::default(),
    }
}

#[test]
fn no_work_until_release_and_only_the_selected_code() {
    if !crate::proc::which("zbarimg") {
        return;
    }
    let mut img = blank(980, 540);
    let a = code(&mut img, 110, 92, "First", 5);
    let b = code(&mut img, 540, 122, "Second", 5);
    let mut s = snap(Arc::new(img));
    let (tx, rx) = calloop::channel::channel();
    let size = (980, 540);
    s.read_selected_qr(size, tx.clone());
    assert!(s.qr.is_none());
    s.sel = Some(("A".into(), R::new(0, 0, 980, 540)));
    s.read_selected_qr(size, tx.clone());
    assert!(s.qr.is_none());
    s.sel = Some(("A".into(), a));
    s.drag = Some(crate::snap::Drag::New(a.x, a.y));
    s.read_selected_qr(size, tx.clone());
    assert!(s.qr.is_none());
    s.drag = None;
    s.read_selected_qr(size, tx.clone());
    let old = wait(&rx);
    s.sel = Some(("A".into(), b));
    s.read_selected_qr(size, tx.clone());
    let cur = s.qr.as_mut().unwrap();
    assert!(cur.receive(old).is_none());
    cur.receive(wait(&rx)).unwrap();
    assert_eq!(cur.hits.len(), 1);
    assert_eq!(cur.hits[0].raw.as_slice(), b"Second");
    assert!(cur.copied.is_none());
    s.sel = Some(("A".into(), R::new(50, 65, 710, 320)));
    s.read_selected_qr(size, tx.clone());
    let cur = s.qr.as_mut().unwrap();
    cur.receive(wait(&rx)).unwrap();
    assert_eq!(cur.hits.len(), 2);
    let selected = cur.click("A").unwrap();
    assert!(cur.is_current("A", &selected));
    assert!(!cur.is_current("B", &selected));
    let _ = cur.action("A", "qr-next");
    assert!(!cur.is_current("A", &selected));
    assert_eq!(cur.index, 1);
    // Пустая область и лишь половина кода не дают результатов.
    let im = &s.imgs["A"];
    assert!(scan(im, R::new(400, 400, 80, 40), 2, &|| true).is_empty());
    assert!(scan(im, R::new(b.x, b.y, b.w / 2, b.h), 2, &|| true).is_empty());
    // Если быстро закрыть/переоткрыть, ни этот результат, ни отложенный старт не протекут.
    s.sel = Some(("A".into(), a));
    s.read_selected_qr(size, tx);
    s.qr = None;
    std::thread::sleep(Duration::from_millis(180));
    assert!(rx.try_recv().is_err());
}

#[test]
fn native_overlay_anchors_to_symbol_not_screen_or_selection() {
    if !crate::proc::which("zbarimg") {
        return;
    }
    let (w, h) = (1024, 650);
    let mut img = blank(w, h);
    let mut f = Fonts::new();
    {
        let mut cv = Canvas::new(&mut img.px, w, h);
        cv.fill(R::new(0, 0, w, h), C::hex(0x293d41));
        cv.fill(R::new(62, 45, 900, 520), C::hex(0xe4e9e1));
        cv.text(
            &mut f,
            crate::font::PX,
            102,
            75,
            "Hikari / QR examples",
            C::hex(0x213c3d),
        );
    }
    let a = code(&mut img, 394, 122, "https://hikari.example/docs", 4);
    let b = code(
        &mut img,
        686,
        124,
        "WIFI:T:WPA;S:Hikari Guest;P:test-only;;",
        4,
    );
    for (x, y, text) in [
        (132, 125, "First example"),
        (133, 350, "Notes"),
        (397, 350, "Version 1"),
        (687, 351, "Morning"),
    ] {
        code(&mut img, x, y, text, 4);
    }
    let img = Arc::new(img);
    let frozen = img.px.clone();
    let mut st = State::new(Settings::default(), Wm::default());
    st.snap = Some(snap(img.clone()));
    let (tx, rx) = calloop::channel::channel();
    let mut icons = Icons::new("hicolor");
    let mut translated = None;
    for frame in 0..5 {
        let sn = st.snap.as_mut().unwrap();
        if frame == 1 || frame == 2 {
            // Достаточно ровно обвести один код. Во втором случае выделение
            // шире и выше: плашка всё равно привязана к QR, не к краю выделения.
            let r = if frame == 1 {
                a.inset(7)
            } else {
                R::new(b.x - 40, b.y - 48, b.w + 95, b.h + 106)
            };
            sn.sel = Some(("A".into(), r));
            sn.read_selected_qr((w, h), tx.clone());
            let s = sn.qr.as_mut().unwrap();
            s.receive(wait(&rx)).unwrap();
            assert_eq!(s.hits.len(), 1);
        }
        if frame == 3 {
            sn.translation = Some(Default::default());
        }
        if frame == 4 {
            sn.qr = None;
        }
        let mut pixels = vec![0u32; (w * h) as usize];
        let mut ui = Ui {
            cv: Canvas::new(&mut pixels, w, h),
            f: &mut f,
            ic: &mut icons,
            t: st.t,
            zones: vec![],
            ptr: None,
            down: false,
            anim: false,
            blink: false,
            tr: crate::i18n::tr,
        };
        st.started = Instant::now();
        crate::snap::draw(&mut ui, &st, "A", w, h);
        let zone = |a: &str| {
            ui.zones
                .iter()
                .find(|z| matches!(z.act,Act::SnapBtn(b) if b==a))
                .map(|z| z.r)
        };
        assert!(zone("qr").is_none());
        if frame == 0 {
            assert!(zone("qr-copy").is_none() && zone("annotate").is_some());
        }
        if frame == 1 || frame == 2 {
            let copy = zone("qr-copy").unwrap();
            let main = zone("qr-main").unwrap();
            assert!(copy.inter(&main).w == 0);
            assert!(main.w > 40);
            let toolbar = zone("none").unwrap();
            let s = st.snap.as_ref().unwrap().qr.as_ref().unwrap();
            let rect = s.hits[0].rect;
            assert_eq!(copy.y - 3, rect.bottom() + 6);
            assert!(copy.inter(&toolbar).w == 0 || copy.inter(&toolbar).h == 0);
            // «распознать текст» — в меню «ещё»
            assert!(zone("extra").is_some() && zone("translate").is_some());
        }
        if frame >= 3 {
            assert!(zone("qr-copy").is_none());
            drop(ui);
            if let Some(expected) = &translated {
                assert_eq!(expected, &pixels)
            } else {
                translated = Some(pixels);
            }
            continue;
        }
        drop(ui);
        assert_eq!(img.px, frozen);
        if let Some(dir) = std::env::var_os("HIKARI_QR_QA_PNG_DIR") {
            let rgba: Vec<u8> = pixels
                .into_iter()
                .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, p as u8, 255])
                .collect();
            image::save_buffer(
                std::path::Path::new(&dir).join(format!("hikari-selected-qr-{frame}.png")),
                &rgba,
                w as u32,
                h as u32,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
}

#[test]
fn cropped_small_code_on_4k_no_frame_copy() {
    if !crate::proc::which("zbarimg") {
        return;
    }
    let mut img = blank(3840, 2160);
    let r = code(&mut img, 3100, 1600, "QR 4K", 2);
    code(&mut img, 152, 152, "Outside selection", 4);
    let img = Arc::new(img);
    let (tx, rx) = calloop::channel::channel();
    let t = Instant::now();
    let mut qr = Session::start("A", r, (3840, 2160), &img, tx).unwrap();
    let enqueue = t.elapsed();
    let n = Arc::strong_count(&img);
    assert!(n <= 2); // либо только снимок, либо снимок и уже стартовавший читающий worker
    qr.receive(wait(&rx)).unwrap();
    assert_eq!(qr.hits.len(), 1);
    let hit = &qr.hits[0];
    assert_eq!(hit.raw.as_slice(), b"QR 4K");
    eprintln!("4K screenshot; only {}x{} selected pixels, QR={}x{}, UI dispatch={:?}, result incl. debounce={:?}",
        r.w,r.h,hit.rect.w,hit.rect.h,enqueue,t.elapsed());
}

// Светлые модули, тёмный градиент и квадратный логотип в центре.
// Синтетический QR не содержит чужих изображений и не требует сети.
fn inverse_fixture(img: &mut Img, x: i32, y: i32, data: &str, module: i32) -> R {
    let qr = qrcode::QrCode::with_error_correction_level(data, qrcode::EcLevel::H).unwrap();
    let n = qr.width() as i32;
    let side = (n + 8) * module;
    for py in 0..side {
        for px in 0..side {
            let (a, b) = (px / module - 4, py / module - 4);
            let grad = (py * 54 / side) as u32;
            let bg = 0xff27_156c + (grad << 16) + (grad << 8);
            let v = if (a - n / 2).abs() <= 2 && (b - n / 2).abs() <= 2 {
                0xffb5_4bdf
            } else if (0..n).contains(&a)
                && (0..n).contains(&b)
                && qr[(a as usize, b as usize)] == qrcode::Color::Dark
            {
                0xfffa_f3ff
            } else {
                bg
            };
            img.px[((y + py) * img.w + x + px) as usize] = v;
        }
    }
    R::new(x, y, side, side)
}

#[test]
fn qr_inverse_reads_gradient_logo_and_multiple_codes_in_selection() {
    if !crate::proc::which("zbarimg") {
        return;
    }
    let mut img = blank(1150, 620);
    let r = inverse_fixture(&mut img, 205, 97, "https://example.invalid/inverse", 11);
    let b = inverse_fixture(&mut img, 743, 168, "Second", 5);
    code(&mut img, 30, 485, "Outside", 3);
    let both = R::new(199, 90, 911, 438);
    assert!(scan(&img, r, 2, &|| true).is_empty());
    assert!(scan(&img, r, 1, &|| true).is_empty());
    let trimmed = R::new(r.x, r.y, r.w - 9, r.h);
    let hits = scan_selection(&img, trimmed, &|| true);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].raw.as_slice(), b"https://example.invalid/inverse");
    assert_eq!(hits[0].rect.inter(&trimmed), hits[0].rect);
    let hits = scan_selection(&img, both, &|| true);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].raw.as_slice(), b"https://example.invalid/inverse");
    assert_eq!(hits[1].raw.as_slice(), b"Second");
    assert_eq!(hits[1].rect.inter(&b), hits[1].rect);
}

#[test]
fn qr_inverse_small_or_broken_never_uses_pixels_beyond_selection() {
    if !crate::proc::which("zbarimg") {
        return;
    }
    let mut img = blank(290, 230);
    let r = inverse_fixture(&mut img, 60, 82, "Tiny", 2);
    let hits = scan_selection(&img, r, &|| true);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].raw.as_slice(), b"Tiny");
    assert!(scan_selection(&img, R::new(r.x, r.y, r.w / 2, r.h), &|| true).is_empty());
    // Почти весь идентифицирующий рисунок потерян. Не подставляем никакого текста.
    let mut img = img;
    for y in r.y..r.y + r.h / 2 {
        let at = (y * img.w + r.x) as usize;
        img.px[at..at + r.w as usize].fill(0xff3f2679);
    }
    assert!(scan_selection(&img, r, &|| true).is_empty());
    assert!(scan_selection(&img, r, &|| false).is_empty());
}

#[test]
fn inverse_result_cannot_return_after_resize() {
    if !crate::proc::which("zbarimg") {
        return;
    }
    let mut img = blank(960, 520);
    let a = inverse_fixture(&mut img, 60, 60, "Before resize", 7);
    let b = code(&mut img, 450, 110, "After resize", 4);
    let mut s = snap(Arc::new(img));
    let (tx, rx) = calloop::channel::channel();
    s.sel = Some(("A".into(), a));
    s.read_selected_qr((960, 520), tx.clone());
    let old = wait(&rx);
    s.sel = Some(("A".into(), b));
    s.read_selected_qr((960, 520), tx);
    let now = s.qr.as_mut().unwrap();
    assert!(now.receive(old).is_none());
    now.receive(wait(&rx)).unwrap();
    assert_eq!(now.hits[0].raw.as_slice(), b"After resize");
}

#[test]
fn qr_only_opens_unambiguous_absolute_http_urls() {
    for s in [
        "javascript:alert(1)",
        "file:///tmp/test",
        "//example.invalid/x",
        "https://пример.рф",
        "https://0x7f000001/x",
        "http://127.0.0.01/x",
        "https:/example.invalid/x",
        "https:///example.invalid/x",
        " https://example.invalid",
        "https://example.invalid\t",
        "https://foo@example.invalid",
        "https://@example.invalid",
        "https://user:pass@example.invalid",
        "https://exa\\mple.invalid",
        "https://example.invalid/\u{202e}test",
        "https://example.invalid/%00",
        "https://example.invalid/%GG",
        "https://example.invalid:",
        "https://example.invalid:99999",
        "https://:443/wrong",
        "https://%61.example.invalid",
        "https://[a:]/bad",
    ] {
        assert!(web_url(s.as_bytes()).is_none(), "{s}");
    }
    for s in [
        "http://example.invalid/",
        "HTTPS://example.invalid/x?a=1&b=2#end",
        "https://xn--e1afmkfd.xn--p1ai:8443/%D0%B0",
        "http://[2001:db8::1]:3030/path",
    ] {
        assert!(web_url(s.as_bytes()).is_some(), "{s}");
    }
}

#[test]
fn qr_open_and_copy_use_distinct_actions_and_never_execute_payload() {
    use std::{ffi::OsStr, os::unix::fs::PermissionsExt};
    let d = tempfile::tempdir().unwrap();
    let opener = d.path().join("opener");
    let clip = d.path().join("clipboard");
    // Эти скрипты сохраняют argv/ввод. Никакого браузера/Wayland/сети.
    std::fs::write(
        &opener,
        "#!/bin/sh\nprintf '%s\\n' \"$#\" \"$1\" > \"$0.argv\"\n",
    )
    .unwrap();
    std::fs::write(
        &clip,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$0.argv\"\ncat > \"$0.data\"\n",
    )
    .unwrap();
    for p in [&opener, &clip] {
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let ordinary = "https://example.invalid/x?a=1&b=2";
    let hit = |s: &str, secret: bool| Hit {
        raw: Zeroizing::new(s.as_bytes().to_vec()),
        sensitive: secret,
        label: "",
        value: s.into(),
        rect: R::new(1, 1, 1, 1),
        link: if secret { None } else { web_url(s.as_bytes()) },
    };
    let h = hit(ordinary, false);
    assert!(h.link_for("qr-copy").is_none());
    assert!(open_web_with(
        opener.as_os_str(),
        h.link_for("qr-main").unwrap()
    ));
    assert_eq!(
        std::fs::read_to_string(d.path().join("opener.argv")).unwrap(),
        format!("1\n{ordinary}\n")
    );
    let text = hit("hello $(echo test)", false);
    assert!(text.link_for("qr-main").is_none());
    assert!(copy_with(clip.as_os_str(), &text.raw, text.sensitive));
    assert_eq!(
        std::fs::read(d.path().join("clipboard.data")).unwrap(),
        text.raw.as_slice()
    );
    let wifi = hit("WIFI:T:WPA;S:Cafe;P:test-only;;", true);
    assert!(wifi.link_for("qr-main").is_none());
    assert!(copy_with(clip.as_os_str(), &wifi.raw, wifi.sensitive));
    assert!(std::fs::read_to_string(d.path().join("clipboard.argv"))
        .unwrap()
        .starts_with("--sensitive\n"));
    assert!(!open_web_with(
        OsStr::new("hikari-no-such-opener"),
        h.link_for("qr-main").unwrap()
    ));
}
