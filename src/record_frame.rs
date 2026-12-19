// Индикатор записи: только за пределами выбранной области, на её мониторе.
// Центр не «закрашен прозрачным» — Wayland-поверхностей там вообще нет.
use crate::app::{App, SKind, State};
use crate::gfx::{C, R};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paint {
    Shade,
    Edge,
}

impl Paint {
    pub fn color(self, st: &State) -> C {
        match self {
            Self::Shade => C::hex(0x000000).alpha(0.27),
            Self::Edge => st.t.ember,
        }
    }
}

// Четыре непересекающиеся полосы; на краю монитора нулевые отбрасываются.
fn ring(outside: R, inside: R) -> [R; 4] {
    [
        R::new(outside.x, outside.y, outside.w, inside.y - outside.y),
        R::new(
            outside.x,
            inside.bottom(),
            outside.w,
            outside.bottom() - inside.bottom(),
        ),
        R::new(outside.x, inside.y, inside.x - outside.x, inside.h),
        R::new(
            inside.right(),
            inside.y,
            outside.right() - inside.right(),
            inside.h,
        ),
    ]
}

fn strips((w, h): (i32, i32), area: R) -> impl Iterator<Item = (Paint, R)> {
    let output = R::new(0, 0, w, h);
    // Два логических пикселя запаса на округление дробного масштаба и фильтр
    // композитора; нечётный кроп кодировщика округляется только внутрь.
    let clear = area.inset(-2).inter(&output);
    let edged = area.inset(-4).inter(&output);
    ring(output, edged)
        .map(|r| (Paint::Shade, r))
        .into_iter()
        .chain(ring(edged, clear).map(|r| (Paint::Edge, r)))
        .filter(|(_, r)| !r.empty())
}

impl App {
    pub(crate) fn record_frame_open(&mut self, out: &str, size: (i32, i32), area: R) {
        for (paint, r) in strips(size, area) {
            let id = self.mk(
                SKind::RecordFrame(paint),
                out,
                Layer::Overlay,
                "hikari-record-frame",
                Anchor::TOP | Anchor::LEFT,
                (r.w, r.h),
                (r.y, 0, 0, r.x),
                -1,
                KeyboardInteractivity::None,
            );
            if let Some(s) = self.surfs.get_mut(&id) {
                s.pass_through(&self.compositor);
            }
        }
        // Плавающий Стоп должен остаться поверх затемнения. record_sync создаст
        // его на прежнем месте, если бар по-прежнему недоступен.
        for id in self.find(&SKind::RecordStop) {
            self.destroy(id);
        }
    }

    pub(crate) fn record_frame_close(&mut self) {
        for paint in [Paint::Shade, Paint::Edge] {
            for id in self.find(&SKind::RecordFrame(paint)) {
                self.destroy(id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ring_only_paints_outside_the_guard_and_without_overdraw() {
        let bounds = R::new(0, 0, 103, 55);
        for x in [0, 1, 21, 100] {
            for y in [0, 1, 13, 52] {
                for area in [R::new(x, y, 3, 3), R::new(x, y, 103 - x, 55 - y)] {
                    let clear = area.inset(-2).inter(&bounds);
                    let edge = area.inset(-4).inter(&bounds);
                    let parts: Vec<_> = strips((103, 55), area).collect();
                    let mut sum = [0; 2];
                    for (i, (paint, r)) in parts.iter().enumerate() {
                        assert_eq!(*r, r.inter(&bounds));
                        assert!(r.inter(&clear).empty());
                        assert!(parts[..i].iter().all(|(_, p)| r.inter(p).empty()));
                        sum[usize::from(*paint == Paint::Edge)] += r.w * r.h;
                    }
                    assert_eq!(
                        sum,
                        [
                            103 * 55 - edge.w * edge.h,
                            edge.w * edge.h - clear.w * clear.h
                        ]
                    );
                }
            }
        }
    }
}
