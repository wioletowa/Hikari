// Ответ прямо в уведомлении (возможность «inline-reply» org.freedesktop.Notifications): у
// мессенджера, что её предлагает (Telegram Desktop, некоторые Matrix- и почтовые клиенты), на
// карточке кнопка «ответить»; ряд действий сменяет поле, Enter отправляет текст сигналом
// NotificationReplied, Esc сворачивает. Текст не попадает ни на диск, ни в буфер обмена.

use crate::app::{App, SKind, State};
use crate::font::PX;
use crate::gfx::R;
use crate::motion::out;
use crate::notif::{Mode, Note};
use crate::ui::{Act, Cur, Field, Ui};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};
use smithay_client_toolkit::shell::wlr_layer::KeyboardInteractivity;
use std::time::Instant;

/// высота поля
pub const H: i32 = 40;
/// поле проявляется, мс
const SHOW: f32 = 180.0;

/// Кому отвечаем. Свёрнутое поле помнит набранное, пока уведомление живо: промах мимо карточки
/// не должен стирать сообщение
#[derive(Default)]
pub struct Reply {
    pub id: u32,
    pub open: bool,
    /// открыто в списке уведомлений, а не на всплывшей карточке
    pub list: bool,
    pub field: Field,
    at: Option<Instant>,
}

/// поле раскрыто у этого уведомления (в списке или на карточке)
pub fn on<'a>(st: &'a State, n: &Note, list: bool) -> Option<&'a Reply> {
    let r = &st.reply;
    (r.open && r.list == list && r.id == n.id && can(n)).then_some(r)
}

pub fn can(n: &Note) -> bool {
    n.actions.iter().any(|a| a.0 == "inline-reply")
}

/// поле и круглая кнопка «отправить»
pub fn draw(ui: &mut Ui, reply: &Reply, r: R) {
    let t = ui.t;
    let f = &reply.field;
    let k = reply.at.map_or(1.0, |a| (a.elapsed().as_millis() as f32 / SHOW).min(1.0));
    ui.anim |= k < 1.0;
    let was = ui.cv.opacity;
    ui.cv.opacity = was * out(k);
    crate::ctlpanel::blob(ui, r, r.h / 2, t.surface_hi.alpha(1.0));
    ui.zone(r, Act::Block, Cur::Text);
    let live = !f.text.trim().is_empty();
    let b = R::new(r.right() - r.h + 4, r.y + 4, r.h - 8, r.h - 8);
    let inner = R::new(r.x + 16, r.y, b.x - r.x - 24, r.h);
    let line = ui.f.line(PX);
    let before: String = f.text.chars().take(f.cur).collect();
    let bw = ui.f.width(PX, &before);
    // курсор всегда виден
    let shift = (bw + 4 - inner.w).max(0);
    ui.cv.push_clip(inner);
    if f.text.is_empty() {
        ui.text_in(PX, R::new(inner.x + 8, inner.y, inner.w - 8, inner.h), "ответ", t.text_dim);
    } else {
        let y = inner.cy() - line / 2;
        if f.all {
            let w = ui.f.width(PX, &f.text);
            ui.cv.fill(R::new(inner.x - shift, y, w, line), t.selection);
        }
        ui.cv.text(ui.f, PX, inner.x - shift, y, &f.text, t.text_hi);
    }
    if ui.blink {
        ui.cv.fill(R::new(inner.x - shift + bw + 1, inner.cy() - line / 2, 2, line), t.red);
    }
    ui.cv.pop_clip();
    if live {
        crate::barpop::round(ui, b, "send", 18, true, Act::ReplySend);
    } else {
        crate::ctlpanel::icon_mid(ui, b, "send", 18, t.text_dim);
    }
    ui.cv.opacity = was;
}

impl App {
    /// «ответить»: поле раскрывается в этой же карточке
    pub fn reply_open(&mut self, id: u32, list: bool) {
        if !Mode::get(&self.st.set).full() || !self.st.notifs.get(id).is_some_and(can) {
            return;
        }
        if self.st.reply.id != id {
            self.st.reply.field.wipe();
        }
        let r = &mut self.st.reply;
        (r.id, r.open, r.list, r.at) = (id, true, list, Some(Instant::now()));
        if !list {
            // щелчок мимо сворачивает: иначе клавиши, набранные в чужом окне, ушли бы в ответ
            if let Some(out) = self.st.notifs.output_of(id) {
                self.mk_catcher(&out);
            }
            self.sync_notifs();
        }
        self.dirty(&SKind::Popup);
    }

    /// свернуть поле; набранное остаётся до ухода уведомления
    pub fn reply_fold(&mut self) {
        if !std::mem::take(&mut self.st.reply.open) {
            return;
        }
        if !self.st.reply.list {
            if self.st.menu.is_none() && self.st.popup.is_none() {
                self.close_kind(&SKind::Catcher);
            }
            self.st.notifs.resume();
            self.sync_notifs();
        }
        self.dirty(&SKind::Popup);
    }

    /// уведомления не стало или текст больше не показывают — набранное стереть
    pub(crate) fn reply_check(&mut self) {
        let r = &self.st.reply;
        if r.id == 0 {
            return;
        }
        let full = Mode::get(&self.st.set).full();
        let note = self.st.notifs.get(r.id).is_some_and(can);
        let shown = r.list || self.st.notifs.popups.contains(&r.id);
        if r.open && (!full || !note || !shown || self.st.locked) {
            self.reply_fold();
        }
        if !full || !note {
            self.st.reply.field.wipe();
            self.st.reply = Reply::default();
        }
    }

    /// в тот же чат пришло ещё сообщение: ответ пойдёт на него, набранное на месте
    pub(crate) fn reply_follow(&mut self, id: u32) {
        let ns = &self.st.notifs;
        let (Some(old), Some(new)) = (ns.get(self.st.reply.id), ns.get(id)) else { return };
        if can(new) && old.chat_key(true) == new.chat_key(true) {
            self.st.reply.id = id;
        }
    }

    /// Клавиатура — карточке с открытым полем, и только на это время
    pub(crate) fn reply_keys(&mut self) {
        let r = &self.st.reply;
        let lane = (r.open && !r.list).then(|| self.st.notifs.lane_of(r.id)).flatten();
        for s in self.surfs.values_mut().filter(|s| !s.closing) {
            let SKind::Notifs(l) = s.kind else { continue };
            let want = Some(l) == lane;
            if s.keys != want {
                s.keys = want;
                s.layer.set_keyboard_interactivity(if want { KeyboardInteractivity::Exclusive } else { KeyboardInteractivity::None });
                s.layer.commit();
            }
        }
    }

    pub fn reply_send(&mut self) {
        if !Mode::get(&self.st.set).full() || !self.st.reply.open { return; }
        let text = self.st.reply.field.text.trim().to_string();
        if text.is_empty() {
            return;
        }
        let id = self.st.reply.id;
        crate::dbus::notif_replied(id, &text);
        self.st.reply.field.wipe();
        self.reply_fold();
        self.st.reply = Reply::default();
        self.st.notifs.remove(id, false);
        crate::dbus::notif_closed(id, 2);
        self.sync_notifs();
        self.dirty(&SKind::Popup);
    }

    /// клавиша в поле; false — поле свёрнуто
    pub fn reply_key(&mut self, e: &KeyEvent) -> bool {
        if !self.st.reply.open {
            return false;
        }
        match e.keysym {
            Keysym::Escape => self.reply_fold(),
            Keysym::Return | Keysym::KP_Enter => self.reply_send(),
            _ => {
                let mods = self.mods;
                App::edit_field(&mut self.st.reply.field, e, &mods);
            }
        }
        self.dirty_where(|k| matches!(k, SKind::Notifs(_) | SKind::Popup));
        true
    }
}
