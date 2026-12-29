// Открытие и закрытие панелей шелла: модальные (питание, настройки, ответ, выбор обоев),
// всплывашки бара и пиксельное меню.

use crate::app::*;
use crate::gfx::R;
use crate::{menu, net, popups};

use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};

impl App {
    // ── модальные панели: питание, ответ, выбор обоев ───────────────────────
    pub fn toggle_modal(&mut self, m: Modal) {
        if self.st.locked {
            return;
        }
        let same = self.st.modal == Some(m);
        self.close_all();
        if same {
            return;
        }
        let out = self.focus_out();
        let (w, h) = match m {
            Modal::Power => crate::power::SIZE,
            Modal::Reply => crate::reply::SIZE,
            Modal::Walls => crate::walls::SIZE,
            Modal::Launcher => crate::launcher::size(&self.st),
            Modal::Clipboard => (0, 0),
            Modal::Emoji => crate::emoji::size(),
        };
        self.st.modal = Some(m);
        match m {
            Modal::Power => self.st.power_cur = 0,
            Modal::Reply | Modal::Walls | Modal::Launcher | Modal::Clipboard | Modal::Emoji => {}
        }
        if m == Modal::Clipboard {
            // как в Vortex: без затемнения, щелчок мимо закрывает; бар не перекрывает (зона 0)
            self.mk_catcher_on(&out, Layer::Overlay);
            let (anchor, size, margin) = crate::clipboard::geometry(&self.st);
            self.mk(
                SKind::Modal,
                &out,
                Layer::Overlay,
                "hikari-clipboard",
                anchor,
                size,
                margin,
                0,
                KeyboardInteractivity::Exclusive,
            );
            return;
        }
        if m == Modal::Launcher {
            // как Spotlight: без затемнения, щелчок мимо закрывает; на четверти высоты сверху
            self.mk_catcher_on(&out, Layer::Overlay);
            let (x, y, saved) = self.launcher_place(&out);
            let g = self.launcher_geometry(&out, x, y);
            let id = self.mk(
                SKind::Modal,
                &out,
                Layer::Overlay,
                "hikari-launcher",
                Anchor::TOP | Anchor::LEFT,
                (w, g.height),
                (g.top, 0, 0, x),
                -1,
                KeyboardInteractivity::Exclusive,
            );
            if let Some(s) = self.surfs.get_mut(&id) {
                s.anchor_side = if saved {
                    "launcher-free".into()
                } else {
                    "launcher".into()
                };
            }
            return;
        }
        self.mk(
            SKind::Dim,
            &out,
            Layer::Overlay,
            "hikari-dim",
            Anchor::all(),
            (0, 0),
            (0, 0, 0, 0),
            -1,
            KeyboardInteractivity::None,
        );
        self.mk(
            SKind::Modal,
            &out,
            Layer::Overlay,
            match m {
                Modal::Power => "hikari-power",
                Modal::Reply => "hikari-reply",
                Modal::Walls | Modal::Launcher | Modal::Clipboard | Modal::Emoji => "hikari-walls",
            },
            Anchor::empty(),
            (w, h + 12),
            (0, 0, 0, 0),
            -1,
            KeyboardInteractivity::Exclusive,
        );
    }

    /// тащим настройки за заголовок: окно открывается по центру (без якоря), при первом сдвиге
    /// получает якорь сверху слева и дальше едет полями. Заголовок не уходит за край экрана
    pub fn modal_drag(&mut self, sid: u32, dx: f64, dy: f64) {
        let Some((w, h, out)) = self.surfs.get(&sid).map(|s| (s.w, s.h, s.output.clone())) else {
            return;
        };
        let (ow, oh) = self.output_size(&out);
        let at = self.modal_at.filter(|m| m.0 == sid).map(|m| m.1);
        let start = *self
            .mdrag
            .get_or_insert(at.unwrap_or(((ow - w) / 2, (oh - h) / 2)));
        let nx = (start.0 + dx.round() as i32).clamp(80 - w, ow - 80);
        let ny = (start.1 + dy.round() as i32).clamp(0, (oh - 40).max(0));
        if at.is_none() {
            if let Some(s) = self.surfs.get(&sid) {
                s.layer.set_anchor(Anchor::TOP | Anchor::LEFT);
            }
        }
        self.modal_at = Some((sid, (nx, ny)));
        self.move_surface(sid, nx, ny);
    }

    pub fn close_modal(&mut self) {
        if self.st.modal.is_none() {
            return;
        }
        {
            use crate::bars::Bar;
            [Bar::Walls, Bar::Emoji, Bar::Clip, Bar::Launch].into_iter().for_each(|b| self.st.bars.fresh(b));
        }
        self.st.drop = None;
        // следующее окно снова откроется по центру
        self.modal_at = None;
        if self.st.modal == Some(Modal::Walls) {
            self.walls_free();
        }
        if matches!(
            self.st.modal,
            Some(Modal::Launcher | Modal::Clipboard | Modal::Emoji)
        ) {
            match self.st.modal {
                Some(Modal::Launcher) => self.launcher_closed(),
                Some(Modal::Emoji) => self.emoji_closed(),
                _ => self.clip_closed(),
            }
            if self.st.menu.is_none() && self.st.popup.is_none() {
                self.close_kind(&SKind::Catcher);
            }
        }
        if std::mem::take(&mut self.st.walls_anchored)
            && self.st.menu.is_none()
            && self.st.popup.is_none()
        {
            self.close_kind(&SKind::Catcher);
        }
        // код выбора обоев велик, а нужен изредка: через полминуты — из памяти. После
        // частых окон — нет: выгрузка задевает и горячий код (бар, тик), а он
        // тут же читается с диска обратно
        if self.st.modal == Some(Modal::Walls) {
            self.shed_at = Some(std::time::Instant::now() + std::time::Duration::from_secs(30));
        }
        self.st.modal = None;
        self.st.field_focus = None;
        self.close_kind(&SKind::Modal);
        self.close_kind(&SKind::Dim);
    }

    // ── всплывашки бара ─────────────────────────────────────────────────────
    /// всплывашка бара; at — точка на мониторе у модуля, который её открыл (x — середина у верхнего и
    /// нижнего бара, y — у бокового)
    pub fn open_popup(&mut self, kind: &'static str, out: &str, at: (i32, i32)) {
        // у вентилятора своего окошка больше нет: он в «системе»
        let kind = if kind == "fan" { "sys" } else { kind };
        let kind = if crate::control::OLD_PAGES || !crate::control::is_tab(kind) || crate::barpop::has(kind) {
            kind
        } else {
            "control"
        };
        // Wallhaven — вкладка окна обоев
        if kind == "wallhaven" {
            if crate::features::WALLHAVEN {
                self.walls_at(out, at, true);
            }
            return;
        }
        if kind == "bat" && self.st.sys.bat.is_none() && self.st.profiles.is_none() {
            return;
        }
        if kind == "cal" { self.record_find_drafts(); }
        // островок ещё сворачивается — довернуть сразу: щелчок по нему раскроет заново
        if self.st.island.closing.is_some() {
            self.close_popup_now();
        }
        if !crate::features::popup_on(kind) {
            return;
        }
        let same = self.st.popup_is(kind);
        // панель уже открыта на другой вкладке: переключить на месте — размер у всех один
        // главная панели — своего размера: в ней и из неё не переключиться на месте
        let (kind_main, at) = if kind == "control" && !crate::bar::vert(&self.st.set) {
            // как шторка: у правого края; кнопку поставили слева или в середину — под ней
            let near = |l: &[String]| l.iter().any(|m| m == crate::status::ID);
            let own = near(&self.st.set.bar_left) || near(&self.st.set.bar_center);
            (true, (if own { at.0 } else { self.output_size(out).0 }, at.1))
        } else {
            (kind == "control", at)
        };
        if kind_main || crate::barpop::has(kind) {
            let (bt, _, bb, _) = self.bar_reserve(out);
            self.st.ctl_room = self.output_size(out).1 - bt - bb - 24;
            self.st.ctl_edit = None;
            self.st.ctl_fill.set([None; 2]);
            self.st.ctl_bt = Default::default();
            self.st.ctl_quick = Default::default();
            self.st.ctl_anim = Default::default();
            self.st.note_list = Default::default();
            self.st.ctl_anim.opened = Some(std::time::Instant::now());
        }
        // страницы прежней панели менялись на месте; новые окошки — каждое своё: прежнее закрыть,
        // это открыть
        if crate::control::OLD_PAGES
            && !same
            && crate::control::is_tab(kind)
            && self
                .st
                .popup
                .as_ref()
                .is_some_and(|p| crate::control::is_tab(p.kind) && p.out == out)
        {
            self.switch_tab(kind);
            return;
        }
        // другая всплывашка вместо раскрытого островка: островок уходит сразу — сворачиваться
        // ему было бы нечем (одна всплывашка на шелл, его поверхность нарисовала бы чужую)
        if !same && self.st.popup_is("island") {
            self.close_popup_now();
        } else {
            self.close_popup();
        }
        self.close_menu();
        if same {
            return;
        }
        self.close_modal();
        // всплывашка встаёт на место полки и забрала бы её щелчки
        if self.st.shelf.open_on(out) {
            self.shelf_close();
        }
        self.st.popup = Some(Popup {
            kind,
            out: out.into(),
        });
        self.popup_opened(kind);
        let (w, h) = popups::size(kind, &self.st);
        let (ow, _) = self.output_size(out);
        if kind == "island" {
            // раскрытый островок — поверх свёрнутого, вниз от верхнего края
            self.mk_catcher_on(out, self.bar_layer());
            self.st.island.open_at = Some(std::time::Instant::now());
            self.st.island.live = None;
            self.st.island.leave = None;
            self.st.island.big = None;
            // у своего края, посередине вдоль него
            let (m, _, _) = crate::bar::geo(&self.st.set, ow);
            let oh = self.output_size(out).1;
            let (x, y) = match crate::island::edge(&self.st.set) {
                crate::island::Edge::Top => ((ow - w) / 2, m),
                crate::island::Edge::Bottom => ((ow - w) / 2, oh - m - h),
            };
            let id = self.mk(
                SKind::Popup,
                out,
                self.bar_layer(),
                "hikari-island",
                Anchor::TOP | Anchor::LEFT,
                (w, h),
                (y, 0, 0, x),
                -1,
                KeyboardInteractivity::OnDemand,
            );
            if let Some(s) = self.surfs.get_mut(&id) {
                s.anchor_side = "island".into();
            }
            self.dirty(&SKind::Bar);
            return;
        }
        self.popup_at = at;
        let (layer, kb) = self.popup_layer(kind);
        self.mk_catcher_on(out, layer);
        // видимый край — в 6 px от бара (где бы он ни был); содержимое всплывашки внутри
        // поверхности опущено на высоту подъёма (12), поэтому сама поверхность — выше.
        // Бар снизу — всплывашка над ним: низ содержимого и есть низ поверхности
        let low = self.bar_reserve_bottom(out);
        let (x, y) = self.bar_beside(out, at, w, h, 6);
        let (anchor, margin) = if low > 0 {
            (Anchor::BOTTOM | Anchor::LEFT, (0, 0, low + 6, x))
        } else {
            (Anchor::TOP | Anchor::LEFT, ((y - 12).max(0), 0, 0, x))
        };
        let id = self.mk(
            SKind::Popup,
            out,
            layer,
            "hikari-popup",
            anchor,
            (w, h + 12),
            margin,
            -1,
            kb,
        );
        // верх поверхности на мониторе: от него меню трея во всплывашке ищет свою строку
        if let Some(s) = self.surfs.get_mut(&id) {
            s.margin = (x, y - 12);
            s.applied = s.margin;
            if kind_main || crate::barpop::has(kind) {
                s.anchor_side = "shade".into();
            }
        }
    }

    /// слой и клавиатура всплывашки. Калькулятор зовут и хоткеем поверх игры или видео: слой выше
    /// полноэкранных окон, и клавиатура сразу его — цифры без щелчка. Всплывашки поднятого бара
    /// (peek.rs) — тоже поверх, но клавиатуру не забирают
    fn popup_layer(&self, kind: &str) -> (Layer, KeyboardInteractivity) {
        if kind == "calc" {
            (Layer::Overlay, KeyboardInteractivity::Exclusive)
        } else {
            (self.bar_layer(), KeyboardInteractivity::OnDemand)
        }
    }

    /// всплывашка этого вида только что показана (или панель переключилась на эту вкладку)
    fn popup_opened(&mut self, kind: &'static str) {
        // модули бара рисуют, открыта ли их всплывашка (стрелка трея, календарь)
        self.dirty(&SKind::Bar);
        match kind {
            "bat" => self.battery_refresh(),
            "control" => {
                net::refresh_bt(self.tx.clone());
            }
            "net" => {
                self.st.wifi_target.clear();
                self.st.wifi_pass.clear();
                self.st.field_focus = None;
                net::refresh_wifi(self.tx.clone())
            }
            "bt" => {
                self.bt_unfold();
                net::refresh_bt(self.tx.clone())
            }
            "cal" => {
                // уведомления показаны — прочитано; карточки поверх окошка не нужны
                self.st.notifs.seen = Some(std::time::Instant::now());
                self.notifs_to_panel();
                self.st.cal_month = 0;
                self.st.pop = Default::default();
                self.st.notif_scroll = 0;
                self.st.bars.fresh(crate::bars::Bar::Notifs);
                self.st.cal_pick = None;
            }
            "fan" => self.st.fan.sample(),
            "sys" => {
                // замер вне очереди сдвинул бы график: только если истории ещё нет
                if self.st.fan.h_pct.v.is_empty() {
                    self.st.fan.sample();
                }
                self.st.procs.sample()
            }
            crate::screen_time_ui::KIND => {
                self.screen_time_tick(std::time::Instant::now());
            }
            _ => {}
        }
        self.viz_sync();
    }

    /// вкладка панели управления: окно то же, меняется только содержимое
    pub fn switch_tab(&mut self, kind: &'static str) {
        let Some(p) = self.st.popup.as_mut() else {
            return;
        };
        if !crate::control::OLD_PAGES || p.kind == kind || !crate::control::is_tab(p.kind) {
            return;
        }
        if kind == "control" || p.kind == "control" {
            let out = p.out.clone();
            let at = self.popup_at;
            self.close_popup_now();
            self.open_popup(kind, &out, at);
            return;
        }
        p.kind = kind;
        self.wifi_qr_clear();
        // на калькуляторе клавиатура — его сразу, на остальных — по щелчку
        let kb = if kind == "calc" {
            KeyboardInteractivity::Exclusive
        } else {
            KeyboardInteractivity::OnDemand
        };
        for s in self
            .surfs
            .values_mut()
            .filter(|s| s.kind == SKind::Popup && !s.closing)
        {
            s.layer.set_keyboard_interactivity(kb);
            s.layer.commit();
        }
        self.st.drop = None;
        self.st.field_focus = None;
        self.popup_opened(kind);
        self.dirty(&SKind::Popup);
    }

    pub fn resize_popup(&mut self) {
        let Some(p) = &self.st.popup else { return };
        let (w, h) = popups::size(p.kind, &self.st);
        // у всплывашек сверху запас на всплытие (12 px); раскрытый островок не всплывает
        let h = h + if p.kind == "island" { 0 } else { 12 };
        // у бокового бара всплывашка прибита к верху: выросшая встаёт заново напротив модуля
        let side = p.kind != "island" && crate::bar::vert(&self.st.set);
        let at = self.popup_at;
        let place = |app: &Self, out: &str| app.bar_beside(out, at, w, h - 12, 6);
        let places: Vec<(u32, (i32, i32))> = self
            .surfs
            .iter()
            .filter(|(_, s)| side && s.kind == SKind::Popup && !s.closing)
            .map(|(id, s)| (*id, place(self, &s.output)))
            .collect();
        for (id, s) in self.surfs.iter_mut() {
            if s.kind == SKind::Popup && !s.closing && (s.w != w || s.h != h) {
                s.layer.set_size(w as u32, h as u32);
                if let Some((_, (x, y))) = places.iter().find(|p| p.0 == *id) {
                    s.layer.set_margin(y - 12, 0, 0, *x);
                    s.margin = (*x, y - 12);
                    s.applied = s.margin;
                }
                s.layer.commit();
            }
        }
    }

    pub fn close_popup(&mut self) {
        // раскрытый островок сворачивается сам: края рассыпаются до свёрнутой полосы
        // (island::draw_panel), поверхность уходит потом (island_tick)
        if self.st.popup_is("island") && self.st.animations() {
            if self.st.island.closing.is_none() {
                self.st.island.closing = Some(std::time::Instant::now());
                // меню трея из островка уходит вместе с ним
                self.close_menu();
                self.st.drop = None;
                self.st.field_focus = None;
                if self.st.menu.is_none() {
                    self.close_kind(&SKind::Catcher);
                }
                self.dirty(&SKind::Popup);
            }
            return;
        }
        self.close_popup_now();
    }

    /// закрыть всплывашку сразу, без своего сворачивания островка
    pub fn close_popup_now(&mut self) {
        self.wifi_qr_clear();
        self.st.island.closing = None;
        self.st.ctl_edit = None;
        if self.st.popup.take().is_some() {
            self.st.drop = None;
            self.dirty(&SKind::Bar);
            self.st.field_focus = None;
            self.close_kind(&SKind::Popup);
            if self.st.menu.is_none() {
                self.close_kind(&SKind::Catcher);
            }
            self.viz_sync();
        }
    }

    /// убрать всплывашку без анимации: дальше снимок экрана, и уходящая панель попала бы в кадр
    pub(crate) fn drop_popup(&mut self) {
        // закрывающуюся find уже не отдаёт
        let ids = self.find(&SKind::Popup);
        self.close_popup_now();
        for id in ids {
            self.destroy(id);
        }
    }

    /// прозрачный ловец кликов мимо всплывашки (бар остаётся живым)
    pub fn mk_catcher(&mut self, out: &str) {
        self.mk_catcher_on(out, Layer::Top);
    }

    /// ловец на своём слое: над полноэкранным окном — Overlay, как и всплывашка
    pub fn mk_catcher_on(&mut self, out: &str, layer: Layer) {
        if self.find(&SKind::Catcher).is_empty() {
            let id = self.mk(
                SKind::Catcher,
                out,
                layer,
                "hikari-catch",
                Anchor::all(),
                (0, 0),
                (0, 0, 0, 0),
                -1,
                KeyboardInteractivity::None,
            );
            // ловит всё, кроме самого бара: бар живой, а поля вокруг плавающего — нет
            let (w, h) = self.output_size(out);
            let mut rs = vec![R::new(0, 0, w, h)];
            // поверхность бара как она есть (сверху, снизу, сбоку — островок): вокруг неё четыре куска
            if let Some(b) = self
                .find_on(&SKind::Bar, out)
                .and_then(|id| self.surfs.get(&id))
                .map(|s| R::new(s.margin.0, s.margin.1, s.w, s.h))
            {
                rs = vec![
                    R::new(0, 0, w, b.y),
                    R::new(0, b.y, b.x, b.h),
                    R::new(b.right(), b.y, w - b.right(), b.h),
                    R::new(0, b.bottom(), w, h - b.bottom()),
                ];
                rs.retain(|r| r.w > 0 && r.h > 0);
            }
            if let Some(s) = self.surfs.get_mut(&id) {
                s.input = Some(rs);
            }
        }
    }

    // ── меню ────────────────────────────────────────────────────────────────
    pub fn open_menu(&mut self, mut m: menu::MenuState) {
        self.close_menu();
        let out = m.output.clone();
        let (ow, oh) = self.output_size(&out);
        let (bt, br, bb, bl) = self.bar_reserve(&out);
        if m.panel.is_some(){m.nav.height=(oh-bt-bb-16).max(1);}
        let (w, h) = menu::size(&m, &mut self.res.fonts);
        // бар не закрываем ни с какого края
        let x = m.x.clamp(bl + 4, (ow - br - w - 8).max(bl + 4));
        // над точкой (из списка трея) — низ меню у курсора
        let y = if m.above { m.y - h } else { m.y };
        let y = y.clamp(bt + 4, (oh - h - 8 - bb).max(bt + 4));
        m.last = Some((w, h));
        self.st.menu = Some(m);
        self.mk_catcher(&out);
        let id = self.mk(
            SKind::Menu,
            &out,
            Layer::Overlay,
            "hikari-menu",
            Anchor::TOP | Anchor::LEFT,
            (w, h + 4),
            (y, 0, 0, x),
            -1,
            KeyboardInteractivity::OnDemand,
        );
        // откуда тащить окно настроек виджета за шапку (Act::EditBarDrag)
        if let Some(s) = self.surfs.get_mut(&id) {
            s.margin = (x, y);
            s.applied = (x, y);
        }
    }
    pub fn close_menu(&mut self) {
        if matches!(self.st.field_focus, Some("w_hex" | "w_font_search" | "w_photo_minutes")) {
            self.st.field_focus = None;
        }
        if self.st.menu.take().is_some() {
            self.close_kind(&SKind::Menu);
            if self.st.popup.is_none() {
                self.close_kind(&SKind::Catcher);
            }
        }
    }
}
