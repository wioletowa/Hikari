use super::*;
use crate::cardfan::Corner;
use crate::ui::Ui;

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("hikari-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn result_never_replaces_a_file() {
    let d = temp("shelf");
    let src = d.join("клип.mov");
    assert_eq!(free_name(&d, &src, "mp4"), d.join("клип.mp4"));
    std::fs::write(d.join("клип.mp4"), "x").unwrap();
    assert_eq!(free_name(&d, &src, "mp4"), d.join("клип (1).mp4"));
    std::fs::remove_dir_all(&d).unwrap();
}

/// то, на чём спотыкались: «%d» в имени, прозрачность в jpg, звук 5.1 в webm
#[test]
fn awkward_files_convert() {
    if !crate::proc::which("magick") || !crate::proc::which("ffmpeg") {
        return;
    }
    let d = temp("conv-%d");
    let go = |src: &Path, to: &str, q: &str| convert(src, to, quality(q), 20, &Stop::default(), |_| ());
    let png = d.join("а%03d [1].png");
    image::RgbaImage::new(8, 8).save(&png).unwrap();
    let jpg = go(&png, "jpg", "mid").unwrap();
    assert_eq!(jpg, d.join("а%03d [1].jpg"));
    assert!(image::open(&jpg).unwrap().to_rgb8().get_pixel(4, 4).0.iter().all(|&c| c > 250), "чёрный фон");
    assert_eq!(magick_thumb(&png).len(), (TW * TH) as usize);
    let mkv = d.join("кино.mkv");
    let mut c = Command::new("ffmpeg");
    c.args(["-v", "error", "-f", "lavfi", "-i", "testsrc=d=0.3:s=65x49", "-f", "lavfi", "-i", "sine=d=0.3"]);
    c.args(["-af", "aformat=channel_layouts=5.1(side)", "-c:a", "ac3", "-c:v", "ffv1"]).arg(&mkv);
    assert!(c.status().unwrap().success());
    assert_eq!(thumb(&mkv).len(), (TW * TH) as usize);
    // живая картинка остаётся живой
    let gif = d.join("кот%d [2].gif");
    let mut c = Command::new("ffmpeg");
    c.args(["-v", "error", "-f", "lavfi", "-i", "testsrc=d=0.5:s=33x21:r=10"]).arg(&gif);
    assert!(c.status().unwrap().success());
    let frames = |p: &Path| {
        let input = std::fs::File::open(p).unwrap();
        let o = Command::new("magick").args(["identify", &format!("{}:-", ext(p))]).stdin(input).output().unwrap();
        o.stdout.iter().filter(|&&b| b == b'\n').count()
    };
    let webp = go(&gif, "webp", "mid").unwrap();
    let back = go(&webp, "gif", "mid").unwrap();
    assert_eq!((frames(&gif), frames(&webp), frames(&back)), (5, 5, 5));
    for to in ["mp4", "webm"] {
        let v = go(&gif, to, "mid").unwrap();
        assert!(seconds(&v).unwrap() > 0.4, "{to}");
    }
    for to in ["webm", "opus", "mp4"] {
        let src = if to == "opus" { d.join("кино.webm") } else { mkv.clone() };
        go(&src, to, "low").unwrap_or_else(|e| panic!("{to}: {e}"));
    }
    let left: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with(".hikari")).collect();
    assert!(left.is_empty(), "остались недоделанные файлы");
    std::fs::remove_dir_all(&d).unwrap();
}

/// «отмена» убивает программу и убирает недописанное
#[test]
fn cancel_kills_the_program_and_leaves_nothing() {
    if !crate::proc::which("ffmpeg") {
        return;
    }
    let d = temp("cancel");
    let src = d.join("долгое.mkv");
    let mut c = Command::new("ffmpeg");
    c.args(["-v", "error", "-f", "lavfi", "-i", "testsrc=d=60:s=640x480", "-c:v", "mpeg4"]).arg(&src);
    assert!(c.status().unwrap().success());
    let stop = Arc::new(Stop::default());
    let other = stop.clone();
    let at = Instant::now();
    let killer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        other.kill();
    });
    let r = convert(&src, "webm", quality("high"), 20, &stop, |_| ());
    killer.join().unwrap();
    assert!(r.is_err() && at.elapsed() < Duration::from_secs(20), "{r:?}");
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "остался только исходник");
    // отменённое заранее не запускается вовсе
    assert!(convert(&src, "mp4", quality("low"), 20, &stop, |_| ()).is_err());
    std::fs::remove_dir_all(&d).unwrap();
}

/// шелл закрыли посреди конвертации: следующий убирает кусок, но только свой
#[test]
fn a_long_clip_gets_fewer_bits_and_never_a_mess() {
    let (short, long) = (plan(19e6, 20.0).unwrap(), plan(19e6, 600.0).unwrap());
    assert!(short.0 > long.0 && short.2 > long.2, "{short:?} {long:?}");
    for secs in [1.0, 60.0, 600.0, 1200.0] {
        let (v, a, ..) = plan(19e6, secs).unwrap();
        assert!((v + a) as f32 * 1000.0 / 8.0 * secs <= 19e6 * 1.001, "{secs}");
    }
    assert!(plan(9.5e6, 7200.0).is_none());
}

#[test]
fn a_clip_is_squeezed_under_the_limit() {
    if !crate::proc::which("ffmpeg") {
        return;
    }
    let d = temp("сжать");
    std::fs::create_dir_all(&d).unwrap();
    let src = d.join("шум.mp4");
    // шум почти не сжимается: честная проверка предела
    let ok = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", "nullsrc=s=426x240:d=4,geq=random(1)*255:128:128", "-c:v", "libx264", "-preset", "ultrafast", "-crf", "10"])
        .arg(&src).status().unwrap();
    assert!(ok.success() && src.metadata().unwrap().len() > 2_000_000);
    let out = convert(&src, SMALL, quality("mid"), 1, &Stop::default(), |_| ()).unwrap();
    assert_eq!(out, d.join("шум 1MB.mp4"));
    let n = out.metadata().unwrap().len();
    assert!(n > 100_000 && n <= 1_000_000, "{n}");
    // влезающее не трогаем; ни журналов, ни недоделанного
    assert!(convert(&out, SMALL, quality("mid"), 1, &Stop::default(), |_| ()).is_err());
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn next_start_sweeps_the_unfinished_file() {
    let d = temp("sweep");
    let note = d.join("note");
    for (name, gone) in [(format!(".hikari-{}-0.webm", std::process::id()), true), ("отпуск.mov".into(), false)] {
        let p = d.join(name);
        std::fs::write(&p, "x").unwrap();
        std::fs::write(&note, p.as_os_str().as_encoded_bytes()).unwrap();
        sweep_note(&note);
        assert_eq!((p.exists(), note.exists()), (!gone, false));
    }
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn browser_pictures_go_where_asked() {
    let mut set = crate::config::Settings::default();
    for (typed, dir) in [("/media/фото", Some("/media/фото".into())), (" ~/web ", Some(crate::config::home().join("web"))), ("web", None), ("", None)] {
        set.shelf_dir = typed.into();
        let p = hikari_px::paths::expand(&set.shelf_dir);
        // пустой и непонятный путь — «Загрузки»; саму папку тут не создаём
        assert_eq!(p.is_absolute().then(|| web_dir(&set)), dir, "{typed}");
    }
    assert!(downloads_path().is_absolute());
}

#[test]
fn only_wanted_formats_and_never_its_own() {
    let every: Vec<String> = FORMATS.iter().flat_map(|c| c.2.iter().map(|f| f.0.to_string())).collect();
    let usual: Vec<String> = USUAL.iter().map(|x| x.to_string()).collect();
    assert!(usual.iter().all(|u| every.contains(u)));
    for f in ["a.JPEG", "a.mp4", "a.gif", "a.webp", "a.png", "a.mp3", "a.mov", "a.avi", "a.tif"] {
        let l = formats(Path::new(f), &every);
        // дуга маленьких карт вмещает восемь
        assert!(!l.is_empty() && l.len() <= 8, "{f}: {l:?}");
        assert!(!l.contains(&ext(Path::new(f)).as_str()), "{f}");
    }
    assert!(!formats(Path::new("a.JPEG"), &every).contains(&"jpg"));
    assert_eq!(formats(Path::new("a.mov"), &usual), ["small", "mp4", "webm", "gif", "mp3"]);
    assert_eq!(formats(Path::new("a.jpg"), &usual), ["png", "webp"]);
    assert_eq!(formats(Path::new("a.gif"), &usual), ["mp4", "webm", "jpg", "png", "webp"]);
    assert!(formats(Path::new("a.pdf"), &every).is_empty() && formats(Path::new("a.mov"), &[]).is_empty());
}

#[test]
fn format_cards_fit_and_read_from_left_to_right() {
    for id in ["br", "bl", "tr", "tl", "l", "r"] {
        let c = Corner::of(id);
        for n in 1..=8 {
            let at: Vec<_> = (0..n).map(|i| crate::fan_pop::slot(c, i, n)).collect();
            assert!(at.windows(2).all(|w| if c.mid { w[0].cy < w[1].cy } else { w[0].cx < w[1].cx }), "{id} {n}");
            let (w, h) = c.size();
            for t in &at {
                let b = t.bounds(6.0);
                assert_eq!(b.inter(&R::new(0, 0, w, h)), b, "{id} {n}");
            }
        }
    }
}

#[test]
fn around_covers_everything_but_the_holes() {
    let holes = [R::new(10, 10, 30, 30), R::new(30, 30, 40, 20)];
    let parts = around(100, 100, &holes);
    for y in 0..100 {
        for x in 0..100 {
            let (fx, fy) = (x as f64 + 0.5, y as f64 + 0.5);
            let inside = holes.iter().any(|h| h.contains(fx, fy));
            assert_eq!(parts.iter().filter(|p| p.contains(fx, fy)).count(), usize::from(!inside), "{x} {y}");
        }
    }
}

// ── веер ────────────────────────────────────────────────────────────────────

const PHASES: [Phase; 5] = [Phase::Rest, Phase::Incoming, Phase::Fan, Phase::Big, Phase::Done(1)];

#[test]
fn cards_stay_inside_the_surface_at_every_corner() {
    for id in ["br", "bl", "tr", "tl", "l", "r"] {
        let c = Corner::of(id);
        for n in [0usize, 1, 5, 30] {
            let (lo, hi) = crate::cardfan::limits(n);
            assert!(lo <= hi);
            for off in [lo, (lo + hi) / 2.0, hi] {
                for phase in PHASES {
                    for i in 0..n {
                        let p = crate::cardfan::place(c, phase, i, off, off.round() as usize, Some(i));
                        if !p.show {
                            continue;
                        }
                        let b = crate::cardfan::tilt(c, p.th, p.r, p.scale).bounds(0.0);
                        // у самого угла карта заходит за край экрана — это и есть «торчит»; внутрь
                        // экрана поверхности должно хватать
                        let over = |low: bool, a: i32, len: i32, max: i32| if low { max - (a + len) >= -90 && a >= 0 } else { a >= -90 && a + len <= max };
                        assert!(over(c.right, b.x, b.w, c.size().0) && (if c.mid { b.y >= 0 && b.bottom() <= c.size().1 } else { over(c.bottom, b.y, b.h, c.size().1) }), "{id} {n} {off} {phase:?} {i}: {b:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn pointer_finds_the_card_it_sees() {
    let c = Corner::of("br");
    let at = |th: f32, r: f32| {
        let p = c.pos(th, r);
        (p.0 as f64, p.1 as f64)
    };
    let mid = at(45.0, 156.0);
    assert_eq!(crate::cardfan::hit(c, Phase::Fan, 7, 3.0, 3, None, mid), Some(3));
    // выехавшая из-под курсора не пропадает
    assert_eq!(crate::cardfan::hit(c, Phase::Fan, 7, 3.0, 3, Some(3), at(45.0, 215.0)), Some(3));
    assert_eq!(crate::cardfan::hit(c, Phase::Fan, 7, 3.0, 3, None, (20.0, 20.0)), None);
    assert_eq!(crate::cardfan::hit(c, Phase::Fan, 0, 0.0, 0, None, mid), None);
}

#[test]
fn a_card_leaves_the_fan_outwards_and_straightens() {
    for id in ["br", "tl", "l", "r"] {
        let c = Corner::of(id);
        for th in [7.0f32, 45.0, 83.0] {
            let card = crate::cardfan::tilt(c, th, 176.0, 1.08);
            let (cx, cy) = c.at();
            let far = |t: &crate::gfx::Tilt| (t.cx - cx).hypot(t.cy - cy);
            let out = crate::cardfan::leaving(&card, c, 1.0, 0.0);
            // у края карта наклонена слабее дуги и уходит чуть в сторону
            let slack = if c.mid { 12.0 } else { 0.5 };
            assert!((far(&out) - far(&card) - crate::cardfan::AWAY).abs() < slack, "{id} {th}");
            assert!(out.ang == 0.0 && (out.w - crate::cardfan::CW).abs() < 0.01);
            let still = crate::cardfan::leaving(&card, c, 0.0, 0.0);
            assert!((still.cx - card.cx).abs() < 0.01 && still.ang == card.ang);
        }
    }
}

/// отпущенный лист летит ровно оттуда, где был, и приходит ровно в свою карту
#[test]
fn a_dropped_sheet_flies_home_from_where_it_was() {
    for id in ["br", "tl", "l", "r"] {
        let card = crate::cardfan::tilt(Corner::of(id), 60.0, 156.0, 0.9);
        let a = crate::cardfan::homing(&card, (20.0, 33.0), 1.0);
        assert!((a.cx - 20.0).abs() < 0.01 && (a.cy - 33.0).abs() < 0.01 && a.ang == 0.0 && (a.w - crate::cardfan::CW).abs() < 0.01);
        let b = crate::cardfan::homing(&card, (20.0, 33.0), 0.0);
        assert!((b.cx - card.cx).abs() < 0.01 && (b.cy - card.cy).abs() < 0.01 && b.ang == card.ang && (b.w - card.w).abs() < 0.01);
    }
}

#[test]
fn the_bin_comes_with_the_second_card_and_waits_for_a_second_press() {
    for id in ["br", "bl", "tr", "tl", "l", "r"] {
        let c = Corner::of(id);
        let mut s = Shelf { open: true, ..Default::default() };
        let at = |s: &Shelf| {
            let p = c.pos(45.0 + (s.items.len() as f32 - 1.0 - s.off) * STEP_TEST + crate::cardfan::bin_gap(c), 156.0);
            (p.0 as f64, p.1 as f64)
        };
        s.items = samples()[..1].to_vec();
        assert!(!crate::cardfan::bin_at(c, &s, at(&s)), "{id}: одна карта");
        s.items = samples()[..2].to_vec();
        s.off = 1.0;
        assert!(crate::cardfan::bin_at(c, &s, at(&s)), "{id}");
        s.off = 0.0;
        assert!(!crate::cardfan::bin_at(c, &s, at(&s)), "{id}: до последней не долистали");
        s.off = 1.0;
        assert!(!s.armed());
        s.arm = Some(Instant::now());
        assert!(s.armed());
        s.arm = Some(Instant::now() - Duration::from_secs(3));
        assert!(!s.armed(), "взведённая гаснет сама");
        // открыта всплывашка — корзины нет
        s.mode = Mode::Pick;
        assert!(!crate::cardfan::bin_at(c, &s, at(&s)), "{id}");
    }
}

#[test]
fn lower_arc_is_files_and_upper_is_clips() {
    let mut s = Shelf::default();
    s.other = vec![PathBuf::from("/нет/а.mp4")];
    for id in ["br", "bl", "tr", "tl", "l", "r"] {
        let c = Corner::of(id);
        let at = |th: f32| { let p = c.pos(th, 82.0); (p.0 as f64, p.1 as f64) };
        let (a, b) = if c.mid { (at(36.0), at(54.0)) } else { (at(20.0), at(70.0)) };
        let (low, high) = if a.1 > b.1 { (a, b) } else { (b, a) };
        assert_eq!(crate::cardfan::page_at(c, &s, low), Some(false), "{id}");
        assert_eq!(crate::cardfan::page_at(c, &s, high), Some(true), "{id}");
    }
    s.other.clear();
    assert_eq!(crate::cardfan::page_at(Corner::of("br"), &s, (400.0, 380.0)), None);
}

// ── снимки ──────────────────────────────────────────────────────────────────

fn samples() -> Vec<PathBuf> {
    ["закат.jpg", "экран.png", "клип.mov", "план.pdf", "трек.mp3", "фото.webp", "карта.png", "обложка.jpg"].iter().map(|n| PathBuf::from(format!("/нет/{n}"))).collect()
}

/// раскраска вместо превью
fn gradient(i: usize) -> Rc<Img> {
    const G: [(u32, u32); 6] = [(0xf6b47a, 0x4a2a6a), (0x8fd3f4, 0x173a63), (0xc9e4a5, 0x17463d), (0xe7e1d6, 0x4d463f), (0xc7a6ff, 0x23195c), (0xffd27a, 0x5a1f45)];
    let (a, b) = G[i % G.len()];
    let (w, h) = (TW as i32, TH as i32);
    let px = (0..w * h).map(|k| {
        let t = ((k % w) + k / w) as f32 / (w + h) as f32;
        crate::gfx::C(0xff00_0000 | a).lerp(crate::gfx::C(0xff00_0000 | b), t).premul()
    });
    Rc::new(Img { w, h, px: px.collect() })
}

fn state(corner: &str, light: bool, n: usize) -> State {
    let mut set = crate::config::Settings::default();
    (set.lang, set.shelf_corner, set.light) = ("ru".into(), corner.into(), light);
    let mut st = State::new(set, crate::wm::Wm::default());
    st.t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, light);
    let s = &mut st.shelf;
    s.items = samples().into_iter().take(n).collect();
    s.thumbs = s.items.iter().enumerate().map(|(i, p)| (p.clone(), (kind(p) != Kind::Audio).then(|| gradient(i)))).collect();
    (s.out, s.open) = ("test".into(), true);
    s.cur = n.saturating_sub(1).min(3);
    s.off = s.cur as f32;
    st
}

struct Stand {
    f: crate::font::Fonts,
    ic: crate::icons::Icons,
}

impl Stand {
    fn new() -> Stand {
        Stand { f: crate::font::Fonts::with("Inter"), ic: crate::icons::Icons::new("hicolor") }
    }
    fn draw(&mut self, st: &State, px: &mut [u32]) -> Vec<R> {
        px.fill(0);
        let (w, h) = Corner::of(&st.set.shelf_corner).size();
        let mut ui = Ui {
            cv: crate::gfx::Canvas::new(px, w, h), f: &mut self.f, ic: &mut self.ic, t: st.t, zones: vec![],
            ptr: st.shelf.ptr.as_ref().map(|p| (p.1, p.2)), down: false, anim: false, blink: false, tr: crate::i18n::tr,
        };
        crate::cardfan::draw(&mut ui, st, "test")
    }
    /// снимок на «обоях»: сперва всё на местах, потом кадр в заданный миг
    fn shot(&mut self, st: &mut State, name: &str, moment: impl FnOnce(&mut State)) {
        let (w, h) = Corner::of(&st.set.shelf_corner).size();
        let mut px = vec![0u32; (w * h) as usize];
        st.flow_platform.disable_animations = true;
        self.draw(st, &mut px);
        st.flow_platform.disable_animations = false;
        moment(st);
        let input = self.draw(st, &mut px);
        for r in &input {
            assert!(r.x >= 0 && r.y >= 0 && r.right() <= w && r.bottom() <= h && !r.empty(), "{name}: {r:?}");
        }
        let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") else { return };
        image::RgbaImage::from_fn(w as u32, h as u32, |x, y| {
            let p = px[(y * w as u32 + x) as usize];
            let k = 255 - (p >> 24);
            let t = (x + y) as f32 / (w + h) as f32;
            let back = [(0x6d as f32, 0x1a as f32), (0x58 as f32, 0x1d as f32), (0x70 as f32, 0x25 as f32)];
            let mix = |s: u32, i: usize| ((p >> s & 255) + (back[i].0 + (back[i].1 - back[i].0) * t) as u32 * k / 255).min(255) as u8;
            image::Rgba([mix(16, 0), mix(8, 1), mix(0, 2), 255])
        })
        .save(format!("{dir}/fan-{name}.png"))
        .unwrap();
    }
}

#[test]
fn fan_looks() {
    let mut stand = Stand::new();
    let ago = |secs: f32| Instant::now() - Duration::from_secs_f32(secs);
    for light in [false, true] {
        let mode = if light { "light" } else { "dark" };
        let mut shot = |st: &mut State, name: &str, moment: &dyn Fn(&mut State)| stand.shot(st, &format!("{name}-{mode}"), |s| moment(s));
        let none = |_: &mut State| {};
        let mut st = state("br", light, 8);
        st.shelf.open = false;
        shot(&mut st, "rest", &none);
        let mut st = state("br", light, 8);
        shot(&mut st, "open", &none);
        let at = Corner::of("br").pos(45.0 + STEP_TEST, 156.0);
        st.shelf.ptr = Some(("test".into(), at.0 as f64, at.1 as f64));
        shot(&mut st, "hover", &none);
        let mut st = state("br", light, 0);
        shot(&mut st, "empty", &none);
        let mut st = state("br", light, 8);
        st.shelf.over = true;
        shot(&mut st, "incoming", &none);
        // всплывашка: 4 и 7 форматов, раздача в середине и конец
        for (cur, name) in [(2usize, "pick7"), (4, "pick5")] {
            let mut st = state("br", light, 8);
            (st.shelf.cur, st.shelf.mode) = (cur, Mode::Pick);
            shot(&mut st, name, &none);
            shot(&mut st, &format!("{name}-deal"), &|s| s.shelf.since = Some(ago(0.11)));
        }
        let mut st = state("br", light, 8);
        st.shelf.items[3] = PathBuf::from("/нет/план.tiff");
        st.shelf.thumbs.insert(st.shelf.items[3].clone(), Some(gradient(3)));
        st.shelf.items[3] = PathBuf::from("/нет/кадр.gif");
        st.shelf.thumbs.insert(st.shelf.items[3].clone(), Some(gradient(3)));
        st.shelf.mode = Mode::Pick;
        shot(&mut st, "pick6", &none);
        let src = samples()[3].clone();
        let mut st = state("br", light, 8);
        st.shelf.items[3] = samples()[2].clone();
        st.shelf.mode = Mode::Work { id: 1, src: src.clone(), to: "mp4", k: 0.62 };
        st.shelf.since = Some(ago(9.0));
        shot(&mut st, "work", &none);
        st.shelf.chosen = Some(0);
        shot(&mut st, "work-fly", &|s| s.shelf.since = Some(ago(0.09)));
        let mut st = state("br", light, 8);
        let out = PathBuf::from("/нет/план.png");
        st.shelf.items.insert(4, out.clone());
        st.shelf.thumbs.insert(out.clone(), Some(gradient(5)));
        st.shelf.mode = Mode::Done { src: src.clone(), out };
        shot(&mut st, "done", &none);
        let mut st = state("br", light, 8);
        st.shelf.mode = Mode::Err { src: src.clone(), text: "поставьте пакет ffmpeg".into() };
        shot(&mut st, "error", &none);
        for (k, name) in [(0.3, "pull-03"), (0.7, "pull-07"), (1.0, "pull-10")] {
            let mut st = state("br", light, 8);
            st.shelf.pull = Some(Pull { path: st.shelf.items[3].clone(), k, lat: 0.0 });
            shot(&mut st, name, &none);
        }
        let mut st = state("br", light, 8);
        st.shelf.carried = Some(st.shelf.items[3].clone());
        shot(&mut st, "pocket", &none);
        for (secs, name) in [(0.0, "home-0"), (0.12, "home-1"), (0.22, "home-2")] {
            let mut st = state("l", light, 8);
            let path = st.shelf.items[3].clone();
            shot(&mut st, name, &|s| s.shelf.slide = Some(Slide { path: path.clone(), from: 1.0, secs: 0.36, at: ago(secs), start: Some((300.0, 120.0)), fade: false }));
        }
        let mut st = state("br", light, 4);
        shot(&mut st, "bin-quiet", &none);
        st.shelf.arm = Some(Instant::now());
        shot(&mut st, "bin", &none);
        let mut st = state("br", light, 8);
        st.shelf.other = vec![PathBuf::from("/нет/запись.mp4")];
        shot(&mut st, "pages", &none);
        for corner in ["l", "r"] {
            let mut st = state(corner, light, 8);
            let at = Corner::of(corner).pos(45.0 + STEP_TEST, 156.0);
            st.shelf.ptr = Some(("test".into(), at.0 as f64, at.1 as f64));
            shot(&mut st, &format!("edge-{corner}-hover"), &none);
            st.shelf.ptr = None;
            st.shelf.over = true;
            shot(&mut st, &format!("edge-{corner}-incoming"), &none);
            st.shelf.over = false;
            st.shelf.other = vec![PathBuf::from("/нет/запись.mp4")];
            st.shelf.items.truncate(4);
            st.shelf.arm = Some(Instant::now());
            shot(&mut st, &format!("edge-{corner}-bin"), &none);
            let mut st = state(corner, light, 8);
            st.shelf.items[3] = samples()[2].clone();
            st.shelf.mode = Mode::Work { id: 1, src: samples()[3].clone(), to: "mp4", k: 0.62 };
            st.shelf.since = Some(ago(9.0));
            shot(&mut st, &format!("edge-{corner}-work"), &none);
            let mut st = state(corner, light, 8);
            (st.shelf.cur, st.shelf.mode) = (2, Mode::Pick);
            shot(&mut st, &format!("edge-{corner}-pick7"), &none);
            shot(&mut st, &format!("edge-{corner}-deal"), &|s| s.shelf.since = Some(ago(0.11)));
            let mut st = state(corner, light, 0);
            shot(&mut st, &format!("edge-{corner}-empty"), &none);
        }
        for corner in ["bl", "tr", "tl", "l", "r"] {
            let mut st = state(corner, light, 8);
            shot(&mut st, &format!("corner-{corner}"), &none);
            st.shelf.mode = Mode::Pick;
            shot(&mut st, &format!("corner-{corner}-pick"), &none);
            st.shelf.mode = Mode::Fan;
            st.shelf.pull = Some(Pull { path: st.shelf.items[3].clone(), k: 0.7, lat: 0.0 });
            shot(&mut st, &format!("corner-{corner}-pull"), &none);
            st.shelf.pull = None;
            st.shelf.open = false;
            shot(&mut st, &format!("corner-{corner}-rest"), &none);
        }
    }
    // значок под курсором — тот же лист
    let st = state("br", false, 8);
    let (w, h) = (crate::cardfan::CW as i32 + 48, crate::cardfan::CH as i32 + 48);
    let mut px = vec![0u32; (w * h) as usize];
    let mut ui = Ui {
        cv: crate::gfx::Canvas::new(&mut px, w, h), f: &mut stand.f, ic: &mut stand.ic, t: st.t, zones: vec![],
        ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
    };
    let face = st.shelf.face(&mut ui, &st.shelf.items[0], true, Corner::of("br"));
    crate::cardfan::icon(&mut ui, &face);
    assert!(px.iter().any(|p| p >> 24 == 255) && px[0] == 0);
}

const STEP_TEST: f32 = crate::cardfan::STEP;

/// сколько стоит кадр веера: cargo test --features full fan_frame_cost -- --ignored --nocapture
#[test]
#[ignore]
fn fan_frame_cost() {
    let mut stand = Stand::new();
    for (corner, name) in ["br", "l"].into_iter().flat_map(|c| ["веер", "всплывашка", "вытаскивание"].map(|n| (c, n))) {
        let mut st = state(corner, false, 8);
        let (w, h) = Corner::of(corner).size();
        let mut px = vec![0u32; (w * h) as usize];
        match name {
            "всплывашка" => (st.shelf.cur, st.shelf.mode) = (2, Mode::Pick),
            "вытаскивание" => st.shelf.pull = Some(Pull { path: st.shelf.items[3].clone(), k: 0.7, lat: 4.0 }),
            _ => {}
        }
        // всё на местах: пружины не должны мерить пустой кадр
        st.flow_platform.disable_animations = true;
        stand.draw(&st, &mut px);
        assert!(px.iter().filter(|p| **p >> 24 == 255).count() > 5000, "{name}: пусто");
        let at = Instant::now();
        for _ in 0..100 {
            stand.draw(&st, &mut px);
        }
        println!("{corner} {name}: {:.2} мс на кадр", at.elapsed().as_secs_f32() * 10.0);
    }
}

/// угол экрана за баром: считается от самого края, а не от бара
#[test]
fn the_real_corner_calls_even_behind_the_bar() {
    let at = |id: &str, x: f64, y: f64| crate::cardfan::Corner::of(id).calls((1920, 1080), x, y);
    assert!(at("tl", 0.0, 0.0) && at("tl", 13.0, 13.0));
    assert!(!at("tl", 2.0, 40.0) && !at("tl", 40.0, 2.0), "под баром и посреди бара не зовёт");
    assert!(at("br", 1919.0, 1079.0) && !at("br", 0.0, 1079.0) && !at("br", 1919.0, 1000.0));
    assert!(at("l", 0.0, 540.0) && at("l", 5.0, 470.0) && at("r", 1919.0, 600.0), "середина края");
    assert!(!at("l", 0.0, 0.0) && !at("l", 9.0, 540.0) && !at("r", 0.0, 540.0) && !at("r", 1919.0, 1079.0));
    assert!(at("tr", 1919.0, 0.0) && at("bl", 0.0, 1079.0));
}
