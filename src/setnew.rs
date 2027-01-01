// Новое окно настроек по макету Nothing: слева крупный заголовок, поиск и вкладки карточками,
// справа строки карточками. Само окно, клавиши и прокрутка — settings.rs.

use crate::app::{SKind, State};
use crate::font::{px, PX};
use crate::gfx::{BoxStyle, RoundBox, C, R};
use crate::settings::{scroll_of, tab, Tab};
use crate::theme::{CLEAR, PRESETS};
use crate::ui::{Act, Cur, Ui};

/// строка слева и справа одной высоты; с пояснением — выше
pub(crate) const LINE: i32 = 40;
const TALL: i32 = 54;
pub(crate) const RAD: i32 = 26;
/// где начинаются карточки: под заголовками
const TOP: i32 = 112;

pub const TABS: &[Tab] = &[
    tab("color", "тема и цвет", "drop", color, "тема, светлая, тёмная, палитра, тон, цвет, акцент, свой цвет, hex, палитра из обоев, цвета обоев, прозрачность, плотность, яркость, затемнение, программы, перекраска, терминал, kitty, Ghostty, foot, GTK, Qt, niri, Hyprland, рамки окон, значки папок, VS Code, Zed, Neovim, Discord, Telegram, Firefox, Zen, Spotify, шаблоны"),
    tab("wall", "обои", "image", crate::wallnew::tab, "обои, картинка, монитор, подгонка, окраска, затемнение, атмосфера, смена, длительность, папка, Wallhaven, ключ API"),
    tab("wallfx", "эффекты обоев", "snow", crate::fxnew::tab, "эффекты обоев, осадки, снег, дождь, гроза, молнии, листья, сакура, туман, свет, оттенки, объекты на обоях, маска, глубина, сугробы, лужи, кадров в секунду"),
    tab("look", "шрифты и значки", "text", look, "шрифт, размер шрифта, значки программ, стиль значков"),
    tab("anim", "анимации", "repeat", anim, "анимации, скорость, закрытие, появление"),
    tab("bar", "бар", "menu", crate::barnew::tab, "бар, вид, высота, ширина, скругление, плашка, модули, край экрана, прятать, островок, панель задач, пуск, поиск на панели, предпросмотр окон, названия окон, кнопка панели, шторка, значки состояния, батарея, проценты, часы, трей, столы, отступы, полка"),
    tab("dock", "док", "tile", dock, "док, край экрана, прятать, размер значков, увеличение, подписи, названия, метки, фон, непрозрачность, размытие, углы, рамка, тень, открытые программы, корзина, лаунчер, разделитель, прыжок"),
    tab("desk", "рабочий стол", "screen", crate::desknew::tab, "рабочий стол, виджеты, редактор виджетов, шрифт виджетов, часы, график, сеть, музыка, фото, календарь, заметки, экранное время, значки файлов, миниатюры, скрытые файлы, папка"),
    tab("notif", "уведомления", "bell", crate::notifnew::tab, "уведомления, не беспокоить, тихо при демонстрации, время на экране, пауза под курсором, срочные, история, карточки, вид, место, картинки, отступ"),
    tab("osd", "OSD", "speaker", osd, "OSD, громкость, микрофон, яркость, раскладка, Caps Lock, место, время на экране, отступ"),
    tab("sound", "звук", "faders", crate::soundnew::tab, "звук, громкость программ, выход программы, микшер, pavucontrol, устройства, колонки, наушники, разъём, режим карты, HDMI, микрофон, уровень микрофона, слышать себя, запрет менять громкость микрофона, автоусиление, эквалайзер, басы, пресет, перезапустить звук, PipeWire, WirePlumber, перезапустить bluetooth, плееры, обложки из сети, умная пауза, продолжить прошлый, картинка в картинке, на всех рабочих столах"),
    tab("launcher", "лаунчер", "search", crate::launchnew::tab, "лаунчер, приложения, калькулятор, курсы, единицы, перевод, питание, выполнить команду, ширина окна, терминал"),
    tab("clipboard", "буфер обмена", "copy", crate::clipnew::tab, "буфер обмена, история буфера, сколько хранить, приват режим, звёздочки, очистить историю"),
    tab("snap", "скриншоты", "camera", crate::snapnew::tab, "скриншоты, снимок, текст со снимка, распознавание, PaddleOCR, tesseract, куда сохранять, папка, шаблон имени, лупа у курсора, курсор на снимке, уведомление, тулбар, панель инструментов, порядок инструментов"),
    tab("shelf", "карман", "folder", crate::shelfnew::tab, "карман, полка, веер, корзина, сжать видео, место, угол, край, файлы, форматы, качество, конвертация, конвертер, картинки из браузера, снятое, закрывать автоматически"),
    tab("flow", "автоматизация", "faders", crate::flownew::tab, "автоматизация, правила, сценарии, Flow, условия, расписание, по времени, запуск программы, при подключении, заготовки"),
    tab("plugins", "плагины", "puzzle", crate::plugnew::tab, "плагины, расширения, песочница, разрешения, интернет плагинам, скрипты, модули бара, команды лаунчера, папка плагинов"),
    tab("wifi", "Wi-Fi", "wifi", crate::sysnew::wifi, "wi-fi, wifi, вайфай, сеть, пароль от сети, искать сети, все подключения"),
    tab("bt", "Bluetooth", "bt", crate::sysnew::bt, "bluetooth, блютуз, наушники, колонки, мышь, клавиатура, сопряжение, подключить, забыть, заряд"),
    tab("system", "блокировка", "lock", crate::sysnew::lock, "заблокировать через, погасить экран, простой, блокировка, процессы, перечитать"),
    tab("time", "экранное время", "chart", crate::timenew::tab, "экранное время, screen time, учёт, статистика, календарь, день, по часам, программы, история, приватность"),
    tab("place", "место и погода", "cloudsun", crate::sysnew::place, "ночной свет, wlsunset, температура, координаты, закат, восход, погода, город, единицы"),
    tab("games", "игры", "dev_pad", crate::sysnew::games, "игры, не беспокоить в играх, steam, gamescope, app-id"),
    #[cfg(feature = "connect-preview")]
    tab("connect", "телефон", "phone", crate::connect_ui::tab, "Hikari Connect, KDE Connect, Android, phone, телефон, сопряжение"),
    tab("svc", "язык и службы", "gear", crate::sysnew::svc, "язык, english, русский, сервер уведомлений, трей, mako, dunst"),
];

/// «О шелле» внизу списка: сама страница и всё о шелле вкладками сверху неё
pub const ABOUT: &[Tab] = &[
    tab("about", "о шелле", "about", crate::aboutnew::tab, "о шелле, версия, память, модули, лог, железо, процессор, видеокарта, система"),
    tab("update", "обновление", "down", crate::aboutpages::update, "обновление, сборка, папка, модули, версия, откат"),
    tab("news", "что нового", "text", crate::aboutpages::whats_new, "новое, что нового, изменения, релиз, версия"),
    tab("config", "конфигурация", "save", crate::aboutpages::config, "конфигурация, импорт, экспорт, JSON, копии, резервные, бэкап, сохранить, вернуть, файл настроек"),
    tab("debug", "отладка", "bug", crate::debug::tab, "отладка, debug, проверка, уведомление, зоны, перезапустить"),
];

/// карточки списка: сколько вкладок в каждой подряд
const GROUPS: &[usize] = &[5, 6, 6, 7 + cfg!(feature = "connect-preview") as usize];

/// меньше этого окно не сжать
pub const MIN: (i32, i32) = (640, 420);

/// размер по макету, но не больше места на экране (с запасом на рамку и зазоры)
pub fn window_size((w, h): (i32, i32)) -> (i32, i32) {
    ((w - 48).clamp(MIN.0, 1240), (h - 48).clamp(MIN.1, 848))
}

pub fn has(id: &str) -> bool {
    all().any(|t| t.id == id)
}

/// все вкладки окна
pub fn all() -> impl Iterator<Item = &'static Tab> {
    // вкладки модуля, что не собран, здесь нет
    TABS.iter().chain(ABOUT).filter(|t| crate::settings::tab_on(t.id))
}

fn side_w(w: i32) -> i32 {
    (w * 24 / 100).clamp(190, 236)
}

/// видимая часть страницы — общая для рисования и колеса
pub fn body_rect(w: i32, h: i32) -> R {
    let x = side_w(w) + 24;
    R::new(x, TOP, (w - x - 28).max(1), (h - TOP - 20).max(1))
}

/// строка карточки: у первой скруглён верх, у последней низ
pub(crate) fn plate(ui: &mut Ui, r: R, first: bool, last: bool, fill: C) {
    if first && last {
        let rad = RAD.min(r.h / 2);
        ui.cv.pxbox(r, &BoxStyle::new(fill, CLEAR).radius(rad));
    } else {
        ui.cv.round_box(
            r,
            &RoundBox {
                cell: 2,
                rad: RAD / 3,
                corners: [first, first, last, last],
                fill,
                outline: CLEAR,
                shadow: 0,
            },
        );
    }
}

pub fn draw(ui: &mut Ui, st: &State, w: i32, h: i32) {
    // подписи окна — с большой буквы, все разом
    ui.tr = crate::i18n::tr_cap;
    let t = ui.t;
    let fr = R::new(0, 0, w, h);
    // до самых углов: окно скругляет компоновщик, своё скругление оставляло бы щель до его рамки
    ui.cv.fill(fr, t.glass_bg());
    if t.glass_bg().a() < 255 {
        ui.cv.blur_rect(fr, 0);
    }
    ui.zone(fr, Act::Block, Cur::Default);
    // за верх окно двигают
    ui.zone(R::new(0, 0, w, TOP - 52), Act::MDrag, Cur::Default);

    side(ui, st, w, h);

    let tb = all().find(|x| x.id == st.stab).unwrap_or(&TABS[0]);
    let about = ABOUT.iter().any(|x| x.id == tb.id);
    let body = body_rect(w, h);
    let close = R::new(body.right() - 36, 40, 36, 36);
    ui.text_in(
        px(28),
        R::new(body.x + 8, 32, body.w - 64, 52),
        if about { ABOUT[0].name } else { tb.name },
        t.text_hi,
    );
    let hov = ui.hover(close);
    ui.cv.pxbox(
        close,
        &BoxStyle::new(if hov { t.surface_hi } else { t.surface }, CLEAR).radius(18),
    );
    ui.cv
        .icon_px("close", close.x + 8, close.y + 8, 20, t.text_hi);
    ui.zone(close, Act::Settings, Cur::Pointer);

    let to = scroll_of(st) as f32;
    let off = crate::bars::glide(ui, st, crate::bars::Bar::Page, crate::bars::tag(st.stab), to).round() as i32;
    ui.zone(
        R::new(body.x, body.y, w - body.x, h - body.y),
        Act::SScroll,
        Cur::Default,
    );
    ui.cv
        .push_clip(R::new(body.x - 4, body.y, body.w + 8, h - body.y));
    ui.cv.reach = i32::MIN;
    let mut page = R::new(body.x, body.y - off, body.w, body.h);
    if about {
        page = about_tabs(ui, st, page, tb.id);
    }
    (tb.draw)(ui, st, page);
    let full = if ui.cv.reach == i32::MIN {
        body.h
    } else {
        (ui.cv.reach + off + 12 - body.y).max(body.h)
    };
    st.sscroll_h.set(full);
    // страница стала короче прокрутки (свернули раскрытое, убрали строку) — к её концу
    let max = (full - body.h).max(0);
    if to > max as f32 {
        st.page_off.set(Some(max));
        ui.anim = true;
    }
    ui.cv.pop_clip();
    crate::bars::bar(ui, st, crate::bars::Bar::Page, R::new(body.right() + 12, body.y, 4, body.h), (body.h, full), off as f32, t.red);
    crate::dropdown::draw(ui, st, &SKind::Settings, w, h);
}

/// видимая часть списка вкладок — общая для рисования и колеса
pub fn list_rect(w: i32, h: i32) -> R {
    let y = TOP + 36 + 12;
    R::new(0, y, side_w(w), (h - y - 12 - LINE - 14).max(1))
}

fn side(ui: &mut Ui, st: &State, w: i32, h: i32) {
    let t = ui.t;
    let sw = side_w(w);
    let (x, cw) = (16, sw - 16);
    ui.text_in(
        px(28),
        R::new(x + 6, 32, cw - 6, 52),
        "настройки",
        t.text_hi,
    );
    ui.field(
        R::new(x, TOP, cw, 36),
        &st.set_search,
        "поиск настроек",
        st.field_focus == Some("set_search"),
        false,
        Act::SField("set_search"),
    );
    let shown = crate::settings::visible(st);
    let rh = LINE;
    let list = list_rect(w, h);
    let mut y = list.y - st.stab_scroll.get();
    let mut from = 0;
    ui.zone(list, Act::SSideScroll, Cur::Default);
    ui.cv.push_clip(list);
    let find = !st.set_search.text.trim().is_empty();
    let mut rail: Vec<(R, (bool, bool), &Tab)> = vec![];
    for n in GROUPS {
        let tabs: Vec<&Tab> = TABS[from..from + n]
            .iter()
            .filter(|x| shown.iter().any(|s| s.id == x.id))
            .collect();
        from += n;
        for (i, tb) in tabs.iter().enumerate() {
            rail.push((R::new(x, y, cw, rh), (i == 0, i + 1 == tabs.len()), tb));
            y += rh + 2;
        }
        if !tabs.is_empty() {
            y += 10;
        }
    }
    let now = rail.iter().position(|r| st.stab == r.2.id || (!has(st.stab) && r.2.id == TABS[0].id));
    // вкладку открыли не отсюда или окно сжали — строка сама встаёт в видимую часть
    if st.stab_seen.replace((st.stab, list.h)) != (st.stab, list.h) {
        if let Some(r) = now.map(|i| rail[i].0) {
            let over = r.y - list.y;
            let by = if over < 0 { over } else { (r.bottom() + 12 - list.bottom()).clamp(0, over) };
            st.stab_scroll.set(st.stab_scroll.get() + by);
            rail.iter_mut().for_each(|r| r.0.y -= by);
            y -= by;
        }
    }
    // строки — там, куда список успел доехать
    let to = st.stab_scroll.get();
    let seen = crate::bars::glide(ui, st, crate::bars::Bar::Side, 0, to as f32).round() as i32;
    rail.iter_mut().for_each(|r| r.0.y += to - seen);
    y += to - seen;
    // заливка перетекает и между карточками, и вниз, к «о шелле»
    let low = R::new(x, h - 14 - LINE, cw, LINE);
    let about = ABOUT.iter().any(|x| x.id == st.stab);
    let spans: Vec<(i32, i32)> = rail.iter().map(|r| (r.0.y, r.0.bottom())).chain([(low.y, low.bottom())]).collect();
    let now = if about { Some(rail.len()) } else { now };
    // «о шелле» внизу стоит на месте, сколько список ни листай
    crate::glide::pinned(st, "side", list.y - seen, rail.len());
    let band = crate::glide::band(ui, st, "side", list.y - seen, &spans, now);
    for (r, ends, tb) in &rail {
        item(ui, *r, *ends, tb.icon, tb.name, band, Act::STab(tb.id));
    }
    if shown.is_empty() {
        ui.text_in(PX, R::new(x + 12, y, cw - 12, 30), "ничего не нашлось", t.text_dim);
    }
    ui.cv.pop_clip();
    st.stab_h.set(y + seen - list.y);
    // «о шелле» внизу всегда. При поиске строка ведёт к найденной вкладке
    // выбранная строка уехала под край списка: её заливка не должна ложиться на «о шелле»
    let under = now.and_then(|i| rail.get(i)).is_some_and(|r| r.0.bottom() > list.bottom());
    let band = band.filter(|_| !under);
    let hot = ABOUT.iter().map(|t| t.id).find(|id| crate::about::news(st, id));
    let hit = ABOUT.iter().map(|t| t.id).find(|id| find && shown.iter().any(|s| s.id == *id));
    item(ui, low, (true, true), "about", ABOUT[0].name, band, Act::STab(hit.or(hot).unwrap_or("about")));
    if let Some(id) = hot.filter(|_| !about) {
        crate::about::dot(ui, st, id, low.right() - 22, low.cy());
    }
}

/// строка списка вкладок. band — где сейчас заливка выбора: строка светлая ровно под ней
pub(crate) fn item(ui: &mut Ui, r: R, ends: (bool, bool), icon: &str, name: &str, band: Option<(i32, i32)>, act: Act) {
    let t = ui.t;
    let paint = |ui: &mut Ui, fill: C, ink: C| {
        plate(ui, r, ends.0, ends.1, fill);
        ui.cv.icon_px(icon, r.x + 12, r.cy() - 10, 20, ink);
        ui.text_in(PX, R::new(r.x + 42, r.y, r.w - 50, r.h), name, ink);
    };
    let lit = band.map_or(R::new(0, 0, 0, 0), |(lo, hi)| R::new(r.x, lo, r.w, hi - lo).inter(&r));
    if lit.h < r.h {
        let (fill, ink) = if ui.hover(r) { (t.surface_hi, t.text_hi) } else { (t.surface, t.text) };
        paint(ui, fill, ink);
    }
    if lit.h > 0 {
        ui.cv.push_clip(lit);
        paint(ui, t.red, t.on_accent);
        ui.cv.pop_clip();
    }
    ui.zone(r, act, Cur::Pointer);
}

// ── строки ──────────────────────────────────────────────────────────────────

pub(crate) enum Kind<'a> {
    Toggle(bool, Act),
    /// варианты одной капсулой: подпись, выбран ли, действие
    Choice(Vec<(&'a str, bool, Act)>),
    /// доля 0..1, подпись внутри, действие
    Slider(f32, String, Act),
    /// список: что выбрано
    Pick(String, Act),
    /// кружки тонов
    Tones,
    Press(Act),
    /// кнопки справа: подпись, главная ли, доступна ли, действие
    Pills(Vec<(String, bool, bool, Act)>),
    /// просто значение справа
    Value(String),
    /// число с «−» и «+» (ключ num_btn)
    Step(String, &'static str),
    /// то же со своими действиями
    Nudge(String, Act, Act),
    /// образцы курсора этой темы
    Cursor(String),
    /// цвета обоев: щелчок берёт цвет, последним — второй акцент
    Wall,
    /// свой цвет: поле, образец, «применить»
    Hex,
    /// свой шаблон с этим номером: включить, убрать, в корзину
    Tmpl(usize),
    /// варианты картинками: настройка дока, а у каждого — значение, подпись, выбран ли, действие
    Pics(&'static str, Vec<(&'static str, &'a str, bool, Act)>),
}

/// картинки варианта: высота, подпись под ней
const PIC: i32 = 76;

pub(crate) struct Row<'a> {
    pub name: &'a str,
    pub sub: &'a str,
    pub kind: Kind<'a>,
    /// значок слева: программы из темы или свой
    pub icon: &'a str,
}

pub(crate) fn row<'a>(name: &'a str, kind: Kind<'a>) -> Row<'a> {
    Row { name, sub: "", kind, icon: "" }
}

/// красная метка: предупреждение рядом с названием. Возвращает ширину; рисует, только если есть где
pub(crate) fn mark(ui: &mut Ui, at: Option<(i32, i32)>, text: &str) -> i32 {
    let face = px(14);
    let w = ui.w(face, text) + 20;
    if let Some((x, y)) = at {
        let r = R::new(x, y, w, 22);
        let red = ui.t.alert;
        ui.cv.pxbox(r, &BoxStyle::new(red, CLEAR).radius(11));
        ui.text_center(face, r, text, C(0xffffffff));
    }
    w
}

/// Переключатель с красной меткой у названия, своей карточкой. В узком окне метка встаёт строкой ниже
pub(crate) fn risky(ui: &mut Ui, b: R, name: &str, sub: &str, warn: &str, on: bool, act: Act) -> i32 {
    let t = ui.t;
    let (x, room) = (b.x + 16, b.w - 32 - 56);
    let side = ui.w(PX, name) + 10;
    let low = side + mark(ui, None, warn) > room;
    let r = R::new(b.x, b.y, b.w, if low { TALL + 28 } else { TALL });
    plate(ui, r, true, true, if ui.hover(r) { t.surface_hi } else { t.surface });
    ui.text_in(PX, R::new(x, r.y + 7, room, 20), name, t.text);
    ui.text_in(PX, R::new(x, r.y + 27, room, 20), sub, t.text_dim);
    mark(ui, Some(if low { (x, r.y + 51) } else { (x + side, r.y + 6) }), warn);
    switch(ui, R::new(r.right() - 56, r.cy() - 12, 40, 24), on);
    ui.zone(r, act, Cur::Pointer);
    r.bottom() + 12
}

/// карточка из строк; возвращает y следующей
pub(crate) fn card(ui: &mut Ui, st: &State, x: i32, mut y: i32, w: i32, rows: Vec<Row>) -> i32 {
    let t = ui.t;
    let n = rows.len();
    for (i, o) in rows.into_iter().enumerate() {
        // широкий выбор не влезает рядом с подписью — встаёт под ней
        let need = match &o.kind {
            Kind::Choice(v) => 6 + v.iter().map(|c| ui.w(PX, c.0) + 24).sum::<i32>(),
            Kind::Slider(..) => (w * 2 / 5).clamp(140, 220),
            Kind::Tones => PRESETS.len() as i32 * 34,
            Kind::Wall => (st.wall_cands.len() as i32 + 1) * 34 + 16,
            Kind::Hex => 250,
            Kind::Step(..) | Kind::Nudge(..) => 118,
            Kind::Pills(v) => v.iter().map(|p| ui.w(PX, &p.0) + 36).sum::<i32>() - 8,
            _ => 0,
        };
        let icon = if o.icon.is_empty() { 0 } else { 40 };
        let below = need > 0 && ui.w(PX, o.name) + icon + need + 48 > w;
        // картинки: сколько в ряд и сколько рядов
        let (cols, lines) = match &o.kind {
            Kind::Pics(_, v) => {
                let n = v.len() as i32;
                // и подпись под картинкой должна влезть целиком
                let longest = v.iter().map(|c| ui.w(PX, c.1)).max().unwrap_or(0);
                let cols = if (w - 22) / n.max(1) >= (longest + 14).max(94) { n } else { (n + 1) / 2 };
                (cols, (n + cols - 1) / cols)
            }
            _ => (1, 0),
        };
        let pics = lines > 0;
        let cursor = matches!(o.kind, Kind::Cursor(_));
        let h = match (below, o.sub.is_empty()) {
            _ if pics => LINE + lines * (PIC + 34),
            _ if cursor => LINE + PIC + 14,
            (true, _) => 78,
            (_, true) if o.icon.is_empty() => LINE,
            (_, true) => LINE + 6,
            _ => TALL,
        };
        let r = R::new(x, y, w, h);
        let whole = matches!(o.kind, Kind::Toggle(..) | Kind::Pick(..) | Kind::Press(..));
        let hov = whole && ui.hover(r);
        plate(ui, r, i == 0, i + 1 == n, if hov { t.surface_hi } else { t.surface });
        let line = R::new(r.x + 16, r.y, r.w - 32, if below || pics || cursor { LINE } else { h });
        let mut tx = line.x;
        if !o.icon.is_empty() {
            // значок — у подписи: кнопки могли уйти на вторую строку
            let c = R::new(line.x - 4, if below { line.cy() } else { r.cy() } - 16, 32, 32);
            let glyph = hikari_px::glyphs::has_icon(o.icon);
            if !glyph && ui.ic.has_app(o.icon) {
                ui.app_icon(o.icon, c.x + 2, c.y + 2, 28, 1.0);
            } else {
                // значка программы в теме нет — свой кружок
                ui.cv.pxbox(c, &BoxStyle::new(t.surface_hi, CLEAR).radius(16));
                let own = if glyph { o.icon } else { "term" };
                ui.cv.icon_px(own, c.x + 7, c.y + 7, 18, t.text_hi);
            }
            tx = c.right() + 12;
        }
        // справа — переключатель, у шаблона — кнопки
        let tw = line.right() - tx - match o.kind {
            Kind::Tmpl(_) => 190,
            Kind::Pills(_) => need + 12,
            // длинное имя не заезжает на выбранное
            Kind::Pick(ref v, _) => ui.w(PX, v).min(line.w * 3 / 5) + 37,
            _ => 56,
        };
        if o.sub.is_empty() {
            let w = if matches!(o.kind, Kind::Pick(..)) { tw } else { line.right() - tx };
            ui.text_in(PX, R::new(tx, line.y, w, line.h), o.name, t.text);
        } else {
            ui.text_in(PX, R::new(tx, line.y + 7, tw, 20), o.name, t.text);
            ui.text_in(PX, R::new(tx, line.y + 27, tw, 20), o.sub, t.text_dim);
        }
        let at = |cw: i32, ch: i32| {
            if below {
                R::new(line.x, r.y + LINE, cw.min(line.w), ch)
            } else {
                R::new(line.right() - cw, r.cy() - ch / 2, cw, ch)
            }
        };
        match o.kind {
            Kind::Toggle(on, act) => {
                switch(ui, at(40, 24), on);
                ui.zone(r, act, Cur::Pointer);
            }
            Kind::Choice(v) => {
                let b = at(need, 30);
                ui.cv
                    .pxbox(b, &BoxStyle::new(t.border, CLEAR).radius(15));
                let mut cx = b.x + 3;
                let cells: Vec<(R, Act)> = v
                    .iter()
                    .map(|x| {
                        let w = ui.w(PX, x.0) + 24;
                        cx += w;
                        (R::new(cx - w, b.y + 3, w, 24), x.2.clone())
                    })
                    .collect();
                let now = v.iter().position(|x| x.1);
                // строк с одним именем на вкладке бывает две: различает их первое действие
                let key = format!("{}/{}/{:?}", st.stab, o.name, v[0].2);
                crate::glide::track(ui, st, &key, &cells, now, t.text, &|ui, i, c, ink| {
                    ui.text_center(PX, c, v[i].0, ink);
                });
            }
            Kind::Slider(v, text, act) => {
                let b = at(if below { line.w } else { need }, 28);
                ui.cv
                    .pxbox(b, &BoxStyle::new(t.border, CLEAR).radius(14));
                let fw = ((b.w as f32 * v.clamp(0.0, 1.0)) as i32).clamp(b.h.min(b.w), b.w);
                let fill = R::new(b.x, b.y, fw, b.h);
                ui.cv
                    .pxbox(fill, &BoxStyle::new(t.red, CLEAR).radius(14));
                // число справа двухцветное: край заливки может пройти через него
                let num = R::new(b.x + 13, b.y, b.w - 26, b.h);
                for (half, ink) in [
                    (fill, t.on_accent),
                    (R::new(fill.right(), b.y, b.right() - fill.right(), b.h), t.text),
                ] {
                    if half.w > 0 {
                        ui.cv.push_clip(half);
                        ui.text_right(PX, num, &text, ink);
                        ui.cv.pop_clip();
                    }
                }
                ui.zone(b, act, Cur::Pointer);
            }
            Kind::Pick(v, act) => {
                pick(ui, line, line.w * 3 / 5, &v, act.clone());
                ui.zone(r, act, Cur::Pointer);
            }
            Kind::Tones => {
                let own = !st.set.accent.is_empty() || st.set.wall_accent;
                let b = at(need, 30);
                let step = (b.w / PRESETS.len() as i32).min(34);
                for (i, p) in PRESETS.iter().enumerate() {
                    let c = R::new(b.right() - (PRESETS.len() - i) as i32 * step + step - 30, b.y, 30, 30);
                    swatch(ui, c, C(0xff00_0000 | p.accent), !own && st.set.palette == p.id);
                    ui.zone(c, Act::SPreset(i), Cur::Pointer);
                }
            }
            Kind::Pills(v) => {
                let b = at(need, 30);
                let mut x = b.x;
                for (s, main, live, act) in v {
                    let w = ui.w(PX, &s) + 28;
                    pill(ui, R::new(x, b.y, w, 30), &s, main, live, act);
                    x += w + 8;
                }
            }
            Kind::Value(v) => {
                // пути и числа — как есть
                let vw = ui.f.width(PX, &v).min(line.w * 2 / 3);
                ui.cv
                    .text_in(ui.f, PX, R::new(line.right() - vw, r.y, vw + 2, r.h), &v, t.text_dim);
            }
            Kind::Step(v, key) => stepper(ui, at(118, 30), &v, Act::SNum(key, -1), Act::SNum(key, 1)),
            Kind::Nudge(v, less, more) => stepper(ui, at(118, 30), &v, less, more),
            Kind::Cursor(theme) => {
                let theme = if theme.is_empty() { "default" } else { &theme };
                let n = SHAPES.len() as i32;
                let b = R::new(line.x, line.bottom() - 2, line.w, PIC);
                ui.cv.pxbox(b, &BoxStyle::new(t.surface_hi, CLEAR).radius(16));
                for (i, names) in SHAPES.iter().enumerate() {
                    let c = R::new(b.x + i as i32 * b.w / n, b.y, b.w / n, b.h);
                    let Some(img) = crate::cursor::shot(theme, names, 48) else { continue };
                    let k = (40.0 / img.w.max(img.h) as f32).min(1.0);
                    let (w, h) = ((img.w as f32 * k) as i32, (img.h as f32 * k) as i32);
                    ui.cv
                        .image_smooth(&img, R::new(c.x + (c.w - w) / 2, c.y + (c.h - h) / 2, w, h), 1.0);
                }
            }
            Kind::Wall => {
                let b = at(need, 30);
                let picked = crate::theme::parse_hex(&st.set.accent);
                for (i, c) in st.wall_cands.iter().enumerate() {
                    let c0 = R::new(b.x + i as i32 * 34, b.y, 30, 30);
                    let on = st.set.wall_accent && picked == Some(*c);
                    swatch(ui, c0, C(0xff00_0000 | c), on);
                    ui.zone(c0, Act::SWallPick(i, st.wall_cands_job), Cur::Pointer);
                }
                // второй акцент — за чертой, его не выбирают
                let x = b.right() - 30;
                ui.cv.fill(R::new(x - 11, b.y + 5, 1, 20), t.dim);
                swatch(ui, R::new(x, b.y, 30, 30), t.accent2, false);
            }
            Kind::Hex => {
                let b = at(need, 30);
                let own = crate::theme::parse_hex(&st.hex.text);
                if let Some(h) = own {
                    swatch(ui, R::new(b.x, b.y, 30, 30), C(0xff00_0000 | h), false);
                }
                let f = R::new(b.x + 36, b.y, 104, 30);
                ui.field(f, &st.hex, "#rrggbb", st.field_focus == Some("hex"), false, Act::SField("hex"));
                pill(ui, R::new(f.right() + 8, b.y, b.right() - f.right() - 8, 30), "применить", own.is_some(), own.is_some(), Act::SCycle("hex_apply"));
            }
            Kind::Tmpl(i) => {
                let free = st.config_test.is_none();
                let Some(tp) = st.templates.get(i) else { continue };
                let (a, z) = (R::new(line.right() - 178, r.cy() - 15, 86, 30), R::new(line.right() - 86, r.cy() - 15, 86, 30));
                if tp.pending {
                    pill(ui, a, "включить", true, free, Act::STmplEnable(i));
                    pill(ui, z, "убрать", false, free, Act::STmplDrop(i));
                } else if st.tmpl_ask.as_deref() == Some(tp.name.as_str()) {
                    pill(ui, a, "в корзину", true, free, Act::STmplTrash(i));
                    pill(ui, z, "оставить", false, true, Act::SCycle("tmpl_keep"));
                } else {
                    let c = R::new(line.right() - 32, r.cy() - 16, 32, 32);
                    if ui.hover(c) {
                        ui.cv.pxbox(c, &BoxStyle::new(t.dim, CLEAR).radius(16));
                    }
                    ui.cv.icon_px("trash", c.x + 7, c.y + 7, 18, t.text_dim);
                    ui.zone(c, Act::STmplDel(i), Cur::Pointer);
                }
            }
            Kind::Pics(key, v) => {
                let gap = 10;
                let w = (line.w - (cols - 1) * gap) / cols;
                for (i, (value, name, on, act)) in v.into_iter().enumerate() {
                    let (cx, cy) = (i as i32 % cols, i as i32 / cols);
                    let c = R::new(line.x + cx * (w + gap), line.bottom() - 2 + cy * (PIC + 34), w, PIC);
                    let all = R::new(c.x, c.y, c.w, PIC + 26);
                    let hov = ui.hover(all);
                    if on || hov {
                        // кольцо с просветом, как у кружков тона
                        let ring = R::new(c.x - 4, c.y - 4, c.w + 8, c.h + 8);
                        ui.cv
                            .pxbox(ring, &BoxStyle::new(if on { t.red } else { t.dim }, CLEAR).radius(20));
                        let inner = R::new(c.x - 2, c.y - 2, c.w + 4, c.h + 4);
                        ui.cv
                            .pxbox(inner, &BoxStyle::new(t.surface.alpha(1.0), CLEAR).radius(18));
                    }
                    crate::dock_preview::picture(ui, st, c, key, value);
                    let label = R::new(c.x, c.bottom() + 6, c.w, 20);
                    ui.text_center(PX, label, name, if on { t.text_hi } else { t.text_dim });
                    ui.zone(all, act, Cur::Pointer);
                }
            }
            Kind::Press(act) => {
                ui.cv
                    .icon_px("right", line.right() - 18, r.cy() - 9, 18, t.text_dim);
                ui.zone(r, act, Cur::Pointer);
            }
        }
        y += h + 2;
    }
    y + 10
}

/// капсула «−  число  +»
pub(crate) fn stepper(ui: &mut Ui, b: R, v: &str, less: Act, more: Act) {
    let t = ui.t;
    ui.cv.pxbox(b, &BoxStyle::new(t.border, CLEAR).radius(15));
    for (c, icon, act) in [(R::new(b.x, b.y, 30, 30), "min", less), (R::new(b.right() - 30, b.y, 30, 30), "plus", more)] {
        if ui.hover(c) {
            ui.cv.pxbox(c, &BoxStyle::new(t.dim, CLEAR).radius(15));
        }
        ui.cv.icon_px(icon, c.x + 7, c.y + 7, 16, t.text_hi);
        ui.zone(c, act, Cur::Pointer);
    }
    ui.text_center(PX, b, v, t.text);
}

/// выбранное у правого края строки r и стрелка вниз; не шире max. Возвращает, сколько места заняли
pub(crate) fn pick(ui: &mut Ui, r: R, max: i32, v: &str, act: Act) -> i32 {
    let t = ui.t;
    let vw = ui.w(PX, v).min(max);
    ui.cv.icon_px("down", r.right() - 18, r.cy() - 9, 18, t.text_dim);
    let b = R::new(r.right() - 25 - vw, r.y, vw + 2, r.h);
    let own = R::new(b.x, r.y, r.right() - b.x, r.h);
    ui.text_in(PX, b, v, if ui.hover(own) { t.text } else { t.text_dim });
    ui.zone(own, act, Cur::Pointer);
    own.w
}

/// переключатель 40×24
pub(crate) fn switch(ui: &mut Ui, b: R, on: bool) {
    let t = ui.t;
    ui.cv
        .pxbox(b, &BoxStyle::new(if on { t.red } else { t.dim }, CLEAR).radius(12));
    let kx = if on { b.right() - 21 } else { b.x + 3 };
    ui.cv.pxbox(
        R::new(kx, b.y + 3, 18, 18),
        &BoxStyle::new(if on { t.on_accent } else { t.surface.alpha(1.0) }, CLEAR).radius(9),
    );
}

/// Карточка из одних переключателей сеткой: столбцов столько, чтобы влезло самое длинное имя (до
/// трёх). Возвращает y следующей
pub(crate) fn toggles(ui: &mut Ui, x: i32, y: i32, w: i32, list: Vec<(&str, bool, Act)>) -> i32 {
    let t = ui.t;
    let name = list.iter().map(|l| ui.w(PX, l.0)).max().unwrap_or(0);
    let fit = |pad: i32| (w / (name + 40 + 8 + 2 * pad)).clamp(1, 3);
    // поля уже обычных, только если от этого встанет ещё столбец
    let pad = if fit(12) > fit(16) { 12 } else { 16 };
    let cols = fit(pad);
    let n = list.len() as i32;
    let rows = (n + cols - 1) / cols;
    // границы столбцов делят ширину без остатка у края
    let left = |c: i32| x + c * (w + 2) / cols;
    let mut list = list.into_iter();
    for i in 0..rows * cols {
        let (c, r) = (i % cols, i / cols);
        let b = R::new(left(c), y + r * (LINE + 2), left(c + 1) - 2 - left(c), LINE);
        let item = list.next();
        let hov = item.is_some() && ui.hover(b);
        let (top, low) = (r == 0, r + 1 == rows);
        let (l, e) = (c == 0, c + 1 == cols);
        ui.cv.round_box(
            b,
            &RoundBox {
                cell: 2,
                rad: RAD / 3,
                corners: [top && l, top && e, low && l, low && e],
                fill: if hov { t.surface_hi } else { t.surface },
                outline: CLEAR,
                shadow: 0,
            },
        );
        // последний ряд неполный — пустая ячейка держит форму карточки
        let Some((name, on, act)) = item else { continue };
        ui.text_in(PX, R::new(b.x + pad, b.y, b.w - 2 * pad - 46, b.h), name, t.text);
        switch(ui, R::new(b.right() - pad - 40, b.cy() - 12, 40, 24), on);
        ui.zone(b, act, Cur::Pointer);
    }
    y + rows * (LINE + 2) + 10
}

/// кружок цвета; выбранный — в кольце
pub(crate) fn swatch(ui: &mut Ui, c: R, color: C, on: bool) {
    let t = ui.t;
    if on {
        ui.cv.pxbox(c, &BoxStyle::new(t.red, CLEAR).radius(15));
        ui.cv.pxbox(
            R::new(c.x + 2, c.y + 2, 26, 26),
            &BoxStyle::new(t.surface.alpha(1.0), CLEAR).radius(13),
        );
    }
    ui.cv.pxbox(
        R::new(c.x + 4, c.y + 4, 22, 22),
        &BoxStyle::new(color, CLEAR).radius(11),
    );
}

/// кнопка-капсула в строке
pub(crate) fn pill(ui: &mut Ui, r: R, text: &str, main: bool, live: bool, act: Act) {
    let t = ui.t;
    let hov = live && ui.hover(r);
    let fill = match (main, hov) {
        (true, false) => t.red,
        (true, true) => t.text,
        (_, true) => t.dim,
        _ => t.border,
    };
    ui.cv.pxbox(r, &BoxStyle::new(fill, CLEAR).radius(r.h / 2));
    let ink = match (main, live) {
        (true, _) => t.on_accent,
        (_, true) => t.text,
        _ => t.text_faint,
    };
    ui.text_center(PX, r, text, ink);
    if live {
        ui.zone(r, act, Cur::Pointer);
    }
}

fn pct(v: f32) -> String {
    format!("{:.0} %", v * 100.0)
}

/// вкладки «О шелле»; где подписи не влезают, у невыбранных остаются значки
fn about_tabs(ui: &mut Ui, st: &State, b: R, now: &str) -> R {
    let t = ui.t;
    let tabs: Vec<&Tab> = ABOUT.iter().filter(|x| x.id != "debug" || st.about.debug).collect();
    let all = R::new(b.x, b.y, b.w, 44);
    ui.cv.pxbox(all, &BoxStyle::new(t.surface, CLEAR).radius(22));
    let words: Vec<i32> = tabs.iter().map(|x| ui.w(PX, x.name) + 24).collect();
    let room = b.w - 8;
    let wide = words.iter().sum::<i32>() <= room;
    let n = tabs.len() as i32;
    let sizes: Vec<i32> = if wide {
        let spare = (room - words.iter().sum::<i32>()) / n;
        words.iter().map(|w| w + spare).collect()
    } else {
        let own = tabs.iter().position(|x| x.id == now).map_or(0, |i| words[i] + 12);
        tabs.iter().map(|x| if x.id == now { own } else { (room - own) / (n - 1) }).collect()
    };
    let mut x = all.x + 4;
    let cells: Vec<(R, Act)> = tabs
        .iter()
        .zip(sizes)
        .map(|(tb, w)| {
            x += w;
            (R::new(x - w, all.y + 4, w, 36), Act::STab(tb.id))
        })
        .collect();
    let now = tabs.iter().position(|x| x.id == now);
    crate::glide::track(ui, st, "about", &cells, now, t.text, &|ui, i, c, ink| {
        if wide || Some(i) == now {
            ui.text_center(PX, c, tabs[i].name, ink);
        } else {
            ui.cv.icon_px(tabs[i].icon, c.x + (c.w - 20) / 2, c.cy() - 10, 20, ink);
        }
    });
    for (tb, (c, _)) in tabs.iter().zip(&cells) {
        if Some(tb.id) != now.map(|i| tabs[i].id) && crate::about::news(st, tb.id) {
            crate::about::dot(ui, st, tb.id, c.right() - 12, c.y + 9);
        }
    }
    R::new(b.x, b.y + 56, b.w, b.h - 56)
}

/// сам шелл: сколько занимает и где что лежит; возвращает низ
pub(crate) fn shell_card(ui: &mut Ui, st: &State, b: R) -> i32 {
    let mods = crate::features::list();
    let mods = if mods.is_empty() { crate::i18n::tr("только ядро").to_string() } else { mods.join(", ") };
    let up = st.started.elapsed().as_secs();
    let y = caption(ui, b.x, b.y, b.w, "шелл");
    let y = card(ui, st, b.x, y, b.w, vec![
        row("память", Kind::Value(crate::tf!("{:.1} МБ", "{:.1} MB", st.rss))),
        row("работает", Kind::Value(crate::tf!("{} ч {} мин", "{} h {} min", up / 3600, up / 60 % 60))),
        row("окон", Kind::Value(st.wm.wins.len().to_string())),
        Row { name: "модули", sub: &mods, kind: Kind::Value(String::new()), icon: "" },
    ]);
    card(ui, st, b.x, y, b.w, vec![
        row("настройки", Kind::Value("~/.config/hikari/settings.json".into())),
        row("команды", Kind::Value("hikari help".into())),
        Row { name: "скопировать лог", sub: "~/.local/state/hikari/hikari.log", kind: Kind::Press(Act::CopyLog), icon: "" },
    ])
}

/// вкладки сверху страницы: одна капсула во всю ширину; возвращает место под ними
pub(crate) fn top_tabs(ui: &mut Ui, st: &State, key: &str, b: R, items: &[(&str, bool, Act)]) -> R {
    let t = ui.t;
    let all = R::new(b.x, b.y, b.w, 44);
    ui.cv.pxbox(all, &BoxStyle::new(t.surface, CLEAR).radius(22));
    let n = items.len().max(1) as i32;
    let mut sizes = vec![(b.w - 8) / n; items.len()];
    // в узком окне длинным подписям места больше, чем коротким
    let words: Vec<i32> = items.iter().map(|x| ui.w(PX, x.0)).collect();
    if words.iter().any(|w| w + 12 > sizes[0]) {
        let spare = (b.w - 8 - words.iter().sum::<i32>()) / n;
        sizes = words.iter().map(|w| w + spare).collect();
    }
    let mut x = all.x + 4;
    let cells: Vec<(R, Act)> = items
        .iter()
        .zip(sizes)
        .map(|(it, w)| {
            x += w;
            (R::new(x - w, all.y + 4, w, 36), it.2.clone())
        })
        .collect();
    let now = items.iter().position(|x| x.1);
    crate::glide::track(ui, st, key, &cells, now, t.text, &|ui, i, c, ink| {
        ui.text_center(PX, c, items[i].0, ink);
    });
    R::new(b.x, b.y + 56, b.w, b.h - 56)
}

fn color(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let b = top_tabs(ui, st, "color", b, &[
        ("палитра", st.color_page == 0, Act::SCycle("color_page_pal")),
        ("программы", st.color_page == 1, Act::SCycle("color_page_apps")),
    ]);
    if st.color_page == 1 {
        return apps(ui, st, b);
    }
    let y = card(ui, st, b.x, b.y, b.w, vec![row(
        "тема",
        Kind::Choice(vec![
            ("тёмная", !s.light, Act::SCycle("theme_dark")),
            ("светлая", s.light, Act::SCycle("theme_light")),
        ]),
    )]);

    let y = caption(ui, b.x, y, b.w, "тон");
    let mut rows = vec![
        row("готовый тон", Kind::Tones),
        Row {
            name: "палитра из обоев",
            sub: "тон берётся из картинки на столе",
            kind: Kind::Toggle(s.wall_accent, Act::SWall("accent")),
            icon: "",
        },
    ];
    if !st.wall_cands.is_empty() {
        rows.push(row("цвета обоев", Kind::Wall));
    }
    rows.push(row("свой цвет", Kind::Hex));
    // сильнее единицы тон уже не становится, а 0 — чисто чёрно-белая
    rows.push(row(
        "сила тона",
        Kind::Slider(s.tint.min(1.0), pct(s.tint.min(1.0)), Act::SSlider("tint", 0.0, 1.0, 10)),
    ));
    let y = card(ui, st, b.x, y, b.w, rows);

    let y = caption(ui, b.x, y, b.w, "панели и плитки");
    let mut rows = vec![flag("без прозрачности", s.opaque, "opaque")];
    if !s.opaque {
        rows.push(row(
            "плотность панелей",
            Kind::Slider(
                (s.glass - 0.15) / 0.85,
                pct(s.glass),
                Act::SSlider("glass", 0.15, 1.0, 17),
            ),
        ));
        rows.push(row(
            "плотность плиток",
            Kind::Slider((s.inner - 0.2) / 0.8, pct(s.inner), Act::SSlider("inner", 0.2, 1.0, 16)),
        ));
    }
    rows.push(row(
        "яркость плиток",
        Kind::Slider(s.lift, pct(s.lift), Act::SSlider("lift", 0.0, 1.0, 20)),
    ));
    rows.push(row(
        "затемнение под меню",
        Kind::Slider(s.dim / 0.8, pct(s.dim), Act::SSlider("dim", 0.0, 0.8, 16)),
    ));
    card(ui, st, b.x, y, b.w, rows);
}

/// Перекраска программ: разделы и значок каждой. Чего здесь нет, встаёт в «Остальные»
const APP_GROUPS: &[(&str, &[(&str, &str)])] = &[
    ("система", &[("gtk", "drop"), ("qt", "drop"), ("icons", "folder")]),
    ("окна", &[("niri", "tile"), ("hyprland", "tile"), ("umbriel", "tile")]),
    (
        "терминалы",
        &[("kitty", "kitty"), ("ghostty", "com.mitchellh.ghostty"), ("foot", "foot"), ("alacritty", "Alacritty"), ("tmux", "term")],
    ),
    (
        "приложения",
        &[("telegram", "telegram"), ("discord", "discord"), ("firefox", "firefox"), ("spicetify", "spotify"), ("fuzzel", "search")],
    ),
    (
        "код и файлы",
        &[("vscode", "code"), ("zed", "zed"), ("nvim", "nvim"), ("yazi", "yazi"), ("bat", "text"), ("btop", "btop")],
    ),
];

/// короткое имя: перечень вариантов уходит в пояснение
fn app_title(name: &str) -> String {
    let name = crate::i18n::tr(name);
    let short = name.split(" (").next().unwrap_or(name);
    short.to_string()
}

fn apps(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let t = ui.t;
    let on = |id: &str| s.theme_apps.iter().any(|a| a == id);
    let h = ui.wrap(
        PX,
        R::new(b.x + 16, b.y, b.w - 32, 60),
        "включённые перекрашиваются в палитру шелла. Выключил — наши файлы и строки из конфигов уходят",
        t.text_dim,
        3,
    );
    let mut y = b.y + h + 8;
    let all: Vec<_> = crate::recolor::apps().filter(|a| a.0 != "templates" && a.0 != "matugen").collect();
    let known = |id: &str| APP_GROUPS.iter().any(|g| g.1.iter().any(|x| x.0 == id));
    let rest: Vec<(&str, &str)> = all.iter().filter(|a| !known(a.0)).map(|a| (a.0, "term")).collect();
    let groups = APP_GROUPS.iter().map(|g| (g.0, g.1)).chain([("остальные", rest.as_slice())]);
    for (name, list) in groups {
        let list: Vec<_> = list
            .iter()
            .filter_map(|(id, icon)| all.iter().find(|a| a.0 == *id).map(|a| (*a, *icon, app_title(a.1))))
            .collect();
        if list.is_empty() {
            continue;
        }
        y = caption(ui, b.x, y, b.w, name);
        let rows = list
            .iter()
            .map(|(a, icon, title)| Row {
                name: title,
                sub: a.2,
                kind: Kind::Toggle(on(a.0), Act::SThemeApp(a.0)),
                icon,
            })
            .collect();
        y = card(ui, st, b.x, y, b.w, rows);
    }
    templates(ui, st, b, y, on("templates"), on("matugen"));
}

/// свои шаблоны: файлы из папки, где вместо цветов {{accent}}, {{bg}}…
fn templates(ui: &mut Ui, st: &State, b: R, y: i32, on: bool, matugen: bool) {
    let t = ui.t;
    let tr = crate::i18n::tr;
    let mut y = caption(ui, b.x, y, b.w, "свои шаблоны");
    let mut rows = vec![Row {
        name: "шаблоны matugen",
        sub: "из твоего конфига, в цветах шелла",
        kind: Kind::Toggle(matugen, Act::SThemeApp("matugen")),
        icon: "",
    }, Row {
        name: "перекрашивать по шаблонам",
        sub: "для программ, которых нет в списке",
        kind: Kind::Toggle(on, Act::SThemeApp("templates")),
        icon: "",
    }];
    if on {
        rows.push(row("открыть папку", Kind::Press(Act::SCycle("tmpl_open"))));
        rows.push(row("добавить файл", Kind::Press(Act::SCycle("tmpl_add"))));
    }
    y = card(ui, st, b.x, y, b.w, rows);
    if !on {
        return;
    }
    // чужой файл ещё ничего не пишет и не запускает: сначала видно, что он сделает
    let subs: Vec<String> = st
        .templates
        .iter()
        .map(|tp| {
            let out = match tp.output.as_deref() {
                Some("") => tr("не текст или больше 64 КБ — не пишется").to_string(),
                None => tr("нет строки «#! output: путь» — не пишется").to_string(),
                Some(o) => format!("→ {o}"),
            };
            match &tp.reload {
                Some(cmd) if tp.pending => crate::tf!("{} · запустит: {}", "{} · runs: {}", out, cmd),
                _ => out,
            }
        })
        .collect();
    let rows: Vec<Row> = st
        .templates
        .iter()
        .zip(&subs)
        .enumerate()
        .map(|(i, (tp, sub))| Row { name: &tp.name, sub, kind: Kind::Tmpl(i), icon: "text" })
        .collect();
    if !rows.is_empty() {
        y = card(ui, st, b.x, y, b.w, rows);
    }
    // у нового шаблона команда и путь видны целиком, а не до края строки
    for (tp, sub) in st.templates.iter().zip(&subs).filter(|x| x.0.pending) {
        let s = format!("{}: {sub}", tp.name);
        y += ui.cv.text_wrap(ui.f, PX, R::new(b.x + 16, y, b.w - 32, 80), &s, t.warn, 4) + 8;
    }
    if !st.tmpl_note.is_empty() {
        ui.cv
            .text_in(ui.f, PX, R::new(b.x + 16, y, b.w - 32, 20), &st.tmpl_note, t.text_dim);
        y += 26;
    }
    let r = R::new(b.x + 16, y, b.w - 32, 160);
    let h = ui.wrap(
        PX,
        r,
        "шаблон — текстовый файл. Первая строка — куда записать: «#! output: ~/.config/программа/colors.conf». Дальше текст конфига, где вместо цветов {{accent}}, {{bg}}, {{text}}, {{color0}}…{{color15}} ({{accent.hex}} — без #, {{accent.rgb}} — r, g, b). Подключи этот файл в программе",
        t.text_faint,
        8,
    );
    // текст зоной не считается: прокрутке нужен его низ
    ui.cv.reach = ui.cv.reach.max(y + h);
}

fn look(ui: &mut Ui, st: &State, b: R) {
    use crate::fonttab;
    let s = &st.set;
    let key = "font_shell";
    let y = caption(ui, b.x, b.y, b.w, "шрифт");
    let open = st.font_open == Some(key);
    let mut y = card(ui, st, b.x, y, b.w, vec![
        row(
            "шрифт шелла",
            Kind::Pick(fonttab::shown(key, fonttab::value(st, key)), Act::SFontOpen(key)),
        ),
        row(
            "размер шрифта",
            Kind::Slider(
                (s.font_size as f32 - 12.0) / 8.0,
                format!("{} px", s.font_size),
                Act::SSlider("font_size", 12.0, 20.0, 8),
            ),
        ),
    ]);
    if open {
        y = fonts(ui, st, R::new(b.x, y, b.w, 0), key);
    }

    let y = caption(ui, b.x, y, b.w, "значки программ");
    let styles = [
        ("orig", "как в теме"),
        ("color", "цветные"),
        ("tinted", "два тона"),
        ("themed", "акцент"),
        ("mono", "монохром"),
        ("glass", "стекло"),
        ("ring", "с кольцом"),
    ];
    let now = if styles.iter().any(|x| x.0 == s.icon_style) { s.icon_style.as_str() } else { "orig" };
    let y = card(ui, st, b.x, y, b.w, vec![Row {
        name: "стиль",
        sub: "",
        kind: pics("icon_style", now, &styles),
        icon: "",
    }]);
    if st.icons_job.is_some() {
        ui.text_in(PX, R::new(b.x + 16, y - 2, b.w - 32, 20), "собираю тему значков для системы…", ui.t.text_dim);
    }
    let y = if st.icons_job.is_some() { y + 26 } else { y };

    let y = caption(ui, b.x, y, b.w, "курсор");
    let (theme, size) = if s.cursor_theme.is_empty() {
        crate::cursor::current()
    } else {
        (s.cursor_theme.clone(), s.cursor_size)
    };
    let name = if theme.is_empty() { "—".to_string() } else { theme.clone() };
    card(ui, st, b.x, y, b.w, vec![
        row("вид", Kind::Cursor(theme)),
        row("тема курсора", Kind::Pick(name, Act::Drop("cursor_theme"))),
        row("размер курсора", Kind::Step(format!("{size} px"), "cursor_size")),
    ]);
}

/// список шрифтов с поиском; возвращает низ
pub(crate) fn fonts(ui: &mut Ui, st: &State, b: R, key: &'static str) -> i32 {
    use crate::fonttab::{options, shown, value, ROWS};
    let t = ui.t;
    const H: i32 = 32;
    let list = options(key, &st.font_search.text);
    let all = R::new(b.x, b.y, b.w, 52 + ROWS as i32 * H + 10);
    ui.cv.pxbox(all, &BoxStyle::new(t.surface, CLEAR).radius(RAD));
    ui.zone(all, Act::SFontScroll, Cur::Default);
    ui.field(
        R::new(all.x + 10, all.y + 10, all.w - 20, 34),
        &st.font_search,
        "поиск шрифта",
        st.field_focus == Some("font_search"),
        false,
        Act::SField("font_search"),
    );
    let top = st.font_scroll.min(list.len().saturating_sub(ROWS));
    let what = crate::bars::tag(&format!("{key}/{}", st.font_search.text));
    let (first, dy, at) = crate::bars::glide_rows(ui, st, crate::bars::Bar::Fonts, what, top, H);
    let area = R::new(all.x + 10, all.y + 52, all.w - 28, ROWS as i32 * H);
    ui.cv.push_clip(area);
    for (i, name) in list.iter().enumerate().skip(first).take(ROWS + 1) {
        let r = R::new(area.x, area.y + (i - first) as i32 * H - dy, area.w, H - 2);
        let on = name.eq_ignore_ascii_case(value(st, key));
        if on || ui.hover(r) {
            ui.cv
                .pxbox(r, &BoxStyle::new(if on { t.red } else { t.surface_hi }, CLEAR).radius(r.h / 2));
        }
        let ink = if on { t.on_accent } else { t.text };
        // имена семейств — как есть
        ui.cv
            .text_in(ui.f, PX, R::new(r.x + 14, r.y, r.w - 28, r.h), crate::i18n::tr_cap(&shown(key, name)), ink);
        ui.zone(r.inter(&area), Act::SFont(name.clone()), Cur::Pointer);
    }
    ui.cv.pop_clip();
    if list.is_empty() {
        ui.text_in(PX, R::new(all.x + 24, all.y + 54, all.w - 48, 24), "ничего не нашлось", t.text_dim);
    }
    let track = R::new(all.right() - 12, all.y + 52, 4, ROWS as i32 * H);
    crate::bars::bar(ui, st, crate::bars::Bar::Fonts, track, (ROWS as i32, list.len() as i32), at, t.text_dim);
    all.bottom() + 12
}

fn anim(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let mut rows = vec![row(
        "анимации",
        Kind::Toggle(s.animations, Act::SBool("animations")),
    )];
    if s.animations {
        rows.push(row(
            "анимация закрытия",
            Kind::Toggle(s.anim_close, Act::SBool("anim_close")),
        ));
        rows.push(Row {
            name: "длительность",
            sub: "",
            icon: "",
            kind: Kind::Slider(
                (s.anim_speed - 0.3) / 1.7,
                format!("×{:.1}", s.anim_speed),
                Act::SSlider("anim_speed", 0.3, 2.0, 17),
            ),
        });
    }
    let y = card(ui, st, b.x, b.y, b.w, rows);
    card(ui, st, b.x, y, b.w, vec![row("размытие под панелями", Kind::Toggle(s.blur_shell, Act::SBool("blur_shell")))]);
}

/// образцы курсора: стрелка, рука, текст, ожидание, перенос, размер
const SHAPES: [&[&str]; 6] = [
    &["default", "left_ptr", "arrow"],
    &["pointer", "hand2", "hand1", "pointing_hand"],
    &["text", "xterm", "ibeam"],
    &["wait", "watch", "progress", "left_ptr_watch"],
    &["move", "fleur", "all-scroll", "grabbing"],
    &[
        "nwse-resize",
        "size_fdiag",
        "bottom_right_corner",
        "se-resize",
    ],
];

/// подпись над карточкой
pub(crate) fn caption(ui: &mut Ui, x: i32, y: i32, w: i32, text: &str) -> i32 {
    ui.text_in(PX, R::new(x + 16, y + 2, w - 32, 20), text, ui.t.text_dim);
    y + 28
}

/// карточка с одной бледной фразой; возвращает y следующей
pub(crate) fn hint(ui: &mut Ui, b: R, text: &str) -> i32 {
    let t = ui.t;
    let h = ui.f.wrap_height(PX, (ui.tr)(text), b.w - 32, 3).max(20) + 20;
    let r = R::new(b.x, b.y, b.w, h);
    plate(ui, r, true, true, t.surface);
    ui.wrap(PX, R::new(r.x + 16, r.y + 10, r.w - 32, h - 20), text, t.text_dim, 3);
    r.bottom() + 12
}

/// пояснение под карточкой, до трёх строк; возвращает y следующей карточки
pub(crate) fn note(ui: &mut Ui, b: R, y: i32, text: &str) -> i32 {
    let ink = ui.t.text_dim;
    let h = ui.f.wrap_height(PX, (ui.tr)(text), b.w - 32, 3);
    ui.wrap(PX, R::new(b.x + 16, y - 4, b.w - 32, h), text, ink, 3);
    y + h + 10
}

fn pics<'a>(key: &'static str, cur: &str, items: &[(&'static str, &'a str)]) -> Kind<'a> {
    Kind::Pics(key, items.iter().map(|(v, name)| (*v, *name, cur == *v, Act::SPick(key, v))).collect())
}

/// ползунок целых пикселей от lo до hi
pub(crate) fn pixels<'a>(v: i32, lo: i32, hi: i32, step: i32, key: &'static str) -> Kind<'a> {
    let (a, z) = (lo as f32, hi as f32);
    Kind::Slider(
        (v as f32 - a) / (z - a),
        format!("{v} px"),
        Act::SSlider(key, a, z, (hi - lo) / step),
    )
}

pub(crate) fn flag<'a>(name: &'a str, on: bool, key: &'static str) -> Row<'a> {
    row(name, Kind::Toggle(on, Act::SBool(key)))
}

fn dock(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    // панель задач занимает его место; сама настройка дока вернётся вместе с баром
    if crate::taskbar::on(s) {
        card(ui, st, b.x, b.y, b.w, vec![
            Row { name: "док выключен", sub: "вместо него панель задач", kind: Kind::Value(String::new()), icon: "" },
            row("настройки панели задач", Kind::Press(Act::SCycle("taskbar_page"))),
        ]);
        return;
    }
    let show = R::new(b.x, b.y, b.w, 130);
    crate::dock_preview::stage(ui, st, show);
    let y = card(ui, st, b.x, show.bottom() + 12, b.w, vec![flag("показывать док", s.dock, "dock")]);

    let y = caption(ui, b.x, y, b.w, "расположение");
    let sides = [("bottom", "снизу"), ("top", "сверху"), ("left", "слева"), ("right", "справа")];
    let hide = [("never", "никогда"), ("smart", "умно"), ("always", "всегда")];
    let y = card(ui, st, b.x, y, b.w, vec![
        row("край экрана", pics("dock_side", &s.dock_side, &sides)),
        row("прятать", pics("dock_hide", &s.dock_hide, &hide)),
        row("отступ от края", pixels(s.dock_margin, 0, 16, 1, "dock_margin")),
    ]);

    let y = caption(ui, b.x, y, b.w, "значки");
    let mark = if s.dock_dots { s.dock_dot_style.as_str() } else { "none" };
    let marks = [
        ("line", "полоска", Some("line")),
        ("dot", "точка", Some("dot")),
        ("squares", "по окнам", Some("squares")),
        ("none", "нет", None),
    ];
    let magnify = s.dock_anim == "magnify";
    let mut rows = vec![
        row(
            "метка открытых",
            Kind::Pics("dock_mark", marks.map(|(v, name, k)| (v, name, mark == v, Act::SDockMark(k))).into()),
        ),
        row("размер", pixels(s.dock_size, 24, 64, 4, "dock_size")),
        row("между значками", pixels(s.dock_gap, 0, 32, 2, "dock_gap")),
        row(
            "увеличение под курсором",
            Kind::Toggle(magnify, Act::SPick("dock_anim", if magnify { "none" } else { "magnify" })),
        ),
    ];
    if magnify {
        rows.push(row(
            "увеличивать до",
            pixels(s.dock_magnify_size, 32, crate::config::MAG_MAX, 8, "dock_magnify_size"),
        ));
    }
    rows.push(flag("названия", s.dock_labels, "dock_labels"));
    if s.dock_labels {
        let look = [("round", "круглое"), ("box", "плашка"), ("plain", "с тенью")];
        rows.push(row("вид названия", pics("dock_label_style", &s.dock_label_style, &look)));
    }
    rows.push(flag("предпросмотр окон под курсором", s.dock_preview, "dock_preview"));
    if s.dock_preview {
        let sizes = [("small", "мелкий"), ("medium", "средний"), ("large", "крупный")];
        let now = s.taskbar_preview_size.as_str();
        rows.push(row(
            "размер предпросмотра",
            Kind::Pics("task_thumb", sizes.map(|(v, n)| (v, n, now == v, Act::SPick("taskbar_preview_size", v))).into()),
        ));
    }
    let y = card(ui, st, b.x, y, b.w, rows);

    let y = caption(ui, b.x, y, b.w, "панель");
    let bg = [("glass", "стекло"), ("solid", "сплошной"), ("none", "без фона")];
    let mut rows = vec![row("фон", pics("dock_bg", &s.dock_bg, &bg))];
    if s.dock_bg != "none" {
        rows.push(row(
            "непрозрачность",
            Kind::Slider(
                (s.dock_opacity - 0.1) / 0.9,
                pct(s.dock_opacity),
                Act::SSlider("dock_opacity", 0.1, 1.0, 18),
            ),
        ));
        rows.push(flag("размытие", s.dock_blur, "dock_blur"));
    }
    let corners = [("straight", "прямые"), ("soft", "мягкие"), ("smooth", "круглые"), ("capsule", "капсула")];
    rows.push(row(
        "углы",
        Kind::Pics(
            "dock_shape",
            corners.map(|(v, name)| (v, name, s.dock_radius == crate::dock_preview::corner(v), Act::SDockShape(v))).into(),
        ),
    ));
    rows.push(row("скругление", pixels(s.dock_radius.min(24), 0, 24, 1, "dock_radius")));
    rows.push(row("поля", pixels(s.dock_pad, 4, 24, 2, "dock_pad")));
    rows.push(flag("рамка", s.dock_border, "dock_border"));
    rows.push(flag("тень", s.dock_shadow, "dock_shadow"));
    let y = card(ui, st, b.x, y, b.w, rows);

    let y = caption(ui, b.x, y, b.w, "что в доке");
    let y = card(ui, st, b.x, y, b.w, vec![
        flag("открытые программы", s.dock_running, "dock_running"),
        flag("кнопка лаунчера", s.dock_launcher, "dock_launcher"),
        flag("корзина", s.dock_trash, "dock_trash"),
        flag("разделитель", s.dock_sep, "dock_sep"),
        flag("закреплённые не менять", s.dock_locked, "dock_locked"),
    ]);

    let y = caption(ui, b.x, y, b.w, "движение");
    card(ui, st, b.x, y, b.w, vec![
        flag("прыжок при запуске", s.dock_bounce, "dock_bounce"),
        flag("прыжок, когда программа зовёт", s.dock_urgent_bounce, "dock_urgent_bounce"),
    ]);
}

fn osd(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let y = osd_place(ui, st, b);
    let y = card(
        ui,
        st,
        b.x,
        y,
        b.w,
        vec![
            row(
                "время на экране",
                Kind::Slider(
                    (s.osd_time - 0.5) / 4.5,
                    crate::tf!("{:.1} с", "{:.1} s", s.osd_time),
                    Act::SSlider("osd_time", 0.5, 5.0, 9),
                ),
            ),
            row("отступ", pixels(s.osd_offset, 0, 400, 4, "osd_offset")),
            row("показать", Kind::Press(Act::SCycle("osd_test"))),
        ],
    );
    let list = crate::notif::OSD_KINDS
        .iter()
        .map(|(k, name)| (*name, s.osd_kinds.iter().any(|x| x == k), Act::SOsd(k)))
        .collect();
    let y = caption(ui, b.x, y, b.w, "на что появляется");
    toggles(ui, b.x, y, b.w, list);
}

/// обои на весь мини-экран p
pub(crate) fn wallpaper(ui: &mut Ui, st: &State, p: R) {
    ui.cv.fill(p, ui.t.bg.alpha(1.0));
    if let Some(img) = crate::wall::preview(st) {
        let k = (p.w as f32 / img.w as f32).max(p.h as f32 / img.h as f32);
        let (iw, ih) = ((img.w as f32 * k).ceil() as i32, (img.h as f32 * k).ceil() as i32);
        ui.cv.image_scaled(img, R::new(p.x + (p.w - iw) / 2, p.y + (p.h - ih) / 2, iw, ih), 1.0);
    }
}

/// Мини-экран с обоями: OSD тащат или щёлкают, куда его поставить; возвращает низ
fn osd_place(ui: &mut Ui, st: &State, b: R) -> i32 {
    let t = ui.t;
    let s = &st.set;
    let w = (b.w - 32).min(420);
    let h = w * 9 / 16;
    let c = R::new(b.x, b.y, b.w, h + 64);
    plate(ui, c, true, true, t.surface);
    let p = R::new(c.x + (c.w - w) / 2, c.y + 16, w, h);
    crate::barpop::picture(ui, p, 16, |ui| {
        wallpaper(ui, st, p);
        ui.cv.fill(p, t.bg.alpha(0.35));
    });
    // размер настоящего, уменьшенный вместе с экраном
    let (ow, oh) = ((60 * w / 1920).max(16), (250 * w / 1920).max(56));
    let edge = 12;
    let spot = |col: i32, line: i32| {
        let x = [p.x + edge, p.right() - edge - ow][col as usize];
        let y = [p.y + edge, p.y + (p.h - oh) / 2, p.bottom() - edge - oh][line as usize];
        R::new(x, y, ow, oh)
    };
    let mut to = spot(1, 1);
    for (line, l) in crate::notif::OSD_GRID.iter().enumerate() {
        for (col, pos) in l.iter().enumerate() {
            let q = spot(col as i32, line as i32);
            if s.osd_pos == *pos {
                to = q;
                continue;
            }
            let cell = R::new(p.x + col as i32 * p.w / 2, p.y + line as i32 * p.h / 3, p.w / 2, p.h / 3);
            let k = if ui.hover(cell) { 0.55 } else { 0.25 };
            ui.cv.smooth_rect(q, ow as f32 / 2.0, t.surface.alpha(k), t.text.alpha(k), 1.0);
        }
    }
    // выбранный едет к новому месту, а не перескакивает
    let at = &st.pop.osd;
    let goal = (to.x as f32 - p.x as f32, to.y as f32 - p.y as f32);
    let (x, y) = match at.get().filter(|_| st.animations()) {
        Some((x, y, seen)) => (crate::ctlpanel::follow(x, goal.0, seen, 0.06), crate::ctlpanel::follow(y, goal.1, seen, 0.06)),
        None => goal,
    };
    at.set(Some((x, y, std::time::Instant::now())));
    ui.anim |= (x, y) != goal;
    let r = R::new(p.x + x.round() as i32, p.y + y.round() as i32, ow, oh);
    let rad = ow / 2;
    ui.cv.pxbox(r, &BoxStyle::new(t.surface.alpha(1.0), CLEAR).radius(rad));
    ui.cv.push_clip(R::new(r.x, r.y + r.h * 2 / 5, r.w, r.h));
    ui.cv.pxbox(r, &BoxStyle::new(t.red, CLEAR).radius(rad));
    ui.cv.pop_clip();
    ui.zone(p, Act::Ctl(crate::ctlpanel::CtlAct::OsdPlace), Cur::Grab);
    let name = crate::widgets::name_of(crate::notif::OSD_POS, &s.osd_pos);
    ui.text_center(PX, R::new(c.x, p.bottom() + 12, c.w, 24), name, t.text_dim);
    c.bottom() + 12
}


#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{config::Settings, font::Fonts, gfx::Canvas, wm::Wm};

    pub(crate) fn zones(st: &State, w: i32, h: i32) -> Vec<Act> {
        let mut f = Fonts::new();
        // снимок с настоящими значками — по просьбе стенда
        let theme = std::env::var("HIKARI_TEST_ICONS").unwrap_or("hicolor".into());
        let mut icons = crate::icons::Icons::new(&theme);
        let mut buf = vec![0; (w * h) as usize];
        let mut ui = Ui {
            cv: Canvas::new(&mut buf, w, h),
            f: &mut f,
            ic: &mut icons,
            t: st.t,
            zones: vec![],
            ptr: None,
            down: false,
            anim: false,
            blink: false,
            tr: crate::i18n::tr,
        };
        draw(&mut ui, st, w, h);
        let acts = ui.zones.into_iter().map(|z| z.act).collect();
        // снимки по просьбе стенда: без Wayland и чужого экрана
        if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
            let img = image::RgbaImage::from_fn(w as u32, h as u32, |x, y| {
                let p = buf[(y as i32 * w + x as i32) as usize];
                image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8])
            });
            let mode = if st.t.light { "light" } else { "dark" };
            img.save(format!("{dir}/set-{}-{w}-{mode}.png", st.stab)).unwrap();
        }
        acts
    }

    #[test]
    fn pinned_about_keeps_its_fill_while_the_list_scrolls() {
        let mut st = State::new(Settings::default(), Wm::default());
        st.stab = "about";
        zones(&st, 646, 500);
        let fill = |st: &State| {
            let at = st.glide.places().into_iter().find(|p| p.0 == "side").unwrap().1;
            // от начала списка — на экран
            at.0 - st.bars.now(crate::bars::Bar::Side).unwrap_or(0.0).round()
        };
        let was = fill(&st);
        for to in [300, 0, 200, 40] {
            st.stab_scroll.set(to);
            for _ in 0..4 {
                std::thread::sleep(std::time::Duration::from_millis(8));
                zones(&st, 646, 500);
                assert!((fill(&st) - was).abs() <= 1.0, "{to}: {} {was}", fill(&st));
            }
        }
    }

    #[test]
    fn wall_effects_keep_every_control() {
        if !crate::features::WEATHER {
            return;
        }
        let mut st = State::new(Settings::default(), Wm::default());
        st.stab = "wallfx";
        let shots = std::env::var("HIKARI_TEST_SHOTS").ok();
        for light in [false, true] {
            st.set.light = light;
            st.t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, light);
            for (_, id, _) in crate::fxnew::TABS {
                st.fx_tab = id;
                for (w, h, open) in [(640, 420, false), (800, 1500, true), (1240, 848, true)] {
                    st.fxprev.more = open;
                    st.fxprev.img = None;
                    zones(&st, w, h);
                    // кадр вместо живого: небо и земля
                    let (iw, ih) = st.fxprev.size.get();
                    let px = (0..iw * ih).map(|i| if i / iw < ih * 2 / 3 { 0xff6b_5a78 } else { 0xff2b_3038 }).collect();
                    st.fxprev.img = Some(crate::gfx::Img { w: iw, h: ih, px });
                    let z = zones(&st, w, h);
                    if let Some(dir) = &shots {
                        let mode = if light { "light" } else { "dark" };
                        std::fs::rename(format!("{dir}/set-wallfx-{w}-{mode}.png"), format!("{dir}/set-wallfx-{id}-{w}-{mode}.png")).unwrap();
                    }
                    assert!(z.contains(&Act::SCycle("fxprev_pause")) && z.contains(&Act::SCycle("fxtab_fog")), "{id} {w}");
                    if h < 1500 {
                        continue;
                    }
                    let slider = |k: &str| z.iter().any(|a| matches!(a, Act::SSlider(x, ..) if *x == k));
                    let k = crate::fxset::keys(id);
                    match *id {
                        "general" => assert!(z.contains(&Act::Drop("snow_mode")) && z.contains(&Act::Drop("snow_fps")) && z.contains(&Act::SBool("cut_on")) && z.contains(&Act::Drop("cut_tier"))),
                        "fog" => assert!(["fog.density", "fog.speed", "fog.wispH"].iter().all(|k| slider(k)) && z.contains(&Act::Drop("fog.mode")) && z.contains(&Act::SBool("fog.keepObj"))),
                        "light" => assert!(["light.strength", "light.obj", "light.bgDark", "light.objWarm"].iter().all(|k| slider(k)) && z.contains(&Act::Drop("light.mode"))),
                        _ => {
                            assert!([k.density, k.speed, k.wind, k.size].iter().all(|k| slider(k)), "{id}");
                            assert!(z.contains(&Act::SPick("snow_mode", id)) && z.contains(&Act::SBool(k.behind)) && z.contains(&Act::SBool(k.over)));
                            assert_eq!(slider(k.flash_rate), *id == "storm");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn snap_tab_offers_text_models() {
        let mut st = State::new(Settings::default(), Wm::default());
        st.stab = "snap";
        for light in [false, true] {
            st.set.light = light;
            st.t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, light);
            for (w, h) in [(1240, 1500), (640, 420)] {
                let press = |z: &[Act]| z.contains(&Act::SCycle("ocr_dl")) || z.contains(&Act::SCycle("ocr_del"));
                // пока качается, нажать нечего
                st.ocr_dl = Some(5_000_000);
                assert!(!press(&zones(&st, w, h)));
                st.ocr_dl = None;
                let z = zones(&st, w, h);
                assert!(h < 1500 || press(&z));
            }
        }
    }

    #[test]
    fn shelf_tab_offers_corners_and_edges() {
        let mut st = State::new(Settings::default(), Wm::default());
        st.stab = "shelf";
        for light in [false, true] {
            st.set.shelf_corner = if light { "r" } else { "bl" }.into();
            st.set.light = light;
            st.t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, light);
            for (w, h) in [(1240, 848), (640, 420)] {
                let z = zones(&st, w, h);
                if w > 640 {
                    for (c, _) in crate::shelfnew::PLACES {
                        assert!(z.contains(&Act::SPick("shelf_corner", c)), "{c}");
                    }
                    assert!(z.contains(&Act::SBool("shelf_autoclose")) && z.contains(&Act::SField("shelf_dir")));
                    // форматы раскрываются под своей строкой и сдвигают остальное вниз
                    assert!(!z.iter().any(|a| matches!(a, Act::ShelfFormat(_))));
                    st.shelf.list_open = true;
                    let open = (0..200).any(|_| {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                        let z = zones(&st, w, 1700);
                        crate::shelf::FORMATS.iter().all(|c| c.2.iter().all(|f| z.contains(&Act::ShelfFormat(f.0))))
                    });
                    assert!(open);
                    st.shelf.list_open = false;
                    st.shelf.motion = Default::default();
                }
            }
        }
    }

    #[test]
    fn wifi_tab_shows_switch_networks_and_password() {
        let mut st = State::new(Settings::default(), Wm::default());
        st.stab = "wifi";
        let net = |ssid: &str, signal, secure, active, known| crate::net::WifiNet {
            ssid: ssid.into(),
            signal,
            secure,
            active,
            known,
            ..Default::default()
        };
        (st.net.loaded, st.net.wifi_present) = (true, true);
        for light in [false, true] {
            st.set.light = light;
            st.t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, light);
            for (w, h) in [(1240, 848), (640, 420)] {
                // снимок каждого состояния — под своим именем
                let shot = |st: &State, name: &str| {
                    let z = zones(st, w, h);
                    if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
                        let mode = if light { "light" } else { "dark" };
                        std::fs::rename(format!("{dir}/set-wifi-{w}-{mode}.png"), format!("{dir}/set-wifi-{name}-{w}-{mode}.png")).unwrap();
                    }
                    z
                };
                st.net.wifi_on = false;
                st.net.nets.clear();
                st.wifi_target.clear();
                st.field_focus = None;
                let z = shot(&st, "off");
                assert!(z.contains(&Act::Wifi(true)) && !z.contains(&Act::WifiRescan));

                st.net.wifi_on = true;
                st.net.nets = vec![
                    net("Дом", 82, true, true, true),
                    net("Соседи с очень длинным названием сети, которое не помещается в строку", 61, true, false, false),
                    net("Кафе", 40, false, false, false),
                    net("Работа", 33, true, false, true),
                ];
                let z = shot(&st, "list");
                assert!(z.contains(&Act::Wifi(false)) && z.contains(&Act::WifiRescan) && z.contains(&Act::NetEditor));
                if h > 600 {
                    assert!(z.contains(&Act::WifiNet("Дом".into())) && z.contains(&Act::WifiNet("Кафе".into())));
                }

                st.wifi_target = "Кафе".into();
                st.wifi_pass.set("12345678");
                st.field_focus = Some("wifi");
                let z = shot(&st, "password");
                assert!(z.contains(&Act::SField("wifi")) && z.contains(&Act::WifiNet("Кафе".into())));
            }
        }
    }

    #[test]
    fn every_tab_draws_at_every_size() {
        let mut st = State::new(Settings::default(), Wm::default());
        assert_eq!(GROUPS.iter().sum::<usize>(), TABS.len());
        for (w, h) in [(1240, 848), (899, 848), (800, 600), (640, 420)] {
            for tb in all() {
                st.stab = tb.id;
                let z = zones(&st, w, h);
                // «о шелле» прибита к низу: видна всегда
                assert!(ABOUT.iter().any(|x| z.contains(&Act::STab(x.id))));
                assert!(z.contains(&Act::Settings));
            }
        }
        st.set.light = true;
        st.t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, true);
        st.stab = "color";
        assert!(zones(&st, 1240, 848).contains(&Act::SCycle("theme_dark")));
        // неизвестная вкладка не оставляет окно пустым
        st.stab = "media";
        assert!(zones(&st, 800, 600).contains(&Act::SPreset(0)));
    }

    #[test]
    fn look_and_about_pages_are_complete() {
        let mut st = State::new(Settings::default(), Wm::default());
        st.stab = "look";
        for (i, n) in [("firefox", "Firefox")].iter().enumerate() {
            st.dock_items.push(crate::dock::Item {
                id: n.0.into(), name: n.1.into(), icon: n.0.into(), exec: String::new(),
                terminal: false, pinned: i == 0, wins: vec![],
            });
        }
        let z = zones(&st, 899, 1000);
        for v in ["orig", "color", "tinted", "themed", "mono", "glass", "ring"] {
            assert!(z.contains(&Act::SPick("icon_style", v)), "{v}");
        }
        assert!(z.contains(&Act::Drop("cursor_theme")) && z.contains(&Act::SNum("cursor_size", 1)));
        assert!(!z.contains(&Act::SField("font_search")));
        st.font_open = Some("font_shell");
        let z = zones(&st, 900, 1300);
        assert!(z.contains(&Act::SField("font_search")) && z.iter().any(|a| matches!(a, Act::SFont(_))));

        st.stab = "about";
        st.about.machine = "ThinkPad P53".into();
        let spec = |icon, name, text: &str| crate::aboutnew::Spec { icon, name, text: text.into() };
        st.about.specs = vec![
            spec("cpu", "Процессор", "Intel Core i7-9850H"),
            spec("chart", "Видеокарта", "Intel UHD Graphics 630\nNVIDIA Quadro T2000 Mobile"),
            spec("ram", "Память", "31 ГБ"),
            spec("save", "Хранилище", "476 ГБ, свободно 120 ГБ"),
            spec("screen", "Экран", "1920×1080, 60 Гц"),
            spec("bolt", "Батарея", "74 Вт·ч, 83 % от новой"),
            spec("term", "Система", "CachyOS"),
            spec("gear", "Ядро", "7.3.7-3-cachyos-eac"),
        ];
        st.about.lit.set(Some(std::time::Instant::now() - std::time::Duration::from_secs(5)));
        let z = zones(&st, 899, 1300);
        assert!(z.contains(&Act::SCycle("about_light")) && z.contains(&Act::CopyLog));
        for tb in ABOUT {
            assert_eq!(z.contains(&Act::STab(tb.id)), tb.id != "debug", "{}", tb.id);
        }
        // отладку открывают три щелчка подряд, и находит её тогда же поиск
        st.set_search.set("отладка");
        assert!(crate::settings::visible(&st).is_empty());
        assert_eq!([(); 3].map(|_| st.about.tap()), [false, false, true]);
        assert_eq!(crate::settings::visible(&st).len(), 1);
        st.set_search.set("");
        assert!(zones(&st, 899, 1300).contains(&Act::STab("debug")));
        // ещё три — снова спрятана
        assert_eq!([(); 3].map(|_| st.about.tap()), [false, false, true]);
        assert!(!zones(&st, 899, 1300).contains(&Act::STab("debug")));
        st.about.lit.set(Some(std::time::Instant::now() - std::time::Duration::from_millis(330)));
        for _ in 0..20 {
            st.about.ripple();
        }
        zones(&st, 640, 900);
    }

    #[test]
    fn color_and_apps_tabs_cover_the_old_page() {
        let mut st = State::new(Settings::default(), Wm::default());
        st.stab = "color";
        st.set.opaque = false;
        st.wall_cands = vec![0x3b6ea5, 0xc0563a, 0xe0c080];
        st.hex.set("#a8d0ad");
        let z = zones(&st, 899, 900);
        for key in ["tint", "glass", "inner", "lift", "dim"] {
            assert!(z.iter().any(|a| matches!(a, Act::SSlider(k, ..) if *k == key)), "{key}");
        }
        assert!(z.contains(&Act::SField("hex")) && z.contains(&Act::SCycle("hex_apply")));
        assert_eq!(z.iter().filter(|a| matches!(a, Act::SWallPick(..))).count(), 3);
        // недописанный цвет применить нельзя
        st.hex.set("#a8d");
        assert!(!zones(&st, 899, 901).contains(&Act::SCycle("hex_apply")));

        assert!(z.contains(&Act::SCycle("color_page_apps")) && !z.contains(&Act::SThemeApp("gtk")));
        st.color_page = 1;
        let z = zones(&st, 899, 2600);
        for a in crate::recolor::apps() {
            assert_eq!(z.iter().filter(|x| **x == Act::SThemeApp(a.0)).count(), 1, "{}", a.0);
        }
        assert!(!z.contains(&Act::SCycle("tmpl_add")));
        st.set.theme_apps.push("templates".into());
        let tp = |name: &str, pending| crate::appthemes::Tmpl {
            name: name.into(),
            output: Some("~/.config/cava/config".into()),
            reload: Some("pkill -USR2 cava".into()),
            pending,
        };
        st.templates = vec![tp("cava.conf", false), tp("new.conf", true)];
        let z = zones(&st, 899, 2601);
        assert!(z.contains(&Act::STmplDel(0)) && !z.contains(&Act::STmplEnable(0)));
        assert!(z.contains(&Act::STmplEnable(1)) && z.contains(&Act::STmplDrop(1)));
        st.tmpl_ask = Some("cava.conf".into());
        assert!(zones(&st, 640, 2600).contains(&Act::STmplTrash(0)));
    }

    #[test]
    fn about_pages_keep_every_control() {
        let mut st = State::new(Settings::default(), Wm::default());
        // виден только последний релиз, прошлые — за «ещё»
        st.stab = "news";
        let picks = |z: &[Act]| z.iter().filter(|a| matches!(a, Act::NewsPick(_))).count();
        let z = zones(&st, 899, 2600);
        let all = crate::news::log().len();
        assert!(all > 30 && picks(&z) == 1 && z.contains(&Act::NewsAll), "{} из {all}", picks(&z));
        st.news_all = true;
        assert_eq!(picks(&zones(&st, 900, 2600)), all);
        (st.news_all, st.news_pick) = (false, all - 1);
        assert_eq!(picks(&zones(&st, 640, 1300)), 2);
        st.news_pick = 0;

        st.stab = "update";
        for channel in ["release", "local"] {
            st.set.upd_channel = channel.into();
            let z = zones(&st, 899, 1400);
            for a in ["ch_release", "ch_main", "restart_toggle", "all", "as_built"] {
                assert!(z.contains(&Act::Upd(a)), "{a}");
            }
            for (m, _) in crate::update::MODS {
                assert!(z.contains(&Act::UpdMod(m)), "{m}");
            }
            for (w, _) in crate::update::WMS {
                assert!(z.contains(&Act::UpdWm(w)), "{w}");
            }
            // «папка» — часть отладки: видна, пока выбрана или отладку открыли
            assert_eq!(z.contains(&Act::Upd("ch_local")), channel == "local");
            st.about.debug = true;
            assert!(zones(&st, 899, 1400).contains(&Act::Upd("ch_local")));
            st.about.debug = false;
            assert_eq!(z.contains(&Act::Upd("fast")), channel == "local");
            assert_eq!(z.contains(&Act::Upd("check")), channel != "local");
        }
        zones(&st, 640, 1400);

        st.stab = "config";
        st.backups = vec![crate::backups::Entry {
            name: "a".into(), kind: "daily".into(), when: "2026-12-28 04:10".into(), size: 48_200,
        }];
        let z = zones(&st, 899, 847);
        for a in [Act::Config("import"), Act::Config("export"), Act::SCycle("open_config"), Act::SCycle("bak_keep"),
            Act::SCycle("bak_make"), Act::SBool("backup_daily"), Act::BakRestore("a".into()), Act::BakDel("a".into())] {
            assert!(z.contains(&a), "{a:?}");
        }
        st.config_path_mode = Some(true);
        let z = zones(&st, 640, 600);
        assert!(z.contains(&Act::Config("path-cancel")) && !z.contains(&Act::Config("path-submit")));

        st.stab = "debug";
        let z = zones(&st, 899, 1100);
        for a in ["dbg_light", "dbg_tone", "dbg_osd_volume", "dbg_osd_mic", "dbg_osd_bright", "dbg_osd_caps",
            "dbg_osd_layout", "dbg_note", "dbg_note_long", "dbg_note_crit", "dbg_slow", "dbg_zones", "dbg_times", "dbg_restart"] {
            assert!(z.contains(&Act::Upd(a)), "{a}");
        }
    }

    #[test]
    fn bar_tab_moves_modules_and_sets_up_the_button() {
        let mut st = State::new(Settings::default(), Wm::default());
        st.set.bar_island = false;
        st.stab = "bar";
        st.bar_ed.zone = 2;
        st.set.bar_right = ["tray", "load", "sep", "settings", "shade"].map(String::from).to_vec();
        let n = st.set.bar_right.len();
        for w in [899, 640] {
            let z = zones(&st, w, 3000);
            assert!(st.sscroll_h.get() < 3000, "{}", st.sscroll_h.get());
            assert_eq!(z.iter().filter(|a| matches!(a, Act::SModDrag(2, _))).count(), n);
            // настройки модуля раскрывает шестерёнка его строки
            assert!(z.contains(&Act::SModGear("load".into(), st.set.bar_right.iter().position(|m| m == "load").unwrap())));
            st.bar_ed.open = Some("load".into());
            let l = zones(&st, w, 3000);
            assert!(l.contains(&Act::Ctl(crate::ctlpanel::CtlAct::Load("ram"))) && l.contains(&Act::SPick("load_style", "graph")));
            st.bar_ed.open = Some("shade".into());
            let mut z = z;
            z.extend(zones(&st, w, 3000));
            st.bar_ed.open = None;
            for (k, _) in crate::status::ITEMS {
                assert!(z.contains(&Act::Ctl(crate::ctlpanel::CtlAct::Show(k))), "{k}");
            }
            for k in ["shade_bat_pct", "shade_vol_pct", "shade_active", "bar_peek"] {
                assert!(z.contains(&Act::SBool(k)), "{k}");
            }
            assert!(z.contains(&Act::SPick("bar_pos", "bottom")) && z.contains(&Act::SPick("bar_hide", "always")));
        }
        // у каждого модуля с настройками они раскрываются на месте
        for m in ["workspaces", "clock", "tray", "media", "bat", "tasks", "sep", "launcher", "notif", "night", "jobs"] {
            let was = std::mem::replace(&mut st.set.bar_right, vec![m.into()]);
            st.bar_ed.open = None;
            let n = zones(&st, 640, 3000).len();
            st.bar_ed.open = Some(crate::barnew::row_id(m, 2, 0));
            assert!(zones(&st, 640, 3000).len() > n, "{m}");
            st.set.bar_right = was;
        }
        // высота есть у любого вида, длина, отступ и углы — только у плашек
        let has = |z: &[Act], k: &str| z.iter().any(|a| matches!(a, Act::SSlider(x, ..) if *x == k));
        let z = zones(&st, 640, 3000);
        assert!(has(&z, "bar_h") && !has(&z, "bar_margin") && z.contains(&Act::SPick("bar_shape", "island")));
        st.set.bar_float = true;
        let z = zones(&st, 640, 3000);
        assert!(has(&z, "bar_h") && has(&z, "bar_margin") && has(&z, "bar_width_pc") && z.contains(&Act::SPick("bar_round", "4")));
        st.set.bar_float = false;
        // кнопку убрали — вкладка предлагает вернуть
        // последний снимок — с раскрытой «системой»
        st.bar_ed.open = Some("load".into());
        let back = Act::SModNew("shade".into());
        assert!(!zones(&st, 899, 3000).contains(&back));
        st.set.bar_right.retain(|m| m != "shade");
        assert!(zones(&st, 899, 3000).contains(&back));
        st.bar_ed.add = Some(2);
        zones(&st, 900, 3000);
        // «панель»: выключена — один переключатель, включена — и её настройки; снимок под своим именем
        st.bar_page = 1;
        for (w, light) in [(640, true), (899, true), (640, false), (899, false)] {
            st.set.light = light;
            st.t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, light);
            assert!(zones(&st, w, 420).contains(&Act::SBool("bar_taskbar")));
            if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
                let t = if light { "light" } else { "dark" };
                std::fs::rename(format!("{dir}/set-bar-{w}-{t}.png"), format!("{dir}/set-risky-{w}-{t}.png")).ok();
            }
        }
        assert!(!zones(&st, 640, 420).contains(&Act::SPick("taskbar_wins", "current")));
        st.set.bar_taskbar = true;
        for w in [640, 899] {
            let z = zones(&st, w, 2600);
            for a in [Act::SBool("bar_taskbar"), Act::SPick("taskbar_wins", "current"), Act::SPick("bar_hide", "smart"), Act::SCycle("bar_page_bar"),
                Act::SPick("taskbar_search", "icon"), Act::SPick("taskbar_search_open", "launcher"), Act::SPick("taskbar_start_view", "list"),
                Act::SPick("taskbar_start_h", "full"), Act::SPick("taskbar_align", "center"), Act::SPick("taskbar_preview_size", "large"),
                Act::SBool("taskbar_labels"), Act::STaskHide("tray".into()), Act::STaskHide("desk".into()), Act::SModDrag(3, 0), Act::SModGear("clock".into(), 3), Act::SBarAdd(3),
                Act::Ctl(crate::ctlpanel::CtlAct::Tab("launcher"))] {
                assert!(z.contains(&a), "{a:?}");
            }
            assert!(has(&z, "taskbar_h") && has(&z, "taskbar_search_w") && has(&z, "taskbar_icon"));
            if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
                std::fs::rename(format!("{dir}/set-bar-{w}-dark.png"), format!("{dir}/set-taskbar-{w}-dark.png")).ok();
            }
        }
        // док при ней выключен, а его настройка цела
        st.stab = "dock";
        let z = zones(&st, 640, 420);
        assert!(z.contains(&Act::SCycle("taskbar_page")) && !z.contains(&Act::SBool("dock")));
        assert!(st.set.dock && !crate::dock::enabled(&st.set));
        if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
            std::fs::rename(format!("{dir}/set-dock-640-dark.png"), format!("{dir}/set-dock-off.png")).ok();
        }
        st.stab = "bar";
        (st.bar_page, st.set.bar_taskbar) = (0, false);
        st.set.bar_island = true;
        island_page(&mut st);
    }

    /// островок настраивается целиком здесь
    fn island_page(st: &mut State) {
        st.bar_ed.open = None;
        for w in [900, 641] {
            let z = zones(st, w, 3000);
            assert!(st.sscroll_h.get() < 3000, "{}", st.sscroll_h.get());
            for a in [Act::IslHang(false), Act::SPick("island_edge", "bottom"), Act::SPick("bar_hide", "smart"), Act::SBool("bar_peek"),
                Act::IslModAdd, Act::IslMod(0), Act::IslModDel(0), Act::IslSlotAdd(0), Act::IslSlotAdd(1),
                Act::IslTile(0), Act::IslSize(0), Act::IslNew("notifs")] {
                assert!(z.contains(&a), "{a:?}");
            }
            assert!(crate::island::EVENTS.iter().all(|e| z.contains(&Act::IslEvent(e.0))));
        }
        st.isl_ed.slot_add = Some(0);
        assert!(zones(st, 899, 3000).contains(&Act::IslSlotNew(0, "tray")));
        st.isl_ed.slot_add = None;
        st.set.island_left = vec!["walls".into(), "night".into()];
        st.set.island_right = vec!["tray".into()];
        st.isl_ed.add = true;
        st.set.island_mods.truncate(3);
        st.isl_ed.gear = st.set.island_tiles.iter().position(|t| t.kind == "load");
        let g = st.isl_ed.gear.unwrap();
        let z = zones(st, 900, 3000);
        assert!(z.contains(&Act::IslOpt(g, "number")) && z.iter().any(|a| matches!(a, Act::IslModNew(_))));
    }

    #[test]
    fn desk_tab_has_widgets_and_file_icons() {
        use crate::widget_layout::{Grid, Preset, Span};
        let mut st = State::new(Settings::default(), Wm::default());
        (st.stab, st.set.desk) = ("desk", true);
        let add = |id, kind: &str, on| {
            let mut w = crate::config::Widget::new(id, kind);
            w.on = on;
            w
        };
        st.set.widgets = vec![add(1, "clock", true), add(2, "media", true), add(3, "graph", true), add(4, "cal", false)];
        let g = Grid::new(Preset::Medium, (1920, 1080), R::new(0, 32, 1920, 1048)).unwrap();
        st.widget_frames.clear();
        for (id, col, row, w, h) in [(1, 8, 0, 1, 2), (2, 7, 3, 2, 1), (3, 0, 0, 2, 1)] {
            st.widget_frames.insert(id, ("eDP-1".into(), g.rect(col, row, Span::new(w, h)).unwrap()));
        }
        st.widget_grids.insert("eDP-1".into(), g);
        for w in [899, 640] {
            let z = zones(&st, w, 1700);
            assert!(st.sscroll_h.get() < 1600, "{}", st.sscroll_h.get());
            for a in [Act::SEdit, Act::SBool("widgets_shown"), Act::SFontOpen("font_widgets"),
                ] {
                assert!(z.contains(&a), "{a:?}");
            }
            // добавляют и прячут виджеты в редакторе
            assert!(!z.iter().any(|a| matches!(a, Act::WidgetGridPreset(_) | Act::WSet(..))));
            for a in [Act::SBool("desk"), Act::SBool("desk_hidden"), Act::SBool("desk_thumbs"), Act::SPick("desk_size", "96"),
                Act::SPick("desk_lines", "3"), Act::SCycle("desk_folder")] {
                assert_eq!(z.contains(&a), crate::features::DESKTOP, "{a:?}");
            }
        }
        st.font_open = Some("font_widgets");
        assert!(zones(&st, 900, 1700).contains(&Act::SField("font_search")));
    }

    #[test]
    fn opened_tab_is_scrolled_into_the_list() {
        let mut st = State::new(Settings::default(), Wm::default());
        st.stab = "snap";
        zones(&st, 646, 500);
        let at = st.stab_scroll.get();
        assert!(at > 0 && zones(&st, 646, 500).contains(&Act::STab("snap")));
        // дальше список крутит только колесо
        st.stab_scroll.set(0);
        zones(&st, 646, 500);
        assert_eq!(st.stab_scroll.get(), 0);
        st.stab = "color";
        st.stab_scroll.set(at);
        // место списка меняется сразу, а строка доезжает плавно
        zones(&st, 646, 500);
        assert!(st.stab_scroll.get() < at);
        let came = (0..200).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            zones(&st, 646, 500).contains(&Act::STab("color"))
        });
        assert!(came);
    }

    #[test]
    fn launcher_tab_keeps_every_control() {
        let mut st = State::new(Settings::default(), Wm::default());
        st.stab = "launcher";
        for i in 0..4 {
            crate::launchset::set(&mut st.set, "translate.backends", Some(serde_json::json!(["google", "libretranslate", "yandex"])));
            st.set.light = i >= 2;
            st.t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, i >= 2);
            let w = [920, 660][i % 2];
            let mut page = |n: i32, tab: &'static str, acts: &[Act]| {
                st.lset.tab = tab;
                let z = zones(&st, w + n, 1100);
                assert!(["general", "rates", "translate", "calc", "history"].iter().all(|p| z.contains(&Act::LaunchTab(p))));
                for a in acts {
                    assert!(z.contains(a), "{tab} {w}: {a:?}");
                }
            };
            page(0, "general", &[
                Act::LaunchOpt("apps", "enabled"), Act::LaunchOpt("calc", "enabled"), Act::LaunchOpt("convert", "enabled"),
                Act::LaunchOpt("translate", "enabled"), Act::LaunchOpt("power", "enabled"), Act::LaunchOpt("shell", "enabled"),
                Act::LaunchNum("view.width", 1), Act::LaunchNum("view.rows", -1), Act::Drop("launcher.view.style"),
                Act::Drop("launcher.view.place"), Act::LaunchOpt("view", "descriptions"), Act::LaunchOpt("view", "always_expanded"),
                Act::LaunchOpt("view", "animations"), Act::LaunchOpt("power", "confirm"), Act::SField("launcher.terminal"),
            ]);
            page(1, "rates", &[
                Act::LaunchCurDel(0), Act::LaunchCurDel(2), Act::Drop("launcher.cur_add"), Act::Drop("launcher.convert.yen_symbol"),
                Act::Drop("launcher.convert.refresh_minutes"), Act::LaunchDo("rates"),
            ]);
            page(2, "translate", &[
                Act::Drop("launcher.translate.default_target"), Act::Drop("launcher.translate.fallback_target"),
                Act::Drop("launcher.translate.timeout_ms"), Act::LaunchOpt("translate", "auto"), Act::LaunchSvcOn(1), Act::LaunchSvcMove(0, 1), Act::LaunchSvcMove(2, -1),
                Act::SField("launcher.libre.url"), Act::SField("launcher.libre.key"), Act::SField("launcher.yandex.key"),
                Act::SField("launcher.yandex.folder"),
            ]);
            page(3, "calc", &[Act::LaunchNum("calc.precision", 1), Act::Drop("launcher.calc.decimal")]);
            page(4, "history", &[]);
        }
    }

    #[test]
    fn clipboard_and_screenshot_tabs_keep_every_control() {
        let mut st = State::new(Settings::default(), Wm::default());
        for light in [false, true] {
            st.set.light = light;
            st.t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, light);
            for w in [930, 670] {
                st.stab = "clipboard";
                let z = zones(&st, w, 800);
                for a in [Act::Drop("clip_pos"), Act::SBool("clip_blur"), Act::Drop("clip_limit"), Act::SCycle("clip_clear"),
                    Act::SCycle("clip_private"), Act::SBool("clip_blur_private")] {
                    assert!(z.contains(&a), "{a:?}");
                }
                assert!(z.iter().any(|a| matches!(a, Act::SSlider("clip_opacity", ..))));

                st.stab = "snap";
                (st.set.shot_tools, st.set.shot_acts) =
                    (crate::snapbar::DEF_TOOLS.map(String::from).to_vec(), crate::snapbar::DEF_ACTS.map(String::from).to_vec());
                assert!(!zones(&st, w + 1, 1700).contains(&Act::SnapSlotReset));
                // убранное лежит ниже и возвращается щелчком
                st.set.shot_tools.retain(|t| t != "t:mosaic");
                let z = zones(&st, w, 1700);
                for a in [Act::SnapSlot("t:pen"), Act::SnapSlot("t:mosaic"), Act::SnapSlot("save"), Act::SnapSlotReset, Act::Drop("shot_save"),
                    Act::Drop("shot_confirm"), Act::SField("shot_path"), Act::SCycle("shot_path_apply"), Act::SBool("shot_loupe"),
                    Act::SBool("shot_pointer"), Act::SBool("shot_notify")] {
                    assert!(z.contains(&a), "{a:?}");
                }
                for a in [Act::Drop("record_quality"), Act::Drop("record_format"), Act::Drop("record_size"), Act::SBool("record_cursor"),
                    Act::SBool("record_remember"), Act::SCycle("record_dir_choose")] {
                    assert_eq!(z.contains(&a), crate::features::RECORD, "{a:?}");
                }
            }
        }
        // кнопку несут: под неё просвет, сама она в руке
        st.snap_ed.drag = Some(crate::snapbar::Grab { act: "t:arrow", x: 400, y: 190, target: Some(4) });
        assert!(!zones(&st, 932, 900).contains(&Act::SnapSlot("t:arrow")));
    }

    #[test]
    fn system_tabs_keep_every_control() {
        use crate::net::BtDev;
        let mut st = State::new(Settings::default(), Wm::default());
        st.set.lang = "ru".into();
        let dev = |path: &str, name: &str, connected, paired, battery| BtDev {
            path: path.into(), name: name.into(), icon: "audio-headphones".into(), connected, paired, battery, ..Default::default()
        };
        (st.bt.present, st.bt.powered) = (true, true);
        st.bt.devices = vec![dev("a", "AirPods Pro", true, true, Some(12)), dev("b", "MX Master 3S", false, true, None), dev("c", "TV Samsung", false, false, None)];
        st.apps = ["Minecraft", "osu!", "Dota 2"].map(|n| crate::icons::App { id: n.to_lowercase(), name: n.into(), ..Default::default() }).to_vec();
        let want: [(&str, Vec<Act>); 5] = [
            ("bt", vec![Act::BtPower(false), Act::BtConnectOn, Act::BtScan, Act::BtDev("a".into()), Act::BtForget("a".into()), Act::BtDev("b".into()), Act::BtForget("b".into()), Act::BtDev("c".into())]),
            ("system", vec![Act::SCycle("do_lock"), Act::SysMon, Act::SCycle("reload")]),
            ("place", vec![Act::SBool("night"), Act::SNum("night_temp", 1), Act::SField("night_geo"), Act::SNum("night_on_h", 1), Act::SNum("night_off_h", -1), Act::SField("weather_city"), Act::SCycle("weather_units")]),
            ("games", vec![Act::SBool("game_dnd"), Act::SField("game_apps"), Act::SField("game_search"), Act::SGame("osu!".into())]),
            ("svc", vec![Act::Drop("lang"), Act::SBool("agent_notif"), Act::SBool("agent_tray")]),
        ];
        for light in [false, true] {
            st.set.light = light;
            st.t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, light);
            for (id, acts) in &want {
                st.stab = id;
                for (w, h) in [(901, 900), (641, 900)] {
                    let z = zones(&st, w, h);
                    for a in acts {
                        assert!(z.contains(a), "{id} {w}: {a:?}");
                    }
                }
                zones(&st, 640, 420);
            }
        }
        st.stab = "system";
        let z = zones(&st, 901, 900);
        assert!(["lock_after", "screen_off_after"].iter().all(|k| z.iter().any(|a| matches!(a, Act::SSlider(x, ..) if x == k))));
        // незнакомое устройство забывать нечего; по координатам часы не нужны
        st.stab = "bt";
        assert!(!zones(&st, 902, 900).contains(&Act::BtForget("c".into())));
        (st.stab, st.set.night_geo) = ("place", "50.4, 30.5".into());
        assert!(!zones(&st, 902, 900).contains(&Act::SNum("night_on_h", 1)));
    }

    #[test]
    fn any_day_of_the_month_opens() {
        let mut st = State::new(Settings::default(), Wm::default());
        st.stab = "time";
        st.set.lang = "ru".into();
        st.set.animations = false;
        assert!(zones(&st, 899, 800).contains(&Act::Block));
        st.screen_time = crate::screen_time::demo();
        let today = st.screen_time.today();
        for light in [false, true] {
            st.set.light = light;
            st.t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, light);
            for (w, h) in [(903, 1000), (643, 1400), (640, 420), (1240, 1000)] {
                let z = zones(&st, w, h);
                assert!(z.contains(&Act::ScreenTimeDay(today)));
                if h > 420 {
                    assert!(z.contains(&Act::SBool("screen_time_enabled")) && z.contains(&Act::SCycle("screen_time_clear")), "{w}");
                }
            }
        }
        // все 31 день доступны: в этом месяце или листая назад, а завтра и старше — нет
        let mut days = std::collections::BTreeSet::new();
        for m in crate::timenew::first_month(&st)..=0 {
            st.screen_time.month = m;
            days.extend(zones(&st, 904, 1000).into_iter().filter_map(|a| match a {
                Act::ScreenTimeDay(d) => Some(d),
                _ => None,
            }));
        }
        assert_eq!(days.into_iter().collect::<Vec<_>>(), (today - 30..=today).collect::<Vec<_>>());
        st.screen_time.day = Some(today - 3);
        assert_eq!(crate::timenew::shown(&st), today - 3);
        zones(&st, 905, 1000);
        // день ушёл из истории — снова сегодня
        st.screen_time.day = Some(today - 31);
        assert_eq!(crate::timenew::shown(&st), today);
        st.screen_time.clear_pending = true;
        assert!(zones(&st, 906, 1100).contains(&Act::SCycle("screen_time_cancel_clear")));
    }

    #[test]
    fn sound_tab_keeps_every_control() {
        use crate::soundtab::{Pick, SndAct as A};
        let (phones, card) = (|| "bluez_output.1".to_string(), || "card".to_string());
        let want: [(&str, Vec<A>); 4] = [
            ("apps", vec![A::Pick(Pick::Out("Discord".into())), A::Pick(Pick::Mic("Discord".into())), A::AppVol(false, 11), A::AppMute(false, 13),
                A::AppVol(true, 21), A::AppMute(true, 21), A::Forget(false, "mpv".into())]),
            ("devs", vec![A::Default(false, phones()), A::Vol(false, card()), A::Mute(false, card()), A::Pick(Pick::Port(card())),
                A::Pick(Pick::Card("c".into())), A::Restart(false), A::Restart(true)]),
            ("mic", vec![A::Vol(true, "mic".into()), A::Mute(true, "mic".into()), A::Hear, A::LockMic]),
            ("eq", vec![A::EqOn, A::EqBand(0), A::EqBand(9), A::Pick(Pick::EqPreset), A::Pick(Pick::EqDev)]),
        ];
        let mut st = crate::soundtab::tests::sample();
        st.stab = "sound";
        let has = |z: &[Act], a: &A| z.contains(&Act::Sound(a.clone()));
        for light in [false, true] {
            st.set.light = light;
            st.t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, light);
            for (i, (page, acts)) in want.iter().enumerate() {
                for w in [900, 650] {
                    // страницу открывают её же вкладкой
                    st.sound.page = page;
                    let z = zones(&st, w + i as i32, 1000);
                    assert!(["apps", "devs", "mic", "eq"].iter().all(|p| has(&z, &A::Page(p))));
                    for a in acts {
                        assert!(has(&z, a), "{page} {w}: {a:?}");
                    }
                }
            }
        }
        // плееры: обложки, умная пауза, картинка в картинке
        st.sound.page = "players";
        st.set.smart_pause = true;
        st.set.pip_follow = true;
        for light in [false, true] {
            st.set.light = light;
            st.t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, light);
            for (w, h) in [(905, 700), (640, 420)] {
                let z = zones(&st, w, h);
                assert!(["media_art_net", "smart_pause"].iter().all(|k| z.contains(&Act::SBool(k))));
                assert!(z.iter().any(|a| matches!(a, Act::SSlider("smart_pause_delay", ..))));
                if h > 420 {
                    assert!(z.contains(&Act::SBool("pip_follow")));
                }
            }
        }
        st.sound.page = "eq";
        // свой набор полос можно сохранить, сохранённый — удалить
        st.set.audio_eq.get_mut("card#spk").unwrap().gains[3] = 5.0;
        let gains = st.set.audio_eq["card#spk"].gains;
        assert!(has(&zones(&st, 910, 900), &A::EqSave));
        st.set.audio_eq_presets.insert("свой 1".into(), gains);
        assert!(has(&zones(&st, 910, 900), &A::EqDel));
        // сервер молчит: остаётся перезапуск, а плееры от него не зависят
        st.audio.ready = false;
        assert!(has(&zones(&st, 911, 700), &A::Restart(false)));
        st.sound.page = "players";
        assert!(zones(&st, 911, 700).contains(&Act::SBool("smart_pause")));
    }

    #[test]
    fn notif_tab_keeps_every_control() {
        use crate::notif::{Mode, POSITIONS};
        let mut st = State::new(Settings::default(), Wm::default());
        st.stab = "notif";
        for light in [false, true] {
            st.set.light = light;
            st.t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, light);
            for w in [898, 639] {
                let z = zones(&st, w, 1500);
                assert!(POSITIONS.iter().all(|p| z.contains(&Act::SNotifPos(p))));
                assert!(Mode::ALL.iter().all(|m| z.contains(&Act::SNotifMode(*m))));
                for k in ["notif_images", "dnd", "cast_dnd", "notif_hover_pause", "notif_critical_stay"] {
                    assert!(z.contains(&Act::SBool(k)), "{k}");
                }
                assert!(z.contains(&Act::Drop("notif_max")) && z.contains(&Act::Drop("notif_history")));
                assert!(z.contains(&Act::SNum("notif_offset", 1)) && z.contains(&Act::SNum("notif_offset_x", -1)));
                assert!(z.iter().any(|a| matches!(a, Act::SSlider("notif_timeout", ..))));
            }
            zones(&st, 641, 420);
        }
        // по центру бокового отступа нет; заглушённую программу можно вернуть
        st.set.notif_pos = "bottom".into();
        st.set.notif_mode = "sender".into();
        st.set.notif_history_only.insert("desktop:tg".into(), "Telegram".into());
        let z = zones(&st, 900, 1500);
        assert!(!z.contains(&Act::SNum("notif_offset_x", 1)));
        assert!(z.contains(&Act::NotifMuteApp("desktop:tg".into())));
    }

    #[test]
    fn wall_tab_keeps_every_control() {
        let mut st = State::new(Settings::default(), Wm::default());
        st.stab = "wall";
        st.wall_output_names = vec!["DP-1".into(), "eDP-1".into()];
        st.wall_edit_out = "DP-1".into();
        st.set.wall_outputs.insert("DP-1".into(), "/tmp/no-such.png".into());
        for w in [1000, 640] {
            let z = zones(&st, w, 1500);
            for a in [
                Act::SWall("pick"), Act::SWall("dir"), Act::SWall("reset"), Act::SWall("inherit"),
                Act::Drop("wall_target"), Act::Drop("wall_primary"), Act::Drop("wall_fade"),
                Act::SPick("wall_fit", "fit"), Act::SPick("wall_tone", "tint"), Act::SField("wall"),
            ] {
                assert!(z.contains(&a), "{a:?}");
            }
            assert!(z.iter().any(|a| matches!(a, Act::SSlider("wall_dim", ..))));
            assert_eq!(z.contains(&Act::SField("wh_key")), crate::features::WALLHAVEN);
        }
    }

    #[test]
    fn same_named_rows_keep_their_own_fill() {
        let mut st = State::new(Settings::default(), Wm::default());
        st.set.bar_island = false;
        st.stab = "bar";
        st.bar_ed.zone = 2;
        st.bar_ed.open = Some("load".into());
        st.set.load_style = "graph".into();
        zones(&st, 899, 3000);
        // второй кадр ничего не двигает: каждая заливка стоит на своём
        let was = st.glide.places();
        zones(&st, 899, 3000);
        assert_eq!(st.glide.places(), was);
        let mut keys: Vec<_> = was.iter().map(|p| p.0.clone()).collect();
        let n = keys.len();
        keys.dedup();
        assert_eq!(keys.len(), n);
        assert!(n >= 3, "{keys:?}");
    }

    #[test]
    fn style_sample_fits_and_touches_no_settings() {
        let mut st = State::new(Settings::default(), Wm::default());
        st.stab = "debug";
        assert!(zones(&st, 899, 847).contains(&Act::Upd("dbg_style")));
        st.demo.page = true;
        for (w, light) in [(899, false), (899, true), (640, false)] {
            st.set.light = light;
            st.t = crate::theme::Theme::new(0xa8d0ad, 0.0, 1.0, 0.0, 1.0, light);
            let z = zones(&st, w, 3400);
            assert!(st.sscroll_h.get() < 3400, "{}", st.sscroll_h.get());
            for a in &z {
                // всё, что нажимается на самой странице, — только образец
                match a {
                    Act::SBool(k) | Act::SPick(k, _) | Act::SNum(k, _) | Act::SSlider(k, ..) => assert_eq!(*k, "demo"),
                    Act::Ctl(_) | Act::CtlTile(_) | Act::CtlVol => panic!("{a:?}"),
                    _ => {}
                }
            }
            assert!(z.iter().any(|a| matches!(a, Act::SSlider("demo", ..))));
        }
    }

    #[test]
    fn dock_tab_has_every_setting_and_hides_what_does_nothing() {
        let mut st = State::new(Settings::default(), Wm::default());
        st.stab = "dock";
        st.set.dock_anim = "magnify".into();
        for (i, icon) in ["telegram", "firefox", "org.gnome.Nautilus", "spotify", "steam"].iter().enumerate() {
            st.dock_items.push(crate::dock::Item {
                id: icon.to_string(),
                name: ["Telegram", "Firefox", "Файлы", "Spotify", "Steam"][i].into(),
                icon: icon.to_string(),
                exec: String::new(),
                terminal: false,
                pinned: true,
                wins: vec![],
            });
        }
        let z = zones(&st, 899, 3000);
        if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
            let _ = std::fs::copy(format!("{dir}/set-dock-899-dark.png"), format!("{dir}/dock-all.png"));
        }
        for key in [
            "dock", "dock_labels", "dock_preview", "dock_blur", "dock_border", "dock_shadow", "dock_running", "dock_sep",
            "dock_launcher", "dock_trash", "dock_locked", "dock_bounce", "dock_urgent_bounce",
        ] {
            assert!(z.contains(&Act::SBool(key)), "{key}");
        }
        for key in ["dock_margin", "dock_size", "dock_gap", "dock_pad", "dock_magnify_size", "dock_opacity", "dock_radius"] {
            assert!(z.iter().any(|a| matches!(a, Act::SSlider(k, ..) if *k == key)), "{key}");
        }
        for (key, v) in [("dock_side", "left"), ("dock_hide", "smart"), ("dock_bg", "solid"), ("dock_label_style", "box")] {
            assert!(z.contains(&Act::SPick(key, v)), "{key}");
        }
        assert!(z.contains(&Act::SDockMark(None)) && z.contains(&Act::SDockShape("capsule")));
        (st.set.dock_bg, st.set.dock_anim, st.set.dock_labels) = ("none".into(), "none".into(), false);
        let z = zones(&st, 899, 3000);
        assert!(!z.contains(&Act::SBool("dock_blur")));
        assert!(!z.iter().any(|a| matches!(a, Act::SSlider("dock_opacity" | "dock_magnify_size", ..))));
        assert!(!z.contains(&Act::SPick("dock_label_style", "box")));
        // уже всего окна картинки ещё помещаются
        zones(&st, 640, 3000);
    }

    #[test]
    fn window_never_asks_for_more_than_the_screen() {
        assert_eq!(window_size((1920, 1044)), (1240, 848));
        assert_eq!(window_size((947, 969)), (899, 848));
        assert_eq!(window_size((1366, 732)), (1240, 684));
        let b = body_rect(899, 848);
        assert!(b.x > side_w(899) && b.right() < 899);
    }

    #[test]
    fn search_finds_tabs_by_their_words() {
        let mut st = State::new(Settings::default(), Wm::default());
        st.set_search.set("громкость");
        let ids: Vec<_> = crate::settings::visible(&st).iter().map(|t| t.id).collect();
        assert_eq!(ids, ["osd", "sound"]);
        // найденное в «О шелле» открывает его строка внизу
        st.set_search.set("бэкап");
        assert!(zones(&st, 800, 600).contains(&Act::STab("config")));
        st.set_search.set("громкость");
    }
}
