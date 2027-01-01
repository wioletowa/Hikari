// Настройки шелла: ~/.config/hikari/settings.json. Меняются в панели настроек,
// перетаскиванием виджетов и руками — файл перечитывается на лету.

use serde::{Deserialize, Serialize};

/// предел увеличения значков дока, px (под него — запас поверхности дока)
pub const MAG_MAX: i32 = 128;
use std::path::PathBuf;

pub use hikari_px::paths::{config_dir, data_dir, home, state_dir, write_atomic};

/// Блокировка вне дерева настроек переживает замену каталога при восстановлении.
fn open_settings_lock(dir: &std::path::Path) -> std::io::Result<std::fs::File> {
    std::fs::create_dir_all(dir)?;
    std::fs::File::options()
        .create(true)
        .append(true)
        .open(dir.join(".hikari.lock"))
}

pub fn settings_lock() -> std::io::Result<std::fs::File> {
    let file = open_settings_lock(&config_dir())?;
    file.lock()?;
    Ok(file)
}

/// Импорт не ждёт занятую блокировку в потоке интерфейса.
pub(crate) fn try_settings_lock(dir: &std::path::Path) -> std::io::Result<Option<std::fs::File>> {
    let file = open_settings_lock(dir)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(e),
    }
}


pub(crate) fn settings_try_lock() -> std::io::Result<std::fs::File> {
    try_settings_lock(&config_dir())?.ok_or_else(|| std::io::ErrorKind::WouldBlock.into())
}
pub fn read_object(
    path: &std::path::Path,
) -> std::io::Result<serde_json::Map<String, serde_json::Value>> {
    let text = std::fs::read_to_string(path)?;
    serde_json::from_str(&text).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

pub fn current_object() -> std::io::Result<serde_json::Map<String, serde_json::Value>> {
    let mut map = match read_object(&settings_path()) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Default::default(),
        result => result?,
    };
    lay_declared(&mut map, declared());
    Ok(map)
}

/// Объявленное пишут под нынешний вид настроек. Файла ещё нет — без этих отметок переходы со старых
/// версий приняли бы его за древний: добавили бы в бар разделители и панель, сдвинули виджеты
fn lay_declared(map: &mut serde_json::Map<String, serde_json::Value>, top: serde_json::Map<String, serde_json::Value>) {
    let has = |keys: &[&str]| keys.iter().any(|k| top.contains_key(*k));
    let mut marks = vec![];
    if has(&["barLeft", "barCenter", "barRight"]) {
        marks.extend(["barV", "shadeShow", "loadShow"]);
    }
    if has(&["widgets"]) {
        marks.extend(["widgetsV", "fxV"]);
    }
    overlay(map, top);
    if !marks.is_empty() {
        let now = serde_json::to_value(Settings::default()).unwrap_or_default();
        for k in marks {
            map.entry(k).or_insert_with(|| now[k].clone());
        }
    }
}

/// Настройки, объявленные снаружи (модули nix): общие для системы, затем свои — они главнее. Файл
/// лежит рядом с папкой шелла, а не в ней: восстановление копии заменяет папку целиком
fn declared_paths() -> [PathBuf; 2] {
    [PathBuf::from("/etc/xdg/hikari-declared.json"), config_dir().join("hikari-declared.json")]
}

/// объявленное: всегда главнее settings.json. Битый файл не мешает шеллу запуститься
fn declared() -> serde_json::Map<String, serde_json::Value> {
    let mut all = serde_json::Map::new();
    for path in declared_paths() {
        match read_object(&path) {
            Ok(map) => overlay(&mut all, map),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => hikari_px::logln!("hikari: {}: {e}", path.display()),
        }
    }
    all
}

/// top поверх base: вложенные наборы сливаются по ключам, списки и значения заменяются целиком
fn overlay(base: &mut serde_json::Map<String, serde_json::Value>, top: serde_json::Map<String, serde_json::Value>) {
    use serde_json::Value;
    for (k, v) in top {
        match (base.get_mut(&k), v) {
            (Some(Value::Object(old)), Value::Object(new)) => overlay(old, new),
            (_, v) => {
                base.insert(k, v);
            }
        }
    }
}

/// Сменилось ли объявленное: у файлов в /nix/store время всегда одно, поэтому смотрим, куда ведёт
/// ссылка
pub(crate) fn declared_stamp() -> [Option<(PathBuf, std::time::SystemTime)>; 2] {
    declared_paths().map(|p| {
        let real = p.canonicalize().ok()?;
        let at = real.metadata().ok()?.modified().ok()?;
        Some((real, at))
    })
}

pub fn settings_path() -> PathBuf {
    config_dir().join("hikari/settings.json")
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Widget {
    pub id: u32,
    /// clock | tileclock | wallclock | graph | net | media | cal | notes | timer | plugin | btbattery
    pub kind: String,
    pub on: bool,
    pub x: i32,
    pub y: i32,
    /// graph: cpu | ram | temp | gpu | swap
    pub source: String,
    /// bars | line | blocks | wave | dots
    pub style: String,
    /// scroll | rise | flicker | none
    pub anim: String,
    /// s | m | l
    pub size: String,
    /// accent | bright | blue | cyan | teal | ok | warn | orange | coral | pink | violet |
    /// text | wall | #RRGGBB
    pub color: String,
    /// Пусто — старый шрифт этого вида виджета; @shell — шрифт шелла.
    #[serde(
        default,
        deserialize_with = "crate::widget_fonts::deserialize",
        skip_serializing_if = "String::is_empty"
    )]
    pub font_family: String,
    /// авто-контраст текста/тени от яркости обоев: None — как в общих настройках
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contrast: Option<bool>,
    /// подложка-панель или прямо по обоям
    pub frame: bool,
    pub label: bool,
    /// часы: секунды, дата; заметка: текст
    pub seconds: bool,
    /// None — дата по умолчанию выбранного циферблата; старое true/false читается без потерь.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<bool>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub terminal_black: bool,
    pub text: String,
    /// таймер: громкость сигнала 0..1
    pub volume: f32,
    /// часы за объектом: погода в верхней строке; место само — за объектом (пока не перетащили);
    /// рамка, растянутая за уголок (0 — по размеру s | m | l)
    pub weather: bool,
    pub auto: bool,
    /// подложка: углы square | step | round, тон glass | surface | accent | clear, тень
    /// hard | soft | none; пусто — как раньше (square, glass, hard)
    pub plate_shape: String,
    pub plate_tone: String,
    pub plate_shadow: String,
    /// музыка: eq | card | cover | dot; пусто — eq
    pub look: String,
    /// музыка-карточка: пройденная часть полосы snake | flat | pixel; пусто — snake
    pub progress: String,
    #[serde(default, skip_serializing_if = "tile_clock_default")]
    pub tile_clock: crate::widget_clock_tiles::TileClock,
    #[serde(default, skip_serializing_if = "folder_default")]
    pub folder: crate::widget_folder::Set,
    #[serde(default, skip_serializing_if = "visual_default")]
    pub visual: crate::widget_viz::Visual,
    /// простые часы: минуты под часами
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clock_vertical: bool,
    /// часы «циферблат»: стрелки вместо цифр
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clock_hands: bool,
    #[serde(default, deserialize_with = "crate::widget_photo::read_album", skip_serializing_if = "crate::widget_photo::Album::empty")]
    pub photo: crate::widget_photo::Album,
    /// Bluetooth: дополнить сетку до четырёх мест, пока есть подключённое устройство.
    #[serde(default, skip_serializing_if = "is_false")]
    pub bt_fixed_slots: bool,
    pub w: i32,
    pub h: i32,
}

fn is_false(value: &bool) -> bool { !*value }

fn folder_default(v: &crate::widget_folder::Set) -> bool { *v == Default::default() }

fn visual_default(v: &crate::widget_viz::Visual) -> bool { *v == Default::default() }

fn tile_clock_default(clock: &crate::widget_clock_tiles::TileClock) -> bool {
    *clock == crate::widget_clock_tiles::TileClock::default()
}

impl Default for Widget {
    fn default() -> Self {
        Widget {
            id: 0,
            kind: "clock".into(),
            on: true,
            x: -1,
            y: -1,
            source: "cpu".into(),
            style: "bars".into(),
            anim: "scroll".into(),
            size: "m".into(),
            color: "accent".into(),
            font_family: String::new(),
            contrast: None,
            frame: true,
            label: true,
            seconds: true,
            date: None,
            terminal_black: false,
            text: String::new(),
            volume: 0.7,
            weather: false,
            auto: true,
            plate_shape: String::new(),
            plate_tone: String::new(),
            plate_shadow: String::new(),
            look: String::new(),
            progress: String::new(),
            tile_clock: Default::default(),
            visual: Default::default(),
            clock_vertical: false,
            clock_hands: false,
            folder: Default::default(),
            photo: Default::default(),
            bt_fixed_slots: false,
            w: 0,
            h: 0,
        }
    }
}

impl Widget {
    pub fn clock_date(&self) -> bool {
        self.date.unwrap_or_else(|| self.style == "serif" || !crate::widgets::modern_clock_face(self))
    }

    pub fn new(id: u32, kind: &str) -> Widget {
        let mut w = Widget {
            id,
            kind: kind.into(),
            ..Default::default()
        };
        if matches!(kind, "clock" | "wallclock") {
            w.frame = false;
            w.style = "stack".into();
        }
        if matches!(kind, "tileclock" | "btbattery" | "photo") {
            // New Bluetooth batteries use the same body as the 1×1 calendar.
            // Deserialization leaves any previously chosen frame=false intact.
            w.frame = kind == "btbattery";
            w.seconds = false;
            w.date = Some(false);
            w.auto = false;
        }
        if kind == crate::widget_viz::KIND {
            w.style = "wave".into();
        }
        if kind == "wallclock" {
            w.frame = false;
            w.weather = true;
            w.seconds = false;
        }
        w
    }
}

/// плитка раскрытого островка: что, где и сколько клеток занимает
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct ITile {
    /// island::TILES
    pub kind: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// свои настройки плитки: у «нагрузки» — счётчики (cpu, fan, ram…) и вид
    pub opts: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// язык интерфейса: "" — по языку системы, "ru", "en"
    pub lang: String,
    // цвет: пресет или свой акцент (#rrggbb, пусто — пресет)
    pub palette: String,
    pub accent: String,
    pub tint: f32,
    /// светлая тема (бумага вместо графита) для шелла и всего, что красит theme.py
    pub light: bool,

    // вид
    pub glass: f32,
    /// без прозрачности: панели, док и буфер сплошные — для компоновщиков без размытия
    pub opaque: bool,
    /// яркость панелей: 0 — графит почти чёрный, 1 — заметно светлее
    pub lift: f32,
    /// плотность карточек, графиков и полей внутри панелей
    pub inner: f32,
    /// затемнение стола под меню и настройками
    pub dim: f32,
    pub blur_shell: bool,
    pub animations: bool,
    /// множитель длительности анимаций: 0.5 — быстрее, 2 — медленнее
    pub anim_speed: f32,
    /// закрывать панели с анимацией (иначе — сразу)
    pub anim_close: bool,
    #[serde(skip_serializing)]
    pub snow_density: f32,
    #[serde(skip_serializing)]
    pub snow_speed: f32,
    #[serde(skip_serializing)]
    pub snow_color: String,
    #[serde(skip_serializing)]
    pub snow_over: bool,
    /// сугроб и шапки: без них снег проходит насквозь и уходит за низ экрана
    #[serde(skip_serializing)]
    pub snow_pile: bool,
    /// снег прячется за объектами обоев (маска и глубина из cutout.rs)
    #[serde(skip_serializing)]
    pub snow_behind: bool,
    /// шапки снега на верхнем контуре объекта обоев
    #[serde(skip_serializing)]
    pub snow_caps_obj: bool,
    /// настройки каждой погоды (fxset.rs); прежние общие снежные поля выше — только прочитать
    /// при переходе (fx_v)
    #[serde(flatten)]
    pub fx: crate::fxset::Effects,
    /// Отдельные настройки эффектов по имени выхода Wayland.
    pub fx_outputs: std::collections::BTreeMap<String, crate::fxset::Effects>,
    /// нет в файле (старый) — 0, переходы будут; 1 — погоды по подвкладкам, 2 — часы-виджет
    #[serde(default)]
    pub fx_v: u32,
    /// нет в файле (старый) — 0: y виджетов был верхом поверхности, видимая рамка — на RISE ниже;
    /// 1 — y и h виджетов — видимая рамка (widgets::migrate)
    #[serde(default)]
    pub widgets_v: u32,
    /// None до появления выхода с действительной геометрией.
    pub widget_grid: Option<crate::widget_layout::Layout>,
    /// прежние настройки больших часов за объектом — только прочитать: теперь это виджет
    /// «wallclock» (переход — fx_v 2, wallclock::migrate)
    #[serde(skip_serializing)]
    pub wclock: bool,
    #[serde(skip_serializing)]
    pub wclock_size: String,
    #[serde(skip_serializing)]
    pub wclock_date: bool,
    #[serde(skip_serializing)]
    pub wclock_weather: bool,
    #[serde(skip_serializing)]
    pub wclock_seconds: bool,
    /// вырезка объектов на обоях (cutout.rs): искать ли и каким уровнем моделей (potato | normal | quality)
    pub cut_on: bool,
    /// сам отключать неудачную вырезку (cutout::quality): узор, пусто, нейросеть не уверена
    pub cut_auto: bool,
    /// решение вручную по обоям: имя файла кэша → использовать объект или нет
    pub cut_over: std::collections::BTreeMap<String, bool>,
    pub cut_tier: String,
    /// край маски объекта: + шире, − уже (px маски 1024); мягкость — размытие края, px
    pub cut_edge: f32,
    pub cut_soft: f32,
    /// стиль значков программ на плитке (hikari-px istyle): orig | color | tinted | themed | mono | glass | ring
    pub icon_style: String,
    /// тема значков системы до нашей hikari-icons (icontheme.rs): «как в теме» возвращает её
    pub icon_theme_prev: String,
    /// свои обои (путь); пусто — обои из палитры
    pub wallpaper: String,
    /// Монитор для палитры из обоев, часов и маски; пусто — автоматически.
    pub wall_primary: String,
    /// Свои обои по имени выхода Wayland: нет ключа — общие, пустой путь — из палитры.
    pub wall_outputs: std::collections::BTreeMap<String, String>,
    /// папка выбора обоев (walls.rs); пусто — ~/Pictures/Wallpapers, папка текущих обоев или ~/Pictures
    pub wall_dir: String,
    /// где выбор обоев был открыт в последний раз: туда он и открывается (и после «из палитры»)
    pub wall_last_dir: String,
    /// порядок картинок в выборе обоев: new — сначала новые, name — по имени
    pub walls_sort: String,
    /// Wallhaven: ключ API (NSFW и больше запросов) и куда качать ("" — папка обоев)
    pub wallhaven_key: String,
    pub wallhaven_dir: String,
    /// смена обоев: узор (wall::FADES; none — сразу), сколько идёт, крупность клеток (точек экрана)
    pub wall_fade: String,
    pub wall_fade_time: f32,
    /// "fill" — заполнить экран (лишнее обрезать), "fit" — вписать целиком, поля цвета фона
    pub wall_fit: String,
    /// окраска своих обоев: "" — как есть, "tint" — оттенок акцента, "palette" — тона палитры с дизерингом
    pub wall_tone: String,
    /// затемнение обоев к фону темы: 0 — нет, 0.8 — почти фон
    pub wall_dim: f32,
    /// на столе вместо картинки — её цвета мягкими пятнами (air.rs)
    pub wall_air: bool,
    /// акцент (а с ним вся палитра) берётся из своих обоев
    pub wall_accent: bool,
    /// все цвета — из палитры Matugen (~/.local/state/hikari/matugen.json) вместо своих тонов
    pub matugen: bool,
    /// команда при смене обоев, пока включён matugen: {path} — картинка, {mode} — dark или light; пусто — не запускать
    pub matugen_cmd: String,
    /// какой по весу цвет обоев брать акцентом (0 — главный); на новых обоях — тот же номер
    pub wall_pick: u32,
    /// второй акцент из обоев (#rrggbb); пусто — напротив основного
    pub accent2: String,

    // бар: модули по сторонам и их порядок
    pub bar_left: Vec<String>,
    pub bar_center: Vec<String>,
    pub bar_right: Vec<String>,
    /// модули, что стоят в бар-листах, но скрыты (глаз во вкладке «бар»)
    pub bar_hidden: Vec<String>,
    /// плагины (plugins.rs), что лежат в папке, но выключены: имена их папок
    pub plugins_off: Vec<String>,
    /// что плагину разрешено: папка плагина → ключи plugbox::PERMS
    pub plugin_grants: std::collections::BTreeMap<String, Vec<String>>,
    /// параметры плагинов: папка → ключ → значение (по умолчанию — из plugin.toml)
    pub plugin_params: std::collections::BTreeMap<String, serde_json::Map<String, serde_json::Value>>,
    /// gauge | graph | number
    pub cpu_style: String,
    /// inherit | gauge | graph | number — независимое оформление модуля GPU
    pub gpu_style: String,
    pub gpu_show_load: bool,
    pub gpu_show_temp: bool,
    /// off | used | total | percent — отображение видеопамяти
    pub gpu_vram: String,
    /// значок вместо подписи gpu
    pub gpu_icon: bool,
    /// модуль fan: gauge | graph | number — как цп и память (процент работы), rpm — значок и обороты
    pub fan_style: String,
    /// столы в баре: boxes — квадраты с номером, dots — точки, активный — квадрат
    pub ws_style: String,
    /// модуль temp: "full" — как цп и память (подпись, шкала или график), "compact" — столбик и число
    pub temp_style: String,
    /// трей: "icons" — значки в баре, "arrow" — одна стрелка, значки во всплывашке
    pub tray_mode: String,
    /// трей «смешанный»: эти программы (по Id или процессу) — значками в баре, остальные под стрелкой
    pub tray_pinned: Vec<String>,
    /// модуль bat прячется от сети без зарядки: полная или держит порог заряда (#21)
    pub bat_hide_full: bool,
    /// последний релиз, который открыли во вкладке «новое» (news.rs): другой — точка дышит
    pub news_seen: String,
    /// «обновление» (update.rs): канал release — теги vX.Y.Z, main — каждый коммит; проверка сама
    /// раз в день (day) или только по кнопке (off); перезапуск после установки; когда проверяли
    pub upd_channel: String,
    /// канал local: папка с исходниками ("" — та, из которой собран шелл) и быстрая ли сборка
    /// (отладочный профиль: секунды вместо минут)
    pub upd_dir: String,
    pub upd_fast: bool,
    pub upd_check: String,
    pub upd_restart: bool,
    pub upd_last: u64,
    /// потоки сборки при обновлении: 1 — fat LTO как в Cargo.toml (дольше, код быстрее всего),
    /// 2 — thin LTO на половине ядер, 3 — thin LTO на всех
    pub upd_threads: u8,
    /// на сколько минут включается кофеин; 0 — пока не выключат
    pub caffeine_mins: u32,
    /// то же для «не беспокоить» и когда оно выключится само (секунды с 1970; 0 — никогда)
    pub dnd_mins: u32,
    pub dnd_until: u64,
    /// модуль bat показывает оставшееся время (1ч20м) вместо процентов, когда оно известно
    pub bat_time: bool,
    /// чужие программы в цветах палитры (recolor::APPS; настройки → цвет → программы); по умолчанию
    /// ни одной: выключенную шелл не трогает
    pub theme_apps: Vec<String>,
    pub clock_seconds: bool,
    pub clock_date: bool,
    /// 12-часовой формат с AM/PM — для всех часов шелла (бар, виджеты, блокировка, остров)
    pub clock_12h: bool,
    /// задачи (модуль `jobs`, jobs.rs): процент — сектором или точками (sector | dots); подпись
    /// справа — процент / время таймера, только число задач или ничего (pct | count | off); без
    /// задач — модуля нет или тусклое колесо (hide | dim); скорость хвоста (slow | normal | fast);
    /// цвет (accent | accent2 | text)
    pub jobs_pct: String,
    pub jobs_label: String,
    pub jobs_idle: String,
    pub jobs_speed: String,
    pub jobs_color: String,
    /// уведомление, когда задача закончилась
    pub jobs_notify: bool,
    /// что считать задачей: пакетники, сборки, загрузки браузера, curl / wget / git, таймеры
    pub jobs_pkg: bool,
    pub jobs_build: bool,
    pub jobs_dl: bool,
    pub jobs_fetch: bool,
    pub jobs_timers: bool,
    pub task_width: i32,
    /// разделитель-модуль "sep": dots | line | blocks | gap
    pub bar_sep: String,
    /// ширина места под разделитель, px
    pub bar_sep_w: i32,
    /// border | accent | dim
    pub bar_sep_color: String,
    /// промежуток между модулями, px
    pub bar_gap: i32,
    /// от левого и правого края бара до крайних модулей, px
    pub bar_pad_l: i32,
    pub bar_pad_r: i32,
    /// от модулей по бокам до списка окон (и модулей середины), px
    pub bar_mid: i32,
    /// между кнопками окон, px
    pub bar_task_gap: i32,
    /// версия раскладки бара: 0 — разделители ещё ставились сами по группам (переносим)
    #[serde(default)]
    pub bar_v: u32,
    /// кнопка панели в баре (status.rs): что показывает, проценты, режимы только включённые
    pub shade_show: Vec<String>,
    pub shade_bat_pct: bool,
    pub shade_vol_pct: bool,
    pub shade_active: bool,
    /// модуль «система» в баре (loadmod.rs): что показывает и как — number, gauge, graph
    pub load_show: Vec<String>,
    pub load_style: String,
    /// бар отдельной плашкой: отступ от краёв экрана, рамка со всех сторон, тень
    pub bar_float: bool,
    /// ширина бара в процентах ширины монитора (100 — во всю ширину; меньше — по центру)
    pub bar_width_pc: i32,
    /// отступ плавающего бара от краёв экрана, px
    pub bar_margin: i32,
    /// скругление углов плашки ступеньками по 2 px, в ступеньках; 0 — фаска как у панелей
    pub bar_radius: i32,
    /// высота бара (у бокового — ширина), px
    pub bar_h: i32,
    /// «раздельный»: левая, средняя и правая части — отдельные плашки со своим фоном
    #[serde(default)]
    pub bar_split: bool,
    /// экраны с баром (имена niri: DP-2, eDP-1); пусто — все. Нет ни одного из них — тоже все (#8)
    pub bar_outputs: Vec<String>,
    /// модули середины: "center" — по центру бара, "clock" — часы ровно по центру экрана, а
    /// остальные модули середины — по бокам от них
    pub bar_center_align: String,
    /// край экрана с баром: "top" или "bottom"
    pub bar_pos: String,
    /// бар островком посередине верхнего края (island.rs): узкий, раздвигается на события,
    /// по щелчку раскрывается вниз плитками
    pub bar_island: bool,
    /// островок висит от края с ушками; иначе — плавает плашкой с тенью
    pub island_hang: bool,
    /// у какого края островок: top, bottom, left, right
    pub island_edge: String,
    /// модули свёрнутого островка, по порядку
    pub island_mods: Vec<String>,
    /// значки в полосе раскрытого слева и справа от часов (island::SLOTS, до island::SLOT_MAX;
    /// трей занимает всю сторону)
    pub island_left: Vec<String>,
    pub island_right: Vec<String>,
    /// плитки раскрытого островка: сетка в island::COLS клеток шириной
    pub island_tiles: Vec<ITile>,
    /// на что островок раздвигается (island::EVENTS)
    pub island_events: Vec<String>,
    /// бар поверх полноэкранного: подержать курсор 2 с у верхнего края (peek.rs)
    pub bar_peek: bool,
    /// автоскрытие бара (peek.rs): never — всегда виден и занимает место; smart — виден на пустом
    /// столе; always — спрятан, выезжает у верхнего края. Спрятанный места у окон не занимает
    pub bar_hide: String,
    /// тема курсора на всю систему (cursor.rs): "" — не трогать, какая стоит
    pub cursor_theme: String,
    pub cursor_size: i32,

    // система
    pub lock_after: u32,
    pub screen_off_after: u32,
    pub dnd: bool,
    /// Старый выбор времени приложения сохраняем для уже существующих настроек.
    /// В интерфейсе теперь только время шелла, по умолчанию оно и используется.
    pub notif_app_timeout: bool,
    pub notif_critical_stay: bool,
    pub notif_hover_pause: bool,
    /// пока показывается экран (демонстрация, запись) — уведомления молча в историю
    pub cast_dnd: bool,
    pub notif_timeout: u32,
    /// где карточки уведомлений: top-right | top-left | top | bottom-right | bottom-left | bottom
    pub notif_pos: String,
    pub notif_mode: String,
    /// где OSD громкости и яркости: bottom | top | center
    pub osd_pos: String,
    /// на что OSD отвечает (OSD_KINDS)
    pub osd_kinds: Vec<String>,
    /// сколько OSD висит, секунд
    pub osd_time: f32,
    /// отступ карточек уведомлений от края экрана (от бара, если он у того края), px (#8)
    pub notif_offset: i32,
    /// карточки: от боковой кромки экрана (в углах)
    pub notif_offset_x: i32,
    /// отступ OSD от края экрана (сверху — от низа бара), px; по центру не нужен (#8)
    pub osd_offset: i32,

    // док
    pub dock: bool,
    /// bottom | top | left | right
    pub dock_side: String,
    /// never | smart | always
    pub dock_hide: String,
    pub dock_size: i32,
    /// анимация значков при наведении: grow | wave | lift | none
    pub dock_anim: String,
    /// до скольких px растёт значок под курсором (как dockMagnifySize в orchard): при любом
    /// размере дока увеличенный значок одного размера; не больше размера дока — без увеличения
    pub dock_magnify_size: i32,
    /// прыжок значка при запуске
    pub dock_bounce: bool,
    pub dock_labels: bool,
    pub dock_running: bool,
    /// огоньки окон под значками (индикаторы открытых программ)
    pub dock_dots: bool,
    /// вид огоньков: squares — квадратики по окну, dot — одна точка (macOS), line — черта
    pub dock_dot_style: String,
    /// фон панели: glass — стекло темы, solid — сплошной, none — без фона
    pub dock_bg: String,
    /// непрозрачность фона панели 0.1–1
    pub dock_opacity: f32,
    /// размывать то, что под панелью
    pub dock_blur: bool,
    /// прежний вид углов: читается один раз, чтобы перевести в скругление, и больше не пишется
    #[serde(skip_serializing)]
    pub dock_shape: String,
    /// радиус углов, px (steps и round)
    pub dock_radius: i32,
    pub dock_border: bool,
    pub dock_shadow: bool,
    /// промежуток между значками, px
    pub dock_gap: i32,
    /// поле панели вокруг значков, px
    pub dock_pad: i32,
    /// отступ панели от края экрана (снизу, сверху или сбоку — по краю дока), 0–16 px
    pub dock_margin: i32,
    /// черта между закреплёнными и просто открытыми программами (как в macOS)
    pub dock_sep: bool,
    /// замок: закреплённые нельзя перетащить, закрепить и открепить
    pub dock_locked: bool,
    /// программа просит внимания — значок мягко подпрыгивает (огонёк окрашивается всегда)
    pub dock_urgent_bounce: bool,
    /// подпись над значком: box — плашка с рамкой, round — скруглённая, plain — текст с тенью
    pub dock_label_style: String,
    pub dock_launcher: bool,
    /// кнопка лаунчера в баре и доке запускает эту команду (fuzzel, rofi -show drun…); "" — кнопки нет
    pub launcher_cmd: String,
    /// встроенный лаунчер (launcher.rs, крейт launch/): секции провайдеров как в config.toml
    /// dart — apps, shell, power, calc, convert, translate, launch — только в JSON
    pub launcher: serde_json::Value,
    /// плитки новой панели управления по порядку, «ключ:ШxВ» (ctlpanel::KINDS)
    pub ctl_tiles: Vec<String>,
    pub dock_trash: bool,
    pub dock_pins: Vec<String>,

    // шрифты (вкладка «шрифты»): семейства fontconfig, "" — по умолчанию
    /// шелл: "" — Geist
    pub font_shell: String,
    /// Базовый кегль интерфейса в логических пикселях.
    pub font_size: u16,
    /// виджеты рабочего стола: "" — как у шелла, иначе семейство
    pub font_widgets: String,

    // виджеты рабочего стола
    pub widgets: Vec<Widget>,
    /// виджеты без подложки — в тон обоям под ними: на светлом месте тёмный текст, на тёмном
    /// светлый, и жёсткая тень у букв (widgets.rs)
    pub widget_contrast: bool,
    /// все виджеты стола разом (настройки → рабочий стол); выключено — ни один не рисуется
    pub widgets_shown: bool,

    pub game_dnd: bool,
    /// ночной свет (wlsunset): температура, координаты «lat, lon» или часы вкл/выкл
    pub night: bool,
    pub night_temp: i32,
    pub night_geo: String,
    /// погода во вкладке панели: город или «широта, долгота»; единицы c или f
    pub weather_city: String,
    /// bluetooth: при включении адаптера (и запуске шелла) подключить доверенные устройства —
    /// один проход, по одному, как у Noctalia
    pub bt_connect_on: bool,
    /// копия настроек раз в сутки (backups.rs) и сколько хранить суточных
    pub backup_daily: bool,
    pub backup_keep: u32,
    /// рабочий стол (desk.rs): значки файлов из папки стола, их размер, скрытые файлы
    pub desk: bool,
    pub desk_size: i32,
    pub desk_hidden: bool,
    /// строк в подписи, миниатюры картинок и видео
    pub desk_lines: i32,
    pub desk_thumbs: bool,
    /// стиль большого эквалайзера во вкладке музыки панели (ЛКМ по нему — следующий; off — выключен)
    pub ctl_viz: String,
    pub weather_units: String,
    pub night_on_h: i32,
    pub night_off_h: i32,
    /// свои app-id игр: через запятую, `name*` — по началу
    pub game_apps: String,
    /// Выбранные .desktop без расширения, отдельно от ручных шаблонов.
    pub game_desktops: Vec<String>,

    // службы (agents.rs): что из D-Bus делает сам шелл; выключенное отдаётся другим программам
    /// сервер уведомлений org.freedesktop.Notifications
    pub agent_notif: bool,
    /// трей (StatusNotifierWatcher)
    pub agent_tray: bool,
    /// карточек на экране сразу и сколько хранит история
    pub notif_max: u32,
    pub notif_history: u32,
    /// Ключ приложения → последнее отображаемое имя; уведомления остаются только в истории.
    pub notif_history_only: std::collections::BTreeMap<String, String>,
    /// картинки в уведомлениях (значки, превью от программ)
    pub notif_images: bool,
    /// обложки музыки по ссылкам из сети (иначе — только локальные файлы)
    pub media_art_net: bool,
    /// умная пауза (smartpause.rs): играет один плеер, замолк — продолжает поставленный на паузу
    pub smart_pause: bool,
    /// через сколько секунд после паузы продолжить прошлого (короткие паузы — не повод)
    pub smart_pause_delay: f32,
    /// PiP на всех столах (pip.rs): окно «картинка в картинке» переезжает на стол в фокусе
    pub pip_follow: bool,
    /// полка — веер из угла экрана (shelf.rs): включена, закрывается сама, когда курсор ушёл, открывается после
    /// записи видео, качество конвертации (low|mid|high)
    pub shelf: bool,
    pub shelf_autoclose: bool,
    pub shelf_clip_open: bool,
    /// угол веера: br | bl | tr | tl
    pub shelf_corner: String,
    pub shelf_quality: String,
    /// до скольких мегабайт сжимать ролики
    pub shelf_fit: i32,
    /// форматы конвертации, что предлагать: «video.mp4» (shelf::FORMATS)
    pub shelf_formats: Vec<String>,
    /// куда складывать картинки, брошенные из браузера; пусто — «Загрузки»
    pub shelf_dir: String,
    /// эквалайзер всплывашки музыки и модуля `media`: стиль виджета (bars, line…) или "off" (#13)
    pub media_viz: String,
    /// свои имена звуковых устройств: имя PipeWire (`pactl list sinks`) → как показывать
    pub audio_names: std::collections::BTreeMap<String, String>,
    /// вкладка «звук» (soundtab.rs): программа → её выход и её микрофон (имена PipeWire)
    pub audio_routes: std::collections::BTreeMap<String, String>,
    pub audio_mics: std::collections::BTreeMap<String, String>,
    /// эквалайзеры устройств (ключ — soundfx::eq_key) и свои пресеты: полосы от 32 Гц до 16 кГц, дБ
    pub audio_eq: std::collections::BTreeMap<String, crate::soundfx::Eq>,
    pub audio_eq_presets: std::collections::BTreeMap<String, crate::soundfx::Gains>,
    /// буфер обмена (clipboard.rs): где панель (center top bottom left right), сколько хранить
    /// незакреплённых, непрозрачность фона, размытие под панелью, мозаика превью в приват режиме
    pub clip_pos: String,
    pub clip_limit: u32,
    pub clip_opacity: f32,
    pub clip_blur: bool,
    pub clip_blur_private: bool,
    /// скриншоты (snap.rs): куда снимок (both — папка и буфер, folder, clipboard), шаблон пути
    /// strftime (как screenshot-path у niri), enter — выделил и Enter / instant — отпустил мышь,
    /// лупа у курсора (пробел), уведомление, курсор на снимке, недавние цвета меню; ysnap.json
    /// уже перенесён
    pub shot_save: String,
    pub shot_path: String,
    pub shot_confirm: String,
    pub shot_loupe: bool,
    pub shot_notify: bool,
    pub shot_pointer: bool,
    pub shot_recent: Vec<String>,
    /// что было выбрано в прошлый раз: цвет («c:0» — кнопка панели или
    /// «#rrggbb» из меню), толщина и вид размытия (2, 4, 8),
    /// кратность лупы (2, 3, 4)
    pub shot_color: String,
    pub shot_size: i32,
    pub shot_blur: i32,
    pub shot_zoom: i32,
    /// тулбар скриншотилки: инструменты и кнопки по порядку (snapbar.rs)
    pub shot_tools: Vec<String>,
    pub shot_acts: Vec<String>,
    pub shot_imported: bool,
    pub record_settings: crate::record_opts::Prefs,
}

/// группа модуля — только для переноса старых настроек (migrate_seps)
fn group(m: &str) -> i32 {
    match m {
        "launcher" => 0,
        "workspaces" => 1,
        "tray" => 3,
        "net" | "netspeed" | "bt" | "kb" | "cpu" | "ram" | "temp" | "bat" | "night"
        | "caffeine" | "walls" | "wallhaven" | "fan" | "privacy_mic" | "privacy_screen"
        | "privacy_cam" | "cast" | "calc" => 4,
        "vol" | "media" => 5,
        "clock" | "notif" | "settings" | "power" | "jobs" => 6,
        _ => 7,
    }
}

/// Скрытость хранится в самом элементе, чтобы перенос не отделял её от разделителя.
pub(crate) const BAR_HIDDEN_SEPARATOR: &str = "sep:hidden";

pub(crate) fn bar_module_kind(id: &str) -> &str {
    if id == BAR_HIDDEN_SEPARATOR { "sep" } else { id }
}

pub const ALL_MODULES: &[(&str, &str)] = &[
    ("shade", "панель"),
    ("load", "система"),
    ("flow", "автоматизация"),
    ("launcher", "лаунчер"),
    ("workspaces", "столы"),
    ("tasks", "окна"),
    ("media", "музыка"),
    ("tray", "трей"),
    ("net", "сеть"),
    ("netspeed", "скорость сети"),
    ("bt", "Bluetooth"),
    ("kb", "раскладка"),
    ("cpu", "процессор"),
    ("ram", "память"),
    ("temp", "температура"),
    ("gpu", "видеокарта"),
    ("disk", "диск"),
    ("fan", "вентилятор"),
    ("vol", "звук"),
    ("bat", "батарея"),
    ("night", "ночной свет"),
    ("caffeine", "кофеин"),
    ("walls", "обои"),
    ("wallhaven", "Wallhaven"),
    ("calc", "калькулятор"),
    ("privacy_mic", "микрофон занят"),
    ("privacy_screen", "показ экрана"),
    ("privacy_cam", "камера занята"),
    ("cast", "цель трансляции"),
    ("clock", "часы"),
    ("jobs", "задачи"),
    ("notif", "уведомления"),
    ("settings", "настройки"),
    ("power", "питание"),
    ("sep", "разделитель"),
];

/// ключи прошлых версий: `config check` не зовёт их незнакомыми
const RETIRED: &[&str] = &[];

/// числа в пикселях, что меняются стрелками в настройках: ключ, от, до, шаг
pub const NUMS: &[(&str, i32, i32, i32)] = &[
    ("bar_pad_l", 12, 64, 2),
    ("bar_pad_r", 12, 64, 2),
    ("bar_gap", 0, 32, 2),
    ("bar_sep_w", 2, 32, 2),
    ("bar_mid", 0, 64, 2),
    ("bar_task_gap", 0, 16, 2),
    ("task_width", 60, 400, 10),
    ("bar_width_pc", 30, 100, 5),
    ("bar_margin", 0, 32, 2),
    ("bar_radius", 0, 8, 1),
    ("bar_h", 28, 56, 2),
    ("cursor_size", 8, 96, 4),
    ("night_temp", 2500, 6000, 250),
    ("night_on_h", 0, 23, 1),
    ("night_off_h", 0, 23, 1),
    ("notif_offset", 0, 400, 2),
    ("notif_offset_x", 0, 800, 2),
    ("osd_offset", 0, 400, 4),
];

impl Default for Settings {
    fn default() -> Self {
        let v = |xs: &[&str]| xs.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        Settings {
            lang: String::new(),
            palette: "mono".into(),
            accent: String::new(),
            tint: 1.0,
            light: false,
            glass: 1.0,
            opaque: false,
            lift: 0.0,
            inner: 1.0,
            dim: 0.5,
            blur_shell: true,
            animations: true,
            anim_speed: 1.0,
            anim_close: true,
            snow_density: 0.5,
            snow_speed: 1.0,
            snow_color: "white".into(),
            snow_over: false,
            snow_pile: true,
            snow_behind: true,
            snow_caps_obj: true,
            fx: Default::default(),
            fx_outputs: Default::default(),
            // новые настройки — без перехода; прочитанные без fxV (старый файл) — с ним
            fx_v: 2,
            widgets_v: 1,
            widget_grid: None,
            // true добавил бы вторые часы при первом запуске: пустой файл проходит переход fx_v
            wclock: false,
            wclock_size: "m".into(),
            wclock_date: true,
            wclock_weather: true,
            wclock_seconds: false,
            cut_on: false,
            cut_auto: true,
            cut_over: Default::default(),
            cut_tier: "normal".into(),
            cut_edge: 0.0,
            cut_soft: 0.0,
            icon_style: "mono".into(),
            icon_theme_prev: String::new(),
            wallpaper: String::new(),
            wall_primary: String::new(),
            wall_outputs: Default::default(),
            wall_dir: String::new(),
            wall_last_dir: String::new(),
            walls_sort: "new".into(),
            wallhaven_key: String::new(),
            wallhaven_dir: String::new(),
            wall_fade: "fade".into(),
            wall_fade_time: 1.2,
            wall_fit: "fill".into(),
            wall_tone: String::new(),
            wall_dim: 0.0,
            wall_air: false,
            wall_accent: false,
            matugen: false,
            matugen_cmd: String::new(),
            wall_pick: 0,
            accent2: String::new(),
            bar_left: v(&["launcher", "sep", "workspaces"]),
            bar_center: v(&["privacy_cam", "clock", "privacy_mic", "privacy_screen"]),
            bar_hidden: vec![],
            plugins_off: vec![],
            plugin_grants: Default::default(),
            plugin_params: Default::default(),
            bar_right: v(&["tray", "kb", "shade", "settings"]),
            cpu_style: "gauge".into(),
            gpu_style: "inherit".into(),
            gpu_show_load: true,
            gpu_show_temp: false,
            gpu_vram: "off".into(),
            gpu_icon: false,
            fan_style: "gauge".into(),
            ws_style: "boxes".into(),
            temp_style: "full".into(),
            tray_mode: "icons".into(),
            tray_pinned: vec![],
            bat_hide_full: false,
            news_seen: String::new(),
            upd_channel: "release".into(),
            upd_dir: String::new(),
            upd_fast: true,
            upd_check: "day".into(),
            upd_restart: true,
            upd_last: 0,
            upd_threads: 2,
            caffeine_mins: 0,
            dnd_mins: 0,
            dnd_until: 0,
            bat_time: false,
            theme_apps: vec![],
            clock_seconds: false,
            clock_date: true,
            clock_12h: false,
            jobs_pct: "sector".into(),
            jobs_label: "pct".into(),
            jobs_idle: "hide".into(),
            jobs_speed: "normal".into(),
            jobs_color: "accent".into(),
            jobs_notify: true,
            jobs_pkg: true,
            jobs_build: true,
            jobs_dl: true,
            jobs_fetch: true,
            jobs_timers: true,
            task_width: 190,
            bar_sep: "dots".into(),
            bar_sep_w: 10,
            bar_sep_color: "border".into(),
            bar_gap: 18,
            bar_pad_l: 6,
            bar_pad_r: 6,
            bar_mid: 14,
            bar_task_gap: 4,
            bar_v: 1,
            shade_show: ["net", "vol", "bat"].map(String::from).to_vec(),
            shade_bat_pct: true,
            shade_vol_pct: false,
            shade_active: true,
            load_show: ["cpu", "ram"].map(String::from).to_vec(),
            load_style: "gauge".into(),
            bar_float: false,
            bar_width_pc: 100,
            bar_outputs: vec![],
            bar_margin: 6,
            bar_radius: 0,
            bar_h: 32,
            bar_split: false,
            bar_center_align: "clock".into(),
            bar_pos: "top".into(),
            bar_island: false,
            island_hang: true,
            island_mods: v(&[
                "workspaces",
                "clock",
                "privacy_mic",
                "privacy_screen",
                "privacy_cam",
                "bat",
            ]),
            island_edge: "top".into(),
            island_left: vec![],
            island_right: vec![],
            island_tiles: crate::island::default_tiles(),
            island_events: crate::island::EVENTS
                .iter()
                .map(|e| e.0.to_string())
                .collect(),
            bar_peek: false,
            bar_hide: "never".into(),
            cursor_theme: String::new(),
            cursor_size: 24,
            lock_after: 10,
            screen_off_after: 15,
            dnd: false,
            notif_app_timeout: false,
            notif_critical_stay: true,
            notif_hover_pause: true,
            cast_dnd: true,
            notif_timeout: 7,
            notif_pos: "top-right".into(),
            notif_mode: "normal".into(),
            osd_pos: "right".into(),
            osd_kinds: crate::notif::OSD_KINDS
                .iter()
                .map(|k| k.0.to_string())
                .collect(),
            osd_time: 1.5,
            notif_offset: 10,
            notif_offset_x: 6,
            osd_offset: 64,
            dock: true,
            dock_side: "bottom".into(),
            dock_hide: "never".into(),
            dock_size: 36,
            dock_anim: "magnify".into(),
            dock_magnify_size: 96,
            dock_bounce: true,
            dock_labels: true,
            dock_running: true,
            dock_dots: true,
            dock_dot_style: "squares".into(),
            dock_bg: "glass".into(),
            dock_opacity: 0.5,
            dock_blur: true,
            dock_shape: String::new(),
            dock_radius: 24,
            dock_border: true,
            dock_shadow: true,
            dock_gap: 12,
            dock_pad: 12,
            dock_margin: 6,
            dock_sep: true,
            dock_locked: false,
            dock_urgent_bounce: true,
            dock_label_style: "round".into(),
            dock_launcher: true,
            launcher_cmd: String::new(),
            launcher: serde_json::json!({}),
            ctl_tiles: crate::ctlpanel::default_tiles(),
            dock_trash: true,
            font_shell: String::new(),
            font_size: crate::font::PX.px,
            font_widgets: String::new(),
            dock_pins: [
                "kitty",
                "librewolf",
                "firefox",
                "chromium",
                "org.telegram.desktop",
                "steam",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect(),
            // одни часы: «за объектом» добавляют сами
            // стоят сверху посередине (widget_layout/migrate.rs), как на экране блокировки
            widgets: vec![Widget {
                x: -1,
                y: -1,
                style: "serif".into(),
                contrast: Some(false),
                frame: false,
                ..Widget::new(1, "clock")
            }],
            widget_contrast: true,
            widgets_shown: true,
            game_dnd: true,
            night: false,
            night_temp: 4000,
            night_geo: String::new(),
            weather_city: String::new(),
            bt_connect_on: true,
            backup_daily: true,
            backup_keep: 7,
            desk: true,
            desk_size: 56,
            desk_hidden: false,
            desk_lines: 2,
            desk_thumbs: true,
            ctl_viz: "bars".into(),
            weather_units: "c".into(),
            night_on_h: 20,
            night_off_h: 7,
            game_apps: String::new(),
            game_desktops: Vec::new(),
            agent_notif: true,
            agent_tray: true,
            notif_max: 4,
            notif_history: 50,
            notif_history_only: Default::default(),
            notif_images: true,
            media_art_net: true,
            smart_pause: false,
            smart_pause_delay: 0.6,
            pip_follow: false,
            shelf: true,
            shelf_autoclose: true,
            shelf_clip_open: false,
            shelf_corner: "br".into(),
            shelf_quality: "mid".into(),
            shelf_fit: 20,
            shelf_formats: crate::shelf::USUAL.iter().map(|x| x.to_string()).collect(),
            shelf_dir: String::new(),
            media_viz: "bars".into(),
            audio_names: Default::default(),
            audio_routes: Default::default(),
            audio_mics: Default::default(),
            audio_eq: Default::default(),
            audio_eq_presets: Default::default(),
            clip_pos: "center".into(),
            clip_limit: 100,
            clip_opacity: 0.94,
            clip_blur: true,
            clip_blur_private: true,
            shot_save: "both".into(),
            shot_path: crate::snap::DEFAULT_PATH.into(),
            shot_confirm: "enter".into(),
            shot_loupe: true,
            shot_notify: true,
            shot_pointer: true,
            shot_recent: vec![],
            shot_color: "c:0".into(),
            shot_size: 4,
            shot_blur: 4,
            shot_zoom: 2,
            shot_tools: crate::snapbar::DEF_TOOLS.map(String::from).to_vec(),
            shot_acts: crate::snapbar::DEF_ACTS.map(String::from).to_vec(),
            shot_imported: false,
            record_settings: Default::default(),
        }
    }
}

impl Settings {
    pub fn fx_for(&self, out: &str) -> &crate::fxset::Effects {
        self.fx_outputs.get(out).unwrap_or(&self.fx)
    }

    pub fn fx_for_mut(&mut self, out: &str) -> &mut crate::fxset::Effects {
        if out.is_empty() {
            &mut self.fx
        } else {
            let common = &self.fx;
            self.fx_outputs.entry(out.to_string()).or_insert_with(|| common.clone())
        }
    }

    pub fn load() -> Settings {
        Self::read().unwrap_or_else(|e| {
            hikari_px::logln!("hikari: {}: {e}", settings_path().display());
            Self::default()
        })
    }

    pub fn read() -> std::io::Result<Self> {
        let map = current_object()?;
        Ok(Self::from_disk(map))
    }

    /// Вернуть объявленным настройкам их значения; None — ни одна не тронута
    pub(crate) fn with_declared(&self) -> Option<Self> {
        self.with_overlay(declared())
    }

    fn with_overlay(&self, top: serde_json::Map<String, serde_json::Value>) -> Option<Self> {
        if top.is_empty() {
            return None;
        }
        let serde_json::Value::Object(mut map) = serde_json::to_value(self).ok()? else { return None };
        overlay(&mut map, top);
        let s = Self::from_disk(map);
        // сравниваем то, что ляжет в файл: 0.35 из nix и 0.35 шелла — разные f64, а настройка одна
        (s.to_json() != self.to_json()).then_some(s)
    }

    pub fn from_disk(map: serde_json::Map<String, serde_json::Value>) -> Self {
        let s = Self::parse_disk(map);
        hikari_px::time::set_12h(s.clock_12h);
        s
    }

    pub(crate) fn parse_disk(map: serde_json::Map<String, serde_json::Value>) -> Self {
        let t = serde_json::Value::Object(map).to_string();
        let mut s = Settings::lenient(&t);
        s.migrate(&t);
        s.migrate_seps();
        s.migrate_shade(&t);
        if !t.contains("\"loadShow\"") {
            s.merge_load();
        }
        s.widgets.retain(|w| w.kind != "agent");
        s.sanitize();
        s
    }

    /// строки из файла (правка руками, чужая тема): имена — без управляющих символов, кавычек и
    /// разделителей, акцент — только #rrggbb
    pub fn sanitize(&mut self) {
        if self.ctl_viz != "off"
            && !crate::widgets::STYLES
                .iter()
                .any(|(k, _)| *k == self.ctl_viz)
        {
            self.ctl_viz = "bars".into();
        }
        if ![48, 56, 64, 96].contains(&self.desk_size) {
            self.desk_size = 56;
        }
        self.desk_lines = self.desk_lines.clamp(1, 3);
        self.audio_eq.values_mut().for_each(|e| crate::soundfx::clamp(&mut e.gains));
        self.audio_eq_presets.values_mut().for_each(crate::soundfx::clamp);
        if self.weather_units != "f" {
            self.weather_units = "c".into();
        }
        let name = |s: &mut String| {
            s.retain(|c| !c.is_control() && !"\"\\'`$;,{}<>|&#=".contains(c));
            if s.chars().count() > 64 {
                *s = s.chars().take(64).collect();
            }
        };
        name(&mut self.font_shell);
        self.font_size = self.font_size.clamp(12, 20);
        name(&mut self.font_widgets);
        self.wallhaven_key.retain(|c| c.is_ascii_alphanumeric());
        self.lang = hikari_px::i18n::normalize(&self.lang).into();
        if !self.accent.is_empty() && crate::theme::parse_hex(&self.accent).is_none() {
            self.accent.clear();
        }
        // app-id: то, что бывает в app-id, и разделители списка
        let ids = |s: &mut String| s.retain(|c| c.is_alphanumeric() || "._-*!+, ".contains(c));
        ids(&mut self.game_apps);
        for o in self.bar_outputs.iter_mut() {
            o.retain(|c| c.is_ascii_alphanumeric() || "_.-".contains(c));
            o.truncate(32);
        }
        self.bar_outputs.retain(|o| !o.is_empty());
        self.bar_outputs.dedup();
        self.bar_outputs.truncate(16);
        if !self.wall_primary.is_empty() && !crate::wall::valid_output(&self.wall_primary) {
            self.wall_primary.clear();
        }
        self.wall_outputs.retain(|out, path| {
            crate::wall::valid_output(out) && !path.contains('\0')
        });
        // как у ползунка: ниже 0.15 панели почти невидимы, а тень и размытие под ними — «битые рамки» (#8)
        self.glass = self.glass.clamp(0.15, 1.0);
        // Старый общий «глаз» превращаем в локальное состояние уже существующих разделителей.
        self.migrate_hidden_separators();
        self.bar_hidden.retain(|m| m != "phone");
        // модули, которых больше нет (лаунчер, «стол», профиль, погода, скрипты)
        for l in [
            &mut self.bar_left,
            &mut self.bar_center,
            &mut self.bar_right,
        ] {
            // модули, которых нет в каталоге или не собранных (features.rs), — убрать
            l.retain(|m| {
                let m = bar_module_kind(m);
                // модуль плагина живёт, пока лежит сам плагин: пропавший просто не рисуется
                m.starts_with("plugin:")
                    || ALL_MODULES.iter().any(|(id, _)| *id == m) && crate::features::module_on(m)
            });
        }
        // пластинка стала обложкой карточки музыки: перевести до отбора по видам
        for w in self
            .widgets
            .iter_mut()
            .filter(|w| w.kind == "vinyl" || (w.kind == "media" && w.look == "vinyl"))
        {
            w.kind = "media".into();
            w.look = "card".into();
        }
        self.widgets
            .retain(|w| crate::widgets::KINDS.iter().any(|(k, _)| *k == w.kind));
        for w in &mut self.widgets {
            w.photo.sanitize();
            // удалённые циферблаты становятся обычной стопкой
            if matches!(w.kind.as_str(), "clock" | "wallclock") {
                w.style = crate::widgets::clock_style_of(w).to_string();
            }
            if w.kind != "wallclock" {
                w.weather = false;
            }
            // «обычный» вид музыки убран: стал обложкой
            if w.kind == "media" {
                w.look = crate::widgets::media_look(w).to_string();
                if w.size == "sq" {
                    w.size = "m".into();
                }
            }
        }
        // «за началом» убран: был — станет «по центру»
        if self.bar_center_align != "clock" {
            self.bar_center_align = "center".into();
        }
        if !matches!(self.bar_pos.as_str(), "bottom" | "left" | "right") {
            self.bar_pos = "top".into();
        }
        crate::island::validate(self);
        if !matches!(self.bar_hide.as_str(), "smart" | "always") {
            self.bar_hide = "never".into();
        }
        if crate::ctlpanel::parse(&self.ctl_tiles).is_empty() {
            self.ctl_tiles = crate::ctlpanel::default_tiles();
        }
        if !crate::wall::FADES.iter().any(|f| f.0 == self.wall_fade) {
            self.wall_fade = "fade".into();
        }
        for m in [&mut self.caffeine_mins, &mut self.dnd_mins] {
            if !crate::caffeine::MINS.contains(m) {
                *m = 0;
            }
        }
        for w in &mut self.widgets {
            if w.progress == "pixel" {
                w.progress = "flat".into();
            }
        }
        self.wall_fade_time = self.wall_fade_time.clamp(0.3, 4.0);
        crate::fxset::migrate(self);
        crate::wallclock::migrate(self);
        crate::widgets::migrate(self);
        for w in self.widgets.iter_mut().filter(|w| w.kind == "tileclock") {
            w.tile_clock.sanitize();
        }
        crate::widget_layout::retain_current(self);
        self.fx.clamp();
        self.fx_outputs.retain(|out, fx| {
            fx.clamp();
            crate::wall::valid_output(out)
        });
        if !crate::cutout::TIERS.iter().any(|t| t.id == self.cut_tier) {
            self.cut_tier = "normal".into();
        }
        if self.snow_color != "accent" {
            self.snow_color = "white".into();
        }
        self.snow_density = self.snow_density.clamp(0.1, 1.0);
        self.snow_speed = self.snow_speed.clamp(0.3, 2.0);
        if self.ws_style != "dots" {
            self.ws_style = "boxes".into();
        }
        if !crate::bartab::GPU_STYLES.iter().any(|(v, _)| *v == self.gpu_style.as_str()) {
            self.gpu_style = "inherit".into();
        }
        if !crate::bartab::GPU_VRAM.iter().any(|(v, _)| *v == self.gpu_vram.as_str()) {
            self.gpu_vram = "off".into();
        }
        if !crate::loadmod::STYLES.iter().any(|x| x.0 == self.load_style) {
            self.load_style = "gauge".into();
        }
        if !matches!(self.fan_style.as_str(), "graph" | "number" | "rpm") {
            self.fan_style = "gauge".into();
        }
        // второй акцент бывает только из обоев
        if !self.wall_accent || crate::theme::parse_hex(&self.accent2).is_none() {
            self.accent2.clear();
        }
        if self.temp_style != "compact" {
            self.temp_style = "full".into();
        }
        self.theme_apps
            .retain(|a| crate::recolor::apps().any(|t| t.0 == a));
        self.theme_apps
            .sort_by_key(|a| crate::recolor::apps().position(|t| t.0 == a));
        self.theme_apps.dedup();
        let pick = |v: &mut String, ok: &[&str]| {
            if !ok.contains(&v.as_str()) {
                *v = ok[0].into();
            }
        };
        pick(&mut self.jobs_pct, &["sector", "dots"]);
        pick(&mut self.jobs_label, &["pct", "count", "off"]);
        pick(&mut self.jobs_idle, &["hide", "dim"]);
        pick(&mut self.jobs_speed, &["normal", "slow", "fast"]);
        pick(&mut self.jobs_color, &["accent", "accent2", "text"]);
        pick(&mut self.dock_anim, &["magnify", "none"]);
        pick(&mut self.shelf_quality, &["mid", "low", "high"]);
        if ![10, 20, 50, 100].contains(&self.shelf_fit) {
            self.shelf_fit = 20;
        }
        self.shelf_formats.retain(|k| crate::shelf::FORMATS.iter().any(|c| c.2.iter().any(|f| f.0 == k)));
        pick(&mut self.shelf_corner, &["br", "bl", "tr", "tl"]);
        pick(&mut self.dock_dot_style, &["squares", "dot", "line"]);
        pick(&mut self.dock_bg, &["glass", "solid", "none"]);
        match std::mem::take(&mut self.dock_shape).as_str() {
            // фаска рисовалась скруглением по размеру, ступени — по три точки на две
            "pixel" => self.dock_radius = 20,
            "steps" => self.dock_radius = (self.dock_radius / 2).clamp(1, 8) * 3,
            _ => {}
        }
        pick(&mut self.dock_label_style, &["box", "round", "plain"]);
        self.dock_opacity = self.dock_opacity.clamp(0.1, 1.0);
        self.dock_radius = self.dock_radius.clamp(0, 32);
        self.dock_gap = self.dock_gap.clamp(0, 32);
        self.dock_pad = self.dock_pad.clamp(4, 24);
        self.dock_margin = self.dock_margin.clamp(0, 16);
        self.dock_magnify_size = self.dock_magnify_size.clamp(24, MAG_MAX);
        pick(&mut self.icon_style, &hikari_px::istyle::Style::IDS);
        if !matches!(self.tray_mode.as_str(), "arrow" | "hybrid") {
            self.tray_mode = "icons".into();
        }
        if self.media_viz != "off"
            && !crate::widgets::STYLES
                .iter()
                .any(|(k, _)| *k == self.media_viz)
        {
            self.media_viz = "bars".into();
        }
        // «минимального» вида больше нет: ближайший — «только имя»
        if self.notif_mode == "minimal" {
            self.notif_mode = "sender".into();
        }
        if !crate::notif::Mode::ALL.iter().any(|mode| mode.id() == self.notif_mode) {
            self.notif_mode = "normal".into();
        }
        if !crate::notif::POS.iter().any(|(k, _)| *k == self.notif_pos) {
            self.notif_pos = "top-right".into();
        }
        self.osd_kinds
            .retain(|k| crate::notif::OSD_KINDS.iter().any(|x| x.0 == k));
        self.osd_time = self.osd_time.clamp(0.5, 5.0);
        // средней колонки у OSD больше нет: на той же высоте, но справа
        match self.osd_pos.as_str() {
            "top" => self.osd_pos = "top-right".into(),
            "bottom" => self.osd_pos = "bottom-right".into(),
            _ => {}
        }
        if !crate::notif::OSD_POS
            .iter()
            .any(|(k, _)| *k == self.osd_pos)
        {
            self.osd_pos = "right".into();
        }
    }

    /// разбор, прощающий ошибки: ключ с негодным значением берётся по умолчанию, а не весь
    /// файл (руками правят по одному ключу — одна опечатка не должна сбросить всё)
    pub fn lenient(text: &str) -> Settings {
        // всегда через Value: разбор Settings прямо из текста — ещё ~100 КБ кода в бинаре (второй
        // экземпляр serde-посетителя на ~200 полей) ради микросекунд на файл в несколько КБ
        let Some(user) = serde_json::from_str::<serde_json::Value>(text)
            .ok()
            .and_then(|v| {
                if let serde_json::Value::Object(m) = v {
                    Some(m)
                } else {
                    None
                }
            })
        else {
            hikari_px::logln!(
                "hikari: {} is not JSON, defaults used",
                settings_path().display()
            );
            return Settings::default();
        };
        if let Ok(s) = serde_json::from_value::<Settings>(serde_json::Value::Object(user.clone())) {
            return s;
        }
        let (bad, _) = Settings::problems(&user);
        let mut v = serde_json::Map::new();
        for (k, x) in user {
            if !bad.contains(&k) {
                v.insert(k, x);
            }
        }
        for k in &bad {
            hikari_px::logln!("hikari: bad value for {k} in the settings, default used");
        }
        serde_json::from_value(serde_json::Value::Object(v)).unwrap_or_default()
    }

    /// ключи файла с негодным значением и неизвестные ключи
    pub fn problems(
        user: &serde_json::Map<String, serde_json::Value>,
    ) -> (Vec<String>, Vec<String>) {
        let base = serde_json::to_value(Settings::default()).unwrap_or_default();
        let known = base.as_object().cloned().unwrap_or_default();
        let (mut bad, mut unknown) = (vec![], vec![]);
        for (k, x) in user {
            if !known.contains_key(k) {
                if !RETIRED.contains(&k.as_str()) {
                    unknown.push(k.clone());
                }
                continue;
            }
            let mut one = base.clone();
            one[k] = x.clone();
            if serde_json::from_value::<Settings>(one).is_err() {
                bad.push(k.clone());
            }
        }
        (bad, unknown)
    }

    /// число в своих пределах (NUMS): в JSON руками можно вписать что угодно
    pub fn num(&self, k: &str) -> i32 {
        let v = match k {
            "bar_pad_l" => self.bar_pad_l,
            "bar_pad_r" => self.bar_pad_r,
            "bar_gap" => self.bar_gap,
            "bar_sep_w" => self.bar_sep_w,
            "bar_mid" => self.bar_mid,
            "bar_task_gap" => self.bar_task_gap,
            "task_width" => self.task_width,
            "night_temp" => self.night_temp,
            "night_on_h" => self.night_on_h,
            "night_off_h" => self.night_off_h,
            "bar_width_pc" => self.bar_width_pc,
            "bar_margin" => self.bar_margin,
            "bar_radius" => self.bar_radius,
            "bar_h" => self.bar_h,
            "cursor_size" => self.cursor_size,
            "notif_offset" => self.notif_offset,
            "notif_offset_x" => self.notif_offset_x,
            "osd_offset" => self.osd_offset,
            _ => 0,
        };
        NUMS.iter()
            .find(|n| n.0 == k)
            .map(|n| v.clamp(n.1, n.2))
            .unwrap_or(v)
    }

    /// шаг числа стрелкой или колесом: d = ±1 шаг
    pub fn step_num(&mut self, k: &str, d: i32) {
        let Some(&(_, lo, hi, step)) = NUMS.iter().find(|n| n.0 == k) else {
            return;
        };
        let v = (self.num(k) + d * step).clamp(lo, hi);
        match k {
            "bar_pad_l" => self.bar_pad_l = v,
            "bar_pad_r" => self.bar_pad_r = v,
            "bar_gap" => self.bar_gap = v,
            "bar_sep_w" => self.bar_sep_w = v,
            "bar_mid" => self.bar_mid = v,
            "bar_task_gap" => self.bar_task_gap = v,
            "task_width" => self.task_width = v,
            "night_temp" => self.night_temp = v,
            "night_on_h" => self.night_on_h = v,
            "night_off_h" => self.night_off_h = v,
            "bar_width_pc" => self.bar_width_pc = v,
            "bar_margin" => self.bar_margin = v,
            "bar_radius" => self.bar_radius = v,
            "bar_h" => self.bar_h = v,
            "cursor_size" => self.cursor_size = v,
            "notif_offset" => self.notif_offset = v,
            "notif_offset_x" => self.notif_offset_x = v,
            "osd_offset" => self.osd_offset = v,
            _ => {}
        }
    }

    /// модуль m есть в баре (с любой стороны)
    pub fn on_bar(&self, m: &str) -> bool {
        self.bar_left
            .iter()
            .chain(&self.bar_center)
            .chain(&self.bar_right)
            .any(|x| x == m)
    }

    /// есть ли хотя бы один показатель в модуле GPU (иначе модуль не занимает места)
    pub fn gpu_metrics_enabled(&self) -> bool {
        self.gpu_show_load || self.gpu_show_temp || self.gpu_vram != "off"
    }

    pub fn gpu_bar_style(&self) -> &str {
        if !self.gpu_show_load {
            "number"
        } else if self.gpu_style == "inherit" {
            &self.cpu_style
        } else {
            &self.gpu_style
        }
    }

    /// на столе есть визуализатор: он слушает любой звук, а не только плеер
    pub fn viz_widget(&self) -> bool {
        self.widgets_shown && self.widgets.iter().any(|w| w.on && w.kind == crate::widget_viz::KIND)
    }

    /// звук нужен вне всплывашек: визуализатору или эквалайзеру в модуле `media` (если не выключен)
    pub fn viz_placed(&self) -> bool {
        self.viz_widget() || (self.on_bar("media") && self.media_viz != "off")
    }

    pub(crate) fn bar_module_hidden(&self, id: &str) -> bool {
        id == BAR_HIDDEN_SEPARATOR || self.bar_hidden.iter().any(|m| m == id)
    }

    pub(crate) fn migrate_hidden_separators(&mut self) {
        if !self.bar_hidden.iter().any(|m| m == "sep") {
            return;
        }
        self.bar_hidden.retain(|m| m != "sep");
        for side in [&mut self.bar_left, &mut self.bar_center, &mut self.bar_right] {
            for id in side.iter_mut().filter(|id| id.as_str() == "sep") {
                *id = BAR_HIDDEN_SEPARATOR.into();
            }
        }
    }

    pub(crate) fn toggle_bar_separator(&mut self, side: usize, slot: usize) -> bool {
        if side > 2 {
            return false;
        }
        self.migrate_hidden_separators();
        let Some(id) = self.side_mut(side).get_mut(slot) else { return false };
        match id.as_str() {
            "sep" => *id = BAR_HIDDEN_SEPARATOR.into(),
            BAR_HIDDEN_SEPARATOR => *id = "sep".into(),
            _ => return false,
        }
        true
    }

    pub(crate) fn reset_bar_side(&mut self, side: usize) {
        if side <= 2 {
            self.migrate_hidden_separators();
            let mut defaults = Self::default();
            *self.side_mut(side) = std::mem::take(defaults.side_mut(side));
        }
    }

    pub(crate) fn place_bar_module(
        &mut self,
        from: Option<(usize, usize)>,
        name: String,
        to: (usize, usize),
        open: usize,
    ) -> bool {
        if to.0 > 2 {
            return false;
        }
        // Индекс назначения посчитан редактором без перетаскиваемой строки.
        let moved = if let Some((side, slot)) = from {
            if side > 2 { return false; }
            let source = self.side_mut(side);
            if source.get(slot) != Some(&name) {
                return false; // раскладка успела смениться; не удаляем чужой модуль
            }
            source.remove(slot)
        } else {
            // Новый элемент из каталога, не из сохранённой строки со скрытостью.
            bar_module_kind(&name).to_owned()
        };
        let target = self.side_mut(to.0);
        let at = if to.0 == open { to.1.min(target.len()) } else { target.len() };
        target.insert(at, moved);
        true
    }

    /// модули стороны бара: 0 — слева, 1 — по центру, 2 — справа
    pub fn side_mut(&mut self, i: usize) -> &mut Vec<String> {
        match i {
            0 => &mut self.bar_left,
            1 => &mut self.bar_center,
            _ => &mut self.bar_right,
        }
    }

    /// шторку открывает только кнопка в баре: у прежних настроек её нет — поставить, один раз
    fn migrate_shade(&mut self, raw: &str) {
        let has = [&self.bar_left, &self.bar_center, &self.bar_right].iter().any(|l| l.iter().any(|m| m == crate::status::ID));
        if !has && !raw.contains("\"shadeShow\"") {
            self.bar_right.push(crate::status::ID.into());
        }
    }

    /// раньше бар сам ставил разделитель между группами модулей; теперь это модуль "sep"
    fn migrate_seps(&mut self) {
        if self.bar_v >= 1 {
            return;
        }
        self.bar_v = 1;
        if self
            .bar_left
            .iter()
            .chain(&self.bar_center)
            .chain(&self.bar_right)
            .any(|m| bar_module_kind(m) == "sep")
        {
            return;
        }
        for l in [&mut self.bar_left, &mut self.bar_right] {
            let mut out: Vec<String> = vec![];
            for m in l.drain(..) {
                if out.last().map(|p| group(p) != group(&m)).unwrap_or(false) {
                    out.push("sep".into());
                }
                out.push(m);
            }
            *l = out;
        }
    }

    fn migrate(&mut self, raw: &str) {
        const MODS: &[(&str, &str)] = &[
            ("tray", "barTray"),
            ("net", "barNet"),
            ("kb", "barKb"),
            ("cpu", "barCpu"),
            ("ram", "barRam"),
            ("vol", "barVol"),
            ("clock", "barClock"),
        ];
        let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) else {
            return;
        };
        let old = ["clockOn", "clockX", "clockY", "barTasks"]
            .iter()
            .chain(MODS.iter().map(|(_, k)| k))
            .any(|k| v.get(*k).is_some());
        if v.get("widgets").is_some() || !old {
            return;
        }
        let num = |k: &str| v.get(k).and_then(|x| x.as_f64()).map(|x| x as i32);
        let flag = |k: &str| v.get(k).and_then(|x| x.as_bool());
        let mut ws = vec![];
        let mut c = Widget::new(1, "clock");
        c.on = flag("clockOn").unwrap_or(true);
        c.x = num("clockX").unwrap_or(48);
        c.y = num("clockY").unwrap_or(72);
        ws.push(c);
        self.widgets = ws;
        let mut right = vec![];
        for &(m, k) in MODS {
            if flag(k).unwrap_or(true) {
                right.push(m.to_string());
            }
        }
        right.push("settings".into());
        right.push("power".into());
        self.bar_right = right;
        if flag("barTasks") == Some(false) {
            self.bar_center.clear();
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default() + "\n"
    }

    /// второй акцент из обоев; None — напротив основного (Theme)
    pub fn accent2_rgb(&self) -> Option<u32> {
        crate::theme::parse_hex(&self.accent2)
    }

    pub fn accent_rgb(&self) -> u32 {
        if let Some(h) = crate::theme::parse_hex(&self.accent) {
            return h;
        }
        crate::theme::PRESETS
            .iter()
            .find(|p| p.id == self.palette)
            .unwrap_or(&crate::theme::PRESETS[0])
            .accent
    }

    pub fn next_widget_id(&self) -> u32 {
        // Даже после удаления и до синхронизации старый placement или архив
        // не должен привязаться к новому виджету; не вторгаемся в ID таймеров CLI.
        let used: std::collections::BTreeSet<_> = self.widgets.iter().map(|w| w.id)
            .chain(self.widget_grid.iter().flat_map(|l| l.entries.keys().chain(l.legacy.keys()).copied()))
            .collect();
        let cap = crate::timer::LAUNCH;
        let highest = used.range(..cap).next_back().copied().unwrap_or(0);
        if highest + 1 < cap { highest + 1 } else {
            (1..cap).find(|id| !used.contains(id)).unwrap_or(0)
        }
    }

    pub fn widget_mut(&mut self, id: u32) -> Option<&mut Widget> {
        self.widgets.iter_mut().find(|w| w.id == id)
    }

    pub fn anim(&self) -> bool {
        self.animations
    }
    /// размытие под панелями: регион отдаётся niri (ext-background-effect), размывает он сам
    pub fn blur_on(&self) -> bool {
        self.blur_shell
    }
}

#[cfg(test)]
mod tests {
    use super::Settings;

    /// бар, объявленный на чистой системе, остаётся как объявлен
    #[test]
    fn declared_bar_is_not_taken_for_an_old_one() {
        let mut file = serde_json::Map::new();
        let top = serde_json::json!({"barLeft":["launcher"],"barCenter":[],"barRight":["tray","cpu","ram","net"],"widgets":[{"id":1,"kind":"clock","y":40}]});
        super::lay_declared(&mut file, top.as_object().unwrap().clone());
        let s = Settings::parse_disk(file);
        assert_eq!((s.bar_left.join(" "), s.bar_center.len(), s.bar_right.join(" ")), ("launcher".into(), 0, "tray cpu ram net".into()));
        assert_eq!((s.widgets.len(), s.widgets[0].y, s.widgets_v), (1, 40, Settings::default().widgets_v));
    }

    /// объявленное снаружи главнее файла, а соседние ключи целы
    #[test]
    fn declared_settings_win_and_leave_the_rest() {
        let map = |s: &str| serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(s).unwrap();
        let mut file = map(r#"{"glass":0.9,"lang":"ru","wallOutputs":{"DP-1":"/a","DP-2":"/b"},"barLeft":["clock","net"]}"#);
        super::overlay(&mut file, map(r#"{"glass":0.35,"wallOutputs":{"DP-1":"/c"},"barLeft":["bat"]}"#));
        assert_eq!(serde_json::Value::Object(file.clone()),
            serde_json::json!({"glass":0.35,"lang":"ru","wallOutputs":{"DP-1":"/c","DP-2":"/b"},"barLeft":["bat"]}));
        let s = Settings::parse_disk(file);
        // то же значение уже стоит: чинить нечего, хоть f32 и записан длиннее
        assert!(s.with_overlay(map(r#"{"glass":0.35}"#)).is_none());
        assert!(s.with_overlay(Default::default()).is_none());
        let fixed = s.with_overlay(map(r#"{"glass":0.6}"#)).unwrap();
        assert_eq!((fixed.glass, fixed.lang.as_str(), fixed.bar_left.clone()), (0.6, "ru", vec!["bat".to_string()]));
    }

    #[test]
    fn legacy_phone_module_no_longer_occupies_any_bar_or_island_slot() {
        let v = serde_json::json!({
            "barV": 1,
            "barLeft": ["phone", "workspaces"],
            "barCenter": ["flow", "phone", "clock"],
            "barRight": ["phone", "bt"],
            "shadeShow": [],
            "loadShow": [],
            "barHidden": ["phone", "cpu"],
            "islandMods": ["phone", "bt", "clock"],
            "islandLeft": ["phone", "walls"],
            "islandRight": ["kb", "phone"]
        });
        let s = Settings::parse_disk(v.as_object().unwrap().clone());
        assert_eq!(s.bar_left, ["workspaces"]);
        assert_eq!(s.bar_center, ["flow", "clock"]);
        assert_eq!(s.bar_right, ["bt"]);
        assert_eq!(s.bar_hidden, ["cpu"]);
        assert_eq!(s.island_mods, ["bt", "clock"]);
        assert_eq!(s.island_left, ["walls"]);
        assert_eq!(s.island_right, ["kb"]);
        assert!(!crate::setnew::has("phone"));
        assert!(crate::setnew::has("flow"));
    }

    #[test]
    fn deleted_widget_cannot_reclaim_an_archived_or_still_mapped_id() {
        use crate::widget_layout::{Layout, Legacy, Position, Span};
        let mut s = Settings::default();
        let mut grid = Layout::default();
        grid.apply(24, "eDP-1", Span::new(2,1), Position::AutoObject);
        grid.legacy.insert(25, Legacy{x:10,y:15,w:0,h:0,size:"m".into(),auto:false});
        s.widget_grid = Some(grid);
        assert_eq!(s.next_widget_id(),26);
        s.sanitize();
        assert!(s.widget_grid.as_ref().unwrap().entries.is_empty());
        assert_eq!(s.next_widget_id(),26);
    }

    fn load(raw: &str) -> Settings {
        let mut s = Settings::lenient(raw);
        s.migrate(raw);
        s.migrate_seps();
        s
    }

    #[test]
    fn strict_object_reader() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("settings.json");
        for text in ["{", "", "[]", "null"] {
            std::fs::write(&p, text).unwrap();
            assert!(super::read_object(&p).is_err());
        }
        std::fs::write(&p, "{}").unwrap();
        assert!(super::read_object(&p).unwrap().is_empty());
    }

    #[test]
    fn separator_legacy_visibility_migrates_all_instances_once() {
        let v = serde_json::json!({
            "barV": 1,
            "loadShow": [],
            "barLeft": ["cpu", "sep", "clock"],
            "barCenter": ["sep", "ram", "sep:hidden"],
            "barRight": ["temp", "sep", "settings"],
            "shadeShow": [],
            "barHidden": ["sep", "cpu", "sep"]
        });
        let mut s = Settings::parse_disk(v.as_object().unwrap().clone());
        assert_eq!(s.bar_hidden, ["cpu"]);
        assert_eq!(s.bar_left, ["cpu", "sep:hidden", "clock"]);
        assert_eq!(s.bar_center, ["sep:hidden", "ram", "sep:hidden"]);
        assert_eq!(s.bar_right, ["temp", "sep:hidden", "settings"]);
        assert!(s.toggle_bar_separator(1, 0));
        assert_eq!(s.bar_center, ["sep", "ram", "sep:hidden"]);
        let restored = Settings::parse_disk(serde_json::from_str(&s.to_json()).unwrap());
        assert_eq!(restored.bar_hidden, ["cpu"]);
        assert_eq!(restored.bar_center, s.bar_center);
        assert!(restored.bar_module_hidden("cpu"));
        assert!(!restored.bar_module_hidden("sep"));
    }

    #[test]
    fn separator_order_survives_drag_add_delete_and_zone_reset() {
        let mut s = Settings::parse_disk(serde_json::from_value(serde_json::json!({
            "barV": 1,
            "barLeft": ["cpu", "sep:hidden", "ram", "sep", "settings"],
            "barCenter": ["clock", "sep:hidden", "vol"],
            "barRight": ["temp", "sep:hidden", "power"],
            "shadeShow": [],
            "loadShow": [],
            "barHidden": ["vol"]
        })).unwrap());
        // Drag moves the raw element, not all other values with the same spelling.
        assert!(s.place_bar_module(Some((0, 1)), super::BAR_HIDDEN_SEPARATOR.into(), (0, 2), 0));
        assert_eq!(s.bar_left, ["cpu", "ram", "sep:hidden", "sep", "settings"]);
        assert!(s.place_bar_module(Some((0, 2)), super::BAR_HIDDEN_SEPARATOR.into(), (1, 0), 0));
        assert_eq!(s.bar_left, ["cpu", "ram", "sep", "settings"]);
        assert_eq!(s.bar_center, ["clock", "sep:hidden", "vol", "sep:hidden"]);
        // Add is visible even before another visible separator. Delete preserves both neighbors.
        assert!(s.place_bar_module(None, "sep".into(), (1, 2), 1));
        assert_eq!(s.bar_center, ["clock", "sep:hidden", "sep", "vol", "sep:hidden"]);
        s.side_mut(1).remove(2);
        assert_eq!(s.bar_center, ["clock", "sep:hidden", "vol", "sep:hidden"]);
        assert!(!s.place_bar_module(Some((1, 2)), super::BAR_HIDDEN_SEPARATOR.into(), (0, 0), 0));
        assert_eq!(s.bar_center, ["clock", "sep:hidden", "vol", "sep:hidden"]);
        s.reset_bar_side(0);
        assert_eq!(s.bar_left, Settings::default().bar_left);
        assert_eq!(s.bar_center, ["clock", "sep:hidden", "vol", "sep:hidden"]);
        assert_eq!(s.bar_right, ["temp", "sep:hidden", "power"]);
        assert!(s.bar_module_hidden("vol"));
    }

    #[test]
    fn font_size_roundtrip_and_limits() {
        assert_eq!(load("{}").font_size, 16);
        for (input, expected) in [(0, 12), (12, 12), (18, 18), (20, 20), (99, 20)] {
            let mut s = load(&format!(r#"{{"fontSize":{input}}}"#));
            s.sanitize();
            assert_eq!(s.font_size, expected);
            assert_eq!(load(&s.to_json()).font_size, expected);
        }
    }

    #[test]
    fn migrate_only_old_files() {
        // файл установщика: бар по умолчанию, со всеми модулями и разделителями
        let s = load(r#"{"palette": "ash", "lang": "en", "fontUi": ""}"#);
        assert_eq!(s.bar_right, Settings::default().bar_right);
        // свой barRight без widgets — как написан
        assert_eq!(
            load(r#"{"barRight": ["vol", "settings"]}"#).bar_right,
            ["vol", "settings"]
        );
        // настоящий старый формат: флаги модулей и часы → список
        let s = load(r#"{"barKb": false, "barCpu": false, "clockX": 10}"#);
        assert_eq!(s.widgets.len(), 1);
        assert_eq!(s.widgets[0].x, 10);
        assert!(!s.bar_right.iter().any(|m| m == "kb" || m == "cpu"));
    }
}

impl Settings {
    /// плотность панелей с учётом «без прозрачности»
    pub fn glass_v(&self) -> f32 {
        if self.opaque {
            1.0
        } else {
            self.glass
        }
    }
}

#[cfg(test)]
mod base_tests {
    /// Первый запуск (файла настроек ещё нет) — то, что задумано, и переходы старых версий его не
    /// меняют
    #[test]
    fn first_run_is_the_designed_one() {
        let s = super::Settings::parse_disk(Default::default());
        assert_eq!(s.bar_left, ["launcher", "sep", "workspaces"]);
        assert_eq!(s.bar_center, ["privacy_cam", "clock", "privacy_mic", "privacy_screen"]);
        assert_eq!(s.bar_right, ["tray", "kb", "shade", "settings"]);
        assert_eq!((s.dock_hide.as_str(), s.dock_size, s.dock_radius), ("never", 36, 24));
        assert_eq!(s.ctl_tiles, crate::ctlpanel::default_tiles());
        let w: Vec<_> = s.widgets.iter().map(|w| (w.kind.as_str(), w.style.as_str(), w.clock_date())).collect();
        assert_eq!(w, [("clock", "serif", true)]);
        // и повторное чтение своего же файла ничего не сдвигает
        let again = super::Settings::parse_disk(serde_json::from_str(&s.to_json()).unwrap());
        assert_eq!(again.to_json(), s.to_json());
    }
}
