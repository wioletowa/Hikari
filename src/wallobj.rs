// Слой объекта: найденный на обоях объект (маска cutout.rs) отдельной поверхностью над обоями —
// как вторые обои с прозрачным фоном. Между ними встают часы за объектом: объект их честно
// заслоняет. Атмосфера (свет, туман) лежит под часами — цифры не тонут в тумане и не тускнеют, —
// а слой объекта тонируется сам по точке той же смесью оттенков фона и объекта (atmo::mix_k), что и
// атмосфера под ним: кромка без шва.
//
// Картинка слоя — пиксели тех же обоев (уже с тоном и пикселизацией) с альфой маски, в размере
// картинки обоев, и растягивается тем же cover, что и обои: совпадает с ними точка в точку.
// Считается раз на обои и маску; пока обои сменяются (проступают клетками), слой пуст.
//
// Порядок на слое обоев (кто создан позже — выше): обои → атмосфера → часы → ореол → объект →
// снег под значками → стол. Новая поверхность в середине пересоздаёт тех, кто выше (restack_above).

use crate::app::{App, SKind, State};
use crate::gfx::{Img, C};
use crate::ui::Ui;
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::rc::Rc;

#[derive(Default)]
pub struct WallObj {
    key: String,
    pub img: Option<Rc<Img>>,
    /// по точке картинки: сколько в ней оттенка объекта (atmo::mix_k), 0–255
    pub mix: Vec<u8>,
}

/// нужен ли слой: есть часы за объектом и найденный объект
pub fn on(st: &State) -> bool {
    if !crate::features::WEATHER {
        return false;
    }
    crate::wallclock::on(st) && st.cut.data.is_some() && st.wall.is_some()
}

/// объект в размере картинки обоев: её пиксели с альфой маски (умноженные); None — объекта нет
fn bake(st: &State, ow: i32, oh: i32) -> Option<(Img, Vec<u8>)> {
    let (c, img) = (st.cut.data.as_ref()?, st.wall.as_ref()?);
    let m = crate::cutout::ScreenMap::new(st, ow, oh)?;
    // обои на мониторе — «как обложка» (wall::cover): точка картинки → точка экрана
    let k = (ow as f32 / img.w as f32).max(oh as f32 / img.h as f32);
    let (offx, offy) = (
        (ow as f32 - img.w as f32 * k) / 2.0,
        (oh as f32 - img.h as f32 * k) / 2.0,
    );
    let mut px = vec![0u32; img.px.len()];
    let mut mix = vec![0u8; img.px.len()];
    let mut any = false;
    for iy in 0..img.h {
        for ix in 0..img.w {
            let (sx, sy) = (offx + (ix as f32 + 0.5) * k, offy + (iy as f32 + 0.5) * k);
            let Some((u, v)) = m.uv(sx, sy) else { continue };
            let a = crate::cutout::mask_at(c, u, v) as u32;
            if a < 8 {
                continue;
            }
            let i = (iy * img.w + ix) as usize;
            let p = img.px[i];
            let ch = |s: u32| ((p >> s) & 255) * a / 255;
            px[i] = a << 24 | ch(16) << 16 | ch(8) << 8 | ch(0);
            let (ui, vi) = ((u as i32).min(c.w - 1), (v as i32).min(c.h - 1));
            let d = c.depth.get((vi * c.w + ui) as usize).copied().unwrap_or(0) as f32 / 255.0;
            mix[i] = (crate::atmo::mix_k(a as f32 / 255.0, d) * 255.0) as u8;
            any = true;
        }
    }
    any.then_some((
        Img {
            w: img.w,
            h: img.h,
            px,
        },
        mix,
    ))
}

pub fn draw(ui: &mut Ui, st: &State, w: i32, h: i32) {
    ui.cv.clear(C(0));
    // спит (часов за объектом нет): пусто
    if !on(st) {
        return;
    }
    // обои сменяются: под слоем другая картинка — пусть пока будет пусто
    if crate::wall::fade_k(st).is_some() && !crate::wall::fade_done(st) {
        return;
    }
    let Some(img) = &st.wallobj.img else { return };
    match crate::atmo::obj_tints(st) {
        // свет атмосферы под слоем: точка тонируется той же смесью фона и объекта, что под ней
        Some((bg, ob)) if st.wallobj.mix.len() == img.px.len() => {
            let px = img
                .px
                .iter()
                .zip(&st.wallobj.mix)
                .map(|(&v, &k)| {
                    let pa = v >> 24;
                    if pa == 0 {
                        return 0;
                    }
                    let k = k as f32 / 255.0;
                    let t = |i: usize| bg[i] + (ob[i] - bg[i]) * k;
                    let (a, pf) = (t(3), pa as f32 / 255.0);
                    let ch = |s: u32, i: usize| {
                        ((((v >> s) & 255) as f32 * (1.0 - a) + t(i) * pf * 255.0) as u32).min(pa)
                    };
                    pa << 24 | ch(16, 0) << 16 | ch(8, 1) << 8 | ch(0, 2)
                })
                .collect();
            crate::wall::cover(
                ui,
                &Img {
                    w: img.w,
                    h: img.h,
                    px,
                },
                w,
                h,
            );
        }
        _ => crate::wall::cover(ui, img, w, h),
    }
}

impl App {
    /// слой объекта на мониторе часов: картинка — когда сменились обои, маска или экран
    pub fn sync_wallobj(&mut self) {
        let have = self.find(&SKind::WallObj);
        let out=crate::wallclock::widget(&self.st).and_then(|w|self.st.widget_frames.get(&w.id))
            .map(|(out,_)|out.clone()).unwrap_or_default();
        if out.is_empty() {
            for id in have {
                self.destroy(id);
            }
            self.st.wallobj = WallObj::default();
            return;
        }
        if !on(&self.st) {
            // засыпает вместе с часами (и тогда же, когда они), а не уходит: место в стопке слоя
            // обоев остаётся. Картинка объекта (до ~40 МиБ на 4K) — прочь: спящий слой её не
            // рисует, а включат часы снова — испечётся заново
            if self.st.wallobj.img.take().is_some() {
                self.dirty(&SKind::WallClock);
            }
            self.st.wallobj.mix = Vec::new();
            self.st.wallobj.key.clear();
            let wait = self
                .st
                .holds
                .iter()
                .find(|h| {
                    !h.destroy
                        && self
                            .surfs
                            .get(&h.sid)
                            .is_some_and(|s| s.kind == SKind::WallClock)
                })
                .map(|h| h.wait.clone());
            for id in have {
                if self.st.holds.iter().any(|h| h.sid == id) {
                    continue;
                }
                match &wait {
                    Some(k) => self.st.holds.push(crate::app::Hold {
                        sid: id,
                        wait: k.clone(),
                        destroy: false,
                        since: std::time::Instant::now(),
                    }),
                    None => self.sleep_surface(id),
                }
            }
            return;
        }
        let (ow, oh) = self.output_size(&out);
        let key = format!(
            "{out}|{ow}x{oh}|{}|{}|{}",
            self.st.wall_stamp, self.st.cut.job, self.st.set.wall_fit
        );
        let changed = key != self.st.wallobj.key;
        if changed {
            self.st.wallobj.key = key;
            let b = bake(&self.st, ow, oh);
            self.st.wallobj.mix = b.as_ref().map(|b| b.1.clone()).unwrap_or_default();
            self.st.wallobj.img = b.map(|b| Rc::new(b.0));
            self.dirty(&SKind::WallClock);
        }
        let cur = have
            .iter()
            .copied()
            .find(|id| self.surfs.get(id).is_some_and(|s| s.output == out));
        for id in have.iter().copied().filter(|id| Some(*id) != cur) {
            self.destroy(id);
        }
        match cur {
            Some(id) => {
                self.st.holds.retain(|h| h.sid != id || h.destroy);
                // спал точкой — снова во весь экран (configure перерисует)
                if let Some(s) = self.surfs.get_mut(&id) {
                    if s.w <= 1 || s.h <= 1 {
                        s.layer.set_size(0, 0);
                        s.layer.commit();
                    }
                }
                if changed {
                    self.dirty(&SKind::WallObj);
                }
            }
            None => {
                let id = self.mk(
                    SKind::WallObj,
                    &out,
                    Layer::Background,
                    crate::atmo::WALL_NS,
                    Anchor::all(),
                    (0, 0),
                    (0, 0, 0, 0),
                    -1,
                    KeyboardInteractivity::None,
                );
                if let Some(s) = self.surfs.get_mut(&id) {
                    // мышь — сквозь, к столу
                    s.pass_through(&self.compositor);
                    s.layer.commit();
                }
                self.restack_above(&SKind::WallObj);
            }
        }
    }

    /// на слое обоев выше то, что создано позже: k встала поверх тех, кто должен быть выше неё —
    /// их заново, по порядку
    pub fn restack_above(&mut self, k: &SKind) {
        let order = [
            SKind::Atmo,
            SKind::WallClock,
            SKind::WallObj,
            SKind::Snow,
            SKind::Desk,
            SKind::EditGrid,
        ];
        let Some(i) = order.iter().position(|o| o == k) else {
            return;
        };
        let above = &order[i + 1..];
        let ids: Vec<(SKind, u32)> = above
            .iter()
            .flat_map(|k| self.find(k).into_iter().map(|id| (k.clone(), id)))
            .collect();
        if ids.is_empty() {
            return;
        }
        for (kind, id) in ids {
            match kind {
                SKind::EditGrid => {
                    if !self.st.stale_grids.contains(&id) {
                        self.st.stale_grids.push(id);
                    }
                }
                // снег и атмосфера рисуют себя сами — их заново сразу
                SKind::Snow | SKind::Atmo => self.destroy(id),
                // стол, часы, объект: прежняя поверхность показывает свой кадр, пока новая не
                // нарисует первый — значки и часы не мигают
                k => self.retire(id, k),
            }
        }
        self.st.snow.drop_bufs();
        self.st.atmo.drop_bufs();
        for k in above {
            match k {
                SKind::WallClock => self.sync_wallclock(),
                SKind::WallObj => self.sync_wallobj(),
                SKind::Atmo => self.sync_atmo(),
                SKind::Snow => self.sync_snow(),
                SKind::EditGrid => self.sync_edit_grid(),
                _ => self.sync_desk(),
            }
        }
    }
}
