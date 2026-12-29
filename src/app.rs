// Ядро: Wayland (layer-shell, ввод, кадры), поверхности шелла, цикл событий, маршрутизация
// кликов в действия. Состояние, которое рисуется, — в State; ресурсы (шрифты, иконки) — в Res.

use crate::config::{self, Settings};
use crate::gfx::R;
use crate::icons::{self, Icons};
use crate::sys::Sys;
use crate::theme::Theme;
use crate::ui::{Act, Field, Zone};
use crate::wm::{self, Wm};
use crate::{audio, dbus, font::Fonts, media, menu, net, notif};

use calloop::{
    channel::{self, Sender},
    timer::{TimeoutAction, Timer},
    EventLoop, LoopHandle,
};
use calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::{
    compositor::CompositorState,
    output::OutputState,
    registry::RegistryState,
    seat::{keyboard::Modifiers, pointer::cursor_shape::CursorShapeManager, SeatState},
    session_lock::{SessionLock, SessionLockState, SessionLockSurface},
    shell::{
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell},
        WaylandSurface,
    },
    shm::{slot::SlotPool, Shm},
};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use wayland_client::{
    globals::registry_queue_init,
    protocol::{wl_keyboard, wl_output, wl_pointer},
    Connection, QueueHandle,
};
use wayland_protocols::ext::background_effect::v1::client::{
    ext_background_effect_manager_v1, ext_background_effect_surface_v1,
};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1, ext_idle_notifier_v1,
};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{
    Shape, WpCursorShapeDeviceV1,
};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1 as frac_mgr, wp_fractional_scale_v1 as frac,
};
use wayland_protocols::wp::viewporter::client::{wp_viewport, wp_viewporter};

pub const BAR_H: i32 = 32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Modal {
    Power,
    /// ответ из уведомления (reply.rs)
    Reply,
    /// выбор обоев (walls.rs)
    Walls,
    /// лаунчер (launcher.rs)
    Launcher,
    /// буфер обмена (clipboard.rs)
    Clipboard,
    /// эмодзи-пикер под курсором (emoji.rs)
    Emoji,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SKind {
    ConfigTest,
    Wall,
    Bar,
    Dim,
    Catcher,
    Modal,
    Popup,
    Menu,
    Notifs(u32),
    /// Автоматическая пробная карточка: отдельный слой ниже реальных уведомлений.
    NotifSample,
    Osd,
    Widget(u32),
    /// окно настроек (xdg-shell, не слой)
    Settings,
    /// большие часы на обоях за объектом (wallclock.rs)
    WallClock,
    /// туман и свет над обоями (atmo.rs)
    Atmo,
    /// объект с обоев своим слоем над часами (wallobj.rs)
    WallObj,
    /// редактор виджетов во весь экран (widget_editor/scene.rs)
    EditStage,
    /// прозрачный слой под окнами: ловит зажатие пустого стола, когда значков файлов нет
    DeskPad,
    /// раскрытая папка приложений: на слое виджетов, под окнами (widget_folder.rs)
    Folder,
    /// подсказка у индикатора приватности (privacy.rs)
    Tip,
    /// рабочий стол: значки файлов на слое обоев (desk.rs)
    Desk,
    /// окно «свойства» файла со стола (xdg-shell, как настройки)
    Info,
    Dock,
    DockEdge,
    /// значок дока, который тащат курсором: во весь экран, без ввода (dock.rs)
    DockDrag,
    /// полоса у верхнего края над полноэкранным окном: подержать курсор — бар поверх (peek.rs)
    PeekEdge,
    /// полоска между краем экрана и плавающим баром: задержать курсор — откроется полка (shelf_call.rs)
    ShelfEdge,
    /// плашка плеера над баром, пока открыт обзор niri (ovmedia.rs)
    OvMedia,
    /// снегопад на столе: одна поверхность на монитор (snow.rs)
    Snow,
    /// оверлей скриншота: замороженный экран, одна поверхность на монитор (snap.rs)
    Snap,
    /// Прозрачный слой живых пометок только на выбранном мониторе.
    Annotate,
    /// Одноцветные полосы строго снаружи записываемой области, без ввода.
    RecordFrame(crate::record_frame::Paint),
}

pub struct Surf {
    pub kind: SKind,
    pub layer: crate::shellsurf::Shell,
    pub output: String,
    pub w: i32,
    pub h: i32,
    pub configured: bool,
    pub pool: Option<SlotPool>,
    /// У рабочего стола и обоев последний показанный кадр живёт в отдельном пуле.
    pub presented_pool: Option<SlotPool>,
    pub dirty: bool,
    pub frame_pending: bool,
    pub anim: bool,
    /// на поверхности живой эквалайзер: кадры в частоту монитора, одинаковые не отдаются
    pub live: bool,
    /// монитор готов к кадру живого эквалайзера; рисовать ли — решит viz_due (render.rs)
    pub live_due: bool,
    /// высоты столбиков бара в последнем кадре: те же — рисовать нечего
    pub live_key: Vec<u8>,
    pub zones: Vec<Zone>,
    pub(crate) clock_ink: crate::widget_clock_contrast::Cache,
    pub closing: bool,
    pub born: Instant,
    /// вход и выход редактора виджетов: слои, которые двигает композитор
    pub layers: Option<crate::widget_editor::layers::Layers>,
    /// папка: закрытая под этой карточкой сейчас спрятана
    pub folder_over: bool,
    pub viewport: Option<wp_viewport::WpViewport>,
    pub margin: (i32, i32),
    /// отложенный сдвиг при ресайзе `(x, y, w, h, к_правому, к_нижнему)`: применяется
    /// в одном commit с новым буфером после configure, чтобы противоположный край не прыгал
    pub pending_margin: Option<(i32, i32, i32, i32, bool, bool)>,
    /// где поверхность сейчас у композитора (подтверждено wl_display.sync): события
    /// курсора приходят относительно именно этого места, а не только что запрошенного
    pub applied: (i32, i32),
    pub input: Option<Vec<R>>,
    pub input_set: Option<Vec<R>>,
    /// обои: буфер отдан и больше не нужен
    pub release_pool: bool,
    /// Одноразовое проявление обоев в начале этого сеанса шелла (своё на каждом выходе).
    pub wall_startup: crate::wall::StartupReveal,
    /// ещё ни разу не рисовалась: анимация появления считается от первого кадра
    pub fresh: bool,
    /// размытие фона через ext-background-effect: объект и отданный композитору регион
    pub fx: Option<ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1>,
    pub blur_set: Vec<R>,
    pub(crate) inhibitor: Option<crate::caffeine::Inhibitor>,
    /// док: у какого края стоит
    pub anchor_side: String,
    /// шторка: верх и высота видимого (ctl_shade своего последнего кадра)
    pub shade: (i32, i32),
    /// физических пикселей на логический (wp_fractional_scale): буфер рисуется в нём,
    /// логический холст увеличивается ближайшим соседом — на HiDPI пиксели чёткие
    pub scale: f64,
    pub frac: Option<frac::WpFractionalScaleV1>,
    /// отпечаток последнего отданного кадра (0 — не было): тот же кадр второй раз не отдаётся —
    /// бар перерисовывается раз в секунду, а меняется обычно раз в минуту
    pub drawn: u64,
    /// последний кадр панели: закрытие проигрывает появление назад на нём — к закрытию
    /// состояние, из которого она рисовалась, уже очищено
    pub last: Option<crate::gfx::Img>,
    /// когда отложили сдвиг pending_margin: ждём configure нового размера не дольше PENDING_MAX
    pub pending_at: Option<Instant>,
    /// клавиатура «по требованию» — отдельным commit после первого кадра (mk)
    pub kb_later: bool,
}

/// сколько держать отложенный сдвиг без configure нужного размера: композитор мог дать другой —
/// тогда сдвиг больше не ждём, иначе sync_widgets так и не сдвинет виджет
pub const PENDING_MAX: std::time::Duration = std::time::Duration::from_millis(300);

/// поверхность держит последний кадр, пока её замена (wait) не нарисует свой: без пустого кадра
/// между старой и новой. destroy — потом убрать, иначе — усыпить (часы и объект за обоями)
pub struct Hold {
    pub sid: u32,
    pub wait: SKind,
    pub destroy: bool,
    pub since: Instant,
}

/// дольше не держим: замена так и не нарисовалась (её убрали, переключили обратно)
pub const HOLD_MAX: std::time::Duration = std::time::Duration::from_millis(1000);

pub struct LockSurf {
    pub s: SessionLockSurface,
    /// монитор: по нему видно, у какого вывода экрана блокировки ещё нет
    pub wl: wl_output::WlOutput,
    pub output: String,
    pub w: i32,
    pub h: i32,
    pub pool: Option<SlotPool>,
    pub zones: Vec<Zone>,
    pub dirty: bool,
    pub scale: f64,
    pub frac: Option<frac::WpFractionalScaleV1>,
    pub vp: Option<wp_viewport::WpViewport>,
}

pub enum Msg {
    /// сочетания программ из хранилища
    Hotkeys(Vec<crate::hotkeys::Program>),
    ConfigPicked {
        save: bool,
        path: Result<Option<std::path::PathBuf>, String>,
    },
    Backups(Vec<crate::backups::Entry>, Result<String, String>, bool),
    Wm(wm::Raw),
    Ipc(String),
    Audio(audio::AudioState),
    Viz(Vec<f32>),
    /// на папку бросили ярлыки
    FolderDrop(u32, Vec<std::path::PathBuf>),
    /// обработка звука (soundfx.rs): что не запустилось; уровень микрофона, клеток
    SoundFail(Option<&'static str>),
    MicLevel(i32),
    /// службы перезапущены: bluetooth или звук; вышло ли (None — отменили)
    SoundRestart(bool, Option<bool>),
    Media(media::MediaState),
    MediaWidgetControls(String, media::WidgetControls),
    /// живые плееры MPRIS (имена без «org.mpris.MediaPlayer2.»)
    Players(Vec<String>),
    /// умная пауза (smartpause.rs): работает, занята другим, нет шины
    SmartPause(crate::smartpause::Run),
    Notif(notif::Incoming),
    NotifClose(u32),
    Tray(dbus::TrayEv),
    TrayMenu(String, Vec<menu::MItem>),
    Net(net::NetState),
    WifiQr(std::sync::Weak<()>, crate::wifiqr::Update),
    Record(std::sync::Weak<std::sync::atomic::AtomicU8>, crate::record::Update),
    RecordDirectory(Result<Option<String>, crate::record_opts::PickError>),
    RecordDrafts(Vec<crate::record_draft::Notice>),
    RecordDraftDone(u32, String, crate::record_draft::Action),
    Bt(net::BtState),
    Pam(bool),
    /// яркость и лампочки клавиатуры (leds.rs)
    Leds(crate::leds::Leds, crate::leds::Changes),
    Lights(Vec<crate::leds::Light>),
    ProfilesRefresh,
    Profiles(Option<crate::profiles::Profiles>, bool, bool),
    BatteryHistory(u64, crate::battery_history::View),
    /// предел заряда записан: что теперь в файле, не вышло ли
    BatLimit(Option<u8>, bool),
    /// кто держит камеру (camera.rs)
    Camera(Vec<String>),
    /// Wallhaven: страница найденного (номер запроса), миниатюра, скачанная и поставленная картинка
    WhResults(u64, Result<(Vec<crate::wallhaven::Item>, u32), String>),
    WhThumb(u64, String, Option<crate::gfx::Img>),
    WhApplied(Result<std::path::PathBuf, String>),
    /// обложка: пикселизованная и гладкая (для плашки в обзоре)
    /// обложка: пиксельная, гладкая маленькая (обзор), гладкая крупная (виджет)
    Art(String, Option<(crate::gfx::Img, crate::gfx::Img, crate::gfx::Img)>),
    /// свои шаблоны программ (tmpltab.rs): заметка (Ok("") — ничего не выбрали) и нужна ли
    /// перекраска — после включения или удаления, но не после добавления
    Templates(Result<String, String>, bool),
    /// железо для страницы «о шелле» прочитано
    About(Vec<crate::aboutnew::Spec>, String),
    /// обои готовы: номер задания, картинка, цвета и канонический путь
    Wall(u64, Option<crate::gfx::Img>, Vec<u32>, Option<String>),
    /// Обои отдельного выхода: имя, номер задания, картинка.
    WallExtra(String, u64, Option<crate::gfx::Img>),
    /// вырезка объектов (cutout.rs): номер задания, маска и глубина с устройством; ход скачивания моделей
    Cut(
        u64,
        Result<(crate::cutout::Cut, String), String>,
    ),
    CutDl(Option<u64>, Result<(), String>),
    /// папка выбора обоев прочитана (walls.rs): номер открытия, папка, картинки, сколько сверх MAX
    WallsListed(
        u64,
        std::path::PathBuf,
        Vec<std::path::PathBuf>,
        Vec<std::path::PathBuf>,
        usize,
    ),
    /// миниатюра для выбора обоев (walls.rs): номер открытия, клетка, картинка
    WallThumb(u64, usize, Option<crate::gfx::Img>),
    /// ответ Open-Meteo (weather.rs)
    Weather(crate::weather::Weather),
    /// провайдер лаунчера получил данные из сети (курсы, перевод): спросить заново
    LaunchWake,
    TextCopied(crate::launcher::CopyDone, bool),
    /// строка от плагина: папка, поколение процесса, строка (None — вышел)
    Plug(String, u64, Option<String>),
    /// курсы по кнопке «обновить сейчас»: время загрузки или ошибка
    LaunchRates(Result<u64, String>),
    /// рабочий стол (desk.rs): список папки, миниатюра картинки, итог действия с файлами
    Desk(std::path::PathBuf, Vec<crate::desk::Item>),
    DeskThumb(String, Option<crate::gfx::Img>),
    DeskDone(String),
    PhotoImported(u32, u64, Vec<String>, usize),
    PhotoPreview(u32, crate::widget_photo::PreviewKey, Option<crate::gfx::Img>),
    /// на стол бросили файлы из другого окна: пути, куда, перенос ли (dnd.rs)
    Shelf(crate::shelf::ShelfMsg),
    DeskDropped(Vec<std::path::PathBuf>, crate::dnd::DropAt, bool),
    /// переименовали снаружи: пары (было, стало) — место за новым именем
    DeskRenamed(std::path::PathBuf, Vec<(String, String)>),
    /// файлы легли в папку: имена, клетка рядом с которой их поставить, ошибки
    DeskPlaced(Vec<String>, Option<(i32, i32)>, String),
    /// посчитан размер для «свойств»
    DeskInfo(String),
    /// прочитан чужой буфер: пути, куда вставить, вырезаны ли, клетка
    DeskPasted(
        Vec<std::path::PathBuf>,
        std::path::PathBuf,
        bool,
        Option<(i32, i32)>,
    ),
    /// система собирается спать: запереть экран (sleep.rs)
    PrepareSleep,
    ResumeSleep,
    Caffeine(u64, Option<zbus::zvariant::OwnedFd>),
    /// wtype не смог напечатать эмодзи — в буфер
    EmojiCopy(&'static str),
    /// значки папок перекрашены (recolor.rs): кеш значков — заново
    IconsRecolored,
    /// прицелом niri выбрали окно: app-id (hide.rs)
    HidePicked(String),
    /// прицелом выбрали окно PiP: app-id и заголовок (pip.rs)
    PipPicked(String, String),
    /// буфер обмена (clipwatch.rs): скопировали, опустел, нить умерла
    Clip(crate::clipwatch::Event),
    /// превью для карточек буфера: номер открытия, ключ, картинка; файл: путь, что о нём, миниатюра
    ClipThumb(u64, String, Option<crate::gfx::Img>),
    ClipFile(
        u64,
        String,
        crate::clipboard::FileInfo,
        Option<crate::gfx::Img>,
    ),
    /// скриншот (snapcap.rs): мониторы через grim, окна niri; готово (путь, в буфере, ошибка,
    /// миниатюра для уведомления); распознан текст или QR
    SnapGrabbed(HashMap<String, crate::gfx::Img>),
    SnapNiri(crate::snapniri::Info),
    SnapDone {
        path: Option<std::path::PathBuf>,
        copied: bool,
        err: Option<String>,
        thumb: Option<crate::gfx::Img>,
    },
    SnapText(bool, Option<String>),
    /// ответ плагина на метку скриншота: папка, номер вопроса
    SnapPlug(String, u32, Result<crate::snapplug::Reply, String>),
    SnapQr(crate::snapqr::Update),
    SnapTranslation(crate::snaptranslate::Update),
    SnapCopied(std::sync::Arc<()>, bool),
    /// задачи (jobs.rs): что сейчас идёт — процессы и загрузки
    Jobs(Vec<crate::jobs::Job>),
}

pub struct Res {
    pub fonts: Fonts,
    pub icons: Icons,
    /// семейство, из которого собраны fonts (fontShell)
    pub font: String,
    /// шрифты виджетов стола (fontWidgets; "" — как у шелла) и их семейство
    pub wfonts: Fonts,
    /// шрифт экрана блокировки; живёт, пока заперто
    pub lfonts: Option<Fonts>,
    pub wfont: String,
    pub widget_fonts: crate::widget_fonts::Cache,
    /// набор значков системы, из которого собраны icons
    pub iset: String,
}

pub struct Popup {
    pub kind: &'static str,
    /// монитор: вкладки панели переключаются на месте только на нём
    pub out: String,
}

pub struct State {
    /// сколько поверхностей открыто (вкладка «отладка»)
    pub dbg_surfaces: usize,
    /// новое окно настроек (setnew.rs); false — прежнее, со всеми вкладками
    pub set_new: bool,
    pub(crate) flow: crate::flow::Flow,
    #[cfg(all(feature = "connect-preview", target_os = "linux"))]
    pub(crate) connect_discovery: crate::connect_ui::Session,
    pub(crate) flow_when_facts: crate::flow_when_sources::Facts,
    pub(crate) flow_ui: crate::flow_ui::Editor,
    pub sound: crate::soundtab::Tab,
    pub config_plan: Option<Box<crate::config_plan::ConfigPlan>>,
    pub config_test: Option<Box<crate::config_test::TestSession>>,
    pub config_message: String,
    pub config_picker_busy: bool,
    pub config_path: Field,
    pub config_path_mode: Option<bool>,
    pub set: Settings,
    pub t: Theme,
    pub wm: Wm,
    pub(crate) screen_time: crate::screen_time::ScreenTime,
    pub sys: Sys,
    pub(crate) flow_platform: crate::flow_platform::Platform,
    pub(crate) flow_power: crate::flow_power::PowerHolds,
    pub(crate) flow_brightness: crate::flow_brightness::Brightness,
    pub(crate) flow_volume: crate::flow_volume::VolumeControl,
    pub apps: Vec<icons::App>,
    pub modal: Option<Modal>,
    pub popup: Option<Popup>,
    pub menu: Option<menu::MenuState>,
    pub bar_hidden: bool,
    pub power_cur: usize,
    pub stab: &'static str,
    /// прокрутка содержимого настроек: сдвиг и вкладка, к которой он относится
    pub sscroll: (i32, &'static str),
    pub about: crate::aboutnew::About,
    pub demo: crate::style::Demo,
    /// уровень на OSD, как он нарисован: догоняет настоящий
    pub osd_fill: std::cell::Cell<Option<(&'static str, f32, Instant)>>,
    /// высота содержимого открытой вкладки и списка вкладок с прошлого кадра
    pub sscroll_h: std::cell::Cell<i32>,
    pub stab_scroll: std::cell::Cell<i32>,
    /// для какой вкладки и высоты списка он уже прокручен к выбранной
    pub stab_seen: std::cell::Cell<(&'static str, i32)>,
    pub stab_h: std::cell::Cell<i32>,
    /// «новое» (news.rs): какой релиз открыт (номер в журнале), какой вид строк оставлен; вопрос
    /// «добавить модуль в бар?» (адрес ссылки)
    pub news_pick: usize,
    /// «ещё N»: показаны все версии
    pub news_all: bool,
    pub news_kind: Option<crate::news::Kind>,
    pub news_ask: Option<&'static str>,
    /// подсветка настройки после перехода по ссылке: ключ и когда началась
    pub flash: Option<(&'static str, std::time::Instant)>,
    /// найти подсвеченную строку и долистать до неё (следующий кадр); куда долистали
    pub flash_seek: std::cell::Cell<bool>,
    pub flash_off: std::cell::Cell<Option<i32>>,
    pub hex: Field,
    pub field_focus: Option<&'static str>,
    pub bar_ed: crate::settings::BarEd,
    /// редактор тулбара скриншотилки (snapbar.rs)
    pub snap_ed: crate::snapbar::Editor,
    pub ctl_ed: crate::ctltab::CtlEd,
    pub sel_widget: u32,
    pub editing: bool,
    /// картинки и прокрутка экрана редактора
    pub scene: crate::widget_editor::scene::Scene,
    /// раскрытая папка; папка под перетаскиваемым
    pub folder: Option<crate::widget_folder::Open>,
    pub folder_over: Option<u32>,
    /// пружины закрытых папок
    pub folder_motion: crate::motion::Motion,
    /// из лаунчера тянут приложение: он невидим, но жив — без него niri отменил бы бросок
    pub launch_ghost: bool,
    /// пустой стол держат нажатым с этого мгновения
    pub desk_hold: Option<Instant>,
    /// Рамки видимого содержимого в логических координатах именно своего выхода.
    pub widget_frames: HashMap<u32, (String, crate::gfx::R)>,
    pub widget_grids: HashMap<String, crate::widget_layout::Grid>,
    pub widget_edit_out: String,
    pub widget_editor: crate::widget_editor::Editor,
    /// вид, который добавит «+» в редакторе
    pub widget_dock_stamp: Option<(String, String, i32)>,
    /// выбранный в календаре день (days_from_civil); None — не выбран
    pub cal_pick: Option<i64>,
    /// расстановка закрыла окно настроек: вернуть его, когда закончат
    pub edit_reopen: bool,
    /// окно настроек открыто (бар подсвечивает шестерёнку)
    pub settings_shown: bool,
    /// выбор обоев открыт из модуля бара: под баром у курсора, без затемнения (закрывается ловцом)
    pub walls_anchored: bool,
    pub notifs: notif::Notifs,
    pub pending_leds: std::collections::VecDeque<&'static str>,
    pub osd: Option<(&'static str, Instant)>,
    pub leds: crate::leds::Leds,
    pub touchpad_on: bool,
    pub camera: Vec<String>,
    /// ползунок панели управления тянут: до этого времени на экране — его значение (ответ системы
    /// приходит позже и со старым), и OSD громкости и яркости молчит
    pub ctl_hold: Option<Instant>,
    /// панель управления: правка плиток и сколько пикселей по высоте ей доступно
    pub ctl_edit: Option<crate::ctlpanel::Edit>,
    pub ctl_room: i32,
    /// какой ползунок сейчас трогают и какую яркость вернёт повторное нажатие на солнце
    pub ctl_touch: Option<crate::ctlpanel::Touch>,
    pub ctl_dim: Option<f32>,
    /// волны динамика громкости: доля шага и когда нарисованы
    pub ctl_waves: std::cell::Cell<Option<(f32, std::time::Instant)>>,
    /// заливки ползунков на экране: громкость, яркость
    pub ctl_fill: std::cell::Cell<[Option<crate::ctlpanel::Fill>; 2]>,
    pub ctl_anim: crate::ctlpanel::Anim,
    /// список уведомлений панели и то, которое тянут вбок
    pub note_list: crate::notelist::List,
    pub note_pull: Option<crate::notelist::Pull>,
    /// плитка Bluetooth и её окошко
    pub ctl_bt: crate::btsheet::Bt,
    pub ctl_quick: crate::quick::Quick,
    /// окошки модулей бара
    pub pop: crate::barpop::Pop,
    /// «не беспокоить» в прошлом тике и его остаток в минутах
    pub dnd_seen: Option<(bool, Option<u64>)>,
    /// где в поверхности панели сама панель: верх и высота (для шторки)
    pub ctl_shade: std::cell::Cell<(i32, i32)>,
    pub glide: crate::glide::Glide,
    /// экраны и клавиатуры с подсветкой
    pub lights: Vec<crate::leds::Light>,
    /// открытый выпадающий список
    pub drop: Option<crate::dropdown::Drop>,
    pub wh: crate::wallhaven::Wh,
    pub fan: crate::fan::Fan,
    /// цвета текущих обоев по весу (wall::candidates): образцы во вкладке цвета
    pub wall_cands: Vec<u32>,
    pub(crate) wall_cands_job: u64,
    /// поля ключа Wallhaven и его папки во вкладке «обои»
    pub wh_key_field: Field,
    pub wh_dir_field: Field,
    /// папка для картинок полки
    pub shelf_dir_field: Field,
    /// шаблон пути скриншотов во вкладке «скриншоты»
    pub shot_path_field: Field,
    /// подсказка индикатора приватности: что и над какой зоной
    pub tip: Option<(&'static str, R)>,
    pub audio: audio::AudioState,
    /// показанный плеер (media_pick_sync), все живые и выбранный в шапке всплывашки (#24)
    pub media: media::MediaState,
    pub hotkeys: crate::hotkeys::Hotkeys,
    pub players: Vec<media::MediaState>,
    pub photo: crate::widget_photo::Runtime,
    pub widget_music_pages: crate::widget_music_pages::MusicPages,
    pub media_pick: String,
    /// умная пауза: что с ней сейчас (для настроек)
    pub spause: crate::smartpause::Run,
    pub art: HashMap<String, Option<std::rc::Rc<crate::gfx::Img>>>,
    /// те же обложки без пикселизации
    pub art_hd: HashMap<String, std::rc::Rc<crate::gfx::Img>>,
    /// гладкие крупные (ART_BIG) — для карточки музыки с выключенной пикселизацией
    pub art_big: HashMap<String, std::rc::Rc<crate::gfx::Img>>,
    /// раздел вкладки «цвет»: 0 — палитра, 1 — программы (#17)
    pub color_page: u8,
    /// свои шаблоны программ (tmpltab.rs): список, отпечаток папки, заметка, о каком спросили «в корзину?»
    pub templates: Vec<crate::appthemes::Tmpl>,
    pub tmpl_stamp: u64,
    pub tmpl_note: String,
    pub tmpl_ask: Option<String>,
    pub viz: Vec<f32>,
    /// когда эквалайзеры плеера перерисованы последний раз: спектр идёт 60 fps, им хватит 30
    pub viz_at: Instant,
    /// между замерами спектра столбики едут плавно: откуда, когда пришёл замер и сколько до следующего
    pub viz_from: Vec<f32>,
    pub viz_got: Instant,
    pub viz_gap: f32,
    /// в этом кадре нарисован живой эквалайзер: следующий кадр — по готовности монитора (render.rs)
    pub viz_live: std::cell::Cell<bool>,
    pub viz_held: crate::widget_viz::Held,
    /// куда тянут полосу позиции (доля трека); перемотка — когда отпустят
    pub seek: Option<f32>,
    pub net: net::NetState,
    pub wifi_qr: Option<crate::wifiqr::Share>,
    pub qr_frames: crate::wifiqr::Frames,
    pub window_capture: std::sync::Arc<()>,
    pub bt: net::BtState,
    /// итог последнего действия во вкладке «копии»
    pub bak_msg: String,
    pub bak_busy: bool,
    pub backups: Vec<crate::backups::Entry>,
    pub wifi_pass: Field,
    pub wifi_target: String,
    /// вкладка bluetooth: раскрытое устройство (путь BlueZ)
    pub bt_open: String,
    /// вкладка bluetooth: прокрутка колонок (мои, рядом) в строках и докуда можно (с прошлого кадра)
    pub bt_scroll: [i32; 2],
    /// уведомления в календаре: прокручено px, и сколько можно (из отрисовки)
    pub notif_settings_focus: u8,
    pub notif_scroll: i32,
    pub notif_scroll_max: std::cell::Cell<i32>,
    pub bt_scroll_max: std::cell::Cell<[i32; 2]>,
    /// сколько строк пропущено на деле: раскрытое у конца списка докручивается в кадре
    pub bt_shown: std::cell::Cell<[i32; 2]>,
    /// вкладка «система»: топ процессов (опрашивается, пока она открыта)
    pub procs: crate::sys::Procs,
    /// рабочий стол (desk.rs)
    pub desk: crate::desk::Desk,
    pub shelf: crate::shelf::Shelf,
    /// сценка «как пользоваться полкой» в настройках (shelf_demo.rs)
    pub shelf_demo: crate::shelf_demo::Demo,
    /// виджеты-таймеры (timer.rs): состояние по id и когда крутили колесо (разгон шага)
    pub timers: HashMap<u32, crate::timer::Timer>,
    /// вкладка калькулятора (calc.rs): выражение и история
    pub calc: crate::calc::Calc,
    /// вкладка «часы» (watch.rs): секундомер и ввод времени таймера
    pub watch: crate::watch::Watch,
    pub timer_wheel_at: HashMap<u32, Instant>,
    /// виджеты-заметки (notes.rs): текст файла, прокрутка, правка
    pub notes: HashMap<u32, crate::notes::Note>,
    /// о низком заряде уже сказали: 1 — на 10%, 2 — на 5%; сбрасывается на зарядке
    pub bat_warn: u8,
    pub profiles: Option<crate::profiles::Profiles>,
    pub profiles_busy: bool,
    pub profiles_refresh_pending: bool,
    pub battery_history: crate::battery_history::State,
    /// предел заряда батареи, % (batlimit.rs); None — ноутбук его не умеет. Пишется — busy
    pub bat_limit: Option<u8>,
    pub bat_limit_busy: bool,
    pub tray: Vec<dbus::TrayItem>,
    pub locked: bool,
    /// раскладка до блокировки: на экране пароля включается английская, после — эта
    pub lock_kb: Option<usize>,
    pub lock_field: Field,
    /// имя и картинка пользователя на экране блокировки
    pub lock_name: String,
    /// движение в поле пароля, сколько букв нарисовано и сколько точек высыпалось при ошибке
    pub lock_motion: crate::motion::Motion,
    /// готовый фон экрана блокировки по мониторам
    pub lock_base: std::cell::RefCell<HashMap<String, crate::lock::Base>>,
    pub lock_seen: std::cell::Cell<usize>,
    pub lock_lost: usize,
    pub lock_face: Option<std::rc::Rc<crate::gfx::Img>>,
    pub lock_status: String,
    pub lock_fails: u32,
    pub lock_shake: Option<Instant>,
    /// когда заперли: уведомления с тех пор — на экране блокировки (без текста)
    pub lock_at: Option<Instant>,
    /// спойлеры истории уведомлений: id → (открыт ли, с какой доли и когда сменилось)
    pub spoilers: std::cell::RefCell<HashMap<u32, (bool, f32, Instant)>>,
    pub cal_month: i32,
    pub blink: bool,
    pub wall: Option<std::rc::Rc<crate::gfx::Img>>,
    pub wall_main_out: String,
    /// Подключённые выходы и выбранный только для редактирования (не настройка).
    pub wall_output_names: Vec<String>,
    pub wall_edit_out: String,
    pub fx_edit_out: String,
    pub wall_preview_stamp: u64,
    pub wall_extra: HashMap<String, crate::wall::ExtraWall>,
    /// в wall лежит уменьшенная копия (wall_park): полная уже у niri
    pub wall_parked: bool,
    pub wall_stamp: u64,
    /// атмосфера обоев по мониторам (air.rs); пусто — выключена
    pub air: HashMap<String, crate::air::Air>,
    /// смена обоев: прошлая картинка, когда началась, и кадр смеси (шаг, картинка)
    pub wall_prev: Option<std::rc::Rc<crate::gfx::Img>>,
    pub wall_fade: Option<Instant>,
    pub wall_mix: std::cell::RefCell<Option<(i32, std::rc::Rc<crate::gfx::Img>)>>,
    /// последний показанный шаг смены: за кадр — не больше одного (иначе медленный кадр
    /// проглатывает шаги и смена «перескакивает»)
    pub wall_step: std::cell::Cell<i32>,
    pub started: Instant,
    pub rss: f32,
    pub wall_field: Field,
    pub game: crate::games::GameMode,
    pub night: crate::night::Night,
    pub caffeine: crate::caffeine::Caffeine,
    /// виджет без подложки стоит на светлых обоях (widgets.rs, widget_contrast)
    pub widget_bg: HashMap<u32, bool>,
    /// цвет обоев под виджетом (widgets.rs, режим «из обоев»)
    pub widget_tint: HashMap<u32, crate::gfx::C>,
    /// поле своего #hex цвета в окне настроек виджета
    pub w_hex: Field,
    /// окно ответа из уведомления
    pub reply: crate::reply::Reply,
    /// лаунчер: поиск, запрос, строки (launcher.rs)
    pub launch: crate::launcher::Launcher,
    /// буфер обмена: история и окно (clipboard.rs)
    pub clip: crate::clipboard::Clip,
    /// эмодзи-пикер (emoji.rs)
    pub emoji: crate::emoji::Picker,
    /// скриншот: открытый оверлей (snap.rs), ждём снимка, `snap screen` — без оверлея; файлы
    /// снимков по уведомлениям (кнопки «открыть», «в папке»)
    pub snap: Option<crate::snap::Snap>,
    pub annotate: Option<crate::annotate::Overlay>,
    pub record: Option<crate::record::Session>,
    pub record_dir_picking: bool,
    pub record_drafts: HashMap<u32, String>,
    pub record_draft_next: u32,
    pub record_draft_busy: std::collections::HashSet<String>,
    pub record_saved_on_restart: Option<std::path::PathBuf>,
    pub snap_wait: bool,
    pub snap_instant: bool,
    /// снимают ради записи: выделил зону — запись пошла
    pub snap_record: bool,
    pub shot_files: HashMap<u32, std::path::PathBuf>,
    /// вкладка настроек лаунчера (launchset.rs)
    pub lset: crate::launchset::SetState,
    /// координаты для ночного света
    pub geo_field: Field,
    /// погода (weather.rs): последний ответ, идёт ли запрос, когда спрашивали, поле города
    pub weather: crate::weather::Weather,
    pub weather_busy: bool,
    pub weather_try: Option<Instant>,
    pub weather_field: Field,
    /// своя команда лаунчера (настройки → бар)
    pub launcher_field: Field,
    /// плагины (plugins.rs) и поле их текстового параметра
    pub plug: crate::plugins::Hub,
    pub plug_field: Field,
    pub plug_edit: Option<(String, String)>,
    /// список шрифтов во вкладке «вид»: открыт ли, поиск, первая видимая строка
    /// какой список открыт: font_shell или font_widgets
    pub font_open: Option<&'static str>,
    pub font_search: Field,
    /// поиск по настройкам (сайдбар окна настроек)
    pub set_search: Field,
    pub search_pos: usize,
    pub search_focus: Option<crate::setsearch::Focus>,
    pub search_seek: std::cell::Cell<bool>,
    pub font_scroll: usize,
    pub game_field: Field,
    pub dock_hover: bool,
    pub dock_leave: Option<Instant>,
    /// прыжки при запуске: программа, начало, сколько у неё было окон (новое окно — стоп)
    /// прыжки запуска: программа, начало, окон было, конец (мс анимации) — когда окно
    /// появилось, прыжок доводится до приземления
    pub dock_bounce: Vec<(String, Instant, usize, Option<f32>)>,
    /// «чпок» значка при щелчке: программа и начало
    pub dock_pop: Option<(String, Instant)>,
    /// огоньки окон: фокус программы плавно (с какой силы, к чему, с какого момента)
    pub dock_focus: std::cell::RefCell<std::collections::HashMap<String, (f32, bool, Instant)>>,
    /// с какого момента программа просит внимания (мягкие прыжки идут от него)
    pub dock_urgent: std::cell::RefCell<std::collections::HashMap<String, Instant>>,
    /// последняя подпись дока (место, текст, когда курсор ушёл) — тает после ухода
    pub dock_tip: std::cell::RefCell<Option<(crate::gfx::R, String, Option<Instant>)>>,
    /// сборка системной темы значков в фоне (icontheme.rs) и что собрано последним
    pub icons_job: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    pub icons_built: Option<crate::icontheme::Want>,
    /// Программы и их окна на момент последнего sync_dock.
    pub dock_items: Vec<crate::dock::Item>,
    /// во сколько раз ужат док, чтобы ряд поместился на экран (1 — не ужат)
    pub dock_fit: f32,
    /// значок дока, который тащат курсором: куда встанет, щель между соседями
    pub dock_drag: std::cell::RefCell<Option<crate::dock::Drag>>,
    /// увеличение под курсором (dock.rs Mag): наведён ли, с какого момента, с какой силы, где курсор
    pub dock_mag: std::cell::Cell<crate::dock::Mag>,
    pub trash_full: bool,
    /// столы-точки: активный стол сейчас, прошлый и когда сменился (анимация в баре)
    pub ws_anim: std::cell::RefCell<HashMap<String, (u64, u64, Instant)>>,
    /// выбор обоев: папка, клетки, миниатюры видимых строк
    pub walls: crate::walls::Walls,
    /// островок (island.rs): живое событие, ширина, раскрытие; его редактор во вкладке «бар»
    pub island: crate::island::Isl,
    pub isl_ed: crate::island::IslEd,
    /// бар поверх полноэкранного окна (peek.rs)
    pub peek: crate::peek::Peek,
    /// снегопад на столе (snow.rs)
    pub snow: crate::snow::Snow,
    /// маска объекта и глубина обоев (cutout.rs)
    pub cut: crate::cutout::CutState,
    /// большие часы на обоях: место и заплатка объекта (wallclock.rs)
    pub wclock: crate::wallclock::WallClock,
    /// подвкладка «эффектов обоев» и поле своего hex-цвета погоды
    pub fx_tab: &'static str,
    pub fx_hex: Field,
    /// превью эффекта в настройках (fxprev.rs)
    pub fxprev: crate::fxprev::Prev,
    pub atmo: crate::atmo::Atmo,
    pub wallobj: crate::wallobj::WallObj,
    /// поверхности, что ждут первого кадра своей замены (смена слоя часов, перестановка слоёв)
    pub holds: Vec<Hold>,
    /// задачи: задачи, законченные, вспышка (jobs.rs)
    pub jobs: crate::jobs::Jobs,
    /// обновление шелла с GitHub (update.rs)
    pub upd: crate::update::Upd,
}

pub struct Press {
    pub sid: u32,
    pub act: Act,
    pub button: u32,
    pub x: f64,
    pub y: f64,
    pub zone: R,
    /// абсолютная позиция на экране в момент нажатия (для перетаскивания)
    pub ax: f64,
    pub ay: f64,
    pub moved: bool,
    pub start: (i32, i32),
    /// где стояла поверхность при нажатии: пока кнопка зажата, композитор (smithay
    /// ClickGrab) считает координаты курсора от этого места, даже если поверхность уехала
    pub origin: (i32, i32),
}

pub struct App {
    pub conn: Connection,
    pub qh: QueueHandle<App>,
    pub handle: LoopHandle<'static, App>,
    pub tx: Sender<Msg>,
    pub(crate) registry: RegistryState,
    pub(crate) seat: SeatState,
    pub outputs: OutputState,
    pub output_removed: bool,
    pub(crate) compositor: CompositorState,
    pub(crate) layer_shell: LayerShell,
    /// обычные окна (настройки); нет xdg-shell — настройки не открываются
    pub(crate) xdg: Option<smithay_client_toolkit::shell::xdg::XdgShell>,
    pub(crate) shm: Shm,
    pub(crate) cursor_mgr: Option<CursorShapeManager>,
    pub(crate) cursor_dev: Option<WpCursorShapeDeviceV1>,
    /// перетаскивание файлов (dnd.rs): менеджер, устройство сиденья, своё состояние, серийный
    /// номер последнего нажатия (им начинается перетаскивание)
    pub(crate) dd_mgr: Option<smithay_client_toolkit::data_device_manager::DataDeviceManagerState>,
    pub(crate) data_dev: Option<smithay_client_toolkit::data_device_manager::data_device::DataDevice>,
    pub(crate) dnd: crate::dnd::Dnd,
    pub(crate) press_serial: u32,
    /// нить сна (sleep.rs): ей — «заперто», и она отпускает сон
    pub(crate) sleep_ack: Option<std::sync::mpsc::Sender<()>>,
    pub(crate) cursor_now: Option<Shape>,
    pub(crate) viewporter: Option<wp_viewporter::WpViewporter>,
    pub(crate) subcompositor: Option<smithay_client_toolkit::subcompositor::SubcompositorState>,
    pub(crate) fx_mgr: Option<ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1>,
    pub(crate) frac_mgr: Option<frac_mgr::WpFractionalScaleManagerV1>,
    /// логический холст перед увеличением (HiDPI); большой — освобождается сразу
    pub(crate) scratch: Vec<u32>,
    /// когда отдать ядру код, который больше не исполняется (hikari_px::shed_code): через 30 с после
    /// старта и после закрытия настроек или выбора обоев (их код велик, а нужен изредка)
    pub(crate) shed_at: Option<Instant>,
    pub(crate) lock_state: SessionLockState,
    pub lock: Option<SessionLock>,
    pub lock_surfs: Vec<LockSurf>,
    pub(crate) inhibit_mgr: Option<crate::caffeine::Manager>,
    /// пока ждём клавиш для сочетания, компоновщик не забирает свои
    pub(crate) hush_mgr: Option<crate::wayland::HushManager>,
    pub(crate) hush: Option<crate::wayland::Hush>,
    pub(crate) idle: Option<ext_idle_notifier_v1::ExtIdleNotifierV1>,
    pub(crate) idle_notes: Vec<ext_idle_notification_v1::ExtIdleNotificationV1>,
    pub(crate) flow_when_idles: std::collections::BTreeMap<u16, ext_idle_notification_v1::ExtIdleNotificationV1>,
    pub(crate) flow_when_idle_seat: Option<wayland_client::protocol::wl_seat::WlSeat>,
    pub(crate) idle_cfg: (u32, u32),
    pub(crate) screen_time_idle: Option<ext_idle_notification_v1::ExtIdleNotificationV1>,
    pub(crate) screen_time_probe: Option<ext_idle_notification_v1::ExtIdleNotificationV1>,
    pub(crate) screen_time_minute: u64,
    pub(crate) pointer: Option<wl_pointer::WlPointer>,
    pub(crate) keyboard: Option<wl_keyboard::WlKeyboard>,
    pub(crate) enter_serial: u32,
    pub surfs: HashMap<u32, Surf>,
    pub(crate) next_id: u32,
    /// курсор: (поверхность, x, y); для экрана блокировки sid = u32::MAX - n
    pub ptr: Option<(u32, f64, f64)>,
    pub press: Option<Press>,
    pub kb_surf: Option<u32>,
    pub mods: Modifiers,
    pub res: Res,
    pub st: State,
    pub(crate) config_save_blocked: bool,
    pub(crate) config_resume_revision: Option<Option<Vec<u8>>>,
    pub(crate) set_saved: Settings,
    pub(crate) save_failed: Option<Instant>,
    pub(crate) set_mtime: Option<std::time::SystemTime>,
    pub(crate) last_sample: Instant,
    pub(crate) desk_drawn_at: Option<Instant>,
    pub(crate) last_min: u32,
    pub(crate) palette_written: String,
    /// обои: ключ того, из чего собрана текущая картинка, и номер последнего задания
    pub wall_key: String,
    pub wall_job: u64,
    pub(crate) wall_worker: Option<crate::wall_worker::Worker<crate::wall::Job>>,
    pub wall_extra_job: u64,
    /// свой рабочий поток обоев на каждый дополнительный выход: только последнее задание, с отменой
    pub(crate) wall_extra_workers: HashMap<String, crate::wall_worker::Worker<crate::wall::Job>>,
    /// картинка последней запущенной подготовки обоев и та, что сейчас на экране: та же —
    /// значит, её только перекрасили (wall_ready не начинает смену заново)
    pub wall_job_path: std::path::PathBuf,
    pub wall_shown_path: std::path::PathBuf,
    pub(crate) wall_palette: crate::wall::PaletteMemory,
    /// когда пришла последняя картинка обоев; идёт пересчёт отложенной (wall_need)
    pub wall_at: Instant,
    pub wall_reload: bool,
    /// Начальное перечисление выходов Wayland; новые выходы потом не повторяют эффект.
    pub(crate) wall_initialising: bool,
    pub quit: bool,
    /// выйти и запустить себя заново (тот же путь: после обновления — новый бинарь)
    pub restart: bool,
    /// перезапуститься другим бинарником (обновление поставило новый — update.rs)
    pub restart_exe: Option<std::path::PathBuf>,
    /// где открыть меню программы трея: монитор, x, y
    /// где открыть меню программы трея: монитор, x, y и вверх ли от y (из списка трея — над курсором)
    pub tray_anchor: Option<(String, i32, i32, bool)>,
    /// точка у модуля бара, что открыл всплывашку: у бокового бара выросшая всплывашка встаёт заново
    pub popup_at: (i32, i32),
    /// меню программы запрошено из списка трея (островок): придёт — встанет подуровнем списка
    pub tray_sub: Option<String>,
    /// тема и размер курсора, что уже разосланы по системе (cursor.rs)
    pub cursor_applied: Option<(String, i32)>,
    /// окно настроек сдвинуто за заголовок: его поверхность и левый верхний угол; mdrag —
    /// угол в начале текущего перетаскивания
    pub modal_at: Option<(u32, (i32, i32))>,
    pub mdrag: Option<(i32, i32)>,
    /// скриншот (snapcap.rs): wlr-screencopy, снимок в процессе, нажатая кнопка панели оверлея
    pub(crate) screencopy: Option<wayland_protocols_wlr::screencopy::v1::client::zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1>,
    pub(crate) snap_pending: Option<crate::snapcap::Pending>,
    pub(crate) annotate_hold: Option<std::time::Instant>,
    pub(crate) snap_press: Option<(u32, &'static str, Option<crate::snapqr::Click>)>,
}

pub(crate) const LOCK_BASE: u32 = u32::MAX - 64;

impl State {
    /// «не беспокоить» на деле: включено руками, игра в фокусе или идёт показ экрана — после игры и
    /// демонстрации уведомления снова приходят сами
    pub fn quiet(&self) -> bool {
        self.set.dnd
            || self.flow_platform.quiet
            || (self.set.game_dnd && (self.game.game || self.game.fullscreen))
            || (self.set.cast_dnd && self.wm.casting)
    }

    /// тихо само (игра, окно на весь экран, демонстрация), а не «не беспокоить» руками: в истории
    /// текст уведомлений спрятан под спойлер
    pub fn auto_quiet(&self) -> bool {
        self.flow_platform.quiet || (self.quiet() && !self.set.dnd)
    }
}

impl State {
    pub(crate) fn runtime_settings(&self) -> &Settings {
        self.config_test
            .as_ref()
            .map_or(&self.set, |t| &t.plan.base)
    }

    pub fn new(set: Settings, wm: Wm) -> State {
        Self::with_sys(set, wm, Sys::new())
    }

    pub(crate) fn with_sys(set: Settings, wm: Wm, sys: Sys) -> State {
        State {
            dbg_surfaces: 0,
            set_new: false,
            flow: crate::flow::Flow::load_default(),
            #[cfg(all(feature = "connect-preview", target_os = "linux"))]
            connect_discovery: Default::default(),
            flow_when_facts: Default::default(),
            flow_ui: Default::default(),
            sound: Default::default(),
            config_plan: None,
            config_test: None,
            config_message: String::new(),
            config_picker_busy: false,
            config_path: Default::default(),
            config_path_mode: None,
            t: Theme::new(
                set.accent_rgb(),
                set.tint,
                set.glass_v(),
                set.lift,
                set.inner,
                set.light,
            )
            .with_accent2(set.accent2_rgb())
            .apply(),
            wm,
            screen_time: Default::default(),
            sys,
            flow_platform: Default::default(),
            flow_power: crate::flow_power::PowerHolds::system(),
            flow_brightness: crate::flow_brightness::Brightness::system(),
            flow_volume: crate::flow_volume::VolumeControl::system(),
            apps: icons::load_apps(),
            modal: None,
            popup: None,
            menu: None,
            bar_hidden: false,
            power_cur: 0,
            stab: "color",
            sscroll: (0, ""),
            about: Default::default(),
            demo: Default::default(),
            osd_fill: Default::default(),
            sscroll_h: Default::default(),
            stab_scroll: std::cell::Cell::new(0),
            stab_seen: std::cell::Cell::new(("", 0)),
            stab_h: Default::default(),
            news_pick: 0,
            news_all: false,
            news_kind: None,
            news_ask: None,
            flash: None,
            flash_seek: Default::default(),
            flash_off: Default::default(),
            hex: Field::default(),
            field_focus: None,
            bar_ed: Default::default(),
            snap_ed: Default::default(),
            ctl_ed: Default::default(),
            sel_widget: 0,
            widget_frames: HashMap::new(),
            widget_grids: HashMap::new(),
            widget_edit_out: String::new(),
            widget_editor: Default::default(),
            widget_dock_stamp: None,
            editing: false,
            scene: Default::default(),
            folder: None,
            folder_over: None,
            folder_motion: Default::default(),
            launch_ghost: false,
            desk_hold: None,
            cal_pick: None,
            edit_reopen: false,
            settings_shown: false,
            walls_anchored: false,
            notifs: notif::Notifs::default(),
            pending_leds: Default::default(),
            osd: None,
            touchpad_on: true,
            leds: Default::default(),
            camera: vec![],
            ctl_hold: None,
            ctl_edit: None,
            ctl_room: 0,
            ctl_touch: None,
            ctl_dim: None,
            ctl_fill: Default::default(),
            ctl_waves: Default::default(),
            ctl_bt: Default::default(),
            ctl_quick: Default::default(),
            pop: Default::default(),
            dnd_seen: None,
            ctl_shade: Default::default(),
            glide: Default::default(),
            lights: vec![],
            ctl_anim: Default::default(),
            note_list: Default::default(),
            note_pull: None,
            drop: None,
            wh: Default::default(),
            fan: Default::default(),
            wall_cands: vec![],
            wall_cands_job: 0,
            wh_key_field: Field::default(),
            wh_dir_field: Field::default(),
            shelf_dir_field: Field::default(),
            shot_path_field: Field::default(),
            tip: None,
            audio: audio::AudioState::default(),
            media: media::MediaState::default(),
            hotkeys: Default::default(),
            photo: Default::default(),
            widget_music_pages: Default::default(),
            players: Vec::new(),
            spause: Default::default(),
            media_pick: String::new(),
            art: HashMap::new(),
            art_hd: HashMap::new(),
            art_big: HashMap::new(),
            color_page: 0,
            templates: vec![],
            tmpl_stamp: 0,
            tmpl_note: String::new(),
            tmpl_ask: None,
            viz: vec![],
            viz_at: Instant::now(),
            viz_from: vec![],
            viz_got: Instant::now(),
            viz_gap: 0.016,
            viz_live: std::cell::Cell::new(false),
            viz_held: Default::default(),
            seek: None,
            net: net::NetState::default(),
            wifi_qr: None,
            qr_frames: Default::default(),
            window_capture: Default::default(),
            bt: net::BtState::default(),
            bak_msg: String::new(),
            bak_busy: false,
            backups: Vec::new(),
            wifi_pass: Field::default(),
            wifi_target: String::new(),
            bt_open: String::new(),
            bt_scroll: [0, 0],
            notif_settings_focus: 0,
            notif_scroll: 0,
            notif_scroll_max: Default::default(),
            bt_scroll_max: Default::default(),
            bt_shown: Default::default(),
            procs: Default::default(),
            shelf: Default::default(),
            shelf_demo: Default::default(),
            desk: Default::default(),
            timers: crate::timer::load(),
            calc: crate::calc::Calc::load(),
            watch: Default::default(),
            timer_wheel_at: HashMap::new(),
            notes: HashMap::new(),
            bat_warn: 0,
            profiles: None,
            profiles_busy: false,
            profiles_refresh_pending: false,
            battery_history: Default::default(),
            bat_limit: None,
            bat_limit_busy: false,
            tray: vec![],
            locked: false,
            lock_kb: None,
            lock_field: Field::default(),
            lock_name: String::new(),
            lock_motion: Default::default(),
            lock_base: Default::default(),
            lock_seen: Default::default(),
            lock_lost: 0,
            lock_face: None,
            lock_status: String::new(),
            lock_fails: 0,
            lock_shake: None,
            lock_at: None,
            spoilers: Default::default(),
            cal_month: 0,
            blink: true,
            wall: None,
            wall_main_out: String::new(),
            wall_output_names: vec![],
            wall_edit_out: String::new(),
            fx_edit_out: String::new(),
            wall_preview_stamp: 0,
            wall_extra: HashMap::new(),
            wall_parked: false,
            wall_stamp: 0,
            air: HashMap::new(),
            wall_prev: None,
            wall_fade: None,
            wall_mix: std::cell::RefCell::new(None),
            wall_step: std::cell::Cell::new(0),
            started: Instant::now(),
            rss: 0.0,
            wall_field: Field::default(),
            game: Default::default(),
            night: Default::default(),
            caffeine: Default::default(),
            widget_bg: HashMap::new(),
            widget_tint: HashMap::new(),
            w_hex: Field::default(),
            reply: Default::default(),
            launch: Default::default(),
            clip: Default::default(),
            emoji: Default::default(),
            snap: None,
            annotate: None,
            record: None,
            record_dir_picking: false,
            record_drafts: HashMap::new(),
            record_draft_next: 10_600_000,
            record_draft_busy: std::collections::HashSet::new(),
            record_saved_on_restart: None,
            snap_wait: false,
            snap_instant: false,
            snap_record: false,
            shot_files: HashMap::new(),
            lset: Default::default(),
            geo_field: Field::default(),
            weather: crate::weather::cached(),
            weather_busy: false,
            weather_try: None,
            weather_field: Field::default(),
            launcher_field: Field::default(),
            plug: Default::default(),
            plug_field: Field::default(),
            plug_edit: None,
            font_open: None,
            font_search: Field::default(),
            set_search: Field::default(),
            search_pos: 0,
            search_focus: None,
            search_seek: Default::default(),
            font_scroll: 0,
            game_field: Field::default(),
            dock_hover: false,
            dock_leave: None,
            dock_bounce: vec![],
            dock_pop: None,
            dock_items: vec![],
            dock_fit: 1.0,
            dock_drag: std::cell::RefCell::new(None),
            dock_focus: Default::default(),
            dock_urgent: Default::default(),
            dock_tip: std::cell::RefCell::new(None),
            icons_job: None,
            icons_built: None,
            dock_mag: std::cell::Cell::new(crate::dock::Mag::default()),
            trash_full: false,
            ws_anim: Default::default(),
            walls: Default::default(),
            island: Default::default(),
            isl_ed: Default::default(),
            peek: Default::default(),
            snow: Default::default(),
            cut: Default::default(),
            wclock: Default::default(),
            fx_tab: "general",
            fx_hex: Field::default(),
            fxprev: Default::default(),
            atmo: Default::default(),
            wallobj: Default::default(),
            holds: Vec::new(),
            jobs: Default::default(),
            upd: Default::default(),
            set,
        }
    }
}

pub fn run() {
    let inherited_shell = std::env::var_os("HIKARI_RESTARTED").is_some();
    crate::proc::note_inherited();
    // из TTY или по ssh: понятная строка вместо паники
    let Ok(conn) = Connection::connect_to_env() else {
        hikari_px::logln!(
            "hikari: no Wayland display (start it inside {}, or set WAYLAND_DISPLAY)",
            wm::NAME
        );
        std::process::exit(1);
    };
    hikari_px::log::init(&crate::cmd::log_head());
    let (globals, mut queue) = registry_queue_init::<App>(&conn).expect("wayland registry");
    let qh = queue.handle();
    let mut ev: EventLoop<'static, App> = EventLoop::try_new().expect("event loop");
    let handle = ev.handle();

    let (tx, rx) = channel::channel::<Msg>();
    handle
        .insert_source(rx, |e, _, app: &mut App| {
            if let channel::Event::Msg(m) = e {
                app.on_msg(m);
                // сеть нашлась, программа зазвучала — окошко модуля меняет высоту
                if crate::barpop::open(&app.st) {
                    app.resize_popup();
                }
            }
        })
        .expect("message channel");

    let compositor = CompositorState::bind(&globals, &qh).expect("wl_compositor");
    let layer_shell = LayerShell::bind(&globals, &qh).expect("layer-shell");
    let xdg = smithay_client_toolkit::shell::xdg::XdgShell::bind(&globals, &qh).ok();
    let shm = Shm::bind(&globals, &qh).expect("wl_shm");
    let cursor_mgr = CursorShapeManager::bind(&globals, &qh).ok();
    // перетаскивание и буфер файлов — только у рабочего стола
    let dd_mgr = if crate::features::DESKTOP {
        smithay_client_toolkit::data_device_manager::DataDeviceManagerState::bind(&globals, &qh)
            .ok()
    } else {
        None
    };
    let viewporter: Option<wp_viewporter::WpViewporter> = globals.bind(&qh, 1..=1, ()).ok();
    let subcompositor =
        smithay_client_toolkit::subcompositor::SubcompositorState::bind(compositor.wl_compositor().clone(), &globals, &qh).ok();
    let fx_mgr: Option<ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1> =
        globals.bind(&qh, 1..=1, ()).ok();
    let inhibit_mgr = globals.bind(&qh, 1..=1, ()).ok();
    let hush_mgr = globals.bind(&qh, 1..=1, ()).ok();
    let idle: Option<ext_idle_notifier_v1::ExtIdleNotifierV1> = globals.bind(&qh, 1..=2, ()).ok();
    let frac_mgr: Option<frac_mgr::WpFractionalScaleManagerV1> = globals.bind(&qh, 1..=1, ()).ok();

    let mut set = Settings::load();
    // настройки отдельного ysnap — один раз в свои (запишутся с первым кадром)
    let set_saved = set.clone();
    if crate::features::SNAP {
        crate::snap::import_ysnap(&mut set);
    }
    crate::i18n::set(&set.lang);
    // исходники — из прежней темы, если системная уже наша (иначе стиль лёг бы дважды)
    let iset = crate::icontheme::source_theme(&set.icon_theme_prev);
    let mut icons = Icons::new(&iset);
    icons.set_style(
        Theme::new(
            set.accent_rgb(),
            set.tint,
            set.glass_v(),
            set.lift,
            set.inner,
            set.light,
        )
        .icon_ramp(),
        false,
        false,
    );
    icons.set_look(&set.icon_style, set.accent_rgb(), set.light);
    let set_font = set.font_shell.clone();
    let set_wfont = if set.font_widgets.is_empty() {
        set.font_shell.clone()
    } else {
        set.font_widgets.clone()
    };

    let wm = Wm::new();

    let mut st = State::new(set, wm);
    st.set_new = true;
    // «вход в сессию» — только при настоящем запуске, не после hikari restart
    if !inherited_shell { st.flow.start_login(); }
    st.night.gamma_available = globals.contents().with_list(|list| {
        list.iter().any(|g| g.interface == "zwlr_gamma_control_manager_v1" && g.version >= 1)
    });

    let mut app = App {
        conn: conn.clone(),
        qh: qh.clone(),
        handle: handle.clone(),
        tx: tx.clone(),
        registry: RegistryState::new(&globals),
        seat: SeatState::new(&globals, &qh),
        outputs: OutputState::new(&globals, &qh),
        output_removed: false,
        compositor,
        layer_shell,
        xdg,
        shm,
        cursor_mgr,
        cursor_dev: None,
        dd_mgr,
        data_dev: None,
        dnd: Default::default(),
        press_serial: 0,
        sleep_ack: None,
        cursor_now: None,
        viewporter,
        subcompositor,
        fx_mgr,
        frac_mgr,
        scratch: vec![],
        shed_at: Some(Instant::now() + Duration::from_secs(30)),
        lock_state: SessionLockState::new(&globals, &qh),
        lock: None,
        lock_surfs: vec![],
        idle,
        idle_notes: vec![],
        flow_when_idles: Default::default(),
        flow_when_idle_seat: None,
        inhibit_mgr,
        hush_mgr,
        hush: None,
        idle_cfg: (0, 0),
        screen_time_idle: None,
        screen_time_probe: None,
        screen_time_minute: 0,
        pointer: None,
        keyboard: None,
        enter_serial: 0,
        surfs: HashMap::new(),
        next_id: 1,
        ptr: None,
        press: None,
        kb_surf: None,
        mods: Modifiers::default(),
        res: Res {
            fonts: Fonts::with(&set_font),
            wfonts: Fonts::with(&set_wfont),
            lfonts: None,
            wfont: set_wfont,
            widget_fonts: Default::default(),
            icons,
            font: set_font,
            iset,
        },
        st,
        config_save_blocked: false,
        config_resume_revision: None,
        set_saved,
        save_failed: None,
        set_mtime: std::fs::metadata(config::settings_path())
            .and_then(|m| m.modified())
            .ok(),
        last_sample: Instant::now(),
        desk_drawn_at: None,
        last_min: 99,
        palette_written: String::new(),
        wall_key: String::new(),
        wall_job: 0,
        wall_worker: None,
        wall_extra_job: 0,
        wall_extra_workers: HashMap::new(),
        wall_job_path: Default::default(),
        wall_shown_path: Default::default(),
        wall_palette: crate::wall::PaletteMemory::read(),
        wall_at: Instant::now(),
        wall_reload: false,
        wall_initialising: true,
        quit: false,
        restart: false,
        restart_exe: None,
        tray_anchor: None,
        popup_at: (0, 0),
        tray_sub: None,
        cursor_applied: None,
        modal_at: None,
        mdrag: None,
        screencopy: if crate::features::SNAP {
            globals.bind(&qh, 1..=3, ()).ok()
        } else {
            None
        },
        snap_pending: None,
        snap_press: None,
        annotate_hold: None,
    };

    app.st.screen_time = crate::screen_time::ScreenTime::load(
        crate::config::state_dir().join("screen-time.json"),
    );
    app.res.fonts.set_ui_size(app.st.set.font_size);
    app.res.wfonts.set_ui_size(app.st.set.font_size);
    // нити: niri, IPC, D-Bus (уведомления, трей), звук, музыка
    {
        let tx = tx.clone();
        app.st.wm.watch(move |v| {
            let _ = tx.send(Msg::Wm(v));
        });
    }
    crate::ipc::serve(tx.clone());
    // буфер обмена: история с диска и своя нить data-control
    app.clip_start();
    dbus::spawn(tx.clone(), app.st.set.agent_notif, app.st.set.agent_tray);
    audio::spawn(tx.clone());
    crate::soundfx::spawn(tx.clone());
    media::spawn(tx.clone());
    // задачи: нить спит, пока модуля нет ни в баре, ни в островке
    crate::jobs::spawn(tx.clone(), app.st.jobs.want.clone());
    // умная пауза: включена в настройках — нить сразу, не только после правки настроек
    app.smart_pause_sync();
    net::spawn_bt(tx.clone());
    crate::profiles::spawn_watch(tx.clone());
    app.sleep_ack = Some(crate::sleep::spawn(tx.clone()));
    if crate::features::PRIVACY {
        app.hide_init();
    }
    crate::leds::spawn(tx.clone());
    crate::camera::spawn(tx.clone());
    app.write_palette();
    // обои: при старте палитра обычно та же, theme.py не запускается — готовим картинку сами
    app.sync_wall();
    app.setup_idle();
    app.side_sync();

    handle
        .insert_source(
            Timer::from_duration(Duration::from_millis(300)),
            |_, _, app: &mut App| {
                app.tick();
                TimeoutAction::ToDuration(app.tick_interval())
            },
        )
        .expect("timer");

    // мониторы, сиденье: первые события — сразу, до цикла
    let _ = queue.roundtrip(&mut app);
    let _ = queue.roundtrip(&mut app);
    app.wall_initialising = false;
    WaylandSource::new(conn.clone(), queue)
        .insert(handle.clone())
        .expect("wayland source");
    app.icons_sync();
    app.record_forget_if_disabled();
    app.record_find_drafts();
    crate::shelf::sweep();
    if std::env::var_os("HIKARI_RESTARTED").is_some() {
        if let Some(path) = std::env::var_os("HIKARI_RECORDED_ON_RESTART").map(std::path::PathBuf::from) {
            if path.is_absolute() && path.is_file() {
                app.record_note(path);
            }
        }
        if std::env::var_os("HIKARI_RECORD_FINISH_TIMEOUT").is_some() {
            app.toast_note("запись не сохранилась", "не дождались окончания записи, черновик оставлен");
        }
    }
    app.flush();
    let mut record_wait = None;
    let mut record_timeout = false;
    loop {
        let wait = if record_wait.is_some() {
            Duration::from_millis(100)
        } else {
            Duration::from_secs(5)
        };
        if ev.dispatch(Some(wait), &mut app).is_err() {
            break;
        }
        // SCTK удаляет wl_output из OutputState уже после output_destroyed. Только теперь
        // можно сверить полный список выходов и отменить жест на отсоединённом мониторе.
        if std::mem::take(&mut app.output_removed) {
            app.ensure_output_surfaces();
        }
        app.flush();
        // компоновщика больше нет (упал, вышел, разорвал связь за ошибку протокола): без него
        // шелл крутился вхолостую и рисовал в буферы, которые никто не вернёт, — пул рос до
        // гигабайт, и памяти не хватало всему сеансу. Сохранить настройки и выйти
        if let Some(why) = lost_wayland(&conn) {
            hikari_px::logln!("hikari: связь с компоновщиком потеряна ({why}), выхожу");
            app.flow_finish_local_actions();
            let _ = app.save_now();
            hikari_px::log::stop();
            std::process::exit(1);
        }
        // Выход через IPC и перезапуск после обновления используют один путь.
        // Не блокируем ни Wayland, ни цикл UI: рабочая нить сама дошлёт EOS и результат.
        if (app.quit || app.restart) && app.st.record.is_some() {
            let since = match record_wait {
                Some(t) => t,
                None => {
                    let t = std::time::Instant::now();
                    record_wait = Some(t);
                    app.record_stop(false);
                    t
                }
            };
            let elapsed = since.elapsed();
            if app.st.record.is_some() && elapsed < Duration::from_secs(18) {
                continue;
            }
            if app.st.record.is_some() {
                if !record_timeout {
                    record_timeout = true;
                    app.record_stop(true);
                    app.toast_note("запись не сохранилась", "не дождались окончания записи, черновик оставлен");
                }
                // Дать отменённой нити короткое окно закрыть дочерние процессы.
                if elapsed < Duration::from_secs(19) {
                    continue;
                }
            }
        }
        if (app.quit || app.restart)
            && !app.config_save_blocked
            && app.save_now().is_err()
            && !app.config_save_blocked
        {
            app.quit = false;
            app.restart = false;
            record_wait = None;
            record_timeout = false;
            app.st.record_saved_on_restart = None;
        }
        if app.quit || app.restart {
            break;
        }
    }
    app.flow_finish_local_actions();
    #[cfg(feature = "hyprland")]
    crate::wm::reset_borders();
    hikari_px::log::stop();
    if app.restart {
        // exec вместо выхода: петля автозапуска niri после чистого выхода не перезапускает
        use std::os::unix::process::CommandExt;
        let args: Vec<String> = std::env::args().skip(1).collect();
        let exe = app
            .restart_exe
            .take()
            .unwrap_or_else(hikari_px::paths::self_exe);
        let recorded = app.st.record_saved_on_restart.take();
        drop(app);
        let mut cmd = std::process::Command::new(exe);
        cmd.args(args)
            .env("HIKARI_RESTARTED", "1")
            .env_remove("HIKARI_RECORDED_ON_RESTART")
            .env_remove("HIKARI_RECORD_FINISH_TIMEOUT");
        if let Some(path) = recorded {
            cmd.env("HIKARI_RECORDED_ON_RESTART", path);
        } else if record_timeout {
            cmd.env("HIKARI_RECORD_FINISH_TIMEOUT", "1");
        }
        let e = cmd.exec();
        hikari_px::logln!("restart: {e}");
        std::process::exit(1);
    }
}

/// связь с компоновщиком оборвана: ошибка протокола или сокет закрыт
fn lost_wayland(conn: &Connection) -> Option<String> {
    if let Some(e) = conn.protocol_error() {
        return Some(format!("ошибка протокола {} у {}", e.code, e.object_interface));
    }
    match conn.flush() {
        Err(wayland_client::backend::WaylandError::Io(e))
            if matches!(
                e.kind(),
                std::io::ErrorKind::BrokenPipe
                    | std::io::ErrorKind::ConnectionReset
                    | std::io::ErrorKind::NotConnected
            ) =>
        {
            Some(e.to_string())
        }
        Err(wayland_client::backend::WaylandError::Protocol(e)) => Some(e.to_string()),
        _ => None,
    }
}

impl App {
    // ── поверхности ─────────────────────────────────────────────────────────
    pub fn output_obj(&self, name: &str) -> Option<wl_output::WlOutput> {
        self.outputs
            .outputs()
            .find(|o| self.outputs.info(o).and_then(|i| i.name.clone()).as_deref() == Some(name))
    }
    pub fn output_names(&self) -> Vec<String> {
        self.outputs
            .outputs()
            .filter_map(|o| self.outputs.info(&o).and_then(|i| i.name.clone()))
            .collect()
    }
    pub fn output_size(&self, name: &str) -> (i32, i32) {
        self.outputs
            .outputs()
            .filter_map(|o| self.outputs.info(&o))
            .find(|i| i.name.as_deref() == Some(name))
            .and_then(|i| i.logical_size)
            .unwrap_or((1920, 1080))
    }
    /// монитор, на котором сейчас работает человек
    pub fn focus_out(&self) -> String {
        let f = self.st.wm.focused_output();
        if !f.is_empty() && self.output_names().contains(&f) {
            return f;
        }
        self.output_names().into_iter().next().unwrap_or_default()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn mk(
        &mut self,
        kind: SKind,
        output: &str,
        layer: Layer,
        ns: &str,
        anchor: Anchor,
        size: (i32, i32),
        margin: (i32, i32, i32, i32),
        excl: i32,
        kb: KeyboardInteractivity,
    ) -> u32 {
        let surface = self.compositor.create_surface(&self.qh);
        let out = self.output_obj(output);
        let ls =
            self.layer_shell
                .create_layer_surface(&self.qh, surface, layer, Some(ns), out.as_ref());
        ls.set_anchor(anchor);
        ls.set_size(size.0.max(0) as u32, size.1.max(0) as u32);
        ls.set_margin(margin.0, margin.1, margin.2, margin.3);
        ls.set_exclusive_zone(excl);
        // стол и заметки лежат под окнами: появившись сразу «по требованию», они забирали бы фокус
        // у окна (niri отдаёт его новой поверхности) — при запуске шелла и при каждом
        // пересоздании. Клавиатура им — после первого кадра (render.rs), фокус — по щелчку
        let quiet = kb == KeyboardInteractivity::OnDemand
            && !self.st.editing
            && matches!(kind, SKind::Desk | SKind::Widget(_))
            // пересоздали то, где как раз печатают, — клавиатуру не терять
            && self.kb_surf.and_then(|sid| self.surf_kind(sid)).as_ref() != Some(&kind);
        ls.set_keyboard_interactivity(if quiet { KeyboardInteractivity::None } else { kb });
        // viewport у всех: Dim/Catcher растягивают буфер 1×1, остальные — буфер в физических пикселях
        let viewport = self
            .viewporter
            .as_ref()
            .map(|v| v.get_viewport(ls.wl_surface(), &self.qh, ()));
        let id = self.next_id;
        self.next_id += 1;
        let frac = self
            .frac_mgr
            .as_ref()
            .map(|m| m.get_fractional_scale(ls.wl_surface(), &self.qh, id));
        ls.commit();
        self.add_surf(
            id,
            kind,
            crate::shellsurf::Shell::Layer(ls),
            output,
            size,
            margin,
            viewport,
            frac,
        );
        if let Some(s) = self.surfs.get_mut(&id) {
            s.kb_later = quiet;
        }
        id
    }

    /// окно xdg-shell (настройки): ставит его niri, размер приходит в configure. Без xdg-shell — None
    pub fn mk_window(
        &mut self,
        kind: SKind,
        app_id: &str,
        title: &str,
        size: (i32, i32),
        // отдельно от size: ниже минимума компоновщик окно не сожмёт
        min: (i32, i32),
    ) -> Option<u32> {
        let xdg = self.xdg.as_ref()?;
        let surface = self.compositor.create_surface(&self.qh);
        let win = xdg.create_window(
            surface,
            smithay_client_toolkit::shell::xdg::window::WindowDecorations::RequestServer,
            &self.qh,
        );
        win.set_app_id(app_id);
        win.set_title(crate::i18n::tr(title));
        win.set_min_size(Some((min.0 as u32, min.1 as u32)));
        let viewport = self
            .viewporter
            .as_ref()
            .map(|v| v.get_viewport(win.wl_surface(), &self.qh, ()));
        let id = self.next_id;
        self.next_id += 1;
        let frac = self
            .frac_mgr
            .as_ref()
            .map(|m| m.get_fractional_scale(win.wl_surface(), &self.qh, id));
        win.commit();
        let out = self.focus_out();
        self.add_surf(
            id,
            kind,
            crate::shellsurf::Shell::Window(win),
            &out,
            size,
            (0, 0, 0, 0),
            viewport,
            frac,
        );
        Some(id)
    }

    #[allow(clippy::too_many_arguments)]
    fn add_surf(
        &mut self,
        id: u32,
        kind: SKind,
        layer: crate::shellsurf::Shell,
        output: &str,
        size: (i32, i32),
        margin: (i32, i32, i32, i32),
        viewport: Option<wp_viewport::WpViewport>,
        frac: Option<frac::WpFractionalScaleV1>,
    ) {
        self.surfs.insert(
            id,
            Surf {
                inhibitor: self.st.caffeine.bind(
                    self.inhibit_mgr.as_ref(),
                    &self.qh,
                    &kind,
                    &layer,
                ),
                kind,
                layer,
                output: output.to_string(),
                w: size.0,
                h: size.1,
                configured: false,
                pool: None,
                presented_pool: None,
                dirty: true,
                frame_pending: false,
                live: false,
                live_due: false,
                live_key: vec![],
                anim: false,
                zones: vec![],
                clock_ink: Default::default(),
                closing: false,
                born: Instant::now(),
                layers: None,
                folder_over: false,
                viewport,
                margin: (margin.3, margin.0),
                pending_margin: None,
                applied: (margin.3, margin.0),
                input: None,
                input_set: None,
                release_pool: false,
                wall_startup: Default::default(),
                fresh: true,
                fx: None,
                blur_set: vec![],
                anchor_side: String::new(),
                shade: (0, 0),
                scale: 1.0,
                frac,
                drawn: 0,
                last: None,
                pending_at: None,
                kb_later: false,
            },
        );
    }

    pub fn find(&self, k: &SKind) -> Vec<u32> {
        self.surfs
            .iter()
            .filter(|(_, s)| &s.kind == k && !s.closing)
            .map(|(i, _)| *i)
            .collect()
    }
    pub fn find_on(&self, k: &SKind, out: &str) -> Option<u32> {
        self.surfs
            .iter()
            .find(|(_, s)| &s.kind == k && s.output == out && !s.closing)
            .map(|(i, _)| *i)
    }
    pub fn dirty(&mut self, k: &SKind) {
        for s in self.surfs.values_mut() {
            if &s.kind == k {
                s.dirty = true;
            }
        }
    }
    /// содержимое панелей сменилось: модальное окно и окно настроек
    pub fn dirty_panels(&mut self) {
        self.dirty_where(|k| matches!(k, SKind::Modal | SKind::Settings));
    }
    pub fn dirty_where(&mut self, f: impl Fn(&SKind) -> bool) {
        for s in self.surfs.values_mut() {
            if f(&s.kind) {
                s.dirty = true;
            }
        }
    }
    /// всё, что рисует состояние (кроме обоев)
    pub fn dirty_all(&mut self) {
        self.dirty_where(|k| *k != SKind::Wall);
        for l in self.lock_surfs.iter_mut() {
            l.dirty = true;
        }
    }
    pub fn destroy(&mut self, id: u32) {
        if let Some(s) = self.surfs.remove(&id) {
            if let Some(i) = s.inhibitor {
                i.destroy();
            }
            if let Some(fx) = s.fx {
                fx.destroy();
            }
            if let Some(f) = s.frac {
                f.destroy();
            }
            if let Some(v) = s.viewport {
                v.destroy();
            }
            self.pointer_left(id, &s.kind);
            if self.kb_surf == Some(id) {
                self.kb_surf = None;
            }
            self.drop_press(id);
        }
        // Слой уже уничтожен; ждём, когда композитор обработает это, перед снимком.
        if let Some(fence) = self.st.qr_frames.clean(id) {
            self.conn.display().sync(&self.qh, fence);
        }
    }

    /// поверхность ушла: нажатие на ней больше ни к чему, и перемотка, которую там тянули, не залипнет
    fn drop_press(&mut self, id: u32) {
        if self.press.as_ref().is_some_and(|p| p.sid == id) {
            self.press = None;
            self.st.seek = None;
        }
    }
    /// закрыть с анимацией (или сразу, если анимации выключены)
    pub fn close(&mut self, id: u32) {
        let anim = self.st.animations() && self.st.set.anim_close;
        if let Some(s) = self.surfs.get_mut(&id) {
            let still =
                s.anchor_side.starts_with("launcher") && !crate::launcher::view(&self.st).anim;
            if !anim || still || !s.configured || s.layer.window().is_some() {
                self.destroy(id);
                return;
            }
            if !s.closing {
                s.closing = true;
                s.born = Instant::now();
                s.dirty = true;
                s.layer
                    .set_keyboard_interactivity(KeyboardInteractivity::None);
                // клики сквозь закрывающееся
                s.pass_through(&self.compositor);
                // уходящий бар места больше не держит: новый (поднятый над полноэкранным, островок
                // вместо бара) встаёт у края, а не над ним
                if s.kind == SKind::Bar {
                    s.layer.set_exclusive_zone(-1);
                }
                s.layer.commit();
            }
        }
        // закрывается посреди перемотки (Esc): бегунок — назад к игре; само нажатие живёт до
        // отпускания (тянуть заголовок окна можно и через пересоздание его поверхности)
        if self.press.as_ref().is_some_and(|p| p.sid == id) {
            self.st.seek = None;
        }
    }
    /// закрытие давно должно было доиграть, а ответа на кадр всё нет: поверхность не видна
    /// (закрыта окном или ушла со столом). Убираем, иначе она всплывёт полурассыпанной
    pub fn reap_closing(&mut self) {
        let limit = std::time::Duration::from_secs_f32(1.5 * self.st.set.anim_speed.max(1.0));
        self.folder_watch();
        self.folder_reap(limit);
        let stuck: Vec<u32> = self
            .surfs
            .iter()
            .filter(|(_, s)| s.closing && s.born.elapsed() > limit)
            .map(|(id, _)| *id)
            .collect();
        for id in stuck {
            self.destroy(id);
        }
    }

    pub fn close_kind(&mut self, k: &SKind) {
        for id in self.find(k) {
            self.close(id);
        }
    }

    pub fn ensure_output_surfaces(&mut self) {
        let names = self.output_names();
        #[cfg(feature = "umbriel")]
        self.st.wm.follow_output_focus(&names);
        let mut sorted = names.clone();
        sorted.sort();
        if self.st.wall_output_names != sorted {
            self.st.wall_output_names = sorted;
            self.dirty(&SKind::Settings);
        }
        // Не удаляем сохранённые переопределения при отключении монитора.
        if !self.st.wall_edit_out.is_empty() && !names.contains(&self.st.wall_edit_out) {
            self.st.wall_edit_out.clear();
            self.st.field_focus = None;
            self.wall_field_sync();
        }
        if !self.st.fx_edit_out.is_empty() && !names.contains(&self.st.fx_edit_out) {
            self.st.fx_edit_out.clear();
            self.st.fx_hex.wipe();
            self.st.field_focus = None;
            self.fxprev_changed();
        }
        self.st
            .ws_anim
            .get_mut()
            .retain(|out, _| names.contains(out));
        // мониторы, которых больше нет
        let gone: Vec<u32> = self
            .surfs
            .iter()
            .filter(|(_, s)| s.layer.window().is_none() && !names.contains(&s.output))
            .map(|(i, _)| *i)
            .collect();
        for id in gone {
            self.destroy(id);
        }
        for n in names {
            if self.find_on(&SKind::Wall, &n).is_none() {
                // стол на слое обоев — выше обоев, только если создан после них
                for id in self.find(&SKind::Desk) {
                    self.destroy(id);
                }
                // кайма по краям — над обоями: тоже после них (sync_edge ниже)
                let edges: Vec<u32> = self
                    .surfs
                    .iter()
                    .filter(|(_, s)| {
                        s.output == n
                            && matches!(
                                s.kind,
                                SKind::Snow
                                    | SKind::Atmo
                                    | SKind::WallClock
                                    | SKind::WallObj
                            )
                    })
                    .map(|(i, _)| *i)
                    .collect();
                for id in edges {
                    self.destroy(id);
                }
                let id = self.mk(
                    SKind::Wall,
                    &n,
                    Layer::Background,
                    "hikari-wall",
                    Anchor::all(),
                    (0, 0),
                    (0, 0, 0, 0),
                    -1,
                    KeyboardInteractivity::None,
                );
                // мышь сквозь обои: щёлкать на них нечего, а вход и выход курсора перерисовывали
                // бы всю картинку
                if let Some(s) = self.surfs.get_mut(&id) {
                    s.input = Some(vec![]);
                    if self.wall_initialising {
                        s.wall_startup = crate::wall::StartupReveal::Armed;
                    }
                }
            }
        }
        // Пересчитать также при отключении монитора или смене разрешения.
        self.sync_wall();
        self.fxprev_changed();
        self.sync_bar_outputs();
        // монитор сменил размер: ширина бара в процентах — от новой
        self.sync_bar();
        self.sync_widgets();
        self.sync_snow();
        self.sync_atmo();
        self.sync_desk();
        self.sync_dock();
        self.sync_lock_surfs();
    }

    pub fn toggle_bar(&mut self) {
        self.st.bar_hidden = !self.st.bar_hidden;
        if self.st.bar_hidden {
            for id in self.find(&SKind::Bar) {
                self.destroy(id);
            }
        }
        self.ensure_output_surfaces();
    }

    pub fn close_all(&mut self) {
        self.close_modal();
        self.close_popup();
        self.close_menu();
    }
}
