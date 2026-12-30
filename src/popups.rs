// Всплывашки бара (ЛКМ по модулю): календарь + история уведомлений, звук (выход, микрофон,
// громкость программ), музыка (обложка, кнопки, перемотка, эквалайзер), сеть (график ↓↑, Wi-Fi),
// bluetooth, система, трей (trayMode = arrow: значки программ списком).
// Клик мимо — закрыть (ловец кликов в app.rs), Esc — тоже.

use crate::app::{App, SKind, State};
use crate::font::PX;
use crate::gfx::R;
use crate::ui::{Act, Tone, Ui};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};

/// виды всплывашек: `popup KIND`, `hikari open KIND`, shot
pub const KINDS: &[&str] = &[
    "cal",
    "sound",
    "media",
    "net",
    "bt",
    "sys",
    "bat",
    "tray",
    "control",
    "wallhaven",
    "fan",
    "jobs",
];

impl State {
    /// открыта всплывашка этого вида
    pub fn popup_is(&self, kind: &str) -> bool {
        self.popup.as_ref().is_some_and(|p| p.kind == kind)
    }
}

/// открытая всплывашка рисует плеер (время, полоса позиции)
pub fn shows_player(st: &State) -> bool {
    st.popup_is("media")
}

/// открытая всплывашка рисует эквалайзер (ему нужен захват звука): у вкладки музыки свой (ctl_viz),
/// у плеера во всплывашке звука — тот же, что в баре (media_viz)
pub fn shows_viz(st: &State) -> bool {
    st.popup_is("media") && st.set.ctl_viz != "off"
}

/// размер всплывашки; вкладки панели управления — все одного размера, со столбиком вкладок
pub fn size(kind: &str, st: &State) -> (i32, i32) {
    if kind == "island" {
        crate::island::panel_size(st)
    } else if kind == "control" {
        crate::ctlpanel::size(st)
    } else if crate::barpop::has(kind) {
        crate::barpop::size(kind, st)
    } else {
        base_size(kind)
    }
}

fn base_size(kind: &str) -> (i32, i32) {
    match kind {
        "flow" => (380, 274),
        _ => (300, 200),
    }
}

pub fn draw(ui: &mut Ui, st: &State, w: i32, h: i32) {
    let Some(p) = &st.popup else { return };
    if p.kind == "island" {
        crate::island::draw_panel(ui, st, &p.out, w, h);
        return;
    }
    if p.kind == "control" {
        crate::ctlpanel::draw(ui, st, w, h);
        return;
    }
    if crate::barpop::has(p.kind) {
        crate::barpop::draw(ui, st, p.kind, w, h);
        return;
    }
    let fr = R::new(0, 0, w - 6, h - 6);
    ui.frame(fr);
    // «язычок» к модулю бара
    let t = ui.t;
    ui.cv.fill(R::new(2, 0, fr.w - 4, 2), t.red);
    let body = R::new(16, 12, w - 38, h - 30);
    if p.kind == "flow" {
        flow_quick(ui, st, body);
    }
    crate::dropdown::draw(ui, st, &crate::app::SKind::Popup, w, h);
}

// ── календарь ───────────────────────────────────────────────────────────────
// ── трей ────────────────────────────────────────────────────────────────────
// trayMode = arrow: в баре одна стрелка, программы — здесь. ЛКМ, ПКМ, СКМ и колесо — как у значка
// в баре; меню программы открывается под её строкой
/// ключ программы трея для закрепления: Id, иначе процесс (имя на шине меняется с каждым запуском)
pub fn tray_key(it: &crate::dbus::TrayItem) -> String {
    if it.id.is_empty() {
        it.app.clone()
    } else {
        it.id.clone()
    }
}

/// значок стоит в баре: все — в режиме «значки», закреплённые — в смешанном
pub fn tray_in_bar(st: &State, it: &crate::dbus::TrayItem) -> bool {
    match st.set.tray_mode.as_str() {
        "arrow" => false,
        "hybrid" => st.set.tray_pinned.contains(&tray_key(it)),
        _ => true,
    }
}

pub fn tray_items(st: &State) -> impl Iterator<Item = &crate::dbus::TrayItem> {
    // сеть показывает модуль `net`: апплет сети в трее её повторял бы (#16)
    let net = st.set.on_bar("net");
    st.tray
        .iter()
        .filter(move |i| i.status != "Passive" && !(net && i.net_applet()))
}

/// имя программы трея для людей: из её .desktop (по процессу или Id), иначе подпись, если она не
/// служебная («discord_status_icon_1», «chrome_status_icon_1»), иначе процесс. Как есть, без перевода
pub fn tray_name(st: &State, it: &crate::dbus::TrayItem) -> String {
    let norm = |s: &str| s.to_lowercase().replace(['-', '_', '.', ' '], "");
    let keys: Vec<String> = [it.app.as_str(), it.id.as_str()]
        .iter()
        .map(|k| norm(k))
        .filter(|k| k.len() >= 3)
        .collect();
    // 1) ярлык с тем же именем или классом окна
    let exact = st.apps.iter().find(|a| {
        [norm(&a.id), norm(&a.wm_class)]
            .iter()
            .any(|i| !i.is_empty() && keys.iter().any(|k| i == k || i.ends_with(k.as_str())))
    });
    if let Some(a) = exact {
        return a.name.clone();
    }
    // 2) своя подпись программы, если она не служебная
    let service_like = |s: &str| {
        s.is_empty()
            || s.contains("status_icon")
            || s.contains("StatusNotifier")
            || s.starts_with(':')
            || s.chars().last().is_some_and(|c| c.is_ascii_digit()) && s.contains('_')
    };
    if !service_like(&it.title) {
        return it.title.clone();
    }
    // 3) ярлык, что запускает эту программу; не ярлыки игр и ссылок (steam steam://rungameid/…)
    let by_exec = st.apps.iter().find(|a| {
        let mut w = a.exec.split_whitespace();
        let bin = norm(w.next().unwrap_or("").rsplit('/').next().unwrap_or(""));
        !bin.is_empty() && !w.any(|x| x.contains("://")) && keys.iter().any(|k| bin == *k)
    });
    if let Some(a) = by_exec {
        return a.name.clone();
    }
    let raw = if !it.app.is_empty() {
        it.app.as_str()
    } else {
        it.id.as_str()
    };
    let clean = raw.split(['_', '-']).next().unwrap_or(raw);
    let mut c = clean.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_else(|| it.icon.clone())
}

// ── сеть ────────────────────────────────────────────────────────────────────
// ── bluetooth ───────────────────────────────────────────────────────────────
// ── батарея ─────────────────────────────────────────────────────────────────
// ── система ─────────────────────────────────────────────────────────────────
impl App {
    pub fn popup_key(&mut self, e: &KeyEvent) {
        if self.st.drop.is_some() && e.keysym == Keysym::Escape {
            return self.drop_close();
        }
        if self.st.reply.list && self.reply_key(e) {
            return;
        }
        if self.wh_key(e) {
            return;
        }
        if self.wifi_key(e) {
            self.dirty(&SKind::Popup);
            return;
        }
        if self.plug_ui_key(e) {
            return;
        }
        if e.keysym == Keysym::Escape {
            // большой вид островка: Esc — сперва обратно к плиткам
            if self.st.popup_is("island") && self.st.island.big.as_ref().is_some_and(|b| !b.back) {
                self.island_click(&Act::IslBack);
                return;
            }
            self.close_popup();
        }
    }

    /// клавиши в поле пароля Wi-Fi (окошко и настройки); false — поле не в фокусе
    pub fn wifi_key(&mut self, e: &KeyEvent) -> bool {
        if self.st.field_focus != Some("wifi") {
            return false;
        }
        match e.keysym {
            Keysym::Escape => {
                self.wifi_forget();
                self.resize_popup();
            }
            Keysym::Return | Keysym::KP_Enter => {
                let ssid = self.st.wifi_target.clone();
                self.wifi_connect(&ssid);
            }
            _ => {
                let mods = self.mods;
                App::edit_field(&mut self.st.wifi_pass, e, &mods);
            }
        }
        true
    }

    /// убрать поле пароля и набранное
    pub fn wifi_forget(&mut self) {
        self.st.wifi_target.clear();
        self.st.wifi_pass.clear();
        if self.st.field_focus == Some("wifi") {
            self.st.field_focus = None;
        }
    }

    /// сперва то, что система уже знает, следом свежий поиск (если радио включено)
    pub fn wifi_look(&self) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let known = crate::net::query_wifi(false);
            let on = known.wifi_on;
            let _ = tx.send(crate::app::Msg::Net(known));
            if on {
                let _ = tx.send(crate::app::Msg::Net(crate::net::query_wifi(true)));
            }
        });
    }

    /// щелчок по сети. Подключённая — отключить; новая с паролем — сначала поле; иначе пробуем,
    /// а если NetworkManager попросит пароль (не сохранён, лежал в KWallet живой сессии, сменили),
    /// поток вернёт `ask` и поле откроется само (app.rs, Msg::Net)
    pub fn wifi_connect(&mut self, ssid: &str) {
        if self.st.net.busy {
            return;
        }
        let Some(n) = self.st.net.nets.iter().find(|n| n.ssid == ssid).cloned() else {
            return;
        };
        if n.active {
            let by = if n.uuid.is_empty() {
                ["id".to_string(), n.ssid.clone()]
            } else {
                ["uuid".to_string(), n.uuid.clone()]
            };
            crate::net::wifi_cmd(
                vec![
                    "connection".into(),
                    "down".into(),
                    by[0].clone(),
                    by[1].clone(),
                ],
                self.tx.clone(),
                self.st.net.clone(),
            );
            return;
        }
        let typed = self.st.wifi_target == ssid && !self.st.wifi_pass.text.is_empty();
        if !n.known && n.secure && !typed && !n.sec.contains("802.1X") {
            self.st.wifi_target = ssid.to_string();
            self.st.wifi_pass.clear();
            self.st.field_focus = Some("wifi");
            // в настройках поле вверху вкладки: к нему не листать
            if self.st.stab == "wifi" {
                self.st.sscroll = (0, "wifi");
                self.dirty(&SKind::Settings);
            }
            self.resize_popup();
            self.dirty(&SKind::Popup);
            return;
        }
        let pass = typed.then(|| std::mem::take(&mut self.st.wifi_pass.text));
        self.st.wifi_target.clear();
        self.st.wifi_pass.clear();
        self.st.field_focus = None;
        crate::net::wifi_connect(n, pass, self.tx.clone(), self.st.net.clone());
        self.resize_popup();
    }
}

// Не исполняем ничего при отрисовке: список только для выбора ручного правила.
const FLOW_BAR_ROWS: usize = 5;

fn flow_bar_rules(st: &State) -> impl Iterator<Item = &crate::flow::Rule> {
    st.flow.rules.iter().filter(|rule| {
        rule.enabled
            && matches!(crate::flow::Flow::rule_event(rule), Some(crate::flow_when::Event::Manual))
    })
}

fn flow_quick(ui: &mut Ui, st: &State, b: R) {
    if st.locked || st.screen_time.suspended || st.config_test.is_some() {
        return;
    }
    let tr = crate::i18n::select;
    let t = ui.t;
    let total = flow_bar_rules(st).count();
    ui.text_in(
        PX,
        R::new(b.x, b.y, b.w, 24),
        tr("Ручной запуск Flow", "Run Flow manually"),
        t.text_hi,
    );
    if total == 0 {
        ui.wrap(
            PX,
            R::new(b.x, b.y + 42, b.w, 54),
            tr("Нет включённых ручных сценариев.", "No enabled manual rules."),
            t.text_dim,
            2,
        );
    }
    for (i, rule) in flow_bar_rules(st).take(FLOW_BAR_ROWS).enumerate() {
        let y = b.y + 32 + i as i32 * 33;
        let x = b.right() - 112;
        ui.cv.text_in(ui.f, PX, R::new(b.x, y, x - b.x - 8, 29), &rule.name, t.text);
        ui.button(
            R::new(x, y, 112, 29),
            tr("Запустить", "Run"),
            "play",
            Tone::Plain,
            false,
            true,
            Act::FlowBarRun(rule.id),
        );
    }
    if total > FLOW_BAR_ROWS {
        ui.text_in(
            PX,
            R::new(b.x, b.y + 199, b.w, 18),
            &crate::tf!("Ещё сценариев: {}", "More rules: {}", total - FLOW_BAR_ROWS),
            t.text_dim,
        );
    }
    ui.button(
        R::new(b.x, b.bottom() - 27, b.w, 28),
        tr("Настройки Flow", "Flow settings"),
        "gear",
        Tone::Plain,
        false,
        true,
        Act::FlowBarSettings,
    );
}
