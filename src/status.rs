// Модуль бара «панель»: как в GNOME, одна кнопка со значками состояния (сеть, звук, батарея и что
// выберут) — и только она открывает шторку панели управления. Что показывать — вкладка «бар».

use crate::app::State;
use crate::ctlpanel::blob;
use crate::font::PX;
use crate::gfx::{C, R};
use crate::ui::{Act, Cur, Ui};

/// ключ модуля в списках бара
pub const ID: &str = "shade";

/// что умеет показывать, в этом же порядке: ключ (shadeShow) и название
pub const ITEMS: &[(&str, &str)] = &[
    ("notif", "уведомления"),
    ("dnd", "не беспокоить"),
    ("caffeine", "кофеин"),
    ("night", "ночной свет"),
    ("kb", "раскладка"),
    ("mic", "микрофон"),
    ("bt", "Bluetooth"),
    ("net", "сеть"),
    ("ssid", "имя сети"),
    ("vol", "звук"),
    ("bat", "батарея"),
];

/// значок громкости: чем громче, тем больше ярких волн
pub fn sound_icon(v: f64, muted: bool) -> &'static str {
    match (v * 100.0).round() as i32 {
        _ if muted => "mute",
        ..=0 => "speaker0",
        1..=50 => "speaker1",
        _ => "speaker",
    }
}

/// значок Wi-Fi: дуги по силе сигнала; сети нет или уровень неизвестен — целиком
pub fn wifi_icon(st: &State) -> &'static str {
    let bars = st.sys.wifi_bars.or_else(|| {
        let n = st.net.nets.iter().find(|n| n.active)?;
        Some(crate::sys::bars(n.signal, None))
    });
    match bars.filter(|_| st.sys.online) {
        Some(0) => "wifi0",
        Some(1) => "wifi1",
        _ => "wifi",
    }
}

/// Значок сети: Wi-Fi, модем или кабель. По маршруту по умолчанию (sys.rs), а не по списку nmcli: тот
/// есть, только пока открыта всплывашка
pub fn net_icon(st: &State) -> &'static str {
    if st.sys.wifi {
        wifi_icon(st)
    } else if st.sys.mobile {
        "cell"
    } else {
        "lan"
    }
}

const ICON: i32 = 16;
const GAP: i32 = 9;
const PAD: i32 = 9;
/// подложка свисает за края модуля: в ширину не входит, иначе она складывалась бы с зазором бара
const OVER: i32 = 8;

struct Bit {
    icon: &'static str,
    label: String,
    ink: C,
    /// все подписи, что бывают на этом месте: оно держится по самой широкой
    room: Vec<String>,
    /// батарея рисуется своим значком с уровнем
    fill: Option<crate::sys::Bat>,
}

/// что показать сейчас: режимы — только включённые (или все, если так выбрано)
fn bits(t: crate::theme::Theme, st: &State) -> Vec<Bit> {
    let s = &st.set;
    let idle = !s.shade_active;
    let bit = |icon, label: String, on: bool| Bit { icon, label, ink: if on { t.text_hi } else { t.text_faint }, room: vec![], fill: None };
    let one = |key: &str| -> Option<Bit> {
        Some(match key {
            "notif" => {
                let n = st.notifs.history.len();
                if n == 0 && !idle {
                    return None;
                }
                bit("bell", if n > 0 { n.to_string() } else { String::new() }, n > 0)
            }
            "dnd" if s.dnd || idle => {
                let left = crate::caffeine::dnd_left(s.dnd, s.dnd_until).map(crate::caffeine::left_text);
                bit("bellx", left.unwrap_or_default(), s.dnd)
            }
            "caffeine" if st.caffeine.on || idle => bit("coffee", st.caffeine.left_note().unwrap_or_default(), st.caffeine.on),
            "night" if st.night.on || idle => bit("moon", String::new(), st.night.on),
            "kb" => {
                let k = st.wm.kb_short();
                if k.is_empty() {
                    return None;
                }
                Bit { room: st.wm.kb_codes().collect(), ..bit("", k, true) }
            }
            // микрофон интересен заглушённым
            "mic" if st.audio.mic_muted || idle => {
                bit(if st.audio.mic_muted { "micx" } else { "mic" }, String::new(), !st.audio.mic_muted)
            }
            "bt" if st.bt.present && (st.bt.powered || idle) => {
                let on = st.bt.devices.iter().any(|d| d.connected);
                bit("bt", String::new(), on)
            }
            "net" => bit(if st.sys.online { net_icon(st) } else { wifi_icon(st) }, String::new(), st.sys.online),
            "ssid" => {
                let name = st.net.current_wifi(&st.sys.iface)?.name.clone();
                // имена сетей прячет та же настройка, что и в панели
                if st.auto_quiet() {
                    return None;
                }
                bit("", name, true)
            }
            "vol" => {
                let a = &st.audio;
                let pct = format!("{:.0}%", a.volume * 100.0);
                bit(sound_icon(a.volume, a.muted), if s.shade_vol_pct { pct } else { String::new() }, !a.muted)
            }
            "bat" => {
                let b = st.sys.bat?;
                let low = b.pct <= 15 && !b.charging && !b.plugged;
                Bit {
                    icon: "",
                    label: if s.shade_bat_pct { format!("{}%", b.pct) } else { String::new() },
                    ink: if low { t.alert } else { t.text_hi },
                    room: vec![],
                    fill: Some(b),
                }
            }
            _ => return None,
        })
    };
    let mut v: Vec<Bit> = ITEMS.iter().filter(|x| s.shade_show.iter().any(|k| k == x.0)).filter_map(|x| one(x.0)).collect();
    // показывать нечего — кнопка всё равно нужна
    if v.is_empty() {
        v.push(bit("faders", String::new(), true));
    }
    v
}

pub const BAT: i32 = 24;

fn width(ui: &mut Ui, b: &Bit) -> i32 {
    let mut w = if b.icon.is_empty() { 0 } else { ICON };
    if b.fill.is_some() {
        w += BAT + if w > 0 { 2 } else { 0 };
    }
    if !b.label.is_empty() {
        let text = b.room.iter().chain([&b.label]).map(|s| ui.f.width(PX, s)).max().unwrap_or(0);
        w += text.min(120) + if w > 0 { 5 } else { 0 };
    }
    w
}

/// значок батареи с уровнем; от сети — с молнией, прорезанной цветом фона back
pub fn battery(ui: &mut Ui, x: i32, cy: i32, b: &crate::sys::Bat, ink: C, back: C) {
    let r = R::new(x, cy - 6, BAT - 3, 13);
    blob(ui, r, 4, ink.fade(0.4));
    blob(ui, R::new(r.right() + 1, cy - 2, 2, 5), 1, ink.fade(0.4));
    let w = (r.w * i32::from(b.pct) / 100).clamp(3, r.w);
    ui.cv.push_clip(R::new(r.x, r.y, w, r.h));
    blob(ui, r, 4, ink);
    ui.cv.pop_clip();
    if b.charging || b.plugged {
        ui.cv.icon_px("bolt", r.x + (r.w - 13) / 2, r.y, 13, back.alpha(1.0));
    }
}

/// подложка: светлеет под мышью и пока шторка открыта
fn plate(ui: &mut Ui, st: &State, r: R) {
    if ui.hover(r) || st.popup_is("control") {
        let c = ui.t.surface_hi.alpha(1.0);
        blob(ui, r, r.w.min(r.h) / 2, c);
    }
}

/// лежачий бар высотой h; возвращает ширину
pub fn module(ui: &mut Ui, st: &State, x: i32, h: i32, measure: bool) -> i32 {
    let all = bits(ui.t, st);
    let inner: i32 = all.iter().map(|b| width(ui, b) + GAP).sum::<i32>() - GAP;
    let w = inner;
    if measure {
        return w;
    }
    let r = R::new(x - OVER, 3, w + 2 * OVER, h - 7);
    plate(ui, st, r);
    let cy = r.cy();
    let mut x = x;
    let mut bell = None;
    for b in all {
        let w = width(ui, &b);
        if b.icon == "bell" {
            bell = Some(R::new(x - GAP / 2, 0, w + GAP, h - 1));
        }
        let mut ix = x;
        if !b.icon.is_empty() {
            ui.cv.icon_px(b.icon, ix, cy - ICON / 2, ICON, b.ink);
            ix += ICON + if b.fill.is_some() { 2 } else { 5 };
        }
        if let Some(v) = b.fill {
            let back = ui.t.bg;
            battery(ui, ix, cy, &v, b.ink, back);
            ix += BAT + 5;
        }
        if !b.label.is_empty() {
            let at = R::new(ix, r.y, x + w - ix, r.h);
            if b.room.is_empty() {
                ui.cv.text_in(ui.f, PX, R::new(at.x, at.y, at.w + 2, at.h), &b.label, b.ink);
            } else {
                ui.cv.text_center(ui.f, PX, at, &b.label, b.ink);
            }
        }
        x += w + GAP;
    }
    ui.zone(R::new(r.x, 0, r.w, h - 1), Act::Popup("control"), Cur::Pointer);
    // счётчик уведомлений ведёт к ним самим
    if let Some(b) = bell {
        ui.zone(b, Act::Popup("cal"), Cur::Pointer);
    }
    w
}

/// боковой бар: те же значки столбиком, без подписей; возвращает высоту
pub fn vmodule(ui: &mut Ui, st: &State, x: i32, w: i32, y: i32, measure: bool) -> i32 {
    let all: Vec<Bit> = bits(ui.t, st).into_iter().filter(|b| !b.icon.is_empty() || b.fill.is_some()).collect();
    let step = ICON + 6;
    let h = all.len() as i32 * step - 6 + 2 * PAD;
    if measure {
        return h;
    }
    let r = R::new(x + 2, y, w - 4, h);
    plate(ui, st, r);
    let cx = x + w / 2;
    for (i, b) in all.into_iter().enumerate() {
        let iy = y + PAD + i as i32 * step;
        match b.fill {
            Some(v) => {
                let back = ui.t.bg;
                battery(ui, cx - BAT / 2 + 1, iy + ICON / 2, &v, b.ink, back)
            }
            None => ui.cv.icon_px(b.icon, cx - ICON / 2, iy, ICON, b.ink),
        }
    }
    ui.zone(r, Act::Popup("control"), Cur::Pointer);
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Settings, wm::Wm};

    #[test]
    fn button_shows_what_is_chosen_and_never_disappears() {
        let mut st = State::new(Settings::default(), Wm::default());
        let icons = |st: &State| bits(st.t, st).iter().map(|b| b.icon).collect::<Vec<_>>();
        // по умолчанию: сеть, звук, батарея — а её у этой машины нет
        st.sys.online = true;
        st.sys.wifi = true;
        st.sys.bat = None;
        (st.audio.volume, st.sys.wifi_bars) = (0.8, Some(2));
        assert_eq!(icons(&st), ["wifi", "speaker"]);
        // тише и дальше от точки доступа — дуг меньше
        (st.audio.volume, st.sys.wifi_bars) = (0.3, Some(1));
        assert_eq!(icons(&st), ["wifi1", "speaker1"]);
        (st.audio.volume, st.sys.wifi_bars) = (0.0, Some(0));
        assert_eq!(icons(&st), ["wifi0", "speaker0"]);
        st.set.shade_show = vec!["dnd".into(), "caffeine".into()];
        // режимы выключены — остаётся значок самой панели
        assert_eq!(icons(&st), ["faders"]);
        st.set.dnd = true;
        assert_eq!(icons(&st), ["bellx"]);
        st.set.shade_active = false;
        assert_eq!(icons(&st), ["bellx", "coffee"]);
        // чужие ключи из файла не мешают
        st.set.shade_show = vec!["nope".into()];
        assert_eq!(icons(&st), ["faders"]);
    }

    /// Снимок: громкость 0, 30, 80 % и без звука; сигнал слабый, средний, полный. Обе темы.
    #[test]
    fn levels() {
        let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") else { return };
        let (w, h, z) = (260, 40, 4u32);
        let (mut f, mut ic) = (crate::font::Fonts::new(), crate::icons::Icons::new("hicolor"));
        for light in [false, true] {
            let t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, light);
            let mut buf = vec![0; (w * h) as usize];
            let mut ui = Ui {
                cv: crate::gfx::Canvas::new(&mut buf, w, h), f: &mut f, ic: &mut ic, t, zones: vec![],
                ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
            };
            ui.cv.fill(R::new(0, 0, w, h), t.bg.alpha(1.0));
            let (loud, far) = ([(0.0, false), (0.3, false), (0.8, false), (0.8, true)], ["wifi0", "wifi1", "wifi"]);
            for (i, icon) in loud.iter().map(|l| sound_icon(l.0, l.1)).chain(far).enumerate() {
                ui.cv.icon_px(icon, 14 + i as i32 * 34, 12, ICON, t.text_hi);
            }
            let img = image::RgbaImage::from_fn(w as u32 * z, h as u32 * z, |x, y| {
                let p = buf[(y / z * w as u32 + x / z) as usize];
                image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, 255])
            });
            img.save(format!("{dir}/status-levels-{}.png", if light { "light" } else { "dark" })).unwrap();
        }
    }

    #[test]
    fn old_settings_get_the_button_once() {
        let read = |s: &str| Settings::parse_disk(serde_json::from_str(s).unwrap());
        let s = read(r#"{"barV":1,"barRight":["tray","clock"]}"#);
        assert_eq!(s.bar_right.last().map(String::as_str), Some(ID));
        // убрали её сами — сама не вернётся
        let s = read(r#"{"barV":1,"shadeShow":["net"],"barRight":["tray","clock"]}"#);
        assert!(!s.bar_right.iter().any(|m| m == ID));
        assert_eq!(s.shade_show, ["net"]);
    }
}
