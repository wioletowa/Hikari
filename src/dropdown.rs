// Выпадающие списки: кнопка выбора (opt_btn с Act::Drop) открывает список вариантов под собой — в
// окне настроек или во всплывашке, поверх содержимого; щелчок — выбор, мимо или Esc — закрыть.
// Варианты, текущее значение и применение — по ключу здесь, в одном месте.

use crate::app::{App, SKind, State};
use crate::font::PX;
use crate::gfx::{BoxStyle, R};
use crate::ui::{Act, Cur, Ui};

/// открытый список: ключ, кнопка (в координатах поверхности), где открыт, первая видимая строка
#[derive(Clone, Debug)]
pub struct Drop {
    pub key: &'static str,
    pub at: R,
    pub kind: SKind,
    pub top: usize,
}

const ROW: i32 = 34;

/// всего два варианта: кнопка просто переключает, без списка
pub fn pair(key: &str) -> bool {
    matches!(
        key,
        "bar_center_align" | "bar_pos" | "ws_style" | "temp_style" | "wall_fit" | "snow_color"
    )
}
const SHOWN: usize = 10;

type Opts = Vec<(String, String)>;

fn list(l: &[(&str, &str)]) -> Opts {
    l.iter()
        .map(|(v, n)| (v.to_string(), crate::i18n::tr(n).to_string()))
        .collect()
}

fn nums(l: &[u32]) -> Opts {
    l.iter().map(|n| (n.to_string(), n.to_string())).collect()
}

/// варианты и текущее значение по ключу
pub fn spec(st: &State, key: &str) -> Option<(Opts, String)> {
    let s = &st.set;
    let w = s.widgets.iter().find(|w| w.id == st.sel_widget);
    let mut eq = crate::widgets::STYLES.to_vec();
    eq.push(("off", "выкл"));
    if key == crate::flow_ui::DROP {
        return crate::flow_ui::drop_spec(st);
    }
    if key == crate::soundtab::DROP {
        return crate::soundtab::drop_spec(st);
    }
    Some(match key {
        "osd_pos" => (list(crate::notif::OSD_POS), s.osd_pos.clone()),
        "notif_max" => (nums(&[1, 2, 3, 4, 5, 6, 8]), s.notif_max.to_string()),
        "clip_pos" => (list(crate::clipboard::POSITIONS), s.clip_pos.clone()),
        "shot_save" => (list(crate::snap::SAVES), s.shot_save.clone()),
        "shot_confirm" => (list(crate::snap::CONFIRMS), s.shot_confirm.clone()),
        "record_quality" => (list(crate::record_opts::QUALITY), s.record_settings.quality.key().into()),
        "record_format" => (list(crate::record_opts::FORMATS), s.record_settings.format.key().into()),
        "record_size" => (list(crate::record_opts::SIZES), s.record_settings.size.key().into()),
        "clip_limit" => (
            nums(&[25, 50, 100, 200, 500, 1000]),
            s.clip_limit.to_string(),
        ),
        "notif_history" => (nums(&[10, 20, 50, 100, 200]), s.notif_history.to_string()),
        "lang" => (
            vec![
                (String::new(), crate::i18n::tr("авто").to_string()),
                ("ru".into(), "Русский".into()),
                ("en".into(), "English".into()),
            ],
            s.lang.clone(),
        ), // i18n-ok: language names
        "dock_side" => (
            list(&[
                ("bottom", "снизу"),
                ("left", "слева"),
                ("right", "справа"),
                ("top", "сверху"),
            ]),
            s.dock_side.clone(),
        ),
        "ovm_side" => (list(crate::ovmedia::SIDES), s.ovm_side.clone()),
        "ovm_width" => (list(crate::ovmedia::WIDTHS), s.ovm_width.clone()),
        "island_edge" => (list(crate::island::EDGES), s.island_edge.clone()),
        "bar_hide" => (
            list(&[
                ("never", "никогда (занимает место)"),
                ("smart", "умно — виден на пустом столе"),
                ("always", "всегда — выезжает у края"),
            ]),
            s.bar_hide.clone(),
        ),
        "dock_hide" => (
            list(&[
                ("smart", "умно — виден на пустом столе"),
                ("always", "всегда — выезжает у края"),
                ("never", "никогда (занимает место)"),
            ]),
            s.dock_hide.clone(),
        ),
        "dock_bg" => (
            list(&[
                ("glass", "стекло темы"),
                ("solid", "сплошной"),
                ("none", "без фона"),
            ]),
            s.dock_bg.clone(),
        ),
        "dock_label_style" => (
            list(&[
                ("box", "плашка с рамкой"),
                ("round", "скруглённая плашка"),
                ("plain", "текст с тенью"),
            ]),
            s.dock_label_style.clone(),
        ),
        "dock_anim" => (
            list(&[("magnify", "увеличение под курсором"), ("none", "нет")]),
            s.dock_anim.clone(),
        ),
        "bar_center_align" => (
            list(&[
                ("center", "по центру"),
                ("clock", "часы ровно по центру"),
            ]),
            s.bar_center_align.clone(),
        ),
        "bar_pos" => (
            list(&crate::bar::EDGES),
            s.bar_pos.clone(),
        ),
        "wall_target" | "wall_primary" => {
            let target = key == "wall_target";
            let mut opts = vec![(String::new(), crate::i18n::tr(if target { "общие обои" } else { "авто" }).into())];
            opts.extend(st.wall_output_names.iter().map(|out| (out.clone(), out.clone())));
            if !target && !s.wall_primary.is_empty() && !st.wall_output_names.contains(&s.wall_primary) {
                opts.push((s.wall_primary.clone(), crate::tf!("{} (отключён)", "{} (disconnected)", s.wall_primary)));
            }
            (opts, if target { st.wall_edit_out.clone() } else { s.wall_primary.clone() })
        }
        "fx_target" => {
            let mut opts = vec![(String::new(), crate::i18n::tr("общие эффекты").into())];
            opts.extend(st.wall_output_names.iter().map(|out| (out.clone(), out.clone())));
            (opts, st.fx_edit_out.clone())
        }
        "wall_fit" => (list(crate::wall::FITS), s.wall_fit.clone()),
        "wall_tone" => (list(crate::wall::TONES), s.wall_tone.clone()),
        "wall_fade" => (list(crate::wall::FADES), s.wall_fade.clone()),
        "snow_mode" => (list(crate::snow::MODES), s.fx_for(&st.fx_edit_out).snow_mode.clone()),
        k if k.starts_with("launcher.") => crate::launchset::drop_spec(st, k)?,
        k if k.ends_with(".mode") => {
            let (l, v) = crate::atmo::mode_opts(s.fx_for(&st.fx_edit_out), &k[..k.len() - 5])?;
            (list(l), v)
        }
        k if k.ends_with(".color") => {
            let id = &k[..k.len() - 6];
            let c = crate::fxset::color(s.fx_for(&st.fx_edit_out), id);
            (
                crate::fxset::color_opts(id),
                if c.starts_with('#') {
                    "custom".into()
                } else {
                    c.clone()
                },
            )
        }
        "cut_tier" => (
            crate::cutout::TIERS
                .iter()
                .map(|t| (t.id.to_string(), crate::cutout::tier_label(t)))
                .collect(),
            s.cut_tier.clone(),
        ),
        "snow_skin" => (list(crate::snow::SKINS), s.snow_skin.clone()),
        "snow_fps" => (list(crate::snow::FPS), s.fx_for(&st.fx_edit_out).snow_fps.to_string()),
        "cursor_theme" => {
            let cur = if s.cursor_theme.is_empty() {
                crate::cursor::current().0
            } else {
                s.cursor_theme.clone()
            };
            (
                crate::cursor::themes()
                    .into_iter()
                    .map(|t| (t.clone(), t))
                    .collect(),
                cur,
            )
        }
        "ws_style" => (
            list(&[("boxes", "квадраты с номером"), ("dots", "точки")]),
            s.ws_style.clone(),
        ),
        "cpu_style" => (
            list(&[("gauge", "шкала"), ("graph", "график"), ("number", "число")]),
            s.cpu_style.clone(),
        ),
        "gpu_style" => (list(crate::bartab::GPU_STYLES), s.gpu_style.clone()),
        "gpu_vram" => (list(crate::bartab::GPU_VRAM), s.gpu_vram.clone()),
        "jobs_pct" => (list(crate::bartab::JOBS_PCT), s.jobs_pct.clone()),
        "jobs_label" => (list(crate::bartab::JOBS_LABEL), s.jobs_label.clone()),
        "jobs_idle" => (list(crate::bartab::JOBS_IDLE), s.jobs_idle.clone()),
        "jobs_speed" => (list(crate::bartab::JOBS_SPEED), s.jobs_speed.clone()),
        "jobs_color" => (list(crate::bartab::JOBS_COLOR), s.jobs_color.clone()),
        "fan_style" => (
            list(&[
                ("gauge", "шкала"),
                ("graph", "график"),
                ("number", "число"),
                ("rpm", "значок и обороты"),
            ]),
            s.fan_style.clone(),
        ),
        "temp_style" => (
            list(&[("full", "как у процессора"), ("compact", "коротко")]),
            s.temp_style.clone(),
        ),
        "icon_style" => (
            list(&[
                ("orig", "как в теме значков"),
                ("color", "цветные на плитке"),
                ("tinted", "два тона своей плитки"),
                ("themed", "знак в цвет акцента"),
                ("mono", "знак на серой плитке"),
                ("glass", "знак на стекле"),
                ("ring", "нейтральная плитка, кольцо цвета программы"),
            ]),
            s.icon_style.clone(),
        ),
        "tray_mode" => (
            list(&[
                ("icons", "все значки в баре"),
                ("hybrid", "закреплённые в баре, остальные под стрелкой"),
                ("arrow", "всё под стрелкой"),
            ]),
            s.tray_mode.clone(),
        ),
        "media_viz" => (list(&eq), s.media_viz.clone()),
        "bar_sep" => (
            list(&[
                ("dots", "точка"),
                ("line", "черта"),
                ("blocks", "три точки"),
                ("gap", "пусто"),
            ]),
            s.bar_sep.clone(),
        ),
        "bar_sep_color" => (
            list(&[
                ("border", "рамка"),
                ("accent", "акцент"),
                ("dim", "тусклый"),
            ]),
            s.bar_sep_color.clone(),
        ),
        "w_source" => (list(crate::widgets::SOURCES), w?.source.clone()),
        "w_style" => (list(crate::widgets::STYLES), w?.style.clone()),
        "w_anim" => (list(crate::widgets::ANIMS), w?.anim.clone()),
        "w_size" => (list(crate::widgets::sizes_of(w?)), w?.size.clone()),
        "w_color" => (list(crate::widgets::COLORS), w?.color.clone()),
        "wh_sort" => (
            list(crate::wallhaven::SORTS),
            crate::wallhaven::SORTS[st.wh.sort].0.to_string(),
        ),
        "wh_ratio" => (
            list(crate::wallhaven::RATIOS),
            crate::wallhaven::RATIOS[st.wh.ratio].0.to_string(),
        ),
        _ => return None,
    })
}

/// список поверх поверхности: под кнопкой (или над ней, если внизу не влезает)
pub fn draw(ui: &mut Ui, st: &State, kind: &SKind, w: i32, h: i32) {
    let Some(d) = st.drop.as_ref().filter(|d| &d.kind == kind) else {
        return;
    };
    let Some((opts, cur)) = spec(st, d.key) else {
        return;
    };
    let t = ui.t;
    // щелчок мимо — закрыть
    ui.zone(R::new(0, 0, w, h), Act::DropClose, Cur::Default);
    let n = opts.len().min(SHOWN);
    let lh = n as i32 * ROW + 12;
    let below = d.at.bottom() + 4 + lh <= h - 4;
    let y = if below {
        d.at.bottom() + 4
    } else {
        (d.at.y - 4 - lh).max(4)
    };
    let lw = opts
        .iter()
        .map(|o| ui.w(PX, &o.1) + 60)
        .max()
        .unwrap_or(0)
        .max(d.at.w)
        .min(w - 8);
    let x = d.at.x.min(w - lw - 4).max(4);
    let r = R::new(x, y, lw, lh);
    ui.cv
        .pxbox(r, &BoxStyle::new(t.surface_hi.alpha(1.0), crate::theme::CLEAR).shadow(4).radius(22));
    ui.zone(r, Act::DropScroll, Cur::Default);
    let top = d.top.min(opts.len().saturating_sub(SHOWN));
    let (first, dy, at) = crate::bars::glide_rows(ui, st, crate::bars::Bar::Drop, crate::bars::tag(d.key), top, ROW);
    let area = R::new(r.x + 6, r.y + 6, r.w - 12, r.h - 12);
    ui.cv.push_clip(area);
    for (i, (v, name)) in opts.iter().enumerate().skip(first).take(SHOWN + 1) {
        let rr = R::new(area.x, area.y + (i - first) as i32 * ROW - dy, area.w, ROW);
        let on = *v == cur;
        if on || ui.hover(rr) {
            crate::ctlpanel::blob(ui, rr, ROW / 2, if on { t.red } else { t.dim });
        }
        if on {
            ui.cv.icon_px("check", rr.right() - 28, rr.cy() - 8, 16, t.on_accent);
        }
        ui.text_in(
            PX,
            R::new(rr.x + 14, rr.y, rr.w - 44, rr.h),
            name,
            if on { t.on_accent } else { t.text },
        );
        ui.zone(rr.inter(&area), Act::DropPick(v.clone()), Cur::Pointer);
    }
    ui.cv.pop_clip();
    let track = R::new(r.right() - 6, r.y + 14, 3, r.h - 28);
    crate::bars::bar(ui, st, crate::bars::Bar::Drop, track, (SHOWN as i32, opts.len() as i32), at, t.text_dim);
}

/// вид бара: strip, float, split или island; false — здесь такого не бывает
fn set_shape(s: &mut crate::config::Settings, v: &str) -> bool {
    let island = v == "island";
    // островок — только у верхнего и нижнего края
    if island && matches!(s.bar_pos.as_str(), "left" | "right") {
        return false;
    }
    s.bar_island = island;
    if !island {
        (s.bar_float, s.bar_split) = (v != "strip", v == "split");
        if v != "float" {
            s.bar_width_pc = 100;
        }
    }
    true
}

impl App {
    /// открыть список у кнопки (zone — её прямоугольник на поверхности sid)
    pub fn drop_open(&mut self, key: &'static str, sid: u32, zone: R) {
        let Some(kind) = self.surf_kind(sid) else {
            return;
        };
        // из двух — сразу другое
        if let Some((opts, cur)) = spec(&self.st, key).filter(|s| s.0.len() == 2) {
            let other = opts
                .into_iter()
                .map(|o| o.0)
                .find(|v| *v != cur)
                .unwrap_or_default();
            self.st.drop = Some(Drop {
                key,
                at: zone,
                kind,
                top: 0,
            });
            return self.drop_pick(other);
        }
        if self.st.drop.as_ref().is_some_and(|d| d.key == key) {
            self.drop_close();
            return;
        }
        self.st.drop = Some(Drop {
            key,
            at: zone,
            kind,
            top: 0,
        });
        self.st.bars.fresh(crate::bars::Bar::Drop);
        self.st.field_focus = None;
        self.dirty_where(|k| matches!(k, SKind::Settings | SKind::Popup | SKind::Modal));
    }

    pub fn drop_close(&mut self) {
        if self.st.drop.take().is_some() {
            self.dirty_where(|k| matches!(k, SKind::Settings | SKind::Popup | SKind::Modal));
        }
    }

    pub fn drop_scroll(&mut self, d: i32) {
        let Some(key) = self.st.drop.as_ref().map(|x| x.key) else {
            return;
        };
        let n = spec(&self.st, key).map_or(0, |s| s.0.len());
        if let Some(dr) = self.st.drop.as_mut() {
            dr.top = (dr.top as i32 + d).clamp(0, n.saturating_sub(SHOWN) as i32) as usize;
        }
        self.dirty_where(|k| matches!(k, SKind::Settings | SKind::Popup | SKind::Modal));
    }

    /// выбор из списка: значение в настройки (или в окно Wallhaven), всё зависящее — следом
    pub fn drop_pick(&mut self, v: String) {
        let Some(key) = self.st.drop.take().map(|d| d.key) else {
            return;
        };
        let preview = self.notif_edit_capture(matches!(key, "notif_max" | "notif_history"));
        if key == crate::flow_ui::DROP {
            self.flow_pick(v);
            return;
        }
        if key == crate::soundtab::DROP {
            self.sound_pick(v);
            return;
        }
        if key == "wall_target" {
            self.set_wall_target(v);
            return;
        }
        if key == "bar_shape" {
            let was = self.st.set.bar_island;
            if set_shape(&mut self.st.set, &v) {
                if self.st.set.bar_island != was {
                    // прежний бар уходит, новый проявляется, а не перекраивается на месте
                    self.close_kind(&SKind::Bar);
                }
                self.settings_changed();
            }
            return;
        }
        if key == "fx_target" {
            self.set_fx_target(v);
            return;
        }
        let s = &mut self.st.set;
        let num = v.parse::<u32>().unwrap_or(0);
        match key {
            "osd_pos" => s.osd_pos = v,
            "notif_max" => s.notif_max = num.max(1),
            "clip_pos" => s.clip_pos = v,
            "shot_save" => s.shot_save = v,
            "shot_confirm" => s.shot_confirm = v,
            "record_quality" => s.record_settings.quality = crate::record_opts::Quality::from_key(&v),
            "record_format" => s.record_settings.format = crate::record_opts::Format::from_key(&v),
            "record_size" => s.record_settings.size = crate::record_opts::Size::from_key(&v),
            "clip_limit" => s.clip_limit = num.clamp(10, 1000),
            "notif_history" => s.notif_history = num.max(1),
            "lang" => s.lang = v,
            "dock_side" => s.dock_side = v,
            "desk_size" => s.desk_size = num as i32,
            "desk_lines" => s.desk_lines = num as i32,
            "ovm_side" => s.ovm_side = v,
            "ovm_width" => s.ovm_width = v,
            "dock_hide" => s.dock_hide = v,
            "bar_hide" => s.bar_hide = v,
            "island_edge" => s.island_edge = v,
            "dock_anim" => s.dock_anim = v,
            "shelf_quality" => s.shelf_quality = v,
            "dock_bg" => s.dock_bg = v,
            "dock_label_style" => s.dock_label_style = v,
            "bar_center_align" => s.bar_center_align = v,
            "bar_pos" => s.bar_pos = v,
            "wall_primary" => {
                if v.is_empty() || self.st.wall_output_names.contains(&v) || v == s.wall_primary {
                    s.wall_primary = v;
                }
            }
            "wall_fit" => s.wall_fit = v,
            "wall_tone" => s.wall_tone = v,
            "load_style" => s.load_style = v,
            "bar_round" => s.bar_radius = num as i32,
            "wall_fade" => s.wall_fade = v,
            "snow_mode" => s.fx_for_mut(&self.st.fx_edit_out).snow_mode = v,
            k if k.starts_with("launcher.") => crate::launchset::drop_pick(s, k, &v),
            k if k.ends_with(".color") => {
                crate::fxset::set_color(s.fx_for_mut(&self.st.fx_edit_out), k, &v);
            }
            k if k.ends_with(".mode") => {
                crate::atmo::set_mode(s.fx_for_mut(&self.st.fx_edit_out), k, &v);
            }
            "cut_tier" => s.cut_tier = v,
            "snow_skin" => s.snow_skin = v,
            "snow_fps" => s.fx_for_mut(&self.st.fx_edit_out).snow_fps = num,
            "cursor_theme" => s.cursor_theme = v,
            "ws_style" => s.ws_style = v,
            "cpu_style" => s.cpu_style = v,
            "gpu_style" => s.gpu_style = v,
            "gpu_vram" => s.gpu_vram = v,
            "jobs_pct" => s.jobs_pct = v,
            "jobs_label" => s.jobs_label = v,
            "jobs_idle" => s.jobs_idle = v,
            "jobs_speed" => s.jobs_speed = v,
            "jobs_color" => s.jobs_color = v,
            "fan_style" => s.fan_style = v,
            "temp_style" => s.temp_style = v,
            "tray_mode" => s.tray_mode = v,
            "icon_style" => s.icon_style = v,
            "media_viz" => s.media_viz = v,
            "bar_sep" => s.bar_sep = v,
            "bar_sep_color" => s.bar_sep_color = v,
            k if k.starts_with("w_") => {
                let id = self.st.sel_widget;
                if let Some(w) = self.st.set.widget_mut(id) {
                    crate::widgets::set_opt(w, &k[2..], &v);
                }
            }
            "wh_sort" | "wh_ratio" => {
                let l = if key == "wh_sort" {
                    crate::wallhaven::SORTS
                } else {
                    crate::wallhaven::RATIOS
                };
                let i = l.iter().position(|x| x.0 == v).unwrap_or(0);
                if key == "wh_sort" {
                    self.st.wh.sort = i;
                } else {
                    self.st.wh.ratio = i;
                }
                self.wh_search(1);
                return;
            }
            _ => return,
        }
        // поверхности, которые от этого пересоздаются на новом месте
        match key {
            "osd_pos" => self.renew_notif(SKind::Osd),
            "dock_side" | "dock_hide" => {
                for k in [SKind::Dock, SKind::DockEdge] {
                    for id in self.find(&k) {
                        self.destroy(id);
                    }
                }
            }
            _ => {}
        }
        if key == "media_viz" {
            self.media_sync();
        }
        self.settings_changed();
        self.notif_edit_finished(preview);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bar_shape_can_be_picked_from_any_other() {
        let all = ["strip", "float", "split", "island"];
        for from in all {
            for to in all {
                let mut s = crate::config::Settings::default();
                assert!(set_shape(&mut s, from) && set_shape(&mut s, to));
                assert_eq!(crate::barnew::shape(&s), to, "{from} → {to}");
                assert_eq!(crate::island::on(&s), to == "island");
            }
        }
        // сбоку островка нет: вид остаётся прежним
        let mut s = crate::config::Settings::default();
        s.bar_pos = "left".into();
        assert!(set_shape(&mut s, "split") && !set_shape(&mut s, "island"));
        assert_eq!(crate::barnew::shape(&s), "split");
    }
}
