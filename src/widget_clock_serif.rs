// Часы с засечками: те же крупные цифры и короткая дата над ними, что на экране блокировки. Замок
// берёт отсюда и место, и размер, поэтому при входе часы стоят на месте (lock.rs, Spot).

use crate::app::App;
use crate::font::{Face, Fonts, Kind};
use crate::gfx::{C, R};
use crate::lock::{Spot, DAY};
use crate::ui::Ui;
use std::collections::HashMap;

/// высота цифр в долях кегля
const TALL: f32 = 0.625;

/// где в рамке r встанут цифры, самые крупные для неё
pub(crate) fn place(f: &mut Fonts, r: R, with_date: bool) -> Spot {
    // мерка — самая широкая строка: от минуты к минуте размер не меняется
    let wide = ('0'..='9').max_by_key(|d| crate::lock::clock_w(f, 100, &d.to_string())).unwrap_or('0').to_string();
    let full = crate::lock::clock_w(f, 100, &format!("{0}{0}:{0}{0}", wide)).max(1);
    // цифры стоят на строке шрифта: их низ — на foot кегля ниже середины строки
    let probe = Face { kind: Kind::Num, px: 400 };
    let foot = (f.ascent(probe) as f32 - f.line(probe) as f32 / 2.0) / 400.0;
    let over = if with_date { DAY.1 + DAY.0 / 2.0 } else { TALL - foot };
    let k = (r.w as f32 / full as f32 * 100.0).min(r.h as f32 / (over + foot)) * 0.97;
    let size = (k as i32).clamp(8, 900);
    let k = size as f32;
    let top = r.y as f32 + (r.h as f32 - k * (over + foot)) / 2.0;
    Spot { cx: r.x + r.w / 2, cy: (top + k * over).round() as i32, size }
}

pub(crate) fn draw(ui: &mut Ui, r: R, tm: &crate::clock::Tm, with_date: bool, c: C) {
    let at = place(ui.f, r, with_date);
    if with_date {
        let (face, y) = crate::lock::day_at(at);
        crate::lock::middle(ui, face, at.cx, y, &crate::lock::date(tm), c);
    }
    // как на замке, с нулём впереди: иначе при входе цифры прыгали бы
    let time = hikari_px::time::digits(tm);
    crate::lock::clock(ui, at.cx, at.cy, at.size, &time, c);
}

impl App {
    /// где на каждом мониторе стоят такие часы: самые крупные, если их несколько
    pub(crate) fn widget_clock_spots(&mut self) -> HashMap<String, Spot> {
        let mut all: HashMap<String, Spot> = HashMap::new();
        if !self.st.set.widgets_shown {
            return all;
        }
        for w in self.st.set.widgets.iter().filter(|w| w.on && crate::widgets::is_serif_clock(w)) {
            let Some((out, r)) = self.st.widget_frames.get(&w.id) else { continue };
            let inner = crate::widgets::clock_room(w, *r);
            if inner.empty() {
                continue;
            }
            let at = place(&mut self.res.fonts, inner, w.clock_date());
            let old = all.entry(out.clone()).or_insert(at);
            if at.size > old.size {
                *old = at;
            }
        }
        all
    }
}
