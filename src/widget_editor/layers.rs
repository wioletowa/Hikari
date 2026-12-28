//! Вход и выход редактора: стол и список — два готовых слоя поверх фона, а двигает и сжимает их сам
//! композитор на видеокарте. Шеллу в кадре остаётся посчитать, где они: рисовать весь экран на
//! процессоре 60 раз в секунду не успевалось.
use super::scene::{self, Way};
use crate::app::{App, Surf};
use crate::gfx::Img;
use smithay_client_toolkit::compositor::Region;
use smithay_client_toolkit::shm::slot::{Buffer, SlotPool};
use std::time::Instant;
use wayland_client::protocol::{wl_shm, wl_subsurface::WlSubsurface, wl_surface::WlSurface};
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;

/// прозрачное поле вокруг стола: край ложится между пикселями и не дрожит
const EDGE: i32 = 2;

struct Layer {
    surf: WlSurface,
    sub: WlSubsurface,
    view: WpViewport,
    _buf: Buffer,
}

impl Drop for Layer {
    fn drop(&mut self) {
        self.view.destroy();
        self.sub.destroy();
        self.surf.destroy();
    }
}

pub struct Layers {
    desk: Layer,
    side: Layer,
    _back: Buffer,
    _pool: SlotPool,
}

/// буфер с картинкой и прозрачным полем
fn buffer(pool: &mut SlotPool, img: &Img, edge: i32) -> Option<Buffer> {
    let (w, h) = (img.w + 2 * edge, img.h + 2 * edge);
    let (buf, bytes) = pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888).ok()?;
    bytes.fill(0);
    for (y, row) in img.px.chunks_exact(img.w as usize).enumerate() {
        let from = ((y as i32 + edge) * w + edge) as usize * 4;
        for (to, p) in bytes[from..from + row.len() * 4].chunks_exact_mut(4).zip(row) {
            to.copy_from_slice(&p.to_ne_bytes());
        }
    }
    Some(buf)
}

/// Кусок слоя длиной size, растянутого на [at, at + len]: куда его поставить в целых пикселях и какую
/// часть взять, чтобы он лёг точно. Часть не выходит за буфер даже после округления протокола до 1/256
fn span(at: f32, len: f32, size: i32) -> (i32, i32, f64, f64) {
    let (from, to) = (at.ceil(), (at + len).floor().max(at.ceil() + 1.0));
    let k = f64::from(size) / f64::from(len.max(1.0));
    let snap = |v: f64| (v * 256.0).floor() / 256.0;
    let start = snap((f64::from(from - at) * k).clamp(0.0, f64::from(size - 1)));
    let part = snap((f64::from(to - from) * k).min(f64::from(size) - start)).max(1.0 / 256.0);
    (from as i32, (to - from) as i32, start, part)
}

impl App {
    fn scene_layer(&self, parent: &WlSurface, buf: Buffer) -> Option<Layer> {
        let (sub, surf) = self.subcompositor.as_ref()?.create_subsurface(parent.clone(), &self.qh);
        let view = self.viewporter.as_ref()?.get_viewport(&surf, &self.qh, ());
        // мышь — самому экрану редактора
        if let Ok(none) = Region::new(&self.compositor) {
            surf.set_input_region(Some(none.wl_region()));
        }
        buf.attach_to(&surf).ok()?;
        surf.damage_buffer(0, 0, i32::MAX, i32::MAX);
        Some(Layer { surf, sub, view, _buf: buf })
    }

    /// Готовит слои; фон ложится на саму поверхность
    fn scene_layers(&mut self, s: &Surf) -> Option<Layers> {
        let way = self.scene_way(&s.output, (s.w, s.h), s.closing)?;
        let Way { back, desk, side } = way;
        let size = |i: &Img, e: i32| ((i.w + 2 * e) as usize * (i.h + 2 * e) as usize * 4).next_multiple_of(64);
        let mut pool = SlotPool::new(size(&back, 0) + size(&desk, EDGE) + size(&side, 0), &self.shm).ok()?;
        let back = buffer(&mut pool, &back, 0)?;
        let desk = buffer(&mut pool, &desk, EDGE)?;
        let side = buffer(&mut pool, &side, 0)?;
        let top = s.layer.wl_surface();
        let desk = self.scene_layer(top, desk)?;
        let side = self.scene_layer(top, side)?;
        back.attach_to(top).ok()?;
        top.damage_buffer(0, 0, s.w, s.h);
        if let Some(v) = &s.viewport {
            v.set_destination(s.w, s.h);
        }
        Some(Layers { desk, side, _back: back, _pool: pool })
    }

    /// Кадр пути. false — экран рисуется как обычно: стоит, проступает или слои недоступны
    pub(crate) fn scene_glide(&mut self, s: &mut Surf) -> bool {
        if !self.st.animations() || self.subcompositor.is_none() || self.viewporter.is_none() || !self.st.scene.covers() {
            return false;
        }
        let (k, _) = scene::clock(&self.st, s.born, s.closing);
        let on_way = if s.closing { k > scene::FADE } else { k >= scene::FADE && k < 1.0 };
        if !on_way {
            return false;
        }
        let mut k = k;
        if s.layers.is_none() {
            s.layers = self.scene_layers(s);
            if s.layers.is_none() {
                return false;
            }
            // выход ещё не тронулся: подготовка в его время не входит
            if s.closing {
                (s.born, k) = (Instant::now(), 1.0);
            }
        }
        let Some(l) = &s.layers else { return false };
        let (w, h) = (s.w, s.h);
        let (d, slide) = scene::spot(&self.st.scene, (w, h), k, s.closing);
        let (kx, ky) = (d[2] / w as f32, d[3] / h as f32);
        let edge = EDGE as f32;
        let (x, dw, sx, sw) = span(d[0] - edge * kx, d[2] + 2.0 * edge * kx, w + 2 * EDGE);
        let (y, dh, sy, sh) = span(d[1] - edge * ky, d[3] + 2.0 * edge * ky, h + 2 * EDGE);
        l.desk.sub.set_position(x, y);
        l.desk.view.set_source(sx, sy, sw, sh);
        l.desk.view.set_destination(dw, dh);
        l.side.sub.set_position(slide, 0);
        l.desk.surf.commit();
        l.side.surf.commit();
        // дети встают на новое место вместе с этим commit
        let top = s.layer.wl_surface();
        top.frame(&self.qh, top.clone());
        s.layer.commit();
        (s.frame_pending, s.anim, s.dirty, s.drawn) = (true, true, false, 0);
        s.zones.clear();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layer_piece_never_leaves_its_buffer_and_lands_where_asked() {
        for i in 0..4000 {
            let k = i as f32 / 4000.0;
            let (at, len) = (-2.0 + 471.3 * k, 1924.0 - 488.7 * k);
            let (x, n, from, part) = span(at, len, 1924);
            assert!(from >= 0.0 && part > 0.0 && from + part <= 1924.0, "{k}: {from} + {part}");
            assert!(n > 0 && x as f32 >= at && (x + n) as f32 <= at + len + 0.01);
            // начало куска там, где ему и положено на экране
            let back = f64::from(at) + from * f64::from(len) / 1924.0;
            assert!((back - f64::from(x)).abs() < 0.01, "{k}: {back} {x}");
        }
    }
}
