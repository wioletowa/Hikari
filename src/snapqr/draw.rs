use super::*;
use crate::{
    font::PX,
    gfx::BoxStyle,
    ui::{Act, Cur, Tone, Ui},
};

fn overlap(a: R, b: R) -> bool {
    let r = a.inter(&b);
    r.w > 0 && r.h > 0
}
fn positions(code: R, width: i32, w: i32, h: i32) -> [R; 6] {
    let cx = (code.x + (code.w - width) / 2).clamp(4, (w - width - 4).max(4));
    let cy = (code.y + (code.h - 30) / 2).clamp(4, (h - 34).max(4));
    [
        R::new(cx, code.bottom() + 6, width, 30),
        R::new(cx, code.y - 36, width, 30),
        R::new(code.right() + 6, cy, width, 30),
        R::new(code.x - width - 6, cy, width, 30),
        // Если QR почти во весь экран и снаружи физически нет места,
        // оставим строку у его края, не за монитором и не поверх тулбара.
        R::new(
            cx,
            (code.bottom() - 32).clamp(4, (h - 34).max(4)),
            width,
            30,
        ),
        R::new(cx, (code.y + 2).clamp(4, (h - 34).max(4)), width, 30),
    ]
}
impl Session {
    fn chip(&self, ui: &mut Ui, sel: R, w: i32, h: i32) -> Option<(R, String, [R; 6])> {
        if self.sel != sel || w < 120 || h < 48 {
            return None;
        }
        let hit = self.hits.get(self.index)?;
        let value = if let Some(url) = &hit.link {
            clean(url.0.as_str())
        } else if hit.label == select("Ссылка", "Link") || hit.label == select("Текст", "Text")
        {
            hit.value.clone()
        } else {
            format!("{} · {}", hit.label, hit.value)
        };
        let counter = if self.hits.len() > 1 {
            format!("{}/{} · ", self.index + 1, self.hits.len())
        } else {
            String::new()
        };
        let value = format!("{counter}{value}");
        let controls = if self.hits.len() > 1 { 78 } else { 26 };
        let width = (ui.f.width(PX, &value) + controls + 44).clamp(110, (w - 8).min(510).max(110));
        let code = scaled(hit.rect, self.physical, (w, h));
        Some((code, value, positions(code, width, w, h)))
    }
    pub fn preferred(&self, ui: &mut Ui, sel: R, w: i32, h: i32) -> Option<R> {
        let (_, _, p) = self.chip(ui, sel, w, h)?;
        (p[0].bottom() <= h - 4).then_some(p[0])
    }
    pub fn draw(&self, ui: &mut Ui, out: &str, sel: R, w: i32, h: i32) {
        if self.out != out {
            return;
        }
        let Some((code, value, opts)) = self.chip(ui, sel, w, h) else {
            return;
        };
        let screen = R::new(4, 4, w - 8, h - 8);
        let usable = |r: R| {
            r.inter(&screen) == r
                && !ui
                    .zones
                    .iter()
                    .any(|q| matches!(q.act, Act::SnapBtn(_)) && overlap(r.inset(-2), q.r))
        };
        let Some(panel) = opts.into_iter().find(|r| usable(*r)) else {
            return;
        };
        let t = ui.t;
        if self.hits.len() > 1 {
            let r = code.inset(-2);
            for (x, y, sx, sy) in [
                (r.x, r.y, 1, 1),
                (r.right() - 1, r.y, -1, 1),
                (r.x, r.bottom() - 1, 1, -1),
                (r.right() - 1, r.bottom() - 1, -1, -1),
            ] {
                if !ui.zones.iter().any(|q| q.r.contains(x as f64, y as f64)) {
                    ui.cv
                        .fill(R::new(x + if sx < 0 { -5 } else { 0 }, y, 6, 1), t.ember);
                    ui.cv
                        .fill(R::new(x, y + if sy < 0 { -5 } else { 0 }, 1, 6), t.ember);
                }
            }
        }
        ui.cv
            .pxbox(panel, &BoxStyle::new(t.panel, t.border).shadow(2));
        ui.cv
            .icon_in("qr", R::new(panel.x + 5, panel.y + 1, 19, 28), 2, t.ember);
        let mut right = panel.right() - 3;
        let btn = |end: &mut i32| {
            *end -= 24;
            let r = R::new(*end, panel.y + 3, 24, 24);
            *end -= 2;
            r
        };
        let copy_icon = match self.copied {
            Some(true) => "check",
            Some(false) => "close",
            None => "copy",
        };
        ui.button(
            btn(&mut right),
            "",
            copy_icon,
            Tone::Ghost,
            false,
            true,
            Act::SnapBtn("qr-copy"),
        );
        if self.hits.len() > 1 {
            ui.button(
                btn(&mut right),
                "",
                "right",
                Tone::Ghost,
                false,
                true,
                Act::SnapBtn("qr-next"),
            );
            ui.button(
                btn(&mut right),
                "",
                "left",
                Tone::Ghost,
                false,
                true,
                Act::SnapBtn("qr-prev"),
            );
        }
        let x = panel.x + 28;
        let main = R::new(panel.x + 2, panel.y + 1, (right - panel.x - 3).max(0), 28);
        let text = R::new(x, main.y, (right - x - 2).max(0), main.h);
        let hot = ui.hover(main);
        let link = self.hits[self.index].link.is_some();
        let ink = if link || hot { t.ember } else { t.text };
        ui.cv.text_in(ui.f, PX, text, &value, ink);
        if link {
            let visible = ui.f.width(PX, &value).min(text.w);
            ui.cv
                .fill(R::new(text.x, text.bottom() - 6, visible, 1), ink);
        }
        ui.zone(main, Act::SnapBtn("qr-main"), Cur::Pointer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn directly_below_then_above_or_inside_only_at_edges() {
        let q = R::new(204, 100, 96, 96);
        assert_eq!(positions(q, 232, 640, 360)[0], R::new(136, 202, 232, 30));
        let near = R::new(230, 279, 76, 80);
        let screen = R::new(4, 4, 632, 352);
        let p = positions(near, 210, 640, 360);
        assert_ne!(p[0].inter(&screen), p[0]);
        assert_eq!(p[1].inter(&screen), p[1]);
        let huge = R::new(2, 1, 636, 358);
        let p = positions(huge, 430, 640, 360);
        assert!(!p[..4].iter().any(|r| r.inter(&screen) == *r));
        assert_eq!(p[4].inter(&screen), p[4]);
    }
}
