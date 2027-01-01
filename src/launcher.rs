// Лаунчер: окно поиска поверх всего (`hikari launcher`, кнопка лаунчера в баре и доке).
// Логика — из dart (крейт launch/): приложения, калькулятор, конвертер валют и единиц, перевод,
// питание, «выполнить как команду», fuzzy-поиск nucleo и история запусков. Здесь — окно
// и клавиши как в dart:
//   ↑/↓, Tab, Ctrl+J/K/N/P — выбор (по кругу), PgUp/PgDn — страница, Enter — запустить или
//   скопировать, Shift+Enter — выполнить ввод как команду, Ctrl+Enter — в терминале,
//   Alt+Enter — второе действие строки (перевод на сайте сервиса), Esc — закрыть;
//   Ctrl+A/U/W/V/C/X, Ctrl+Backspace — правка запроса.
// Всё, что выключает машину или завершает сеанс, — только вторым Enter (проверка здесь, а не
// в провайдере). Поиск собирается при первом открытии и остаётся (список приложений — десятки КБ);
// поверхность и буфер — только пока окно открыто.
// i18n: inline pairs

use crate::app::{App, Modal, SKind, State};
use crate::ctlpanel::{blob, icon_mid};
use crate::font::{self, PX};
use crate::gfx::{BoxStyle, R};
use crate::soft;
use crate::theme::CLEAR;
use crate::ui::{Act, Cur, Ui};
use hikari_launch::base::exec;
use hikari_launch::editor::LineEditor;
use hikari_launch::matcher::{Engine, Row};
use hikari_launch::{Action, Icon, Item};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};
use std::time::Duration;

/// высота поля запроса
const HEAD: i32 = 60;
/// id строки «запустить таймер» (timer::parse_phrase)
const TIMER_ROW: &str = "shell:timer";
/// высота строки (иконка 32 и две строки текста)
const ROW: i32 = 50;
/// строк текста у длинного перевода (Item::wrap), больше — многоточие
const WRAP_LINES: usize = 4;
/// вид окна из настроек (`launcher.view`): ширина с тенью, строк без прокрутки, место, анимации
pub struct View {
    pub width: i32,
    pub rows: usize,
    /// "free" — где оставил, "fifth" — на пятой части сверху, "center" — по центру экрана
    pub place: String,
    pub anim: bool,
    pub grid: bool,
    pub descriptions: bool,
    pub always_expanded: bool,
}

pub fn view(st: &State) -> View {
    let v = st.set.launcher.get("view");
    let num = |k: &str, d: i64| {
        v.and_then(|v| v.get(k))
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(d)
    };
    let mut view = View {
        width: num("width", 640).clamp(480, 1000) as i32,
        rows: num("rows", 7).clamp(3, 12) as usize,
        place: v
            .and_then(|v| v.get("place"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("free")
            .to_string(),
        grid: v
            .and_then(|v| v.get("style"))
            .and_then(serde_json::Value::as_str)
            == Some("grid"),
        always_expanded: crate::launchset::always_expanded(&st.set),
        descriptions: v
            .and_then(|v| v.get("descriptions"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true),
        anim: v
            .and_then(|v| v.get("animations"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true),
    };
    // «Пуск»: все программы во всю высоту, частые сверху
    if let Some(d) = &st.launch.docked {
        // список узкий, сетка — своей ширины
        match st.set.taskbar_start_view.as_str() {
            "list" => view.grid = false,
            "grid" => view.grid = true,
            _ => {}
        }
        view.width = if view.grid { view.width } else { DOCKED_W };
        (view.rows, view.place, view.always_expanded) = (d.rows, "docked".into(), true);
    }
    view
}

/// высота «Пуска» в процентах экрана
pub fn start_part(v: &str) -> i32 {
    match v {
        "half" => 35,
        "full" => 75,
        _ => 50,
    }
}

/// место «Пуска» на мониторе высотой oh над панелью толщиной bar: до part процентов высоты
fn docked(out: &str, oh: i32, bar: i32, part: i32) -> Docked {
    let header = oh - bar - HEAD - SHADOW;
    Docked { out: out.into(), at: (SHADOW, header - FIELD_INSET), rows: (((oh * part / 100).min(header + HEAD) - HEAD - 2 * PAD) / ROW).max(3) as usize }
}

/// поверхность: под самый высокий список; лишнее прозрачно и пропускает щелчки
pub fn size(st: &State) -> (i32, i32) {
    let v = view(st);
    (v.width, HEAD + 2 * PAD + v.rows as i32 * ROW + SHADOW)
}

// В файле сохранена позиция поверхности старого лаунчера: поле начиналось на 12 px ниже.
const FIELD_INSET: i32 = 12;
const PAD: i32 = 8;
/// поля списка по бокам
const SIDE: i32 = 8;
const SHADOW: i32 = 6;

// Обратный переход чуть дальше первого: дрожание у границы не гоняет список туда-сюда.
const FLIP_SLOP: i32 = 12;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Placement {
    header: i32,
    screen: i32,
    wanted: i32,
    pub top: i32,
    pub height: i32,
    head: i32,
    above: bool,
    budget: i32,
}

impl Placement {
    fn new(saved_y: i32, screen: i32, rows: usize) -> Self {
        let header = saved_y
            .saturating_add(FIELD_INSET)
            .clamp(0, (screen - HEAD - SHADOW).max(0));
        let wanted = rows as i32 * ROW;
        let g = Self {
            header,
            screen,
            wanted,
            ..Self::default()
        };
        let below = g.room(false);
        g.on_side(below < wanted && g.room(true) > below)
    }

    fn room(self, above: bool) -> i32 {
        if above {
            self.header - 2 * PAD
        } else {
            self.screen - self.header - HEAD - SHADOW - 2 * PAD
        }
        .max(0)
    }

    fn on_side(mut self, above: bool) -> Self {
        self.above = above;
        self.budget = self.wanted.min(self.room(above));
        // Размер буфера при перетаскивании тот же; смещаются только рамка и её ввод.
        self.height = (HEAD + self.wanted + 2 * PAD + SHADOW)
            .min(self.screen)
            .max(1);
        let y = if above {
            self.header - self.wanted - 2 * PAD
        } else {
            self.header
        };
        self.top = y.clamp(0, (self.screen - self.height).max(0));
        self.head = self.header - self.top;
        self
    }

    fn keep_side(self, was_above: bool) -> Self {
        if was_above
            && !self.above
            && self.room(true) >= ROW
            && self.room(false) < self.wanted + FLIP_SLOP
            && self.room(false) < self.room(true) + 2 * FLIP_SLOP
        {
            self.on_side(true)
        } else {
            self
        }
    }

    fn extent_limit(self) -> i32 {
        if self.budget > 0 {
            self.budget + 2 * PAD
        } else {
            0
        }
    }

    fn frame(self, width: i32, extra: i32) -> R {
        R::new(
            0,
            self.head - if self.above { extra } else { 0 },
            width,
            HEAD + extra,
        )
    }
}

// При быстром наборе или развороте мыши новый переход начинается с видимой высоты.
#[derive(Clone, Copy)]
struct Unfold {
    above: bool,
    from: f32,
    to: i32,
    since: std::time::Instant,
    duration: f32,
}

impl Unfold {
    fn at(self, now: std::time::Instant) -> f32 {
        let t = (now.saturating_duration_since(self.since).as_secs_f32() / self.duration).min(1.0);
        self.to as f32 + (self.from - self.to as f32) * (1.0 - t).powi(3)
    }
}

pub(crate) enum CopyDone {
    Plain,
    Emoji(String),
    Item(std::sync::Arc<()>,String),
    Cut(std::sync::Arc<()>,String,std::ops::Range<usize>),
}

/// лаунчер у кнопки «Пуск»: монитор, место и сколько строк влезает
pub struct Docked {
    pub out: String,
    at: (i32, i32),
    rows: usize,
}

/// ширина списка у кнопки «Пуск»
const DOCKED_W: i32 = 440;

#[derive(Default)]
pub struct Launcher {
    /// открыт кнопкой «Пуск» панели задач
    pub docked: Option<Docked>,
    life: std::sync::Arc<()>,
    engine: Option<Engine>,
    position: (i32, i32),
    placement: Placement,
    unfold: std::cell::Cell<Option<Unfold>>,
    /// заливка выбранного: перетекает к новой строке
    glide: crate::motion::Motion,
    /// настройки, из которых собран engine: сменились — собрать заново
    built_from: Option<serde_json::Value>,
    terminal: Vec<String>,
    /// ошибки разбора секций настроек — первой строкой
    errors: Vec<String>,
    pub field: LineEditor,
    /// запрос, по которому посчитаны rows
    asked: String,
    /// полный список по стрелке вниз в пустом поле (без сетки)
    show_all: bool,
    pub rows: Vec<Row>,
    pub sel: usize,
    pub scroll: usize,
    /// строка ждёт второго Enter (перезагрузка, выключение)
    pub armed: Option<String>,
    /// «✓ скопировано» на строке до закрытия
    pub copied: Option<String>,
    /// окно уже закрывается (после запуска или копирования): ввод не принимается
    pub leaving: bool,
    /// где поверхность стояла, когда начали тащить
    drag_from: Option<(i32, i32)>,
    /// прошлый щелчок по шапке — для двойного
    last_click: Option<std::time::Instant>,
    /// своё место окна по имени монитора (~/.local/state/hikari/launcher.json)
    places: Option<std::collections::HashMap<String, (i32, i32)>>,
}

impl Launcher {
    // До нулевой высоты список живёт и принимает ввод на старой стороне.
    fn paint_placement(&self, animate: bool, now: std::time::Instant) -> Placement {
        let wanted = self.placement;
        let Some(a) = self
            .unfold
            .get()
            .filter(|a| animate && a.at(now).round() > 0.0)
        else {
            return wanted;
        };
        wanted.on_side(a.above)
    }

    #[cfg(test)]
    fn extent(&self, shown: Placement, target: i32, animate: bool, now: std::time::Instant) -> (i32, bool) {
        self.extent_scaled(shown, target, animate, now, 1.)
    }

    fn extent_scaled(
        &self,
        shown: Placement,
        target: i32,
        animate: bool,
        now: std::time::Instant,
        speed: f32,
    ) -> (i32, bool) {
        let flip = animate && shown.above != self.placement.above;
        let target = if flip { 0 } else { target };
        let mut a = self
            .unfold
            .get()
            .filter(|a| a.above == shown.above)
            .unwrap_or(Unfold {
                above: shown.above,
                from: 0.0,
                to: 0,
                since: now,
                duration: 0.14,
            });
        if !animate || a.to != target {
            let from = if animate {
                a.at(now).min(shown.extent_limit() as f32)
            } else {
                target as f32
            };
            a = Unfold {
                from,
                to: target,
                since: now,
                duration: (if flip { 0.09 } else { 0.14 }) * speed.max(0.1),
                ..a
            };
        }
        let value = (a.at(now).round() as i32).min(shown.extent_limit());
        self.unfold.set(Some(a));
        (value, flip || value != target)
    }

    fn input_budget(&self) -> i32 {
        self.unfold.get().map_or(self.placement.budget, |a| {
            self.placement.on_side(a.above).budget
        })
    }

    pub fn engine(&self) -> Option<&Engine> {
        self.engine.as_ref()
    }
    pub fn engine_mut(&mut self) -> Option<&mut Engine> {
        self.engine.as_mut()
    }
    /// собрать поиск заново при следующем открытии (свежие курсы в кэше)
    pub fn forget_engine(&mut self) {
        self.built_from = None;
    }
}

// ── рисование ───────────────────────────────────────────────────────────────

// Один расчёт для отрисовки, колеса и клавиатуры. Перевод, команды и
// смешанные результаты остаются строками с подсказками и подтверждениями.
#[derive(Clone, Copy)]
struct Layout {
    cols: usize,
    lines: usize,
    height: i32,
}

impl Layout {
    fn new(v: &View, rows: &[Row], budget: i32) -> Self {
        if v.grid && !rows.is_empty() && rows.iter().all(|r| r.item.id.starts_with("app:")) {
            let height = if v.descriptions { 106 } else { 86 };
            Self {
                cols: ((v.width - SHADOW - 2 * SIDE) / 112).max(1) as usize,
                lines: (budget / height).max(1) as usize,
                height,
            }
        } else {
            Self {
                cols: 1,
                lines: (budget / ROW).max(1) as usize,
                height: ROW,
            }
        }
    }

    // Высокая строка перевода может занять несколько обычных строк экрана.
    fn page_start(
        self,
        last: usize,
        l: &Launcher,
        fonts: &mut font::Fonts,
        fw: i32,
        budget: i32,
    ) -> usize {
        if self.cols != 1 || l.rows.is_empty() {
            return self.reveal(last, 0);
        }
        let mut start = last;
        let mut used = row_h(fonts, &l.rows[last], fw);
        while start > 0 {
            let h = row_h(fonts, &l.rows[start - 1], fw);
            if used + h > budget {
                break;
            }
            used += h;
            start -= 1;
        }
        start
    }

    fn last_page(self, l: &Launcher, fonts: &mut font::Fonts, fw: i32, budget: i32) -> usize {
        if self.cols == 1 && !l.rows.is_empty() {
            self.page_start(l.rows.len() - 1, l, fonts, fw, budget)
        } else {
            self.max_scroll(l.rows.len())
        }
    }

    fn selected_scroll(
        self,
        scroll: usize,
        l: &Launcher,
        fonts: &mut font::Fonts,
        fw: i32,
        budget: i32,
    ) -> usize {
        self.reveal(l.sel, scroll)
            .max(self.page_start(l.sel, l, fonts, fw, budget))
            .min(self.last_page(l, fonts, fw, budget))
    }

    fn max_scroll(self, count: usize) -> usize {
        count.div_ceil(self.cols).saturating_sub(self.lines) * self.cols
    }

    fn reveal(self, index: usize, scroll: usize) -> usize {
        let line = index / self.cols;
        let first = (scroll / self.cols).clamp((line + 1).saturating_sub(self.lines), line);
        first * self.cols
    }
}

/// Рамка для ввода и отступ поверхности; станут видимы вместе с этим кадром.
pub fn draw(ui: &mut Ui, st: &State, w: i32) -> (R, (i32, i32)) {
    let t = ui.t;
    let l = &st.launch;
    let fw = w - 6;
    let v = view(st);
    let now = std::time::Instant::now();
    let animate = v.anim && st.animations();
    let g = l.paint_placement(animate, now);
    let margin = (l.position.0, g.top);
    let layout = Layout::new(&v, &l.rows, g.budget);
    let cols = layout.cols as i32;
    let mut cells = Vec::new();
    let mut list_h = 0;
    let start = (l.scroll / layout.cols * layout.cols).min(layout.last_page(l, ui.f, fw, g.budget));
    for (k, row) in l
        .rows
        .iter()
        .skip(start)
        .take(layout.lines * layout.cols)
        .enumerate()
    {
        let h = if cols == 1 {
            row_h(ui.f, row, fw)
        } else {
            layout.height
        };
        let col = k as i32 % cols;
        if col == 0 {
            if list_h + h > g.budget && (list_h > 0 || g.budget == 0) {
                break;
            }
            list_h += h.min(g.budget);
        }
        let x = col * (fw - 2 * SIDE) / cols;
        let right = (col + 1) * (fw - 2 * SIDE) / cols;
        cells.push(R::new(SIDE + x, list_h - h.min(g.budget), right - x, h));
    }
    let shown = cells.len().div_ceil(layout.cols);
    let target = if shown > 0 { list_h + 2 * PAD } else { 0 };
    let (extent, moving) = l.extent_scaled(g, target, animate, now, st.set.anim_speed);
    ui.anim |= moving;
    let fr = g.frame(fw, extent);
    ui.cv.pxbox(fr, &BoxStyle::new(t.glass_bg(), CLEAR).shadow(4).radius(HEAD / 2));
    ui.zone(fr, Act::Block, Cur::Default);

    let field = R::new(PAD, g.head + PAD, fw - 2 * PAD, HEAD - 2 * PAD);
    blob(ui, field, field.h / 2, t.surface);
    let what = (l.field.text(), l.field.cursor(), l.field.selection());
    soft::search(ui, field, what, &crate::tf!("Поиск", "Search"), ui.blink && !l.leaving, 19);
    // шапка — ручка окна: тащить, двойной щелчок — обратно в центр
    if l.docked.is_none() {
        ui.zone(R::new(0, g.head, fw, HEAD), Act::LaunchDrag, Cur::Default);
    }
    if shown == 0 || extent <= 2 * PAD {
        return (fr, margin);
    }

    // список
    let edge = if g.above { g.head } else { g.head + HEAD };
    let lr = R::new(
        SIDE,
        if g.above { fr.y + PAD } else { edge + PAD },
        fw - 2 * SIDE,
        extent - 2 * PAD,
    );
    ui.cv.push_clip(lr);
    ui.zone(lr, Act::LaunchList, Cur::Default);
    // Список доезжает до своей строки: рисуется с той, что сейчас сверху, и с запасом на одну. Размер
    // окна при этом — уже от конечного места
    let top = start / layout.cols;
    let at = crate::bars::glide(ui, st, crate::bars::Bar::Launch, crate::bars::tag(l.field.text()), top as f32).max(0.0);
    let from = if at == top as f32 { start } else { at.floor() as usize * layout.cols };
    let last = cells.clone();
    if from != start || at != top as f32 {
        cells.clear();
        let mut y = 0;
        for (k, row) in l.rows.iter().skip(from).enumerate() {
            let col = k as i32 % cols;
            let h = if cols == 1 { row_h(ui.f, row, fw) } else { layout.height };
            if k == 0 {
                y = -((at - at.floor()) * h as f32).round() as i32;
            }
            if col == 0 && y >= lr.h {
                break;
            }
            let (x, right) = (col * (fw - 2 * SIDE) / cols, (col + 1) * (fw - 2 * SIDE) / cols);
            cells.push(R::new(SIDE + x, y, right - x, h));
            if col + 1 == cols {
                y += h;
            }
        }
    }
    // заливка выбранного едет, а не перескакивает; уехала вместе со строкой — держится за неё
    let mut picked = None;
    let away = l.sel.checked_sub(start).and_then(|k| last.get(k)).is_none();
    if let Some(c) = l.sel.checked_sub(from).and_then(|k| cells.get(k)).filter(|_| away) {
        let r = [c.x, c.y, c.w, c.h].map(|v| v as f32);
        l.glide.put(crate::motion::key(1, 0), r);
        blob(ui, R::new(c.x, lr.y + c.y + 1, c.w, c.h - 2), 20, t.surface_hi);
    }
    if let Some(c) = l.sel.checked_sub(start).and_then(|k| last.get(k)) {
        let to = [c.x, c.y, c.w, c.h].map(|v| v as f32);
        let key = crate::motion::key(1, 0);
        if !animate || moving {
            l.glide.put(key, to);
        }
        let at = l.glide.rect(ui, st, key, to, to, crate::motion::Feel(34.0, 1.0)).map(|v| v.round() as i32);
        let armed = l.rows.get(l.sel).is_some_and(|r| l.armed.as_deref() == Some(r.item.id.as_str()));
        // подтверждение — тревожным цветом: следующий Enter перезагрузит или выключит
        let fill = if armed { t.alert } else { t.surface_hi };
        blob(ui, R::new(at[0], lr.y + at[1] + 1, at[2], at[3] - 2), 20, fill);
        picked = Some(R::new(at[0], lr.y + at[1], at[2], at[3]));
    }
    for (k, mut r) in cells.into_iter().enumerate() {
        r.y += lr.y;
        let i = from + k;
        let row = &l.rows[i];
        if cols > 1 {
            draw_tile(ui, &row.item, i == l.sel, r, v.descriptions);
        } else {
            draw_row(ui, st, row, i, r, v.descriptions);
        }
        ui.zone(r.inter(&lr), Act::LaunchRow(row.item.id.clone()), Cur::Pointer);
    }
    // подсказка едет вместе с заливкой
    if let Some(r) = picked.filter(|_| cols == 1) {
        draw_hint(ui, st, r);
    }
    let total = l.rows.len().div_ceil(layout.cols);
    // полоса — на поле справа от списка
    ui.cv.pop_clip();
    crate::bars::bar(ui, st, crate::bars::Bar::Launch, R::new(fw - 7, lr.y, 3, lr.h), (shown as i32, total as i32), at, t.text_faint);
    (fr, margin)
}

fn row_h(fonts: &mut font::Fonts, r: &Row, fw: i32) -> i32 {
    if !r.item.wrap {
        return ROW;
    }
    let lines = fonts
        .wrap(PX, &r.item.title, fw - 2 * SIDE - text_x() - 130, WRAP_LINES)
        .len()
        .max(1) as i32;
    ROW + (lines - 1) * fonts.line(PX)
}

const fn text_x() -> i32 {
    60
}

fn draw_tile(ui: &mut Ui, item: &Item, selected: bool, r: R, descriptions: bool) {
    let t = ui.t;
    let icon = R::new(r.x + (r.w - 48) / 2, r.y + 8, 48, 48);
    draw_icon(ui, &item.icon, &item.title, icon, selected);
    let title = R::new(r.x + 7, r.y + 59, r.w - 14, 21);
    let label = ui.f.elide(PX, &item.title, title.w);
    ui.cv.text_center(
        ui.f,
        PX,
        title,
        &label,
        if selected { t.text_hi } else { t.text },
    );
    if descriptions {
        let sub = ui.f.elide(PX, &item.subtitle, title.w);
        ui.cv.text_center(
            ui.f,
            PX,
            R::new(title.x, title.y + 20, title.w, 20),
            &sub,
            t.text_dim,
        );
    }
}

fn draw_row(ui: &mut Ui, st: &State, row: &Row, i: usize, r: R, descriptions: bool) {
    let t = ui.t;
    let l = &st.launch;
    let it = &row.item;
    let sel = i == l.sel;
    let armed = l.armed.as_deref() == Some(it.id.as_str());
    // иконка
    let ic = R::new(r.x + 12, r.y + (ROW - 36) / 2, 36, 36);
    draw_icon(ui, &it.icon, &it.title, ic, sel);
    // текст: название (с подсветкой совпавших букв) и подпись
    let x = r.x + text_x();
    let hint_w = if sel { 128 } else { 0 };
    let tw = r.right() - x - 10 - hint_w;
    let lh = ui.f.line(PX);
    let white = crate::theme::WHITE;
    let title_c = if armed { white } else if sel { t.text_hi } else { t.text };
    let subtitle = descriptions || !it.id.starts_with("app:");
    let mut y = r.y + if subtitle { (ROW - 2 * lh) / 2 } else { (ROW - lh) / 2 };
    if it.wrap {
        let lines = ui.f.wrap(PX, &it.title, tw, WRAP_LINES);
        for ln in &lines {
            ui.cv.text(ui.f, PX, x, y, ln, title_c);
            y += lh;
        }
    } else {
        let title = if it.busy {
            format!("{}{}", it.title.trim_end_matches('…'), dots(st))
        } else {
            it.title.clone()
        };
        let shown = ui.f.elide(PX, &title, tw);
        ui.cv.text(ui.f, PX, x, y, &shown, title_c);
        // совпавшие буквы — поверх тем же знаком цветом акцента
        if !row.highlight.is_empty() {
            let chars: Vec<char> = shown.chars().collect();
            let full = shown == title;
            for &h in &row.highlight {
                let h = h as usize;
                if h >= chars.len() || (!full && h + 1 >= chars.len()) {
                    continue;
                }
                let pre: String = chars[..h].iter().collect();
                let px = x + ui.f.width(PX, &pre);
                ui.cv.text(
                    ui.f,
                    PX,
                    px,
                    y,
                    &chars[h].to_string(),
                    if armed { white } else { t.text_hi },
                );
            }
        }
        y += lh;
    }
    // подпись: «Нажмите Enter ещё раз…», «✓ скопировано» или от провайдера
    if subtitle {
        let sub_c = if armed { white.alpha(0.8) } else { t.text_dim };
        let sub = if l.copied.as_deref() == Some(it.id.as_str()) {
            crate::tf!("✓ скопировано", "✓ copied")
        } else {
            it.subtitle.clone()
        };
        let sub = ui.f.elide(PX, &sub, tw);
        ui.cv.text(ui.f, PX, x, y, &sub, sub_c);
    }
}

/// «…» ожидания сети: точки по одной, по полсекунды
fn dots(st: &State) -> &'static str {
    match (st.started.elapsed().as_millis() / 400) % 3 {
        0 => ".",
        1 => "..",
        _ => "...",
    }
}

/// подсказка у выбранной строки: что сделает Enter
fn draw_hint(ui: &mut Ui, st: &State, r: R) {
    let t = ui.t;
    let l = &st.launch;
    let Some(it) = l.rows.get(l.sel).map(|r| &r.item) else {
        return;
    };
    let armed = l.armed.as_deref() == Some(it.id.as_str());
    let white = crate::theme::WHITE;
    let hint = match &it.action {
        _ if armed => crate::tf!("↵ ещё раз", "↵ again"),
        Action::Spawn(_) => crate::tf!("↵ запуск", "↵ open"),
        Action::Copy(_) => crate::tf!("↵ копировать", "↵ copy"),
        Action::Open(_) => crate::tf!("↵ открыть", "↵ open"),
        Action::None => return,
    };
    let w = ui.f.width(PX, &hint) + 24;
    let b = R::new(r.right() - 12 - w, r.y + (ROW - 28) / 2, w, 28);
    blob(ui, b, 14, if armed { white.alpha(0.2) } else { t.dim });
    ui.cv.text_center(ui.f, PX, b, &hint, if armed { white } else { t.text });
}

fn draw_icon(ui: &mut Ui, icon: &Icon, title: &str, r: R, sel: bool) {
    let t = ui.t;
    let img = match icon {
        Icon::Name(n) => ui.ic.app(n, r.w),
        Icon::Path(p) => ui.ic.file(p, r.w),
        _ => None,
    };
    if let Some(img) = img {
        ui.cv
            .image(&img, r.x + (r.w - img.w) / 2, r.y + (r.h - img.h) / 2, 1.0);
        return;
    }
    // плитка: значок шелла, знак (=, валюта, Aa) или первая буква названия
    blob(ui, r, r.w / 2, if sel { t.dim } else { t.border });
    match icon {
        Icon::Builtin(b) => {
            let name = match *b {
                "lock" => "lock",
                "sleep" => "moon",
                "reboot" => "reboot",
                "power" => "power",
                "logout" => "exit",
                "run" => "term",
                "swap" => "repeat",
                "error" => "close",
                "timer" => "timer",
                _ => "dots",
            };
            icon_mid(ui, r, name, r.w * 5 / 9, if *b == "error" { t.alert } else { t.text_hi });
        }
        Icon::Glyph(g) => {
            ui.cv.text_center(
                ui.f,
                if g.chars().count() > 1 {
                    PX
                } else {
                    font::px(19)
                },
                r,
                g,
                t.text_hi,
            );
        }
        _ => {
            let c: String = title
                .chars()
                .next()
                .map(|c| c.to_uppercase().collect())
                .unwrap_or_default();
            ui.cv.text_center(ui.f, font::px(19), r, &c, t.text_dim);
        }
    }
}

// ── место окна ──────────────────────────────────────────────────────────────

/// магнит к центру, px
const SNAP: i32 = 10;

fn places_path() -> std::path::PathBuf {
    hikari_px::paths::state_dir().join("launcher.json")
}

impl App {
    fn launcher_places(&mut self) -> &mut std::collections::HashMap<String, (i32, i32)> {
        self.st.launch.places.get_or_insert_with(|| {
            std::fs::read_to_string(places_path())
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or_default()
        })
    }

    /// место по умолчанию: посередине; на пятой части высоты сверху или по центру экрана
    fn launcher_home(&self, out: &str) -> (i32, i32) {
        if let Some(d) = &self.st.launch.docked {
            return d.at;
        }
        let (ow, oh) = self.output_size(out);
        let (w, h) = size(&self.st);
        let y = if view(&self.st).place == "center" {
            ((oh - h) / 2).max(0)
        } else {
            oh / 5
        };
        ((ow - w) / 2, y)
    }

    /// где открыть на этом мониторе: (x, y, своё ли место). Своё — только при «где оставил»
    /// и в пределах экрана
    pub fn launcher_place(&mut self, out: &str) -> (i32, i32, bool) {
        let (ow, oh) = self.output_size(out);
        let home = self.launcher_home(out);
        let w = size(&self.st).0;
        let free = view(&self.st).place == "free";
        match self.launcher_places().get(out).copied().filter(|_| free) {
            Some((x, y)) => (
                x.clamp(0, (ow - w).max(0)),
                y.clamp(0, (oh - HEAD - 18).max(0)),
                true,
            ),
            None => (home.0, home.1, false),
        }
    }

    pub fn launcher_geometry(&mut self, out: &str, x: i32, y: i32) -> Placement {
        let g = Placement::new(y, self.output_size(out).1, view(&self.st).rows);
        self.st.launch.position = (x, y);
        self.st.launch.placement = g;
        g
    }

    // Переставляем рамку и пиксели одним коммитом: при смене стороны поле не мигает на другом краю.
    fn launcher_position(&mut self, sid: u32, out: &str, x: i32, y: i32) {
        let was_above = self.st.launch.placement.above;
        let g = self.launcher_geometry(out, x, y).keep_side(was_above);
        self.st.launch.placement = g;
        let Some(s) = self.surfs.get_mut(&sid) else {
            return;
        };
        if s.h != g.height {
            s.layer.set_size(s.w as u32, g.height as u32);
            s.layer.commit();
        }
        self.mark(sid);
    }

    pub fn launcher_output_changed(&mut self) {
        if self.st.modal != Some(Modal::Launcher) {
            return;
        }
        let Some((id, out, free)) = self
            .surfs
            .iter()
            .find(|(_, s)| s.kind == SKind::Modal && !s.closing)
            .map(|(id, s)| (*id, s.output.clone(), s.anchor_side == "launcher-free"))
        else {
            return;
        };
        let (ow, oh) = self.output_size(&out);
        let (x, y) = if free {
            self.st.launch.position
        } else {
            self.launcher_home(&out)
        };
        let (x, y) = (
            x.clamp(0, (ow - size(&self.st).0).max(0)),
            y.clamp(0, (oh - HEAD - FIELD_INSET - SHADOW).max(0)),
        );
        let v = view(&self.st);
        if self.st.launch.position != (x, y)
            || self.st.launch.placement != Placement::new(y, oh, v.rows)
        {
            self.launcher_position(id, &out, x, y);
            let l = &mut self.st.launch;
            let layout = Layout::new(&v, &l.rows, l.placement.budget);
            l.scroll = layout.selected_scroll(
                l.scroll,
                l,
                &mut self.res.fonts,
                v.width - SHADOW,
                l.placement.budget,
            );
        }
    }

    pub fn launcher_drag(&mut self, sid: u32, dx: f64, dy: f64) {
        let Some((out, side)) = self
            .surfs
            .get(&sid)
            .map(|s| (s.output.clone(), s.anchor_side.clone()))
        else {
            return;
        };
        let start = *self
            .st
            .launch
            .drag_from
            .get_or_insert(self.st.launch.position);
        if side != "launcher-free" {
            if let Some(s) = self.surfs.get_mut(&sid) {
                s.layer.set_anchor(
                    smithay_client_toolkit::shell::wlr_layer::Anchor::TOP
                        | smithay_client_toolkit::shell::wlr_layer::Anchor::LEFT,
                );
                s.anchor_side = "launcher-free".into();
            }
        }
        let (ow, oh) = self.output_size(&out);
        let home = self.launcher_home(&out);
        let mut x = (start.0 + dx.round() as i32).clamp(0, (ow - size(&self.st).0).max(0));
        let mut y = (start.1 + dy.round() as i32).clamp(0, (oh - HEAD - 18).max(0));
        if (x - home.0).abs() <= SNAP {
            x = home.0;
        }
        if (y - home.1).abs() <= SNAP {
            y = home.1;
        }
        self.launcher_position(sid, &out, x, y);
    }

    pub fn launcher_drag_end(&mut self) {
        if self.st.launch.drag_from.take().is_none() {
            return;
        }
        let Some(out) = self
            .find(&SKind::Modal)
            .first()
            .and_then(|id| self.surfs.get(id))
            .map(|s| s.output.clone())
        else {
            return;
        };
        let home = self.launcher_home(&out);
        let m = self.st.launch.position;
        // «по центру» и «на пятой сверху»: сдвиг — только до закрытия
        if view(&self.st).place != "free" {
            return;
        }
        let places = self.launcher_places();
        if m == home {
            places.remove(&out);
        } else {
            places.insert(out, m);
        }
        let text = serde_json::to_string(&*places).unwrap_or_default();
        let _ = crate::config::write_atomic(&places_path(), &text);
    }

    /// щелчок по шапке без сдвига: второй подряд — в центр
    pub fn launcher_header_click(&mut self) {
        let now = std::time::Instant::now();
        if self
            .st
            .launch
            .last_click
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(400))
        {
            self.st.launch.last_click = None;
            self.launcher_center();
        } else {
            self.st.launch.last_click = Some(now);
        }
    }

    /// `hikari launcher center`, двойной щелчок: плавно (200 мс) в центр, своё место забыто
    pub fn launcher_center(&mut self) {
        let Some(sid) = self
            .find(&SKind::Modal)
            .first()
            .copied()
            .filter(|_| self.st.modal == Some(Modal::Launcher))
        else {
            // закрыт — просто забыть места
            self.st.launch.places = Some(Default::default());
            let _ = crate::config::write_atomic(&places_path(), "{}");
            return;
        };
        let from = self.st.launch.position;
        let Some(out) = self.surfs.get(&sid).map(|s| s.output.clone()) else {
            return;
        };
        let to = self.launcher_home(&out);
        self.launcher_places().remove(&out);
        let text = serde_json::to_string(&*self.launcher_places()).unwrap_or_default();
        let _ = crate::config::write_atomic(&places_path(), &text);
        if from == to {
            return;
        }
        if let Some(s) = self.surfs.get_mut(&sid) {
            if s.anchor_side != "launcher-free" {
                return;
            }
        }
        let t0 = std::time::Instant::now();
        let anim = self.st.animations() && view(&self.st).anim;
        let _ = self.handle.insert_source(
            calloop::timer::Timer::immediate(),
            move |_, _, app: &mut App| {
                if !app.surfs.contains_key(&sid) {
                    return calloop::timer::TimeoutAction::Drop;
                }
                let k = if anim {
                    (t0.elapsed().as_secs_f32() / 0.2).min(1.0)
                } else {
                    1.0
                };
                let e = 1.0 - (1.0 - k).powi(3);
                let x = from.0 + ((to.0 - from.0) as f32 * e).round() as i32;
                let y = from.1 + ((to.1 - from.1) as f32 * e).round() as i32;
                app.launcher_position(sid, &out, x, y);
                let _ = app.conn.flush();
                if k >= 1.0 {
                    calloop::timer::TimeoutAction::Drop
                } else {
                    calloop::timer::TimeoutAction::ToDuration(Duration::from_millis(16))
                }
            },
        );
    }
}

// ── поведение ───────────────────────────────────────────────────────────────

/// умолчания питания под шелл, если в настройках своих нет: блокирует сам шелл (logind-сигнал
/// Lock он не слушает, `loginctl lock-session` не сделал бы ничего), выход — командой своего
/// компоновщика
fn with_defaults(cfg: &serde_json::Value) -> serde_json::Value {
    let mut cfg = if cfg.is_object() {
        cfg.clone()
    } else {
        serde_json::json!({})
    };
    let exe = hikari_px::paths::self_exe().to_string_lossy().into_owned();
    let logout: &[&str] = if crate::features::SWAY {
        &["swaymsg", "exit"]
    } else if crate::features::HYPRLAND {
        &["hyprctl", "dispatch", "exit"]
    } else if crate::features::LABWC {
        &["labwc", "--exit"]
    } else if crate::features::UMBRIEL {
        &["umbriel", "msg", "session-quit", "skip-confirmation"]
    } else {
        &["niri", "msg", "action", "quit", "--skip-confirmation"]
    };
    if let Some(root) = cfg.as_object_mut() {
        let p = root.entry("power").or_insert_with(|| serde_json::json!({}));
        if let Some(p) = p.as_object_mut() {
            p.entry("lock")
                .or_insert_with(|| serde_json::json!([exe, "lock"]));
            p.entry("logout")
                .or_insert_with(|| serde_json::json!(logout));
        }
    }
    cfg
}

impl App {
    /// `hikari msg launcher`: с панелью задач — «Пуск» на мониторе с фокусом, иначе обычный лаунчер
    pub fn launcher_call(&mut self) {
        if crate::taskbar::on(&self.st.set) {
            let out = self.focus_out();
            self.launcher_start(&out);
        } else {
            self.launcher_toggle();
        }
    }

    /// обычный лаунчер: открыть; открыт — закрыть
    pub fn launcher_toggle(&mut self) {
        if !crate::features::LAUNCHER {
            return;
        }
        if self.st.modal == Some(Modal::Launcher) {
            self.close_modal();
            return;
        }
        self.st.launch.docked = None;
        self.launcher_prepare();
        self.toggle_modal(Modal::Launcher);
    }

    /// кнопка «Пуск»: лаунчер растёт вверх от панели задач, поле поиска внизу
    pub fn launcher_start(&mut self, out: &str) {
        if !crate::features::LAUNCHER {
            return;
        }
        if self.st.modal == Some(Modal::Launcher) {
            self.close_modal();
            return;
        }
        // панель под полноэкранным окном или спрятана — поднять вместе с «Пуском»; закроют его —
        // peek_tick уберёт и её
        if !self.st.peek.on && (self.st.game.fullscreen || self.bar_tucked(out)) {
            self.peek_set(true);
        }
        let part = start_part(&self.st.set.taskbar_start_h);
        self.st.launch.docked = Some(docked(out, self.output_size(out).1, crate::bar::thick(&self.st.set), part));
        self.launcher_prepare();
        self.toggle_modal(Modal::Launcher);
    }

    /// перед показом: поиск по нынешним настройкам, пустой запрос, свежий список приложений
    fn launcher_prepare(&mut self) {
        self.plug_query_reset();
        self.launcher_engine();
        let l = &mut self.st.launch;
        l.unfold.set(None);
        l.field = LineEditor::default();
        l.asked.clear();
        l.armed = None;
        l.copied = None;
        l.leaving = false;
        self.launcher_update();
    }

    /// поиск по нынешним настройкам: собрать, если его нет или настройки сменились, иначе —
    /// освежить (новые программы, правка истории на диске)
    pub fn launcher_engine(&mut self) {
        let cfg = with_defaults(&self.st.set.launcher);
        let l = &mut self.st.launch;
        if l.engine.is_none() || l.built_from.as_ref() != Some(&cfg) {
            let (providers, errors, terminal) = match hikari_launch::Config::from_json(&cfg) {
                Ok(c) => {
                    let (p, e) = hikari_launch::providers(&c);
                    (
                        p,
                        e,
                        c.launch
                            .terminal
                            .clone()
                            .filter(|t| !t.is_empty())
                            .unwrap_or_else(exec::default_terminal),
                    )
                }
                Err(e) => {
                    // сломанная секция launch — остальное по умолчанию
                    let c = hikari_launch::Config::default();
                    let (p, mut es) = hikari_launch::providers(&c);
                    es.insert(0, e);
                    (p, es, exec::default_terminal())
                }
            };
            let mut providers: Vec<_> = providers.into_iter().map(|p| {
                if p.id() == "apps" { hikari_launch::apps::background(p) } else { p }
            }).collect();
            providers.push(Box::new(crate::plugins::Provider {
                shared: self.st.plug.shared.clone(),
            }));
            let mut engine = Engine::new(providers, 50);
            engine.set_history(hikari_launch::base::history::History::open());
            let tx = std::sync::Mutex::new(self.tx.clone());
            engine.set_waker(std::sync::Arc::new(move || {
                if let Ok(tx) = tx.lock() {
                    let _ = tx.send(crate::app::Msg::LaunchWake);
                }
            }));
            l.engine = Some(engine);
            l.built_from = Some(cfg);
            l.errors = errors;
            l.terminal = terminal;
        } else if l.engine.as_mut().is_some_and(|e| e.refresh()) {
            // список программ сменился: значки, которых раньше не было, — искать заново
            self.res.icons.forget_missing();
        }
    }

    /// окно закрылось: строки и запрос — из памяти (поиск остаётся)
    pub fn launcher_closed(&mut self) {
        let l = &mut self.st.launch;
        l.rows = Vec::new();
        l.field = LineEditor::default();
        l.asked.clear();
        l.life = Default::default();
        l.show_all = false;
        l.armed = None;
        l.copied = None;
        l.leaving = false;
    }

    /// пересчитать строки по запросу
    fn launcher_update(&mut self) {
        let v = view(&self.st);
        let l = &mut self.st.launch;
        let q = l.field.text().to_owned();
        l.show_all &= q.is_empty();
        l.armed = None;
        l.asked = q.clone();
        l.rows = l
            .engine
            .as_mut()
            .map(|e| {
                if v.grid && q.trim().is_empty() {
                    e.all()
                        .into_iter()
                        .filter(|r| r.item.id.starts_with("app:"))
                        .collect()
                } else if l.show_all || (v.always_expanded && q.trim().is_empty()) {
                    e.all()
                } else {
                    e.query(&q)
                }
            })
            .unwrap_or_default();
        l.sel = 0;
        l.scroll = 0;
        // таймер фразой («5m чай», «в 18:30 созвон», «секундомер») — первой строкой
        if let Some((plan, label)) = crate::timer::parse_phrase(&q) {
            let what = match plan {
                crate::timer::Plan::Count(s) => {
                    crate::tf!("Таймер {}", "Timer {}", crate::timer::fmt(s))
                }
                crate::timer::Plan::Alarm(h, m) => {
                    crate::tf!("Будильник на {:02}:{:02}", "Alarm at {:02}:{:02}", h, m)
                }
                crate::timer::Plan::Stopwatch => crate::tf!("Секундомер", "Stopwatch"),
            };
            let title = if label.is_empty() {
                what
            } else {
                format!("{what} — {label}")
            };
            let sub = crate::tf!(
                "Enter — запустить · виден в задачах",
                "Enter to start · shown in tasks"
            );
            l.rows.insert(
                0,
                Row {
                    item: Item::new(TIMER_ROW, title, sub, Icon::Builtin("timer"), Action::None),
                    highlight: Vec::new(),
                },
            );
        }
        if !l.errors.is_empty() {
            let item = Item::new(
                "launcher:config-error",
                crate::tf!("Ошибка в настройках лаунчера", "Launcher settings error"),
                l.errors.join("; "),
                Icon::Builtin("error"),
                Action::None,
            );
            l.rows.insert(
                0,
                Row {
                    item,
                    highlight: Vec::new(),
                },
            );
            l.sel = usize::from(l.rows.len() > 1);
        }
    }

    /// то же, но выбор остаётся на месте (пришли курсы или перевод)
    fn launcher_update_keep(&mut self) {
        let (sel, scroll) = (self.st.launch.sel, self.st.launch.scroll);
        let id = self.st.launch.rows.get(sel).map(|r| r.item.id.clone());
        self.launcher_update();
        let v = view(&self.st);
        let fw = v.width - SHADOW;
        let budget = self.st.launch.input_budget();
        let layout = Layout::new(&v, &self.st.launch.rows, budget);
        let l = &mut self.st.launch;
        // запрос адресован плагину его префиксом: ответ пришёл позже строк программ, но ждали его
        let asked = sel == 0
            && l.rows.first().is_some_and(|r| {
                self.st.plug.shared.lock().is_ok_and(|s| s.addressed(l.field.text(), &r.item.id))
            });
        l.sel = id
            .filter(|_| !asked)
            .and_then(|id| l.rows.iter().position(|r| r.item.id == id))
            .unwrap_or_else(|| sel.min(l.rows.len().saturating_sub(1)));
        l.scroll = layout.selected_scroll(scroll, l, &mut self.res.fonts, fw, budget);
    }

    /// Раз в секунду, только у открытого лаунчера. Без изменений строки не пересчитываем.
    pub fn launcher_refresh_open(&mut self) {
        if self.st.modal == Some(Modal::Launcher)
            && !self.st.launch.leaving
            && self.st.launch.engine.as_mut().is_some_and(|e| e.refresh())
        {
            self.res.icons.forget_missing();
            self.launcher_update_keep();
            self.dirty(&SKind::Modal);
        }
    }

    /// провайдер получил данные из сети: спросить заново
    pub fn launcher_woke(&mut self) {
        self.launcher_refresh_open();
        if self.st.modal != Some(Modal::Launcher)
            || self.st.launch.field.text().trim().is_empty()
            || self.st.launch.leaving
        {
            return;
        }
        self.launcher_update_keep();
        self.dirty(&SKind::Modal);
    }

    fn launcher_move(&mut self, delta: isize) {
        let v = view(&self.st);
        let fw = v.width - SHADOW;
        let budget = self.st.launch.input_budget();
        let layout = Layout::new(&v, &self.st.launch.rows, budget);
        let l = &mut self.st.launch;
        if l.rows.is_empty() {
            return;
        }
        let last = l.rows.len() as isize - 1;
        // по одной — по кругу, как Spotlight; страницей — до края
        let next = l.sel as isize + delta;
        l.sel = if delta.abs() == 1 {
            next.rem_euclid(last + 1)
        } else {
            next.clamp(0, last)
        } as usize;
        l.scroll = layout.selected_scroll(l.scroll, l, &mut self.res.fonts, fw, budget);
        self.launcher_disarm();
    }

    /// строка ждала подтверждения — вернуть ей настоящую подпись
    fn launcher_disarm(&mut self) {
        if self.st.launch.armed.take().is_some() {
            self.launcher_update_keep();
        }
    }

    /// колесо над списком
    pub fn launcher_scroll(&mut self, up: bool) {
        let v = view(&self.st);
        let fw = v.width - SHADOW;
        let budget = self.st.launch.input_budget();
        let layout = Layout::new(&v, &self.st.launch.rows, budget);
        let l = &mut self.st.launch;
        let max = layout.last_page(l, &mut self.res.fonts, fw, budget);
        l.scroll = if up {
            l.scroll.saturating_sub(layout.cols)
        } else {
            (l.scroll + layout.cols).min(max)
        };
        self.dirty(&SKind::Modal);
    }

    /// бегунок полосы: верхний видимый ряд
    pub(crate) fn launcher_to(&mut self, row: usize) {
        let v = view(&self.st);
        let fw = v.width - SHADOW;
        let budget = self.st.launch.input_budget();
        let layout = Layout::new(&v, &self.st.launch.rows, budget);
        let l = &mut self.st.launch;
        l.scroll = (row * layout.cols).min(layout.last_page(l, &mut self.res.fonts, fw, budget));
    }

    pub fn launcher_hover(&mut self, i: usize) {
        if self.st.launch.sel != i && !self.st.launch.leaving {
            self.st.launch.sel = i;
            self.launcher_disarm();
        }
    }

    /// Shift+ПКМ по строке: ярлык приложения (его .desktop) — на рабочий стол
    pub fn launcher_to_desk(&mut self, i: usize) {
        let Some(row) = self.st.launch.rows.get(i) else {
            return;
        };
        let title = row.item.title.clone();
        let Some(src) = hikari_launch::apps::desktop_file(&row.item.id) else {
            return;
        };
        let dir = crate::desk::desktop_dir();
        let _ = std::fs::create_dir_all(&dir);
        let name = src.file_name().map(|n| n.to_owned()).unwrap_or_default();
        let dst = dir.join(&name);
        let ok = !dst.exists() && std::fs::copy(&src, &dst).is_ok() && {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dst, std::fs::Permissions::from_mode(0o755)).is_ok()
        };
        let body = if ok {
            crate::tf!(
                "ярлык «{}» на рабочем столе",
                "«{}» shortcut is on the desktop",
                title
            )
        } else if dst.exists() {
            crate::tf!(
                "«{}» уже на рабочем столе",
                "«{}» is already on the desktop",
                title
            )
        } else {
            crate::tf!(
                "не вышло положить «{}» на стол",
                "couldn't put «{}» on the desktop",
                title
            )
        };
        self.toast_note(&crate::tf!("Лаунчер", "Launcher"), &body);
        self.st.launch.sel = i;
        self.dirty(&SKind::Modal);
    }

    /// ПКМ по строке: приложение — в закреплённые дока (уже закреплённое не трогаем)
    pub fn launcher_pin(&mut self, i: usize) {
        let Some(id) = self
            .st
            .launch
            .rows
            .get(i)
            .and_then(|r| r.item.id.strip_prefix("app:"))
            .map(|id| id.trim_end_matches(".desktop").to_string())
        else {
            return;
        };
        // закрепляется там, что сейчас на экране: на панели задач или в доке
        if crate::taskbar::on(&self.st.set) {
            if !crate::taskbar::pins(&self.st.set).contains(&id) {
                self.task_pin(&id);
            }
        } else if !self.st.set.dock_pins.contains(&id) {
            self.st.set.dock_pins.push(id);
            self.settings_changed();
            self.sync_dock();
        }
        self.st.launch.sel = i;
        self.dirty(&SKind::Modal);
    }

    pub fn launcher_click(&mut self, i: usize) {
        if self.st.launch.leaving {
            return;
        }
        self.st.launch.sel = i;
        self.launcher_activate(i, false);
        self.dirty(&SKind::Modal);
    }

    /// Shift+Enter (или Enter, когда ничего не нашлось): ввод как команда
    fn launcher_run_query(&mut self, in_terminal: bool) {
        let l = &mut self.st.launch;
        let Some(e) = l.engine.as_mut() else { return };
        let q = l.field.text().to_owned();
        let rows = e.fallback(&q);
        if rows.is_empty() {
            return;
        }
        l.rows = rows;
        l.sel = 0;
        l.scroll = 0;
        self.launcher_activate(0, in_terminal);
    }

    /// Alt+Enter: второе действие строки
    fn launcher_secondary(&mut self) {
        let l = &self.st.launch;
        let Some(Action::Open(url)) = l.rows.get(l.sel).and_then(|r| r.item.secondary.clone())
        else {
            return;
        };
        if exec::spawn(
            &hikari_launch::Spawn::new(vec!["xdg-open".into(), url]),
            &l.terminal,
        )
        .is_ok()
        {
            self.launcher_leave(0);
        }
    }

    fn launcher_activate(&mut self, i: usize, in_terminal: bool) {
        // строка таймера: запустить по той же фразе
        if self
            .st
            .launch
            .rows
            .get(i)
            .is_some_and(|r| r.item.id == TIMER_ROW)
        {
            if let Some((plan, label)) = crate::timer::parse_phrase(self.st.launch.field.text()) {
                self.timer_launch(&plan, &label);
                self.launcher_leave(0);
            }
            return;
        }
        let l = &mut self.st.launch;
        let Some(row) = l.rows.get_mut(i) else { return };
        let id = row.item.id.clone();
        // пункт плагина с "id": выбор — ему, лаунчер закрывается
        if let Action::Spawn(s) = &row.item.action {
            if s.argv.first().map(String::as_str) == Some(crate::plugins::PICK) && s.argv.len() == 3
            {
                let (pid, pick) = (s.argv[1].clone(), s.argv[2].clone());
                self.plug_pick(&pid, &pick);
                self.launcher_leave(0);
                return;
            }
        }
        let l = &mut self.st.launch;
        let Some(row) = l.rows.get_mut(i) else { return };
        match &row.item.action {
            // последняя линия защиты: что бы ни сказал провайдер, команда, что выключит машину
            // или завершит сеанс, ждёт второго Enter
            Action::Spawn(s)
                if (s.confirm || exec::is_power_action(&s.argv))
                    && l.armed.as_deref() != Some(id.as_str()) =>
            {
                row.item.subtitle = crate::tf!(
                    "Нажмите Enter ещё раз, чтобы подтвердить",
                    "Press Enter again to confirm"
                );
                l.armed = Some(id);
                l.sel = i;
                return;
            }
            Action::Spawn(s) => {
                let mut s = s.clone();
                s.terminal |= in_terminal;
                let term = l.terminal.clone();
                // уже работает — показать её, а не вторую копию
                let app = id.strip_prefix("app:").filter(|_| !in_terminal).map(|a| a.trim_end_matches(".desktop"));
                let shown = app.is_some_and(|a| {
                    let (s, term) = (s.clone(), term.clone());
                    self.reopen(a, move || { let _ = exec::spawn(&s, &term); })
                });
                if !shown && exec::spawn(&s, &term).is_err() {
                    return;
                }
            }
            Action::Copy(text) => {
                copy_later(self.tx.clone(),text.clone(),CopyDone::Item(l.life.clone(),id));
                return;
            }
            Action::Open(url) => {
                if exec::spawn(
                    &hikari_launch::Spawn::new(vec!["xdg-open".into(), url.clone()]),
                    &l.terminal,
                )
                .is_err()
                {
                    return;
                }
            }
            Action::None => return,
        }
        if let Some(e) = self.st.launch.engine.as_mut() { e.record(&id); }
        self.launcher_leave(0);
    }

    pub(crate) fn text_copied(&mut self, action: CopyDone, ok: bool) {
        if !ok { return; }
        match action {
            CopyDone::Plain => (),
            CopyDone::Emoji(ch) => self.toast_note(&format!("{ch} {}",crate::tf!("скопировано","copied")), &crate::tf!("вставь через Ctrl+V","paste with Ctrl+V")),
            CopyDone::Item(life,id) if self.st.modal == Some(Modal::Launcher) && std::sync::Arc::ptr_eq(&life,&self.st.launch.life) => {
                let l = &mut self.st.launch;
                if let Some(e) = l.engine.as_mut() { e.record(&id); }
                l.copied = Some(id); self.launcher_leave(600);
            }
            CopyDone::Cut(life,before,range) if self.st.modal == Some(Modal::Launcher) && std::sync::Arc::ptr_eq(&life,&self.st.launch.life) => {
                let q = &mut self.st.launch.field;
                if q.text() == before && q.selection()==Some(range) {
                    q.delete_selection(); self.launcher_update(); self.dirty(&SKind::Modal);
                }
            }
            _ => (),
        }
    }

    /// закрыть окно через ms (ввод уже не принимается)
    fn launcher_leave(&mut self, ms: u64) {
        self.st.launch.leaving = true;
        if ms == 0 {
            self.close_modal();
            return;
        }
        self.dirty(&SKind::Modal);
        let _ = self.handle.insert_source(
            calloop::timer::Timer::from_duration(Duration::from_millis(ms)),
            |_, _, app: &mut App| {
                if app.st.modal == Some(Modal::Launcher) && app.st.launch.leaving {
                    app.close_modal();
                }
                calloop::timer::TimeoutAction::Drop
            },
        );
    }

    pub fn launcher_key(&mut self, e: &KeyEvent) {
        if self.st.launch.leaving {
            return;
        }
        let m = self.mods;
        let ctrl_letter = if m.ctrl {
            crate::keys::latin_letter(e)
        } else {
            None
        };
        let layout = Layout::new(
            &view(&self.st),
            &self.st.launch.rows,
            self.st.launch.input_budget(),
        );
        let cols = layout.cols as isize;
        let grid_nav = cols > 1 && !m.ctrl && !m.shift;
        let step: Option<isize> = match e.keysym {
            Keysym::Up => Some(-cols),
            Keysym::Down => Some(cols),
            Keysym::Left if grid_nav => Some(-1),
            Keysym::Right if grid_nav => Some(1),
            Keysym::ISO_Left_Tab => Some(-1),
            Keysym::Tab => Some(1),
            Keysym::Page_Up => Some(-cols * layout.lines as isize),
            Keysym::Page_Down => Some(cols * layout.lines as isize),
            _ => match ctrl_letter {
                Some('K' | 'P') => Some(-1),
                Some('J' | 'N') => Some(1),
                _ => None,
            },
        };
        // пустое поле, ничего не показано: стрелка вниз — все приложения (частые сверху, затем по имени)
        if e.keysym == Keysym::Down
            && self.st.launch.field.text().is_empty()
            && self.st.launch.rows.is_empty()
        {
            self.st.launch.show_all = true;
            self.launcher_update();
            self.dirty(&SKind::Modal);
            return;
        }
        if let Some(d) = step {
            self.launcher_move(d);
            self.dirty(&SKind::Modal);
            return;
        }
        let enter = matches!(e.keysym, Keysym::Return | Keysym::KP_Enter);
        match e.keysym {
            Keysym::Escape => {
                self.close_modal();
                return;
            }
            _ if enter && m.alt => self.launcher_secondary(),
            _ if enter && m.shift => self.launcher_run_query(m.ctrl),
            _ if enter && self.st.launch.rows.is_empty() => self.launcher_run_query(m.ctrl),
            _ if enter => {
                let i = self.st.launch.sel;
                self.launcher_activate(i, m.ctrl);
            }
            _ => {
                let (ctrl, shift) = (m.ctrl, m.shift);
                let q = &mut self.st.launch.field;
                match e.keysym {
                    Keysym::BackSpace if ctrl => q.delete_word_back(),
                    Keysym::BackSpace => q.backspace(),
                    Keysym::Delete => q.delete(),
                    Keysym::Left if ctrl => q.word_left(shift),
                    Keysym::Left => q.left(shift),
                    Keysym::Right if ctrl => q.word_right(shift),
                    Keysym::Right => q.right(shift),
                    Keysym::Home => q.home(shift),
                    Keysym::End => q.end(shift),
                    _ if ctrl => match ctrl_letter {
                        Some('A') => q.select_all(),
                        Some('E') => q.end(false),
                        Some('U') => q.delete_to_start(),
                        Some('W') => q.delete_word_back(),
                        Some('C') => {
                            if let Some(t) = q.selected_text() {
                                copy_later(self.tx.clone(),t.to_owned(),CopyDone::Plain);
                            }
                        }
                        Some('X') => {
                            if let Some(t) = q.selected_text().map(str::to_owned) {
                                if let Some(range) = q.selection() {
                                    copy_later(self.tx.clone(), t, CopyDone::Cut(self.st.launch.life.clone(), q.text().into(), range));
                                }
                            }
                        }
                        Some('V') => {
                            if let Some(t) = hikari_px::ui::paste() {
                                q.insert(&t);
                            }
                        }
                        _ => return,
                    },
                    _ => match e.utf8.as_deref() {
                        Some(t) if !t.is_empty() && !t.chars().any(char::is_control) => q.insert(t),
                        _ => return,
                    },
                }
                if self.st.launch.field.text() != self.st.launch.asked {
                    self.launcher_update();
                }
            }
        }
        self.dirty(&SKind::Modal);
    }
}

impl App {
    /// `launcher query ТЕКСТ` (nest.sh): как будто набрали
    pub fn launcher_test_query(&mut self, q: &str) {
        if self.st.modal != Some(Modal::Launcher) {
            self.launcher_toggle();
        }
        let mut f = LineEditor::default();
        f.insert(q);
        self.st.launch.field = f;
        self.launcher_update();
        self.dirty(&SKind::Modal);
    }

    /// `launcher key down|up|enter|shift-enter|esc` (nest.sh)
    pub fn launcher_test_key(&mut self, k: &str) {
        match k {
            "down" | "up" => {
                let cols = Layout::new(
                    &view(&self.st),
                    &self.st.launch.rows,
                    self.st.launch.input_budget(),
                )
                .cols as isize;
                self.launcher_move(if k == "down" { cols } else { -cols });
            }
            "enter" => {
                let i = self.st.launch.sel;
                self.launcher_activate(i, false);
            }
            "shift-enter" => self.launcher_run_query(false),
            "esc" => self.close_modal(),
            _ => {}
        }
        self.dirty(&SKind::Modal);
    }
}

/// текст в буфер обмена через wl-copy (он сам остаётся служить буфером)
pub(crate) fn copy_later(tx:calloop::channel::Sender<crate::app::Msg>, text:String, after:CopyDone) {
    std::thread::spawn(move || {
        let _ = tx.send(crate::app::Msg::TextCopied(after,copy_text(&text)));
    });
}

pub fn copy_text(text: &str) -> bool {
    copy_with(std::process::Command::new("wl-copy"),text)
}
fn copy_with(mut command:std::process::Command, text:&str) -> bool {
    use std::{io::Write,os::fd::AsRawFd,process::Stdio,time::{Duration,Instant}};
    let Ok(mut ch) = command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else { return false; };
    let mut pipe = ch.stdin.take().expect("piped stdin");
    let result = (|| {
        if unsafe { libc::fcntl(pipe.as_raw_fd(),libc::F_SETFL,libc::O_NONBLOCK) } < 0 { return false; }
        let until = Instant::now()+Duration::from_secs(8);
        let mut bytes = text.as_bytes();
        while !bytes.is_empty() && Instant::now()<until {
            match pipe.write(bytes) {
                Ok(0) => return false,
                Ok(n) => bytes = &bytes[n..],
                Err(e) if e.kind()==std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(5)),
                Err(e) if e.kind()==std::io::ErrorKind::Interrupted => continue,
                Err(_) => return false,
            }
        }
        drop(pipe);
        while bytes.is_empty() && Instant::now()<until {
            match ch.try_wait() {
                Ok(Some(s)) => return s.success(),
                Ok(None) => std::thread::sleep(Duration::from_millis(5)),
                Err(_) => return false,
            }
        }
        false
    })();
    if !result && !matches!(ch.try_wait(),Ok(Some(_))) { let _=ch.kill(); let _=ch.wait(); }
    result
}

/// открыт ли лаунчер — для тика (точки ожидания сети)
pub fn busy(st: &State) -> bool {
    st.modal == Some(Modal::Launcher) && st.launch.rows.iter().any(|r| r.item.busy)
}

#[cfg(test)]
mod tests {
    use super::{HEAD, Launcher, Layout, PAD, Placement, ROW, SHADOW};
    use std::time::{Duration, Instant};

    #[test]
    fn header_is_fixed_while_the_frame_unfolds_at_either_edge() {
        for y in [0, 100, 550, 690, 935, 1000] {
            let g = Placement::new(y, 1080, 7);
            assert_eq!(g.top + g.head, y + super::FIELD_INSET);
            for extra in [0, 1, 23, g.budget + 2 * PAD] {
                let frame = g.frame(640, extra);
                assert!(frame.y >= 0);
                assert!(frame.y + frame.h + SHADOW <= g.height);
                assert_eq!(frame.y + if g.above { extra } else { 0 }, g.head);
            }
        }
        assert!(!Placement::new(0, 1080, 7).above);
        assert!(Placement::new(930, 1080, 7).above);
    }

    /// «Пуск»: поле прямо над панелью задач, список растёт вверх и не вылезает за экран
    #[test]
    fn start_list_grows_up_from_the_taskbar() {
        use super::{docked, draw, view, Action, Icon, Item, Row};
        use crate::ui::{Act, Ui};
        for (oh, light, part) in [(1080, false, 50), (1080, true, 75), (768, false, 35), (480, false, 75)] {
            let mut st = crate::app::State::new(crate::config::Settings::default(), crate::wm::Wm::default());
            st.set.animations = false;
            st.t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, light);
            st.launch.docked = Some(docked("t", oh, 44, part));
            let v = view(&st);
            assert!(v.always_expanded && !v.grid);
            let (x, y) = st.launch.docked.as_ref().unwrap().at;
            st.launch.position = (x, y);
            st.launch.placement = Placement::new(y, oh, v.rows);
            let g = st.launch.placement;
            assert!(g.above && g.top >= 0 && g.top + g.head + super::HEAD <= oh - 44, "{g:?}");
            st.launch.rows = (0..40).map(|i| Row {
                item: Item::new(format!("app:{i}"), format!("Программа {i}"), "описание".to_string(), Icon::Glyph("A".into()), Action::None),
                highlight: vec![],
            }).collect();
            let (w, h) = (super::size(&st).0, g.height);
            let mut px = vec![0u32; (w * h) as usize];
            let (mut f, mut ic) = (crate::font::Fonts::new(), crate::icons::Icons::new(""));
            let mut ui = Ui {
                cv: crate::gfx::Canvas::new(&mut px, w, h), f: &mut f, ic: &mut ic, t: st.t, zones: vec![],
                ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
            };
            let (frame, _) = draw(&mut ui, &st, w);
            assert!(frame.y >= 0 && frame.bottom() <= h);
            assert!(!ui.zones.iter().any(|z| z.act == Act::LaunchDrag));
            assert_eq!(ui.zones.iter().filter(|z| matches!(z.act, Act::LaunchRow(_))).count(), v.rows.min((g.budget / super::ROW) as usize));
            drop(ui);
            let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") else { continue };
            let rgb = px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
            image::RgbImage::from_raw(w as u32, h as u32, rgb).unwrap().save(format!("{dir}/start-{oh}-{light}.png")).unwrap();
        }
    }

    /// список в обеих темах: выбранная строка, ждущая второго Enter, и обычные
    #[test]
    fn list_and_confirmation_look() {
        use super::{draw, Action, Icon, Item, Row};
        use crate::ui::{Act, Ui};
        let item = |id: &str, title: &str, sub: &str, icon| Row {
            item: Item::new(id, title.to_string(), sub.to_string(), icon, Action::Copy("x".into())),
            highlight: vec![0, 1],
        };
        for light in [false, true] {
            let mut st = crate::app::State::new(crate::config::Settings::default(), crate::wm::Wm::default());
            st.set.animations = false;
            st.t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, light);
            st.launch.placement = Placement::new(20, 700, 7);
            st.launch.rows = vec![
                item("power:reboot", "Перезагрузить", "Нажмите Enter ещё раз", Icon::Builtin("reboot")),
                item("calc:1", "= 18", "Калькулятор", Icon::Glyph("=".into())),
                item("shell:run", "Запустить команду", "Терминал", Icon::Builtin("run")),
            ];
            let (w, h) = super::size(&st);
            for armed in [false, true] {
                st.launch.armed = armed.then(|| "power:reboot".to_string());
                let mut px = vec![0u32; (w * h) as usize];
                let (mut f, mut ic) = (crate::font::Fonts::new(), crate::icons::Icons::new(""));
                let mut ui = Ui {
                    cv: crate::gfx::Canvas::new(&mut px, w, h), f: &mut f, ic: &mut ic, t: st.t, zones: vec![],
                    ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
                };
                let (frame, _) = draw(&mut ui, &st, w);
                assert!(ui.zones.iter().filter(|z| matches!(z.act, Act::LaunchRow(_))).all(|z| z.r.inter(&frame) == z.r));
                assert_eq!(ui.zones.iter().filter(|z| matches!(z.act, Act::LaunchRow(_))).count(), 3);
                drop(ui);
                let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") else { continue };
                let rgb = px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
                image::RgbImage::from_raw(w as u32, h as u32, rgb).unwrap()
                    .save(format!("{dir}/launcher-{}-{armed}.png", if light { "light" } else { "dark" })).unwrap();
            }
        }
    }

    #[test]
    fn exact_fit_prefers_down_and_small_outputs_use_the_larger_side() {
        let fit = 1080 - (super::FIELD_INSET + HEAD + 7 * ROW + 2 * PAD + SHADOW);
        assert!(!Placement::new(fit, 1080, 7).above);
        assert!(Placement::new(fit + 1, 1080, 7).above);
        let g = Placement::new(200, 400, 12);
        assert!(g.above);
        assert_eq!(g.budget, 196);
        let g = Placement::new(50, 400, 12);
        assert!(!g.above);
        assert_eq!(g.budget, 256);
    }

    #[test]
    fn rapid_reversal_starts_at_visible_height_and_disabled_motion_is_immediate() {
        let g = Placement::new(200, 1080, 7);
        let l = Launcher {
            placement: g,
            ..Launcher::default()
        };
        let now = Instant::now();
        assert_eq!(l.extent(g, 230, true, now), (0, true));
        let mid = now + Duration::from_millis(42);
        let (height, _) = l.extent(g, 230, true, mid);
        assert!((1..230).contains(&height));
        assert_eq!(l.extent(g, 0, true, mid), (height, true));
        assert_eq!(
            l.extent(g, 0, true, mid + Duration::from_millis(150)),
            (0, false)
        );
        assert_eq!(l.extent(g, 120, false, mid), (120, false));
    }

    #[test]
    fn crossing_collapses_then_unfolds_and_can_reverse_before_switching() {
        let start = Instant::now();
        let low = Placement::new(710, 1080, 7);
        let high = Placement::new(600, 1080, 7);
        let mut l = Launcher {
            placement: high,
            ..Launcher::default()
        };
        assert_eq!(l.extent(high, 300, false, start), (300, false));
        l.placement = low;
        let g = l.paint_placement(true, start);
        assert!(!g.above);
        assert_eq!(g.top + g.head, low.top + low.head);
        assert_eq!(l.extent(g, 300, true, start), (g.extent_limit(), true));
        let mid = start + Duration::from_millis(32);
        let (part, _) = l.extent(g, 300, true, mid);
        assert!((1..g.extent_limit()).contains(&part));
        l.placement = high;
        let back = l.paint_placement(true, mid);
        assert!(!back.above);
        assert_eq!(l.extent(back, 300, true, mid), (part, true));
        let later = mid + Duration::from_millis(90);
        l.placement = low;
        l.extent(l.paint_placement(true, later), 300, true, later);
        let folded = later + Duration::from_millis(100);
        assert_eq!(l.paint_placement(true, folded), low);
        assert_eq!(l.extent(low, 300, true, folded), (0, true));
        assert_eq!(
            l.extent(low, 300, true, folded + Duration::from_millis(160)),
            (300, false)
        );
        l.placement = high;
        assert_eq!(l.paint_placement(false, folded), high);
        assert_eq!(l.extent(high, 300, false, folded), (300, false));
    }

    #[test]
    fn clipboard_requires_successful_exit_after_writing_the_entire_payload() {
        let run = |status| {
            let mut cmd = std::process::Command::new("sh"); cmd.args(["-c", &format!("cat >/dev/null; exit {status}")]);
            super::copy_with(cmd,&"sample".repeat(90_000))
        };
        assert!(run(0)); assert!(!run(7));
    }
    #[test]
    fn flip_dead_band_keeps_old_side_without_changing_header_position() {
        let fit = 1080 - (super::FIELD_INSET + HEAD + 7 * ROW + 2 * PAD + SHADOW);
        let prev = Placement::new(fit + 1, 1080, 7);
        let back = Placement::new(fit - 1, 1080, 7);
        assert!(prev.above && !back.above);
        let kept = back.keep_side(prev.above);
        assert!(kept.above);
        assert_eq!(kept.top + kept.head, back.top + back.head);
        assert!(
            !Placement::new(fit - super::FLIP_SLOP, 1080, 7)
                .keep_side(prev.above)
                .above
        );
    }

    #[test]
    fn scroll_to_partial_grid_row() {
        let layout = Layout {
            cols: 5,
            lines: 3,
            height: 106,
        };
        assert_eq!(layout.max_scroll(0), 0);
        assert_eq!(layout.max_scroll(15), 0);
        assert_eq!(layout.max_scroll(16), 5);
        assert_eq!(layout.reveal(15, 0), 5);
        assert_eq!(layout.reveal(4, 5), 0);
        assert_eq!(layout.reveal(24, 15), 15);
    }
}
