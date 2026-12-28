// Плашка плеера в обзоре niri (и, по настройке, на пустом столе: окон нет или только плавающие): над баром (или под верхним) —
// обложка без пикселизации, название, кнопки, перемотка, переключатель плееров и громкость.
// Уходит быстрее, чем niri сводит столы обратно (DUR), чтобы не заслонять обзор.

use crate::app::{App, SKind, State};
use crate::font::{self, PX};
use crate::gfx::{BoxStyle, RoundBox, R};
use crate::ui::{Act, Cur, Tone, Ui};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};

/// сторона гладкой обложки, px (media::fetch_art)
pub const ART: u32 = 48;
/// проявление, мс; закрытие — 0.7 от него (render::reveal_at), короче анимации обзора
pub const DUR: f32 = 150.0;
const H: i32 = 72;
const RISE: i32 = 8;
const SHADE: i32 = 4;
pub const SIDES: &[(&str, &str)] = &[("bar", "у бара"), ("top", "сверху"), ("bottom", "снизу")];
pub const WIDTHS: &[(&str, &str)] = &[("s", "узкая"), ("m", "обычная"), ("l", "широкая")];

fn width(st: &State) -> i32 {
    match st.set.ovm_width.as_str() {
        "s" => 600,
        "l" => 880,
        _ => 720,
    }
}

/// плашка нужна: обзор открыт, плеер есть, экран не заперт и не открыто ничего своего
/// (всплывашка, меню, окно поверх, расстановка виджетов): уступает им место и возвращается, когда их закроют
fn wanted(st: &State, out: &str) -> bool {
    let s = &st.set;
    s.ovm
        && (st.wm.overview || (s.ovm_desk && desk_empty(st, out)))
        && !st.media.title.is_empty()
        && (s.ovm_paused || st.media.playing())
        && !st.locked
        // расстановка виджетов: плашка закрыла бы их кнопки
        && !st.editing
        && st.popup.is_none()
        && st.modal.is_none()
        && st.menu.is_none()
}

/// на активном столе монитора нет окон в ленте: пусто или только плавающие
pub(crate) fn desk_empty(st: &State, out: &str) -> bool {
    st.wm
        .active_ws(out)
        .is_none_or(|ws| st.wm.windows_on(ws.id).iter().all(|w| w.floating))
}

impl App {
    /// открыть или убрать плашку по обзору, пустому столу и плееру
    pub fn ovmedia_sync(&mut self) {
        let s = &self.st.set;
        // место и ширина: сменились в настройках — плашку заново
        let key = format!("{}|{}|{}", s.ovm_side, s.ovm_width, s.ovm_gap);
        let stale: Vec<u32> = self
            .surfs
            .iter()
            .filter(|(_, s)| s.kind == SKind::OvMedia && !s.closing && s.anchor_side != key)
            .map(|(i, _)| *i)
            .collect();
        for id in stale {
            self.destroy(id);
        }
        let open: Vec<u32> = self
            .surfs
            .iter()
            .filter(|(_, s)| s.kind == SKind::OvMedia && !s.closing)
            .map(|(i, _)| *i)
            .collect();
        let out = self.focus_out();
        if !wanted(&self.st, &out) {
            for id in open {
                self.close(id);
            }
            return;
        }
        if !open.is_empty() {
            return;
        }
        let gap = self.st.set.ovm_gap;
        // сверху или снизу; «у бара» — с той стороны, где бар. Бар с этой стороны — отступ от него
        let low = match self.st.set.ovm_side.as_str() {
            "top" => false,
            "bottom" => true,
            _ => crate::bar::low(&self.st.set),
        };
        let bar_low = crate::bar::low(&self.st.set);
        let (anchor, margin) = if low {
            (
                Anchor::BOTTOM,
                (
                    0,
                    0,
                    if bar_low {
                        self.bar_reserve_bottom(&out)
                    } else {
                        0
                    } + gap,
                    0,
                ),
            )
        } else {
            (
                Anchor::TOP,
                (
                    if bar_low { 0 } else { self.bar_bottom(&out) } + gap,
                    0,
                    0,
                    0,
                ),
            )
        };
        let w = width(&self.st);
        let id = self.mk(
            SKind::OvMedia,
            &out,
            Layer::Overlay,
            "hikari-ovmedia",
            anchor,
            (w + 2 * SHADE, H + SHADE + RISE),
            margin,
            -1,
            KeyboardInteractivity::None,
        );
        if let Some(s) = self.surfs.get_mut(&id) {
            s.anchor_side = key;
        }
    }
}

/// левый край середины
fn cx0_of(fr: R) -> i32 {
    fr.x + fr.w / 2 - 130
}

pub fn draw(ui: &mut Ui, st: &State, w: i32, h: i32) {
    let t = ui.t;
    let m = &st.media;
    // как у бара: стекло, скругление barRadius ступеньками, жёсткая тень справа и снизу
    // поверхность шире на тень с обеих сторон: сама плашка — ровно по центру экрана
    let fr = R::new(SHADE, 0, w - 2 * SHADE, h - SHADE);
    let rad = st.set.num("bar_radius");
    if rad > 0 {
        ui.cv.round_box(
            fr,
            &RoundBox {
                cell: 2,
                rad,
                corners: [true; 4],
                fill: t.glass_panel(),
                outline: t.border,
                shadow: SHADE,
            },
        );
    } else {
        ui.cv
            .pxbox(fr, &BoxStyle::new(t.glass_panel(), t.border).shadow(SHADE));
    }
    let r = fr.inset(12);
    // обложка: гладкая, как есть
    let set = &st.set;
    let a = R::new(r.x, r.y, ART as i32, ART as i32);
    match st.art_hd.get(&m.art).filter(|_| set.ovm_art) {
        _ if !set.ovm_art => {}
        Some(img) => {
            ui.cv.image_scaled(img, a, 1.0);
            ui.cv
                .outline(a, if ui.hover(a) { t.red } else { t.border }, 1);
        }
        None => {
            ui.cv.pxbox(a, &BoxStyle::new(t.code_bg, t.border));
            ui.cv.icon_in("music", a, 3, t.dim);
        }
    }
    // без обложки щелчок по названию — к окну плеера
    let tx = if set.ovm_art { a.right() + 12 } else { r.x };
    ui.zone(
        if set.ovm_art {
            a
        } else {
            R::new(r.x, r.y, cx0_of(fr) - 14 - r.x, ART as i32)
        },
        Act::MediaFocus,
        Cur::Pointer,
    );
    let tw = cx0_of(fr) - 14 - tx;
    ui.text_in(PX, R::new(tx, r.y + 4, tw, 20), &m.title, t.text_hi);
    ui.text_in(
        PX,
        R::new(tx, r.y + 26, tw, 18),
        if m.artist.is_empty() {
            &m.player
        } else {
            &m.artist
        },
        t.text_dim,
    );
    // середина: кнопки сверху, перемотка снизу
    // середина — по центру плашки (и экрана), а не следом за подписью
    let cw = 260;
    let mid = fr.x + fr.w / 2;
    let cx0 = mid - cw / 2;
    // без перемотки кнопки — по середине высоты
    let seek = set.ovm_seek && m.length > 0.0;
    let live = set.ovm_seek && m.live;
    let by = if seek || live {
        r.y - 4
    } else {
        r.y + (ART as i32 - 28) / 2
    };
    ui.button(
        R::new(mid - 22 - 8 - 34, by, 34, 28),
        "",
        "prev",
        Tone::Ghost,
        false,
        true,
        Act::MediaPrev,
    );
    ui.button(
        R::new(mid - 22, by, 44, 28),
        "",
        if m.playing() { "pause" } else { "play" },
        Tone::Primary,
        false,
        true,
        Act::MediaPlay,
    );
    ui.button(
        R::new(mid + 22 + 8, by, 34, 28),
        "",
        "next",
        Tone::Ghost,
        false,
        true,
        Act::MediaNext,
    );
    if seek {
        let sy = r.y + 28;
        let at = st.seek.map(|f| f as f64 * m.length).unwrap_or(m.now_pos());
        let lw = ui.text_in(
            PX,
            R::new(cx0, sy, 60, 20),
            &hikari_px::clock(at),
            if st.seek.is_some() { t.red } else { t.text_dim },
        );
        let rw = ui.text_right(
            PX,
            R::new(cx0, sy, cw, 20),
            &hikari_px::clock(m.length),
            t.text_faint,
        );
        let px0 = cx0 + lw + 8;
        let pw = cx0 + cw - rw - 8 - px0;
        if pw > 30 {
            crate::widgets::seek_bar(ui, st, R::new(px0, sy - 1, pw, 22), t.red, false);
        }
    } else if live {
        crate::widgets::live_mark(ui, R::new(cx0, r.y + 28, cw, 20), t.red, t.text_dim, t.border);
    }
    // справа: плеер (переключатель, если их несколько) и громкость
    // ширина как в первой версии: шкала громкости не растягивается на всё свободное место
    let rwid = 156;
    let rx = r.right() - rwid;
    let n = st.players.len();
    let py = if set.ovm_vol {
        r.y
    } else {
        r.y + (ART as i32 - 20) / 2
    };
    if n > 1 && set.ovm_players {
        let k = st
            .players
            .iter()
            .position(|p| p.inst == m.inst)
            .map_or(1, |i| i + 1);
        let label = format!("{} {k}/{n}", m.player);
        let lw = (ui.w(PX, &label) + 16).min(rwid);
        ui.button(
            R::new(r.right() - lw + 8, py - 2, lw, 22),
            &label,
            "",
            Tone::Ghost,
            false,
            true,
            Act::MediaPlayer,
        );
    } else {
        ui.text_right(PX, R::new(rx, py, rwid, 20), &m.player, t.text_faint);
    }
    if !set.ovm_vol {
        return;
    }
    let au = &st.audio;
    let vy = r.y + 30;
    ui.cv.icon(
        if au.muted { "mute" } else { "speaker" },
        rx,
        vy + 1,
        2,
        if au.muted { t.text_faint } else { t.red },
    );
    // проценты справа под ширину «100%»: шкала кончается вплотную к ним и не прыгает
    let pw = ui.w(PX, "100%");
    let g = R::new(rx + 22, vy, rwid - 22 - pw - 6, 14);
    let hov = ui.hover(g);
    ui.cv.gauge(
        R::new(g.x, g.y + 2, g.w, 10),
        16,
        if au.muted {
            0.0
        } else {
            au.volume.min(1.0) as f32
        },
        if hov { t.ember } else { t.red },
        t.surface_hi.lerp(t.border, 0.45),
        2,
    );
    ui.zone(g, Act::VolSlider, Cur::Pointer);
    ui.text_right(
        font::PX,
        R::new(g.right() + 6, vy - 3, pw, 20),
        &format!("{}%", (au.volume * 100.0).round()),
        t.text_dim,
    );
}

impl App {
    /// щелчок по обложке: окно плеера в фокус (свёрнутое — развернуть), обзор закрыть
    pub fn ovmedia_focus(&mut self) {
        let name = self.st.media.player.to_lowercase();
        let inst = self.st.media.inst.to_lowercase();
        let base = inst.split('.').next().unwrap_or("").to_string();
        let Some(w) = self.st.wm.wins.iter().find(|w| {
            let a = w.app_id.to_lowercase();
            !a.is_empty()
                && (a == name
                    || a == base
                    || a.contains(&name)
                    || (!base.is_empty() && a.contains(&base)))
        }) else {
            return;
        };
        let (id, min) = (w.id, self.st.wm.is_min(w));
        if min {
            self.st.wm.restore(id);
        } else {
            self.st.wm.focus(id);
        }
        self.st.wm.act(crate::wm::Do::CloseOverview);
    }
}
