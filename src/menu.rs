// Меню у курсора: меню трея (dbusmenu, по уровням), меню окна (свернуть,
// во весь экран, плавающим, поверх всех…), меню виджета в режиме расстановки.

use crate::app::{App, SKind, State};
use crate::font::{px, Fonts, PX};
use crate::gfx::{BoxStyle, R};
use crate::ctlpanel::{blob, icon_mid};
use crate::theme::{CLEAR, WHITE};
use crate::ui::{Act, Cur, Ui};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};

#[derive(Clone, Debug, PartialEq)]
pub enum MAct {
    Win(u64, &'static str),
    Tray(String, String, i32),
    Widget(u32, &'static str, String),
    WidgetDel(u32),
    WidgetPlugin(String),
    WidgetSpan(u32, crate::widget_layout::Span),
    WidgetPlace(u32),
    /// редактор виджетов: сразу добавить экземпляр из каталога
    WidgetAdd(&'static str),
    MoveToWs(u64, u64),
    Dock(String, &'static str),
    /// смешанный трей: закрепить или открепить программу (ключ — popups::tray_key)
    TrayPin(String),
    /// список трея из островка: открыть программу, как щелчком по значку
    TrayOpen(String),
    /// рабочий стол: действие и его довесок (команда «открыть в»)
    Desk(&'static str, String),
}

#[derive(Clone, Debug, Default)]
pub struct MItem {
    pub label: String,
    pub icon: String,
    pub check: Option<bool>,
    pub enabled: bool,
    pub sep: bool,
    pub danger: bool,
    pub act: Option<MAct>,
    pub children: Vec<MItem>,
    /// заголовок раздела (не нажимается)
    pub head: bool,
    /// строка вариантов в ряд: подпись, действие, выбран ли
    pub chips: Vec<(String, MAct, bool)>,
    /// меню не закрывается после нажатия (настройки виджета: правишь — и сразу видно)
    pub keep: bool,
}

impl MItem {
    pub fn new(label: &str, icon: &str, act: MAct) -> MItem {
        MItem {
            label: label.into(),
            icon: icon.into(),
            enabled: true,
            act: Some(act),
            ..Default::default()
        }
    }
    pub fn sep() -> MItem {
        MItem {
            sep: true,
            ..Default::default()
        }
    }
    pub fn check(mut self, on: bool) -> MItem {
        self.check = Some(on);
        self
    }
    pub fn danger(mut self) -> MItem {
        self.danger = true;
        self
    }
    pub fn head(label: &str) -> MItem {
        MItem {
            label: label.into(),
            head: true,
            ..Default::default()
        }
    }
    /// строка вариантов: label слева, варианты — кнопками справа
    pub fn chips(label: &str, chips: Vec<(String, MAct, bool)>) -> MItem {
        MItem {
            label: label.into(),
            enabled: true,
            chips,
            keep: true,
            ..Default::default()
        }
    }
    pub fn keep(mut self) -> MItem {
        self.keep = true;
        self
    }
    pub fn sub(label: &str, icon: &str, children: Vec<MItem>) -> MItem {
        MItem {
            label: label.into(),
            icon: icon.into(),
            enabled: true,
            children,
            ..Default::default()
        }
    }
}

pub struct MenuState {
    pub output: String,
    pub x: i32,
    pub y: i32,
    /// y — низ меню (меню встаёт над точкой), а не верх
    pub above: bool,
    pub stack: Vec<(String, Vec<MItem>)>,
    pub cur: Option<usize>,
    /// смена уровня (список трея ↔ меню программы): рамка тянется от прежнего размера к новому
    pub from: Option<(i32, i32, std::time::Instant)>,
    /// размер последнего уровня — от него начнётся следующая смена
    pub last: Option<(i32, i32)>,
    /// меню настроек этого виджета: после правки пересобирается на месте
    pub widget: Option<u32>,
    /// панель настроек виджета (wpanel) вместо строк меню: снимок виджета — для размера
    pub panel: Option<crate::config::Widget>,
    pub(crate) nav: crate::wpanel::Nav,
    pub(crate) widget_fonts: crate::widget_fonts::Picker,
    pub(crate) photo_minutes: crate::ui::Field,
}

impl MenuState {
    pub fn new(output: &str, x: i32, y: i32, title: &str, items: Vec<MItem>) -> MenuState {
        MenuState {
            output: output.into(),
            x,
            y,
            above: false,
            stack: vec![(title.into(), items)],
            cur: None,
            from: None,
            last: None,
            widget: None,
            panel: None,
            nav: Default::default(),
            widget_fonts: Default::default(),
            photo_minutes: Default::default(),
        }
    }
    fn top(&self) -> &(String, Vec<MItem>) {
        self.stack.last().unwrap()
    }
    /// строки меню: «назад» на подуровнях
    fn rows(&self) -> Vec<MItem> {
        let mut v = vec![];
        if self.stack.len() > 1 {
            v.push(MItem {
                label: "назад".into(),
                icon: "left".into(),
                enabled: true,
                ..Default::default()
            });
        }
        v.extend(self.top().1.iter().cloned());
        v
    }
}

const W_MIN: i32 = 230;
/// поля рамки; строка внутри — капсула со своими полями
const PAD: i32 = 8;
const SIDE: i32 = 12;
/// место под значок слева и стрелку справа
const ICON: i32 = 30;
const ARROW: i32 = 26;
/// подпись меню и раздела
const HEAD: i32 = 26;

/// высота строки; n — сколько их всего: длинное меню программы стоит плотнее, чтобы влезть в экран
fn row_h(r: &MItem, n: usize) -> i32 {
    match r {
        _ if r.sep => 11,
        _ if r.head => HEAD,
        _ if !r.chips.is_empty() => 38,
        _ if n > 26 => 24,
        _ => 32,
    }
}

/// есть ли у меню столбик значков: без них подписи стоят от края
fn icons(rows: &[MItem]) -> i32 {
    let has = |r: &MItem| !r.icon.is_empty() || r.check.is_some() || matches!(r.act, Some(MAct::TrayOpen(_)));
    if rows.iter().any(has) { ICON } else { 0 }
}

pub fn size(m: &MenuState, f: &mut Fonts) -> (i32, i32) {
    if let Some(w) = &m.panel {
        return crate::wpanel::size(w, m.nav, m.widget_fonts.options.len());
    }
    let rows = m.rows();
    let col = icons(&rows);
    let title = &m.top().0;
    let mut w = W_MIN.max(f.width(px(14), crate::i18n::tr(title)) + 2 * (PAD + SIDE));
    for r in &rows {
        let chips: i32 = r.chips.iter().map(|c| f.width(PX, crate::i18n::tr(&c.0)) + 24).sum();
        let more = if r.chips.is_empty() { col + ARROW } else { chips + 6 + 20 };
        w = w.max(f.width(PX, crate::i18n::tr(&r.label)) + more + 2 * (PAD + SIDE));
    }
    let h = 2 * PAD + if title.is_empty() { 0 } else { HEAD } + rows.iter().map(|r| row_h(r, rows.len())).sum::<i32>();
    (w.min(620) + 4, h + 4)
}

/// меню; возвращает, где ловить мышь (рамка во время смены уровня меньше поверхности)
pub fn draw(ui: &mut Ui, st: &State, w: i32, h: i32) -> Option<R> {
    let t = ui.t;
    let Some(m) = &st.menu else { return None };
    if let (Some(id), Some(_)) = (m.widget, &m.panel) {
        return crate::wpanel::draw(ui, st, id, w, h);
    }
    // смена уровня: рамка тянется к размеру нового уровня, содержимое — по рамке
    let (w, h) = match m.from {
        Some((fw, fh, at)) => {
            let (tw, th) = size(m, ui.f);
            let dur = if st.animations() {
                170.0 * st.set.anim_speed.max(0.1)
            } else {
                0.0
            };
            let k = if dur == 0.0 {
                1.0
            } else {
                (at.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0)
            };
            if k < 1.0 {
                ui.anim = true;
            }
            let e = 1.0 - (1.0 - k).powi(3);
            let lerp = |a: i32, b: i32| a + ((b - a) as f32 * e).round() as i32;
            (lerp(fw, tw).min(w), (lerp(fh, th) + 4).min(h))
        }
        None => (w, h),
    };
    let fr = R::new(0, 0, w - 4, h - 8);
    ui.cv.pxbox(fr, &BoxStyle::new(t.panel, CLEAR).shadow(4).radius(24));
    ui.zone(fr, Act::Block, Cur::Default);
    ui.cv.push_clip(fr);
    let rows = m.rows();
    let col = icons(&rows);
    let mut y = PAD;
    let small = |ui: &mut Ui, y: i32, s: &str| {
        ui.text_in(px(14), R::new(PAD + SIDE, y, fr.w - 2 * (PAD + SIDE), HEAD - 4), s, t.text_dim);
    };
    let title = &m.top().0;
    if !title.is_empty() {
        small(ui, y, title);
        y += HEAD;
    }
    for (i, it) in rows.iter().enumerate() {
        let r = R::new(PAD, y, fr.w - 2 * PAD, row_h(it, rows.len()));
        y += r.h;
        if it.sep {
            ui.cv.fill(R::new(r.x + SIDE, r.cy(), r.w - 2 * SIDE, 1), t.border);
            continue;
        }
        if it.head {
            small(ui, r.y + 2, &it.label);
            continue;
        }
        if !it.chips.is_empty() {
            ui.text_in(PX, R::new(r.x + SIDE, r.y, r.w, r.h), &it.label, t.text);
            // варианты прижаты вправо, все в одной капсуле
            let ws: Vec<i32> = it.chips.iter().map(|c| ui.w(PX, &c.0) + 24).collect();
            let all = ws.iter().sum::<i32>() + 6;
            let left = if it.label.is_empty() { r.x } else { r.right() - all };
            blob(ui, R::new(left, r.y + 4, all, 30), 15, t.border);
            let mut x = left + 3;
            for (j, (lab, _, on)) in it.chips.iter().enumerate() {
                let b = R::new(x, r.y + 7, ws[j], 24);
                let hov = ui.hover(b);
                if *on || hov {
                    blob(ui, b, 12, if *on { t.red } else { t.dim });
                }
                ui.text_center(PX, b, lab, if *on { t.on_accent } else { t.text });
                ui.zone(b, Act::MenuChip(i, j), Cur::Pointer);
                x += ws[j];
            }
            continue;
        }
        let hov = it.enabled && (ui.hover(r) || m.cur == Some(i));
        let ink = match (it.enabled, it.danger, hov) {
            (false, ..) => t.text_faint,
            (_, true, true) => WHITE,
            (_, true, false) => t.alert,
            (.., true) => t.text_hi,
            _ => t.text,
        };
        if hov {
            blob(ui, r, r.h / 2, if it.danger { t.alert } else { t.surface_hi.alpha(1.0) });
        }
        let ic = R::new(r.x + SIDE - 2, r.cy() - 10, 20, 20);
        if let Some(on) = it.check {
            // выбранное — с галочкой
            if on {
                icon_mid(ui, ic, "check", 18, ink);
            }
        } else if let Some(t) = match &it.act {
            // программа из списка трея — её же значок, что в баре (файл, тема или картинка)
            Some(MAct::TrayOpen(svc)) => st.tray.iter().find(|t| t.service == *svc),
            _ => None,
        } {
            crate::bar::tray_icon(ui, t, ic.x + 2, r.cy() - 8, st.set.tray_pixel);
        } else if !it.icon.is_empty() {
            if crate::gfx::has_icon(&it.icon) {
                icon_mid(ui, ic, &it.icon, 18, ink);
            } else {
                ui.app_icon(&it.icon, ic.x, ic.y, 20, 1.0);
            }
        }
        ui.text_in(PX, R::new(r.x + SIDE + col, r.y, r.w - 2 * SIDE - col, r.h), &it.label, ink);
        if !it.children.is_empty() {
            icon_mid(ui, R::new(r.right() - SIDE - 14, r.cy() - 9, 18, 18), "right", 18, t.text_dim);
        }
        if it.enabled {
            let act = if i == 0 && m.stack.len() > 1 { Act::MenuBack } else { Act::Menu(i) };
            ui.zone(r, act, Cur::Pointer);
        }
    }
    ui.cv.pop_clip();
    Some(R::new(0, 0, w, h + 4))
}

impl App {
    pub fn menu_pick(&mut self, i: usize) {
        let Some(m) = self.st.menu.as_mut() else {
            return;
        };
        let rows = m.rows();
        let Some(it) = rows.get(i).cloned() else {
            return;
        };
        if m.stack.len() > 1 && i == 0 {
            m.stack.pop();
            m.cur = None;
            self.resize_menu();
            return;
        }
        if !it.children.is_empty() {
            m.stack.push((it.label.clone(), it.children.clone()));
            m.cur = None;
            self.resize_menu();
            return;
        }
        let act = it.act.clone();
        if it.keep {
            if let Some(a) = act {
                self.menu_act(a);
            }
            self.menu_refresh();
            return;
        }
        self.close_menu();
        if let Some(a) = act {
            self.menu_act(a);
        }
    }

    pub fn menu_chip(&mut self, i: usize, j: usize) {
        let Some(m) = self.st.menu.as_ref() else {
            return;
        };
        let Some(a) = m
            .rows()
            .get(i)
            .and_then(|it| it.chips.get(j))
            .map(|c| c.1.clone())
        else {
            return;
        };
        self.menu_act(a);
        self.menu_refresh();
    }

    /// меню настроек виджета: пересобрать пункты после правки (и подогнать размер)
    pub fn menu_refresh(&mut self) {
        let Some(id) = self.st.menu.as_ref().and_then(|m| m.widget) else {
            return;
        };
        let Some(w) = self.st.set.widgets.iter().find(|w| w.id == id).cloned() else {
            self.close_menu();
            return;
        };
        if let Some(m) = self.st.menu.as_mut() {
            if m.panel.is_some() {
                m.panel = Some(w);
            } else if let Some(top) = m.stack.last_mut() {
                top.1 = crate::widgets::widget_menu(&w);
            }
        }
        self.resize_menu();
        self.dirty_where(|k| *k == SKind::Menu);
    }

    fn resize_menu(&mut self) {
        let anim = self.st.animations();
        let bounds=self.st.menu.as_ref().and_then(|m|m.panel.as_ref().map(|_| {
            let (ow,oh)=self.output_size(&m.output);
            (ow,oh-self.bar_reserve_bottom(&m.output))
        }));
        let Some(m) = self.st.menu.as_mut() else {
            return;
        };
        if let Some((_,oh))=bounds { m.nav.height=(oh-16).max(1); }
        let (w, h) = size(m, &mut self.res.fonts);
        // плавно — только вниз и вправо (меню над точкой растёт вверх: ему пришлось бы ехать)
        let smooth = anim && !m.above && m.panel.is_none();
        let prev = m.last.unwrap_or((w, h));
        m.last = Some((w, h));
        m.from = smooth.then(|| (prev.0, prev.1, std::time::Instant::now()));
        for s in self.surfs.values_mut() {
            if s.kind == SKind::Menu && !s.closing {
                // поверхность — под больший из двух: рамка тянется внутри, без пересоздания
                let (w, h) = if smooth {
                    (w.max(s.w), h.max(s.h - 4))
                } else {
                    (w, h)
                };
                if let Some((ow,oh))=bounds {
                    let (x,y)=crate::wpanel::panel_position(s.margin,(w,h+4),(ow,oh));
                    s.layer.set_margin(y,0,0,x);
                    s.margin=(x,y); s.applied=(x,y);
                    s.zones.clear();
                }
                s.layer.set_size(w as u32, (h + 4) as u32);
                s.layer.commit();
                s.dirty = true;
            }
        }
    }

    pub fn menu_act(&mut self, a: MAct) {
        let widget = matches!(a, MAct::WidgetAdd(_) | MAct::WidgetPlugin(_) | MAct::WidgetSpan(..)
            | MAct::WidgetPlace(_) | MAct::Widget(..) | MAct::WidgetDel(_));
        self.run_menu_act(a);
        if widget { self.widget_history_note(); }
    }

    fn run_menu_act(&mut self, a: MAct) {
        match a {
            MAct::WidgetAdd(k) => { self.settings_click(&Act::SWidgetAdd(k)); }
            MAct::WidgetPlugin(src) => {
                let mut w=crate::config::Widget::new(self.st.widget_editor.next_widget_id(&self.st.set),"plugin");
                w.source=src;
                self.widget_place_new(w);
            }
            MAct::WidgetSpan(id,span) => self.widget_editor_size(id,span),
            MAct::WidgetPlace(id) => {
                if let Some(w)=self.st.set.widgets.iter().find(|w|w.id==id).cloned(){self.widget_place_new(w);}
            }
            MAct::MoveToWs(id, target) => {
                let wm = &self.st.wm;
                if let Some(ws) = wm.ws.iter().find(|x| x.id == target) {
                    wm.act(crate::wm::Do::MoveToWs(id, ws.clone()));
                }
            }
            MAct::Win(id, op) => self.window_op(id, op),
            MAct::Tray(svc, path, item) => {
                crate::dbus::tray_menu_click(&svc, &path, item);
                // пункт выбран из меню во всплывашке трея — закрыть и её
                if self.st.popup_is("tray") {
                    self.close_popup();
                }
            }
            MAct::Widget(id, key @ ("layer" | "look" | "style" | "auto" | "clock_type"
                | "tile_direction" | "tile_seconds"), val) => {
                self.widget_change_kind_or_style(id,key,&val);
            }
            MAct::Widget(id, "reset", val) if self.st.set.widgets.iter().any(|w| w.id == id && w.kind == "tileclock") => {
                self.widget_change_kind_or_style(id, "reset", &val);
            }
            MAct::Widget(id, key @ ("tile_hour_color" | "tile_minute_color" | "tile_second_color"), val) => {
                if let Some(w) = self.st.set.widget_mut(id) {
                    crate::widgets::set_opt(w, key, &val);
                }
                self.dirty(&SKind::Widget(id));
            }
            MAct::Widget(id, key @ "terminal_ink", val) => {
                if let Some(w) = self.st.set.widget_mut(id) {
                    crate::widgets::set_opt(w, key, &val);
                }
                self.dirty(&SKind::Widget(id));
                self.dirty(&SKind::WallClock);
            }
            MAct::Widget(id, "photo_auto", mode) => {
                if let Some(w) = self.st.set.widget_mut(id).filter(|w| w.kind == "photo") {
                    crate::widgets::set_opt(w, "photo_auto", &mode);
                    self.st.field_focus = None;
                    self.photo_tick();
                    if mode == "custom" {
                        self.focus_photo_minutes(id);
                    }
                }
            }
            MAct::Widget(id, "photo_minutes_focus", _) => self.focus_photo_minutes(id),
            MAct::Widget(id, "hex_focus", _) => {
                if let Some(w) = self.st.set.widget_mut(id) {
                    if w.color.starts_with('#') && self.st.w_hex.text.is_empty() {
                        self.st.w_hex.set(&w.color);
                    }
                }
                self.st.field_focus = Some("w_hex");
                self.dirty(&SKind::Menu);
            }
            MAct::Widget(id, "hex_apply", _) => {
                self.apply_widget_hex(id, true);
            }
            MAct::Widget(id, "contrast", _) => {
                let def = self.st.set.widget_contrast;
                if let Some(w) = self.st.set.widget_mut(id) {
                    let cur = w.contrast.unwrap_or(def);
                    w.contrast = Some(!cur);
                }
                self.settings_changed();
            }
            MAct::Widget(id, "dup", _) => {
                if let Some(mut w) = self.st.set.widgets.iter().find(|w| w.id == id).cloned() {
                    w.id = self.st.widget_editor.next_widget_id(&self.st.set);
                    if w.kind=="wallclock" {w.kind="clock".into();}
                    w.auto = false;
                    self.widget_place_by(w, Some(id));
                }
                self.close_menu();
            }
            MAct::Widget(id, key, val) => {
                if self.st.field_focus == Some("w_photo_minutes") {
                    self.st.field_focus = None;
                }
                if key == "color" {
                    self.st.field_focus = None;
                    if !val.starts_with('#') {
                        self.st.w_hex.wipe();
                    }
                }
                if let Some(w) = self.st.set.widget_mut(id) {
                    crate::widgets::set_opt(w, key, &val);
                }
                self.settings_changed();
            }
            MAct::Dock(id, op) => self.dock_op(&id, op),
            MAct::Desk(op, arg) => self.desk_op(op, arg),
            MAct::TrayOpen(svc) => {
                if let Some(it) = self.st.tray.iter().find(|t| t.service == svc) {
                    crate::dbus::tray_call(&it.bus.clone(), &it.path.clone(), "Activate", 0, 0);
                }
            }
            MAct::TrayPin(key) => {
                let p = &mut self.st.set.tray_pinned;
                match p.iter().position(|x| *x == key) {
                    Some(i) => {
                        p.remove(i);
                    }
                    None => p.push(key),
                }
                self.settings_changed();
                if self.st.popup_is("tray") {
                    self.resize_popup();
                    self.dirty(&SKind::Popup);
                }
            }
            MAct::WidgetDel(id) => {
                if let Some(images) = self.st.set.widgets.iter()
                    .find(|w| w.id == id && w.kind == "photo").map(|w| w.photo.images.clone())
                {
                    self.widget_history_remove_photos(&images);
                }
                self.st.set.widgets.retain(|w| w.id != id);
                if let Some(l) = self.st.set.widget_grid.as_mut().filter(|l| l.version == 1) {
                    l.entries.remove(&id);
                }
                if self.st.sel_widget == id { self.st.sel_widget = 0; }
                self.widget_editor_cancel();
                self.settings_changed();
            }
        }
    }

    fn focus_photo_minutes(&mut self, id: u32) {
        let Some(m) = self.st.menu.as_mut().filter(|m| m.widget == Some(id)
            && m.nav.page == crate::wpanel::Page::Look) else { return };
        let Some(w) = self.st.set.widgets.iter().find(|w| w.id == id && w.kind == "photo"
            && w.photo.interval_mode() == "custom") else { return };
        if self.st.field_focus != Some("w_photo_minutes") {
            m.photo_minutes.set(&w.photo.minutes().to_string());
            m.photo_minutes.select_all();
        }
        self.st.field_focus = Some("w_photo_minutes");
        self.dirty(&SKind::Menu);
    }

    fn photo_minutes_key(&mut self, e: &KeyEvent) {
        match e.keysym {
            Keysym::Tab | Keysym::ISO_Left_Tab => {
                self.st.field_focus = None;
                self.widget_panel_key(e);
            }
            Keysym::Return | Keysym::KP_Enter | Keysym::Escape => {
                self.st.field_focus = None;
            }
            _ => {
                if let Some(m) = self.st.menu.as_mut() {
                    let before = m.photo_minutes.clone();
                    if Self::edit_field(&mut m.photo_minutes, e, &self.mods) {
                        let text = &m.photo_minutes.text;
                        if text.len() > 3 || !text.bytes().all(|b| b.is_ascii_digit()) {
                            m.photo_minutes = before;
                        } else if let Some((id, n)) = m.widget.zip(crate::widget_photo::photo_minutes(text)) {
                            let changed = self.st.set.widget_mut(id).filter(|w| w.kind == "photo")
                                .is_some_and(|w| w.photo.set_minutes(n));
                            if changed {
                                self.photo_tick();
                            }
                        }
                    }
                }
            }
        }
        self.dirty(&SKind::Menu);
    }

    fn apply_widget_hex(&mut self, id: u32, close_focus: bool) {
        let mut h = self.st.w_hex.text.trim().to_string();
        if !h.starts_with('#') {
            h.insert(0, '#');
        }
        if crate::theme::parse_hex(&h).is_some() {
            if let Some(w) = self.st.set.widget_mut(id) {
                w.color = h.clone();
            }
            self.st.w_hex.set(&h);
            if close_focus {
                self.st.field_focus = None;
            }
            self.settings_changed();
            self.menu_refresh();
        } else if close_focus {
            self.st.field_focus = None;
            self.dirty(&SKind::Menu);
        }
    }

    pub(crate) fn widget_panel_go(&mut self, cmd: &'static str) {
        if let Some(m)=self.st.menu.as_mut() {
            if let Some(w)=&m.panel {
                m.nav.go(w,cmd);
                m.cur=None;
                if cmd == "font" && m.nav.page == crate::wpanel::Page::Font {
                    m.widget_fonts = Default::default();
                    m.widget_fonts.refresh();
                    self.st.field_focus = Some("w_font_search");
                } else if m.nav.page != crate::wpanel::Page::Font {
                    self.st.field_focus = None;
                }
            }
        }
        self.resize_menu(); self.dirty(&SKind::Menu);
    }

    pub(crate) fn widget_font_pick(&mut self, id: u32, name: &str) {
        if !self.st.menu.as_ref().is_some_and(|m| m.widget == Some(id)
            && m.nav.page == crate::wpanel::Page::Font
            && m.widget_fonts.options.iter().any(|option| option == name))
        {
            return;
        }
        let Some(w) = self.st.set.widget_mut(id).filter(|w| crate::widget_fonts::supports(w)) else {
            return;
        };
        let changed = w.font_family != name;
        crate::widgets::set_opt(w, "font_family", name);
        // Обычное сохранение settings.json. Не применяем глобальную тему и не трогаем
        // состояние перетаскивания/сетки; за объектом только пересчитываем маску.
        self.st.field_focus = None;
        if let Some(m) = self.st.menu.as_mut() {
            m.nav.page = crate::wpanel::Page::Look;
            m.nav.part = 0;
            m.cur = None;
        }
        if changed {
            self.res.widget_fonts.retain(&self.st.set.widgets);
            self.dirty(&SKind::Widget(id));
            if crate::wallclock::widget(&self.st).is_some_and(|w| w.id == id) {
                self.sync_widgets();
                self.dirty(&SKind::WallClock);
            }
        }
        self.menu_refresh();
        self.widget_history_note();
    }

    fn widget_panel_key(&mut self,e:&KeyEvent) {
        let detail=self.st.menu.as_ref().is_some_and(|m|m.nav.detail());
        match e.keysym {
            Keysym::Escape if !detail => { self.close_menu(); return; }
            Keysym::Escape | Keysym::BackSpace if detail => { self.widget_panel_go("look"); return; }
            _ => {}
        }
        let Some((&sid,s))=self.surfs.iter().find(|(_,s)|s.kind==SKind::Menu && !s.closing) else {return;};
        let zones: Vec<_>=s.zones.iter().filter(|z|crate::wpanel::focusable(&z.act)).cloned().collect();
        if zones.is_empty(){return;}
        let m=self.st.menu.as_mut().unwrap();
        let n=zones.len();
        match e.keysym {
            Keysym::Tab | Keysym::ISO_Left_Tab | Keysym::Left | Keysym::Up | Keysym::Right | Keysym::Down => {
                let back=matches!(e.keysym,Keysym::ISO_Left_Tab|Keysym::Left|Keysym::Up)||(e.keysym==Keysym::Tab&&self.mods.shift);
                m.cur=Some(match(m.cur,back){(Some(i),true)=>(i.min(n-1)+n-1)%n,(Some(i),false)=>(i+1)%n,(None,true)=>n-1,(None,false)=>0});
            }
            Keysym::Return | Keysym::KP_Enter | Keysym::space => {
                if let Some(z)=m.cur.and_then(|i|zones.get(i)) {
                    self.on_click(z.act.clone(),crate::click::LMB,sid,z.r);
                }
            }
            _=>return,
        }
        self.dirty(&SKind::Menu);
    }

    pub fn menu_key(&mut self, e: &KeyEvent) {
        if self.st.menu.as_ref().is_some_and(|m| m.widget.is_some())
            && self.widget_editor_history_key(e)
        {
            return;
        }
        // Text input keeps its usual key routing; only successful field edits
        // get remembered, and a field focused on Ctrl+Z never replays widget history.
        let field = matches!(self.st.field_focus, Some("w_hex" | "w_photo_minutes"));
        self.run_menu_key(e);
        if field { self.widget_history_note(); }
    }

    fn run_menu_key(&mut self, e: &KeyEvent) {
        if self.st.field_focus == Some("w_photo_minutes") {
            self.photo_minutes_key(e);
            return;
        }
        if self.st.field_focus == Some("w_font_search") {
            match e.keysym {
                Keysym::Escape => self.widget_panel_go("look"),
                Keysym::Tab | Keysym::ISO_Left_Tab | Keysym::Down | Keysym::Up => {
                    self.st.field_focus = None;
                    self.widget_panel_key(e);
                }
                Keysym::Return | Keysym::KP_Enter => {
                    let first = self.st.menu.as_ref().and_then(|m| {
                        if m.widget_fonts.query.text.trim().is_empty() { return None; }
                        Some((m.widget?, m.widget_fonts.options.first()?.clone()))
                    });
                    if let Some((id, name)) = first {
                        self.widget_font_pick(id, &name);
                    }
                }
                _ => {
                    let mut resize = false;
                    if let Some(m) = self.st.menu.as_mut() {
                        let query = &mut m.widget_fonts.query;
                        let before = query.text.clone();
                        if Self::edit_field(query, e, &self.mods) {
                            if query.text.chars().count() > 96 {
                                let trimmed: String = query.text.chars().take(96).collect();
                                query.set(&trimmed);
                            }
                            if query.text != before {
                                m.widget_fonts.refresh();
                                m.nav.part = 0;
                                m.cur = None;
                                resize = true;
                            }
                        }
                    }
                    if resize { self.resize_menu(); }
                    self.dirty(&SKind::Menu);
                }
            }
            return;
        }
        if self.st.field_focus == Some("w_hex") {
            if let Some(id) = self.st.menu.as_ref().and_then(|m| m.widget) {
                match e.keysym {
                    Keysym::Tab | Keysym::ISO_Left_Tab=>{
                        self.st.field_focus=None;
                        self.widget_panel_key(e);
                    }
                    Keysym::Escape => {
                        self.st.field_focus = None;
                        self.dirty(&SKind::Menu);
                    }
                    Keysym::Return | Keysym::KP_Enter => {
                        self.apply_widget_hex(id, true);
                    }
                    _ if Self::edit_field(&mut self.st.w_hex, e, &self.mods) => {
                        let raw = self.st.w_hex.text.trim().trim_start_matches('#');
                        if raw.len() == 6 && raw.chars().all(|c| c.is_ascii_hexdigit()) {
                            self.apply_widget_hex(id, false);
                        } else {
                            self.dirty(&SKind::Menu);
                        }
                    }
                    _ => {}
                }
                return;
            }
        }
        if self.st.menu.as_ref().is_some_and(|m|m.panel.is_some()) {
            self.widget_panel_key(e); return;
        }
        let Some(m) = self.st.menu.as_mut() else {
            return;
        };
        let rows = m.rows();
        let n = rows.len();
        let ok = |i: usize| !rows[i].sep && rows[i].enabled;
        match e.keysym {
            Keysym::Escape => self.close_menu(),
            Keysym::Down | Keysym::Up => {
                let mut i = m
                    .cur
                    .unwrap_or(if e.keysym == Keysym::Down { n - 1 } else { 0 });
                for _ in 0..n {
                    i = if e.keysym == Keysym::Down {
                        (i + 1) % n
                    } else {
                        (i + n - 1) % n
                    };
                    if ok(i) {
                        break;
                    }
                }
                m.cur = Some(i);
            }
            Keysym::Return | Keysym::KP_Enter | Keysym::Right => {
                if let Some(c) = m.cur {
                    self.menu_pick(c);
                }
            }
            Keysym::Left | Keysym::BackSpace => {
                if m.stack.len() > 1 {
                    m.stack.pop();
                    m.cur = None;
                    self.resize_menu();
                }
            }
            _ => {}
        }
        self.dirty(&SKind::Menu);
    }

    /// меню окна у курсора (ПКМ по окну в баре или по заголовку)
    pub fn open_window_menu(&mut self, id: u64, out: &str, x: i32, y: i32) {
        let Some(w) = self.st.wm.win(id).cloned() else {
            return;
        };
        let min = self.st.wm.is_min(&w);
        let mut items = vec![
            MItem::new(
                if min {
                    "вернуть"
                } else {
                    "свернуть"
                },
                if min { "up" } else { "min" },
                MAct::Win(id, "minimize"),
            ),
            MItem::new("развернуть", "max", MAct::Win(id, "maximize")),
            MItem::new("во весь экран", "max", MAct::Win(id, "fullscreen")),
            MItem::new(
                if w.floating {
                    "в ленту"
                } else {
                    "плавающим"
                },
                if w.floating { "tile" } else { "float" },
                MAct::Win(id, "float"),
            ),
            MItem::new("по центру", "grid", MAct::Win(id, "center")),
        ];
        // на другой стол
        let mut wsm = vec![];
        for ws in self.st.wm.ws.iter().filter(|x| x.output == out) {
            let name = ws
                .name
                .clone()
                .unwrap_or_else(|| crate::tf!("стол {}", "workspace {}", ws.idx));
            wsm.push(MItem::new(&name, "right", MAct::MoveToWs(id, ws.id)));
        }
        if !wsm.is_empty() {
            items.push(MItem::sub("на стол", "right", wsm));
        }
        items.push(MItem::sep());
        items.push(MItem::new("закрыть", "close", MAct::Win(id, "close")).danger());
        let title = if w.app_id.is_empty() {
            w.title.clone()
        } else {
            w.app_id.clone()
        };
        self.close_popup();
        self.open_menu(MenuState::new(out, x, y, &title, items));
    }

    pub fn window_op(&mut self, id: u64, op: &str) {
        use crate::wm::Do;
        let n = &mut self.st.wm;
        match op {
            "minimize" => n.toggle_minimize(id),
            "maximize" => n.act(Do::Maximize {
                id,
                floating: n.win(id).map(|w| w.floating).unwrap_or(false),
            }),
            "fullscreen" => n.act(Do::Fullscreen(id)),
            "float" => n.act(Do::ToggleFloat(id)),
            "center" => n.act(Do::Center(id)),
            "close" => n.close_window(id),
            "focus" => {
                if n.win(id).map(|w| n.is_min(w)).unwrap_or(false) {
                    n.restore(id);
                } else {
                    n.focus(id);
                }
            }
            _ => {}
        }
    }

    /// строка i открытого меню — программа из списка трея (островок): её служба
    pub fn menu_tray_svc(&self, i: usize) -> Option<String> {
        match self.st.menu.as_ref()?.rows().get(i)?.act.as_ref()? {
            MAct::TrayOpen(svc) => Some(svc.clone()),
            _ => None,
        }
    }

    pub fn open_tray_menu(&mut self, svc: &str, items: Vec<MItem>) {
        if items.is_empty() {
            return;
        }
        // из списка трея: подуровнем того же меню
        if self.tray_sub.take().as_deref() == Some(svc) && self.st.menu.is_some() {
            let it = self.st.tray.iter().find(|t| t.service == svc);
            let title = it
                .map(|t| crate::popups::tray_name(&self.st, t))
                .unwrap_or_default();
            let mut sub = items.clone();
            // смешанный трей: «Закрепить» — сразу под «назад», программа встанет в полосу значком
            if let (Some(t), "hybrid") = (it, self.st.set.tray_mode.as_str()) {
                let key = crate::popups::tray_key(t);
                let pinned = self.st.set.tray_pinned.contains(&key);
                sub.insert(
                    0,
                    MItem::new(
                        if pinned {
                            "Открепить"
                        } else {
                            "Закрепить"
                        },
                        "pin",
                        MAct::TrayPin(key),
                    ),
                );
                sub.insert(1, MItem::sep());
            }
            if let Some(m) = self.st.menu.as_mut() {
                m.stack.push((title, sub));
                m.cur = None;
                self.resize_menu();
                self.dirty(&SKind::Menu);
                return;
            }
        }
        let (out, x, y, above) = self.tray_anchor.clone().unwrap_or_else(|| {
            let out = self.focus_out();
            // бар снизу — меню встанет над ним (open_menu прижимает к нему)
            let y = if crate::bar::low(&self.st.set) {
                i32::MAX / 2
            } else {
                self.bar_bottom(&out) + 2
            };
            (out, 100, y, false)
        });
        let it = self.st.tray.iter().find(|t| t.service == svc);
        let title = it
            .map(|t| crate::popups::tray_name(&self.st, t))
            .unwrap_or_default();
        let mut items = items;
        // смешанный трей: закрепить в баре или убрать под стрелку
        if let (Some(t), "hybrid") = (it, self.st.set.tray_mode.as_str()) {
            let key = crate::popups::tray_key(t);
            let pinned = self.st.set.tray_pinned.contains(&key);
            items.push(MItem::sep());
            items.push(MItem::new(
                if pinned {
                    "Открепить"
                } else {
                    "Закрепить"
                },
                "pin",
                MAct::TrayPin(key),
            ));
        }
        let mut m = MenuState::new(&out, x, y, &title, items);
        m.above = above;
        self.open_menu(m);
    }
}

#[cfg(test)]
mod looks {
    use super::*;

    #[test]
    fn every_kind_of_row_fits_and_answers() {
        let desk = |op| MAct::Desk(op, String::new());
        let mut off = MItem::new("вставить", "copy", desk("paste"));
        off.enabled = false;
        let menus = [
            ("desk", "рабочий стол", vec![
                MItem::new("новая папка", "folder", desk("a")),
                MItem::sub("новый документ", "pen", vec![MItem::new("пустой", "", desk("a"))]),
                MItem::sep(),
                off,
                MItem::sep(),
                MItem::new("открыть в файловом менеджере", "folder", desk("a")),
                MItem::new("в корзину", "trash", desk("a")).danger(),
            ]),
            ("size", "размер", ["1×2", "2×2", "2×3"].iter().map(|s| MItem::new(s, "", desk("a")).check(*s == "1×2")).collect()),
            ("plain", "", vec![
                MItem::head("вид"),
                MItem::chips("график", ["столбики", "линия"].iter().map(|s| (s.to_string(), desk("a"), *s == "линия")).collect()),
                MItem::new("свернуть", "", desk("a")),
            ]),
            ("long", "программа", (0..40).map(|i| MItem::new(&format!("пункт {i}"), "", desk("a"))).collect()),
        ];
        let mut st = State::new(crate::config::Settings::default(), crate::wm::Wm::default());
        let mut f = Fonts::new();
        let mut icons = crate::icons::Icons::new("hicolor");
        for light in [false, true] {
            st.t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, light);
            for (name, title, items) in &menus {
                let live: usize = items.iter().map(|i| if i.chips.is_empty() { usize::from(i.enabled && !i.sep) } else { i.chips.len() }).sum();
                let mut m = MenuState::new("", 0, 0, title, items.clone());
                m.cur = Some(items.len() - 1);
                let (w, h) = size(&m, &mut f);
                let (w, h) = (w, h + 4);
                assert!(h < 1040, "{name} {h}");
                st.menu = Some(m);
                let mut buf = vec![0u32; (w * h) as usize];
                let mut ui = Ui {
                    cv: crate::gfx::Canvas::new(&mut buf, w, h), f: &mut f, ic: &mut icons, t: st.t, zones: vec![],
                    ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
                };
                draw(&mut ui, &st, w, h).unwrap();
                let frame = R::new(0, 0, w - 4, h - 8);
                let hits: Vec<R> = ui.zones.iter().filter(|z| matches!(z.act, Act::Menu(_) | Act::MenuChip(..))).map(|z| z.r).collect();
                assert_eq!(hits.len(), live, "{name}");
                assert!(hits.iter().all(|r| *r == r.inter(&frame.inset(PAD))), "{name}");
                if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
                    let img = image::RgbaImage::from_fn(w as u32, h as u32, |x, y| {
                        let p = buf[(y as i32 * w + x as i32) as usize];
                        image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8])
                    });
                    img.save(format!("{dir}/menu-{name}-{light}.png")).unwrap();
                }
            }
        }
    }
}
