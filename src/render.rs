// Рисование поверхностей шелла: каждая грязная поверхность рисуется заново в логическом холсте,
// при дробном масштабе увеличивается без сглаживания в буфер, размытие и ввод — регионами.
// Кадр, совпавший с уже отданным, композитору не отдаётся (frame_hash).

use crate::app::*;
use crate::gfx::{Canvas, R};
use crate::theme::CLEAR;
use crate::ui::{Act, Ui};
use smithay_client_toolkit::{compositor::Region, shm::slot::SlotPool};
use std::time::Instant;
use wayland_client::protocol::wl_shm;

/// Empty Bluetooth tiles keep the same layer placement, with an explicit
/// empty input region (a null region would intercept the entire surface).
pub(crate) fn widget_input_regions(
    st: &State,
    widget: Option<&crate::config::Widget>,
    frame: R,
    zones: &[crate::ui::Zone],
) -> Vec<R> {
    if widget.is_some_and(|w| crate::widgets::widget_idle_hidden(st, w)) {
        return Vec::new();
    }
    if !st.editing && widget.is_some_and(crate::widget_music_pages::is_dot) {
        return zones.iter().map(|z| z.r.inter(&frame)).filter(|r| !r.empty()).collect();
    }
    let mut all: Vec<R> = (!frame.empty()).then_some(frame).into_iter().collect();
    // над другим виджетом визуализатор пропускает мышь к нему
    if let Some(w) = widget.filter(|w| !st.editing && crate::widget_layout::floats(&w.kind)) {
        if let Some((out, own)) = st.widget_frames.get(&w.id) {
            for (id, (o, r)) in &st.widget_frames {
                if *id != w.id && o == out {
                    let hole = R::new(r.x - own.x + frame.x, r.y - own.y + frame.y, r.w, r.h);
                    all = all.into_iter().flat_map(|a| cut(a, hole)).collect();
                }
            }
        }
    }
    all
}

/// a без дыры b: до четырёх полос вокруг
fn cut(a: R, b: R) -> Vec<R> {
    let b = a.inter(&b);
    if b.empty() {
        return vec![a];
    }
    [
        R::new(a.x, a.y, a.w, b.y - a.y),
        R::new(a.x, b.bottom(), a.w, a.bottom() - b.bottom()),
        R::new(a.x, b.y, b.x - a.x, b.h),
        R::new(b.right(), b.y, a.right() - b.right(), b.h),
    ]
    .into_iter()
    .filter(|r| r.w > 0 && r.h > 0)
    .collect()
}

impl Surf {
    fn clock_paint_origin(&self, rise: i32) -> (i32, i32) {
        let margin = self.pending_margin.and_then(|(x, y, w, h, right, bottom)| {
            let ready = (self.w, self.h) == (w, h)
                || self.pending_at.is_some_and(|t| t.elapsed() >= PENDING_MAX);
            ready.then(|| (if right { x + w - self.w } else { x },
                if bottom { y + h - self.h } else { y }))
        }).unwrap_or(self.margin);
        // Буфер проявляется несколько кадров; считаем по окончательному месту.
        (margin.0, margin.1 + rise)
    }

    pub(crate) fn pass_through(
        &mut self,
        compositor: &smithay_client_toolkit::compositor::CompositorState,
    ) {
        self.input = Some(Vec::new());
        self.apply_input(compositor);
    }

    pub(crate) fn apply_input(
        &mut self,
        compositor: &smithay_client_toolkit::compositor::CompositorState,
    ) {
        if self.input == self.input_set {
            return;
        }
        let surf = self.layer.wl_surface();
        if let Some(rects) = &self.input {
            let Ok(r) = Region::new(compositor) else {
                self.dirty = true;
                return;
            };
            for q in rects {
                r.add(q.x, q.y, q.w, q.h);
            }
            surf.set_input_region(Some(r.wl_region()));
        } else {
            surf.set_input_region(None);
        }
        self.input_set.clone_from(&self.input);
    }
}

impl App {
    /// монитор, закрытый окном на весь экран: стол на нём не рисуется
    pub(crate) fn covered(&self) -> Option<String> {
        self.st.game.fullscreen.then(|| self.focus_out())
    }

    // ── рисование ───────────────────────────────────────────────────────────
    pub fn flush(&mut self) {
        // закрывающееся под закрытым столом кадров не получает: доиграть ему нечем — просто убрать
        self.reap_closing();
        // окно на весь экран (игра): что под ним, не рисуем — останется грязным до выхода из него.
        // Бар и док — рисуем: окно, развёрнутое до краёв, того же размера, но они над ним видны, и
        // без кадров застывали посреди анимации. Под настоящим полноэкранным кадры придержит сам
        // компоновщик. Закрывающееся рисуем всегда, иначе оно не закроется
        let covered = self.covered();
        let under = |s: &Surf| {
            !s.closing
                && covered.as_deref() == Some(s.output.as_str())
                && matches!(s.kind, SKind::Widget(_) | SKind::Wall)
        };
        // всплывашка перерисовывается — значит, её данные поменялись, и размер (строки сетей, устройств,
        // программ трея, время трека) мог тоже; resize_popup ничего не делает, если он тот же
        if self
            .surfs
            .values()
            .any(|s| s.kind == SKind::Popup && s.dirty && !s.closing)
        {
            self.resize_popup();
        }
        if self.st.record.is_some() || self.surfs.values().any(|s| s.kind == SKind::RecordDot) {
            self.record_dot_sync();
        }
        self.viz_due();
        self.expire_holds();
        let frame_waiting = self.record_frame_waiting();
        let mut ids: Vec<u32> = self
            .surfs
            .iter()
            .filter(|(id, s)| {
                s.dirty
                    && s.configured
                    && !s.frame_pending
                    && !under(s)
                    && !(frame_waiting && matches!(s.kind, SKind::RecordFrame(_)))
                    && !self.st.holds.iter().any(|h| h.sid == **id)
                    && !matches!(s.kind, SKind::Snow | SKind::Atmo)
            })
            .map(|(i, _)| *i)
            .collect();
        // обои отложены в копии (wall_park): поверхность обоев ждёт полную картинку
        // атмосфере полная не нужна — пока не заперто: там картинка чёткая
        let soft = self.st.set.wall_air && !self.st.locked;
        if self.st.wall_parked && !soft && ids.iter().any(|i| {
            let s = &self.surfs[i];
            s.kind == SKind::Wall && crate::wall::shared_image(&self.st, &s.output)
        }) {
            self.wall_need();
            ids.retain(|i| {
                let s = &self.surfs[i];
                s.kind != SKind::Wall || !crate::wall::shared_image(&self.st, &s.output)
            });
        }
        if ids.iter().any(|i| self.surfs[i].kind == SKind::EditStage) {
            self.scene_prepare();
        }
        for id in ids {
            let out = self.surfs.get(&id)
                .filter(|s| s.kind == SKind::Wall)
                .map(|s| s.output.clone());
            if out.as_deref().is_some_and(|out| !soft && self.wall_extra_need(out)) {
                continue;
            }
            self.draw(id);
        }
        for i in 0..self.lock_surfs.len() {
            if self.lock_surfs[i].dirty {
                self.draw_lock(i);
            }
        }
        self.record_handoff();
        let _ = self.conn.flush();
    }

    /// монитор готов к следующему кадру эквалайзера. В баре столбики мелкие и чаще стоят на том же
    /// пикселе: тогда бар не рисуется вовсе, только просим следующий кадр
    fn viz_due(&mut self) {
        if !self.surfs.values().any(|s| s.live_due) {
            return;
        }
        let key = self.st.viz_key();
        // под экраном редактора столбиков не видно, а кадры у него отнимают
        let hidden: Vec<String> = self.find(&SKind::EditStage).iter().map(|id| self.surfs[id].output.clone()).collect();
        for s in self.surfs.values_mut() {
            if hidden.contains(&s.output) {
                continue;
            }
            if !std::mem::take(&mut s.live_due) || s.dirty || s.frame_pending {
                continue;
            }
            if s.kind == SKind::Bar && s.live_key == key && self.st.viz_fresh() {
                let surf = s.layer.wl_surface();
                surf.frame(&self.qh, surf.clone());
                surf.commit();
                s.frame_pending = true;
            } else {
                s.dirty = true;
            }
        }
    }

    pub(crate) fn draw(&mut self, id: u32) {
        let Some(mut s) = self.surfs.remove(&id) else {
            return;
        };
        s.dirty = false;
        let wall_startup_before = s.wall_startup;
        if s.fresh {
            s.fresh = false;
            s.born = Instant::now();
        }
        if s.kind == SKind::EditStage {
            // бар и док уезжают вместе со входом, а выезжают, когда стол уже встал на место
            use crate::widget_editor::scene;
            if !s.closing && self.st.scene.under_way() {
                self.edges_go(&s.output, true);
            } else if s.closing && scene::clock(&self.st, s.born, true).0 <= scene::FADE {
                self.edges_go(&s.output, false);
            }
        }
        if s.kind == SKind::EditStage && self.scene_glide(&mut s) {
            self.surfs.insert(id, s);
            return;
        }
        // обои: пиксели нужны один раз
        let scaled = matches!(s.kind, SKind::Dim | SKind::Catcher | SKind::DeskPad | SKind::ShelfCatch)
            || (s.viewport.is_some() && matches!(s.kind, SKind::RecordFrame(_)));
        let (bw, bh) = if scaled { (1, 1) } else { (s.w, s.h) };
        if bw <= 0 || bh <= 0 {
            self.surfs.insert(id, s);
            return;
        }
        // HiDPI: буфер в физических пикселях, холст — логический, потом увеличение. Застывший экран
        // скриншота — не пиксель-арт: буфер логический, растягивает композитор
        let (pw, ph) = if scaled || s.viewport.is_none() || s.scale == 1.0 || s.kind == SKind::Snap
        {
            (bw, bh)
        } else {
            crate::gfx::phys(bw, bh, s.scale)
        };
        // поверхность ещё без размера (до первого configure): пул в 0 байт — ошибка протокола,
        // композитор рвёт соединение со всем шеллом
        if pw <= 0 || ph <= 0 {
            self.surfs.insert(id, s);
            return;
        }
        let up = (pw, ph) != (bw, bh);
        if s.kind == SKind::Desk {
            self.desk_drawn_at = Some(Instant::now());
        }
        // SlotPool выравнивает каждый слот до 64 байт. Два невыровненных
        // кадра могли не поместиться в пул и удвоить его при второй выдаче.
        let need = (pw as usize * ph as usize * 4).next_multiple_of(64);
        let split = matches!(s.kind, SKind::Desk | SKind::Wall);
        if s.pool
            .as_ref()
            // окно сжали (4K → 800×600): пул в разы больше нужного — заново, по размеру
            .is_none_or(|p| p.len() < need || (split && p.len() > need) || p.len() > need * 4)
        {
            let capacity = if split { need } else { need * 2 };
            s.pool = SlotPool::new(capacity, &self.shm).ok();
        }
        let Some(pool) = s.pool.as_mut() else {
            self.surfs.insert(id, s);
            return;
        };
        let before = pool.len();
        let Ok((buffer, bytes)) = pool.create_buffer(pw, ph, pw * 4, wl_shm::Format::Argb8888)
        else {
            self.surfs.insert(id, s);
            return;
        };
        let (out_ptr, out_len) = (bytes.as_mut_ptr() as *mut u32, bytes.len() / 4);
        // Композитор не вернул прежние буферы (окно не на экране — niri не рисует и не отпускает
        // их), а SlotPool растёт под каждый новый кадр. Без предела пул переваливал за 2 ГБ: размер
        // не влезал в int протокола, niri рвал связь «invalid wl_shm_pool size» и падал сам.
        // Кадр пропускаем и ждём frame callback — он придёт, когда поверхность снова покажут.
        // У стола и обоев пулов два и они чередуются: в свободном прежний кадр уже отпущен, так что
        // любой рост там — тот же признак, что композитор буферы не возвращает
        if pool.len() > before && (split || pool.len() > need * 4) {
            drop(buffer);
            let surf = s.layer.wl_surface().clone();
            if !s.frame_pending {
                surf.frame(&self.qh, surf.clone());
                surf.commit();
                s.frame_pending = true;
            }
            s.dirty = true;
            self.surfs.insert(id, s);
            return;
        }
        let mut scratch = std::mem::take(&mut self.scratch);
        let buf: &mut [u32] = if up {
            scratch.clear();
            scratch.resize((bw * bh) as usize, 0);
            &mut scratch
        } else {
            unsafe { std::slice::from_raw_parts_mut(out_ptr, out_len) }
        };
        let ptr = self.ptr.filter(|p| p.0 == id).map(|p| (p.1, p.2));
        let down = self
            .press
            .as_ref()
            .map(|p| p.sid == id && p.button == 0x110)
            .unwrap_or(false);
        let mut done_closing = false;
        let blur: Vec<R>;
        let text_layer;
        // раскрытый островок собирается сам (island::draw_panel): без всплытия и проявления
        let island = s.kind == SKind::Popup && s.anchor_side == "island";
        // OSD въезжает от своего края экрана пружинкой: тоже без проявления
        let slides = s.kind == SKind::Osd && s.anchor_side.starts_with("osd-");
        // панель управления раскрывается шторкой: содержимое стоит, едет только край
        let shade = s.kind == SKind::Popup && s.anchor_side == "shade";
        // редактор и папка раскрываются сами: без всплытия и проявления целиком
        let own = matches!(s.kind, SKind::EditStage | SKind::Folder);
        let rise = match s.kind {
            _ if slides => 0,
            _ if island || s.anchor_side.starts_with("launcher") => 0,
            SKind::Modal | SKind::Popup => 12,
            SKind::Widget(_) => crate::widgets::RISE,
            SKind::Osd => 8,
            SKind::Dock => crate::dock::RISE,
            SKind::Menu => 4,
            _ => 0,
        };
        let (w, h) = (s.w, s.h - rise);
        let (off, off_done) = if matches!(s.kind, SKind::Bar | SKind::Dock) { self.st.edges_off(&s.output) } else { (0.0, true) };
        let (widget, default_shell) = match s.kind {
            SKind::Widget(id) => {
                let widget = self.st.set.widgets.iter().find(|widget| widget.id == id);
                let use_shell = widget.is_some_and(|widget| {
                    crate::widgets::widget_uses_shell_font(widget)
                });
                (widget, use_shell)
            }
            SKind::WallClock => (crate::wallclock::widget(&self.st), false),
            _ => (None, true),
        };
        let clock_ink = if let Some(w) = widget.filter(|w| !s.closing
            && crate::widgets::local_clock_contrast(w, self.st.set.widget_contrast)) {
            let screen = self.output_size(&s.output);
            let origin = s.clock_paint_origin(rise);
            crate::widget_clock_contrast::Source::for_widget(
                &self.st, w, screen, origin, s.kind == SKind::WallClock, &s.clock_ink,
            )
        } else {
            None
        };
        let fonts = self.res.widget_fonts.pick(
            widget, default_shell, self.st.set.font_size,
            &mut self.res.fonts, &mut self.res.wfonts,
        );
        {
            let mut ui = Ui {
                cv: Canvas::new(buf, bw, bh),
                f: &mut *fonts,
                ic: &mut self.res.icons,
                t: self.st.t,
                zones: vec![],
                ptr,
                down,
                anim: false,
                blink: self.st.blink,
                tr: crate::i18n::tr,
            };
            // экран редактора закрашивает себя целиком сам
            if s.kind != SKind::EditStage || !self.st.scene.covers() {
                ui.cv.clear(CLEAR);
            }
            let st = &self.st;
            let paint_started = Instant::now();
            st.viz_live.set(false);
            // появление: проступает и плавно всплывает
            let (k, finished) = match s.kind {
                _ if slides => crate::notif::osd_slide(st, s.born, s.closing),
                _ if shade => crate::ctlpanel::shade_at(st, s.born, s.closing),
                // бар тоже проявляется и рассыпается: смена бар ↔ островок, автоскрытие
                SKind::Modal
                | SKind::Popup
                | SKind::Menu
                | SKind::TaskView
                | SKind::Dim
                | SKind::Catcher
                | SKind::Osd
                | SKind::Widget(_)
                | SKind::Dock
                | SKind::Bar => {
                    let dur = match s.kind {
                        SKind::Bar => 200.0,
                        SKind::Dock => 200.0,
                        SKind::Widget(_) => 320.0,
                        SKind::Menu | SKind::TaskView => 140.0,
                        SKind::Popup | SKind::Osd => 190.0,
                        _ => 230.0,
                    };
                    let (k, fin) = reveal_of(st, &s, dur);
                    (k, fin)
                }
                // ход ровный: разгон и остановку рисует сам экран
                SKind::EditStage => crate::widget_editor::scene::clock(st, s.born, s.closing),
                _ => (1.0, true),
            };
            // лаунчер с выключенными анимациями (launcher.view.animations): сразу целиком
            let (k, finished) =
                if s.anchor_side.starts_with("launcher") && !crate::launcher::view(st).anim {
                    (if s.closing { 0.0 } else { 1.0 }, true)
                } else {
                    (k, finished)
                };
            // островок свернулся сам (island::draw_panel): поверхность уходит без своего растворения
            let (k, finished) = if s.closing && s.kind == SKind::Popup && s.anchor_side == "island"
            {
                (0.0, true)
            } else {
                (k, finished)
            };
            if !finished {
                ui.anim = true;
            }
            if s.closing && finished {
                done_closing = true;
            }
            ui.cv.opacity = if slides || shade || own || island && !s.closing {
                1.0
            } else {
                (0.35 + 0.65 * k).min(1.0)
            };
            ui.cv.oy = rise - ((1.0 - k) * rise as f32).round() as i32;
            // Не повторять текст поверх маски буфера обмена или эффектов.
            ui.cv.text_layer.enabled = up
                && pw > bw
                && finished
                && off == 0.0
                && !s.closing
                && !(s.kind == SKind::Modal && st.modal == Some(Modal::Clipboard));
            // закрывается: последний кадр (снят со всплытием rise) — с тем же погружением
            let snap = s.closing.then(|| s.last.take()).flatten();
            if shade {
                ui.cv.oy = rise;
            }
            if slides {
                (ui.cv.ox, ui.cv.oy) = (crate::notif::osd_place(&s.anchor_side, w, k, snap.is_none()), 0);
            }
            match &s.kind {
                _ if snap.is_some() => {
                    if let Some(img) = &snap {
                        ui.cv.image_scaled(img, R::new(0, -rise, img.w, img.h), 1.0);
                    }
                }
                SKind::Wall => crate::wall::draw(&mut ui, st, &s.output, w, h, &mut s.wall_startup),
                SKind::WallClock =>
                    crate::wallclock::draw_with_clock_contrast(&mut ui, st, w, h, clock_ink.as_ref()),
                // Копию участка обоев над часами не показываем раньше самого изображения.
                SKind::WallObj => {
                    if !self.surfs.values().any(|wall| {
                        wall.kind == SKind::Wall && wall.output == s.output && wall.wall_startup.pending()
                    }) {
                        crate::wallobj::draw(&mut ui, st, w, h);
                    }
                }
                SKind::Bar => s.input = crate::bar::draw(&mut ui, st, &s.output, w, h).map(|r| vec![r]),
                SKind::Shelf => {
                    let input = crate::cardfan::draw(&mut ui, st, &s.output);
                    if st.shelf.open_on(&s.output) {
                        *st.shelf.holes.borrow_mut() = input.clone();
                    }
                    s.input = Some(input);
                }
                SKind::ShelfCatch => s.input = Some(crate::shelf::catch_input(st, w, h)),
                SKind::ShelfEdge => s.input = Some(st.shelf.edges.get(&s.output).cloned().unwrap_or_default()),
                SKind::Dim => {
                    // затемнение цветом фона темы, а не чёрным: стол остаётся виден
                    let a = if st.modal == Some(crate::app::Modal::Walls) {
                        st.set.dim * 0.7
                    } else {
                        st.set.dim
                    };
                    ui.cv.opacity = 1.0;
                    ui.cv.oy = 0;
                    ui.cv.clear(if st.launch_ghost { CLEAR } else { st.t.bg.alpha(a * k) });
                }
                SKind::Catcher => {}
                SKind::Modal => match st.modal {
                    Some(Modal::Power) => crate::power::draw(&mut ui, st, w, h),
                    Some(Modal::Walls) => crate::walls::draw(&mut ui, st, w, h),
                    // Рамка, отступ и область ввода меняются вместе, в одном коммите.
                    Some(Modal::Launcher) if st.launch_ghost => s.input = Some(vec![]),
                    Some(Modal::Launcher) => {
                        let (r, margin) = crate::launcher::draw(&mut ui, st, w);
                        s.input = Some(vec![R::new(r.x, r.y, r.w + 6, r.h + 6)]);
                        if s.margin != margin {
                            s.pending_margin = Some((margin.0, margin.1, w, h, false, false));
                            s.pending_at = Some(Instant::now());
                        }
                    }
                    Some(Modal::Emoji) => {
                        let r = crate::emoji::draw(&mut ui, st, w, h);
                        s.input = Some(vec![R::new(r.x, r.y + ui.cv.oy, r.w + 6, r.h + 6)]);
                    }
                    Some(Modal::Clipboard) => {
                        let r = crate::clipboard::draw(&mut ui, st, w, h);
                        s.input = Some(vec![R::new(r.x, r.y + ui.cv.oy, r.w + 6, r.h + 6)]);
                    }
                    None => {}
                },
                SKind::Settings => crate::setnew::draw(&mut ui, st, w, h),
                SKind::ConfigTest => crate::config_ui::overlay(&mut ui, st, w, h),
                SKind::TaskView => crate::taskview::draw(&mut ui, st, w, h),
                SKind::Tip => crate::privacy::draw_tip(&mut ui, st, w, h),
                SKind::Desk => crate::desk::draw(&mut ui, st, w, h),
                SKind::Info => crate::desk::draw_info(&mut ui, st, w, h),
                SKind::Popup => crate::popups::draw(&mut ui, st, w, h),
                SKind::Menu => s.input = crate::menu::draw(&mut ui, st, w, h).map(|r| vec![r]),
                // ввод — только над живыми карточками: поля под въезд и распадающиеся — насквозь
                SKind::Notifs(lane) => {
                    s.input = Some(crate::notif::draw(&mut ui, st, w, h, *lane).into_iter().collect())
                }
                SKind::NotifSample => crate::notif::draw_test(&mut ui, st, w, h, Instant::now()),
                SKind::Osd => crate::notif::draw_osd(&mut ui, st, w, h),
                SKind::Widget(wid) => {
                    crate::widgets::draw_with_clock_contrast(&mut ui, st, *wid, w, h, clock_ink.as_ref());
                    // Прозрачный запас для подъёма/тени не ловит клики
                    // соседей. Берём смещение текущего (ещё анимированного) кадра.
                    let frame = R::new(ui.cv.ox, ui.cv.oy, (w-4).max(0), (h-4).max(0));
                    s.input = Some(widget_input_regions(st, widget, frame, &ui.zones));
                }
                SKind::EditStage => {
                    crate::widget_editor::scene::draw(&mut ui, st, &s.output, w, h, k, s.closing);
                    // бар и значки не исчезают рывком: в начале слой проступает
                    let a = (k / crate::widget_editor::scene::FADE).min(1.0);
                    if a < 1.0 {
                        ui.cv.fade_all(a);
                    }
                    // картинки готовились в этом кадре: ход начинается после них, а не посреди
                    if st.scene.warmed.take() {
                        s.born = Instant::now();
                    }
                }
                // холст 1×1 растянут на экран: ui.zone обрезал бы зону по нему
                SKind::DeskPad => ui.zones.push(crate::ui::Zone { r: R::new(0, 0, w, h), act: Act::DeskHold, cur: crate::ui::Cur::Default }),
                SKind::Folder => {
                    let (gone, input) = crate::widget_folder::draw_screen(&mut ui, st, w, h);
                    s.input = input;
                    done_closing |= gone;
                }
                // уходящий док (смена размера, скрытие) рисуется без курсора: состояние наведения ведёт
                // только живой, иначе они по очереди сбрасывали бы увеличение
                // область ввода — в координатах поверхности: холст дока сдвинут на всплытие (oy),
                // без сдвига нижние пиксели панели (самое дно экрана при отступе 0) не ловили курсор
                SKind::Dock => {
                    let dragging = crate::dock::draw(&mut ui, st, w, h, !s.closing, &s.zones);
                    // Панель и значки — зоны уже со сдвигом холста. Запас буфера для роста,
                    // тени и подписи пропускает ввод в окно под доком.
                    s.input = Some(if dragging {
                        vec![R::new(0, 0, s.w, s.h)]
                    } else {
                        ui.zones.iter().map(|z| z.r).collect()
                    });
                }
                SKind::DockEdge | SKind::PeekEdge => {}
                SKind::DockDrag => crate::dock::draw_drag(&mut ui, st, w, h),
                // снег рисует себя сам (snow.rs)
                SKind::Snow | SKind::Atmo => {}
                SKind::Annotate => {
                    if let Some(a) = &st.annotate {
                        if !up {
                            crate::annotate::draw_ink(&mut ui.cv, ui.f, a, (1., 1.));
                        }
                        crate::annotate::draw_panel(&mut ui, a, w);
                        s.input = a.input(w);
                    }
                }
                SKind::Snap => crate::snap::draw(&mut ui, st, &s.output, w, h),
                SKind::RecordFrame(paint) => ui.cv.clear(paint.color(st)),
                SKind::RecordDot => s.input = Some(crate::record_dot::draw(&mut ui, st, &s.anchor_side, w, h)),
            }
            // готовый кадр панели — для анимации закрытия (без проявления: оно наложится заново)
            let stable_record_bar = st.record.is_some() && s.kind == SKind::Bar;
            let keep = !s.closing
                && !stable_record_bar
                && st.animations()
                && st.set.anim_close
                && finished
                && matches!(
                    s.kind,
                    SKind::Modal
                        | SKind::Popup
                        | SKind::Menu
                        | SKind::TaskView
                        | SKind::Osd
                        | SKind::Widget(_)
                        | SKind::Dock
                        | SKind::Bar
                );
            if !matches!(s.kind, SKind::Wall | SKind::WallObj) && snap.is_none() {
                crate::debug::overlay(&mut ui, paint_started);
            }
            if keep {
                // в прежний буфер, если размер тот же: без выделения памяти на каждый кадр
                let px = &ui.cv.buf[..(bw * bh) as usize];
                match s.last.as_mut().filter(|l| l.w == bw && l.h == bh) {
                    Some(l) => l.px.copy_from_slice(px),
                    None => {
                        s.last = Some(crate::gfx::Img {
                            w: bw,
                            h: bh,
                            px: px.to_vec(),
                        })
                    }
                }
            }
            if !s.closing && (stable_record_bar || !st.set.anim_close || !st.animations()) {
                s.last = None;
            }
            let replay = snap.is_some();
            if let Some(img) = snap {
                s.last = Some(img);
            }
            if shade && !replay {
                s.shade = st.ctl_shade.get();
            }
            let mut shade_blur = None;
            if shade && k < 1.0 {
                // у закрывающейся — свои размеры: рядом уже может открываться другое окошко
                let up = crate::bar::low(&st.set);
                let r = R::new(s.shade.x, rise + s.shade.y, s.shade.w, s.shade.h);
                let shown = (r.h as f32 * k).round() as i32;
                ui.cv.curtain(r, shown, 38, up);
                // размытие — только под открытой частью. Прежнюю область (blur_set) не трогаем: с ней
                // сравнивается новая, иначе композитор не узнал бы, что она уменьшилась
                let all = if replay { s.blur_set.clone() } else { std::mem::take(&mut ui.cv.blur) };
                shade_blur = Some(crate::ctlpanel::shade_blur(&all, r, shown, up));
            }
            if k < 1.0 && !slides && !shade && !own && !matches!(s.kind, SKind::Dim | SKind::Catcher) && !(island && !s.closing)
            {
                if s.kind == SKind::Bar {
                    // полоса во всю ширину экрана: рост был бы виден как съехавшие края
                    ui.cv.fade_from(k, CLEAR);
                } else {
                    // растёт от своего края: у дока и нижнего бара — снизу
                    let low = s.kind == SKind::Dock || crate::bar::low(&st.set);
                    ui.cv.appear(k, 0.5, if low { 1.0 } else { 0.0 });
                }
            }
            // на время редактора бар и док уезжают за свой край
            if off > 0.0 {
                let dock = s.kind == SKind::Dock;
                let side = if dock { st.set.dock_side.as_str() } else { crate::bar::edge(&st.set) };
                // у дока над панелью запас под рост значков: его не отъезжаем
                let p = if dock { crate::dock::panel(st, w, h) } else { R::new(0, 0, bw, bh) };
                let full = match side {
                    "left" => p.right(),
                    "right" => bw - p.x,
                    "top" => p.bottom() + rise,
                    _ => bh - p.y,
                };
                let d = (full as f32 * off).round() as i32;
                crate::widget_editor::edges::shift(ui.cv.buf, (bw, bh), side, d, (1.0 - off) * 4.0);
                for r in &mut ui.cv.blur {
                    *r = crate::widget_editor::edges::moved(*r, side, d).inter(&R::new(0, 0, bw, bh));
                }
                ui.cv.blur.retain(|r| !r.empty());
            }
            ui.anim |= !off_done;
            // размытие — с первой трети проявления (#18: раньше ждало конца анимации и появлялось
            // рывком): под почти пустыми клетками ещё не нужно, дальше идёт вместе с панелью
            // (прямоугольники размытия сдвигаются с её всплытием); при закрытии гаснет так же
            blur = if !st.set.blur_on() || k < 0.35 && !shade {
                vec![]
            } else if let Some(b) = shade_blur {
                b
            } else if replay {
                // снимок не знает своих областей размытия — прежние, пока панель не погасла
                s.blur_set.clone()
            } else {
                std::mem::take(&mut ui.cv.blur)
            };
            s.zones = std::mem::take(&mut ui.zones);
            s.anim = ui.anim;
            if s.kind == SKind::Bar {
                s.live_key = st.viz_key();
            }
            s.live = st.viz_live.get()
                && !s.closing
                && matches!(s.kind, SKind::Bar | SKind::Popup | SKind::Widget(_));
            text_layer = ui.cv.text_layer;
        }
        // области веера сменились — ловцу щелчков мимо заново обойти их
        if s.kind == SKind::Shelf && s.input != s.input_set {
            self.surfs.values_mut().filter(|c| c.kind == SKind::ShelfCatch).for_each(|c| c.dirty = true);
        }
        // тот же кадр, что уже у композитора (часы без секунд, датчики не сдвинулись): не отдавать —
        // композитору нечего пересобирать. Обои рисуются один раз и так
        let keep_big = (s.anim || s.live) && !matches!(s.kind, SKind::Wall | SKind::Snap);
        let hash = if s.anim
            || done_closing
            || matches!(s.kind, SKind::Wall | SKind::Snap | SKind::Annotate)
        {
            0
        } else {
            frame_hash(buf, [s.w, s.h, pw, ph])
        };
        if hash != 0
            && hash == s.drawn
            && s.input == s.input_set
            && blur == s.blur_set
            && s.pending_margin.is_none()
        {
            drop(buffer);
            // столбики не сдвинулись ни на пиксель: буфер прежний, но следующий кадр нужен
            if s.live {
                let surf = s.layer.wl_surface().clone();
                surf.frame(&self.qh, surf.clone());
                surf.commit();
                s.frame_pending = true;
            }
            self.scratch = if scratch.capacity() > 1 << 20 && !keep_big {
                Vec::new()
            } else {
                scratch
            };
            self.surfs.insert(id, s);
            return;
        }
        s.drawn = hash;
        if up {
            let dst = unsafe { std::slice::from_raw_parts_mut(out_ptr, out_len) };
            text_layer.render(fonts, &mut scratch, (bw, bh), dst, (pw, ph));
            if s.kind == SKind::Annotate {
                if let Some(a) = &self.st.annotate {
                    crate::annotate::draw_ink_scaled(&mut Canvas::new(dst, pw, ph), fonts, a, (bw, bh));
                }
            }
        }
        // большой холст не держим — кроме как на время анимации (HiDPI: ~8 МиБ, которые иначе
        // выделялись бы заново каждый кадр); последний, неподвижный кадр его отпускает. Обои и
        // скриншот — никогда
        self.scratch = if scratch.capacity() > 1 << 20 && !keep_big {
            Vec::new()
        } else {
            scratch
        };
        let surf = s.layer.wl_surface().clone();
        if buffer.attach_to(&surf).is_err() {
            s.wall_startup = wall_startup_before;
            s.drawn = 0;
            s.frame_pending = false;
            s.dirty = true;
            self.surfs.insert(id, s);
            return;
        }
        if let Some(vp) = &s.viewport {
            vp.set_destination(s.w.max(1), s.h.max(1));
        }
        surf.damage_buffer(0, 0, pw, ph);
        // поверхность ввода (заголовки окон: только видимые куски)
        if s.closing {
            s.input = Some(Vec::new());
        }
        s.apply_input(&self.compositor);
        if blur != s.blur_set {
            if let Some(mgr) = &self.fx_mgr {
                let fx =
                    s.fx.get_or_insert_with(|| mgr.get_background_effect(&surf, &self.qh, ()));
                if blur.is_empty() {
                    fx.set_blur_region(None);
                    s.blur_set.clear();
                } else if let Ok(r) = Region::new(&self.compositor) {
                    for q in &blur {
                        r.add(q.x, q.y, q.w, q.h);
                    }
                    fx.set_blur_region(Some(r.wl_region()));
                    s.blur_set = blur;
                } else {
                    s.dirty = true;
                }
            } else {
                s.blur_set = blur;
            }
        }
        let wants_frame = s.anim
            || s.live
            || s.kind == SKind::Wall
            || (s.kind == SKind::Desk && self.st.desk.band.is_some());
        if wants_frame {
            surf.frame(&self.qh, surf.clone());
            s.frame_pending = true;
        }
        if let Some((tx, ty, tw, th, ar, ab)) = s.pending_margin {
            let ready = (s.w, s.h) == (tw, th)
                || s.pending_at.is_some_and(|t| t.elapsed() >= PENDING_MAX);
            // Не ставим буфер прежнего размера в новое место, если tick пришёл
            // раньше configure. Остальные поверхности оставляют свой протокол.
            if ready || !matches!(s.kind, SKind::Widget(_) | SKind::WallClock) {
                let mx = if ar { tx + tw - s.w } else { tx };
                let my = if ab { ty + th - s.h } else { ty };
                if s.margin != (mx, my) {
                    s.layer.set_margin(my, 0, 0, mx);
                    s.margin = (mx, my);
                    self.conn.display().sync(&self.qh, (id, mx, my));
                }
            }
            if ready {
                s.pending_margin = None;
                s.pending_at = None;
            }
        }
        s.layer.commit();
        // нарисованный кадр сменил слои пути
        s.layers = None;
        if std::mem::take(&mut s.kb_later) && !s.closing {
            use smithay_client_toolkit::shell::wlr_layer::KeyboardInteractivity;
            s.layer.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
            s.layer.commit();
        }
        if split {
            // Пока композитор держит один буфер, его memfd остаётся целиком.
            // Чередуем два пула, чтобы отпустить предыдущий независимо.
            std::mem::swap(&mut s.pool, &mut s.presented_pool);
        }
        // обои рисуются один раз: буфер у композитора, свой не держим. Пока идёт смена обоев,
        // кадры нужны дальше — буфер остаётся до последнего
        if s.kind == SKind::Wall {
            s.release_pool = !s.anim;
            if wall_startup_before.pending() && !s.wall_startup.pending() {
                if let Some(obj) = self.find_on(&SKind::WallObj, &s.output) {
                    self.mark(obj);
                }
            }
        }
        // карточка папки появилась или вернулась на место: папке под ней исчезнуть или показаться
        let folder = (s.kind == SKind::Folder).then(|| self.st.folder.as_ref().map(|o| (o.id, o.over.get()))).flatten();
        if let Some((id, _)) = folder.filter(|f| s.folder_over != f.1) {
            self.dirty(&SKind::Widget(id));
        }
        s.folder_over = folder.is_some_and(|f| f.1);
        let drawn_kind = (!s.closing).then(|| (s.kind.clone(), s.output.clone(), s.w, s.h));
        self.surfs.insert(id, s);
        if let Some((k, out, w, h)) = drawn_kind {
            self.release_holds(&k, &out, w, h);
        }
        if done_closing {
            // Как и при немедленном закрытии, освободить Wayland-объекты и захват мыши.
            let folder = self.surfs.get(&id).is_some_and(|s| s.kind == SKind::Folder);
            self.destroy(id);
            if folder {
                self.st.folder = None;
            }
        }
    }
}

/// отпечаток кадра: размер и пиксели (FNV по 64-битным словам — на бар ~30 мкс)
fn frame_hash(px: &[u32], dims: [i32; 4]) -> u64 {
    // FNV-1a по 8-байтным словам, а не по байтам: кадр — сотни килобайт, умножений в 8 раз меньше
    let mut h = hikari_px::FNV0;
    let mut eat = |v: u64| h = (h ^ v).wrapping_mul(0x0000_0100_0000_01b3);
    for d in dims {
        eat(d as u32 as u64);
    }
    let mut it = px.chunks_exact(2);
    for c in &mut it {
        eat(c[0] as u64 | (c[1] as u64) << 32);
    }
    for c in it.remainder() {
        eat(*c as u64);
    }
    h | 1
}

pub fn reveal_of(st: &State, s: &Surf, dur_ms: f32) -> (f32, bool) {
    if !st.animations() {
        return (if s.closing { 0.0 } else { 1.0 }, true);
    }
    reveal_at(&st.set, s.born, s.closing, dur_ms)
}

/// то же по времени начала: и для частей поверхности (карточки уведомлений)
pub fn reveal_at(
    set: &crate::config::Settings,
    born: Instant,
    closing: bool,
    dur_ms: f32,
) -> (f32, bool) {
    if !set.anim() {
        return (if closing { 0.0 } else { 1.0 }, true);
    }
    // закрытие быстрее открытия
    let dur = dur_ms * set.anim_speed.max(0.1) * crate::debug::slow() * if closing { 0.7 } else { 1.0 };
    reveal_timed(born, closing, dur)
}

/// Общая кривая проявления; длительность в миллисекундах уже рассчитана вызывающим кодом.
pub(crate) fn reveal_timed(born: Instant, closing: bool, dur_ms: f32) -> (f32, bool) {
    let t = (born.elapsed().as_secs_f32() * 1000.0 / dur_ms).min(1.0);
    // открытие: быстро и мягко садится (ease-out cubic); закрытие: разгоняется (ease-in)
    let k = if closing {
        1.0 - t * t
    } else {
        1.0 - (1.0 - t).powi(3)
    };
    (k, t >= 1.0)
}

impl App {
    /// поверхность kind нарисовала кадр: кто ждал её — убрать или усыпить. Часы за объектом
    /// считаются заменой, только когда нарисованы своего размера, а не спящей точкой
    fn release_holds(&mut self, k: &SKind, out: &str, w: i32, h: i32) {
        if !self.st.holds.iter().any(|x| &x.wait == k) {
            return;
        }
        if *k == SKind::WallClock {
            let r = self.st.wclock.rect;
            if (w, h) != (r.w, r.h) || r.w <= 1 {
                return;
            }
        }
        let surfs = &self.surfs;
        let (done, keep): (Vec<Hold>, Vec<Hold>) = std::mem::take(&mut self.st.holds)
            .into_iter()
            .partition(|x| &x.wait == k && surfs.get(&x.sid).is_none_or(|s| s.output == out));
        self.st.holds = keep;
        for x in done {
            self.finish_hold(x);
        }
    }

    /// замена так и не нарисовалась (нет её или ждём слишком долго) — не держать
    fn expire_holds(&mut self) {
        if self.st.holds.is_empty() {
            return;
        }
        let surfs = &self.surfs;
        let (done, keep): (Vec<Hold>, Vec<Hold>) = std::mem::take(&mut self.st.holds)
            .into_iter()
            .partition(|x| {
                !surfs.contains_key(&x.sid)
                    || x.since.elapsed() >= HOLD_MAX
                    || !surfs.values().any(|s| s.kind == x.wait && !s.closing)
            });
        self.st.holds = keep;
        for x in done {
            self.finish_hold(x);
        }
    }

    fn finish_hold(&mut self, x: Hold) {
        if x.destroy {
            self.destroy(x.sid);
        } else {
            self.sleep_surface(x.sid);
        }
    }

    /// держать поверхность sid с последним кадром, пока wait не нарисуется; потом — убрать
    pub fn retire(&mut self, sid: u32, wait: SKind) {
        let Some(s) = self.surfs.get_mut(&sid) else {
            return;
        };
        s.closing = true;
        s.dirty = false;
        s.layer
            .set_keyboard_interactivity(smithay_client_toolkit::shell::wlr_layer::KeyboardInteractivity::None);
        s.pass_through(&self.compositor);
        s.layer.commit();
        self.st.holds.retain(|x| x.sid != sid);
        self.st.holds.push(Hold {
            sid,
            wait,
            destroy: true,
            since: Instant::now(),
        });
    }

    /// усыпить часы или слой объекта: точка 1×1 без картинки. Поверхность остаётся на своём месте
    /// в стопке слоя обоев — проснувшись, она не требует пересоздавать стол, снег и сетку
    pub fn sleep_surface(&mut self, sid: u32) {
        let Some(s) = self.surfs.get_mut(&sid) else {
            return;
        };
        if (s.w, s.h) == (1, 1) {
            return;
        }
        s.layer.set_size(1, 1);
        s.layer.commit();
        s.dirty = true;
    }
}
