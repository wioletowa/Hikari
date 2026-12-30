// Действия панелей шелла. Сам немедленный UI (кнопки, поля, зоны) — общий, в hikari-px:
// им же рисуют файловый менеджер и диалоги.

pub use hikari_px::ui::{Cur, Field, Tone};

pub type Ui<'a, 'b> = hikari_px::ui::Ui<'a, 'b, Act>;
pub type Zone = hikari_px::ui::Zone<Act>;

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// полоса прокрутки (bars.rs)
    Roll(crate::bars::Bar),
    #[cfg(all(feature = "connect-preview", target_os = "linux"))]
    Connect(crate::connect_ui::Action),
    OpenFlow,
    FlowBarRun(u32),
    FlowBarSettings,
    Flow(crate::flow_ui::UiAct),
    /// вкладка «звук»
    Sound(crate::soundtab::SndAct),
    /// глушит клики (фон панели)
    Block,
    /// кнопка оверлея скриншота (snap.rs): инструмент, цвет, толщина, действие
    SnapBtn(&'static str),
    /// редактор тулбара скриншотилки: фишка (тащить, щёлкнуть), вкл/выкл из вкладки плагинов, сброс
    SnapSlot(&'static str),
    SnapSlotPlace(&'static str),
    SnapSlotReset,
    RecordStop,
    CloseModal,
    // бар
    Launcher,
    /// всплывашка батареи: предел заряда, %
    BatLimit(u8),
    Power,
    Settings,
    Ws(u64),
    Task(u64),
    Tray(String),
    Kb,
    Popup(&'static str),
    // питание
    PowerDo(usize),
    /// лаунчер: строка списка и сам список (колесо)
    LaunchRow(String),
    EmojiCell(usize),
    /// строка недавних под поиском
    EmojiRecent(usize),
    /// категория эмодзи (номер в emoji::CATS)
    EmojiCat(usize),
    EmojiGrid,
    LaunchList,
    /// шапка лаунчера: тащить окно, двойной щелчок — в центр
    LaunchDrag,
    /// буфер обмена: карточка (скопировать), список (колесо), закрепить, удалить, кнопки панели
    ClipCard(usize),
    ClipList,
    ClipPin(usize),
    ClipDel(usize),
    ClipSettings,
    ClipPrivate,
    ClipPinOnly,
    ClipClear,
    /// вкладка «лаунчер»: переключатель в секции настроек launcher (секция, ключ; по умолчанию вкл.)
    LaunchOpt(&'static str, &'static str),
    /// вкладка «лаунчер»: подвкладка, число (путь, шаг), убрать валюту, сервис перевода вкл/выкл
    /// и сдвиг в очереди, кнопка
    LaunchTab(&'static str),
    LaunchNum(&'static str, i32),
    LaunchCurDel(usize),
    LaunchSvcOn(usize),
    LaunchSvcMove(usize, i32),
    LaunchDo(&'static str),
    /// замок, сон из плитки островка (power.rs sys_action)
    ISys(&'static str),
    // островок (island.rs): режим бара и вид; редактор — плитки, фишки свёрнутого, события
    /// шестерёнка раскрытого островка: настройки на вкладке «бар»
    IslSettings,
    /// плитка на весь островок и обратно
    IslBig(&'static str),
    IslBack,
    /// окно из значка полосы раскрытого (обои, Wallhaven, скрытые окна) — посередине
    IslOpen(&'static str),
    /// стрелка трея в полосе раскрытого: список программ меню
    IslTray,
    /// большой вид нагрузки: система ↔ вентилятор
    IslFanView,
    /// ползунки островка в ширину: громкость и яркость
    IslVol,
    IslBright,
    IslHang(bool),
    IslTile(usize),
    IslSize(usize),
    IslNew(&'static str),
    IslDel(usize),
    IslGear(usize),
    IslOpt(usize, &'static str),
    IslClose,
    IslMod(usize),
    IslModNew(&'static str),
    IslModDel(usize),
    IslModAdd,
    IslEvent(&'static str),
    /// слоты полосы раскрытого: сторона (0 — слева, 1 — справа), что поставить, какой убрать
    IslSlotAdd(usize),
    IslSlotNew(usize, &'static str),
    IslSlotDel(usize, usize),
    // настройки
    STab(&'static str),
    Config(&'static str),
    /// «новое»: ссылка журнала (адрес), выбранный релиз, фильтр по виду строк, ответ на «добавить модуль в бар?»
    NewsLink(&'static str),
    NewsPick(usize),
    NewsAll,
    NewsKind(crate::news::Kind),
    NewsAsk(bool),
    /// сценка полки в настройках: слайд назад (-1) или вперёд (1)
    Fan(crate::shelf::FanAct),
    /// «обновление»: команда, модуль сборки, компоновщик, лог (колесо)
    Upd(&'static str),
    UpdMod(&'static str),
    UpdWm(&'static str),
    UpdLog,
    /// «о шелле»: лог в буфер обмена
    CopyLog,
    /// колесо над содержимым вкладки и над списком вкладок
    SScroll,
    SSideScroll,
    SSearchHit(usize),
    SPreset(usize),
    /// вкладка цвета: акцент — i-й цвет обоев
    SWallPick(usize, u64),
    SBool(&'static str),
    SNotifPos(&'static str),
    SNotifMode(crate::notif::Mode),
    SDockShape(&'static str),
    SDockMark(Option<&'static str>),
    /// значение из списка плиткой, тем же путём, что и выпадающий список: (ключ, значение)
    SPick(&'static str, &'static str),
    /// выпадающий список (dropdown.rs): открыть по ключу, выбрать значение, закрыть, листать
    Drop(&'static str),
    DropPick(String),
    DropClose,
    DropScroll,
    /// настройки → уведомления: отвечает ли OSD на это (notif::OSD_KINDS)
    SOsd(&'static str),
    /// формат конвертации полки: предлагать или нет
    ShelfFormat(&'static str),
    /// шрифт шелла из списка ("" — Tiny5, "sans" — системный); колесо над списком
    SFont(String),
    /// открыть список шрифтов: font_shell или font_widgets
    SFontOpen(&'static str),
    SFontScroll,
    /// настройки → цвет → программы: красить ли эту программу (recolor::APPS)
    SThemeApp(&'static str),
    SSlider(&'static str, f32, f32, i32),
    SCycle(&'static str),
    SGame(String),
    /// число в пикселях (config::NUMS): на шаг вниз (-1) или вверх (+1); колесо — тоже
    SNum(&'static str, i32),
    /// вкладка «обои» (wall.rs)
    SWall(&'static str),
    /// выбор обоев (walls.rs): клетка, колесо над сеткой, назад
    WallPick(usize),
    WallsScroll,
    /// вкладка окна обоев: Wallhaven или свои
    WallsWeb(bool),
    WallsBack,
    WallsUp,
    WallsHere,
    WallsSort,
    /// модуль бара во вкладке «бар»: тащить (сторона, индекс), новый, убрать
    SModDrag(usize, usize),
    SModNew(String),
    /// вкладка зоны в «модулях бара»
    SBarZone(usize),
    /// вкладка «бар»: скрыть модуль в баре, его настройки, сбросить колонку, «добавить» в колонку,
    /// закрыть окошко
    SModHide(String),
    SBarSepToggle(usize, usize),
    SModGear(String, usize),
    SBarReset(usize),
    SBarAdd(usize),
    NightToggle,
    Caffeine,
    PowerProfile(&'static str),
    /// бар под модулями (ПКМ — панель управления)
    BarBg,
    /// модуль «обои»: выбор обоев у курсора
    BarWalls,
    /// панель управления: ползунки громкости и яркости (вертикальные), плитка
    CtlVol,
    CtlBright,
    /// шестерёнка панели: открыть настройки или перевести на них фокус
    CtlSettings,
    CtlTile(String),
    CtlWall,
    /// вкладка панели управления
    CtlTab(&'static str),
    /// новая панель управления и правка её плиток
    Ctl(crate::ctlpanel::CtlAct),
    ScreenTimeRange(usize),
    /// вкладка «экранное время»: открыть день, листать месяцы
    ScreenTimeDay(i32),
    ScreenTimeMonth(i32),
    /// вкладка погоды без города: открыть настройки на нём
    CtlWeatherSet,
    /// калькулятор: кнопка, строка истории (её ответ — в выражение), очистить историю, колесо над ней
    CalcKey(&'static str),
    CalcHist(usize),
    CalcClear,
    CalcList,
    /// щель в выражении: курсор ввода туда (сколько знаков за ним)
    CalcCaret(usize),
    /// большой эквалайзер вкладки музыки: следующий стиль
    CtlViz,
    /// рабочий стол: значок (имя в папке) и пустое место
    DeskItem(String),
    DeskBg,
    /// закрыть окно «свойства»
    InfoClose,
    /// таймер: колесо над кольцом, запустить/пауза, сбросить
    /// список уведомлений во всплывашке календаря: колесо листает
    NotifList,
    /// вкладка «часы»: кольцо таймера (колесо, тянуть, двойной щелчок — вписать), секундомер:
    /// старт-пауза, круг-сброс
    WatchTime,
    SwGo,
    SwLap,
    TimerGo(u32),
    TimerReset(u32),
    /// настройки виджета-таймера: громкость сигнала (ползунок) и «прослушать»
    /// задачи (jobs.rs): щелчок по строке, к окну, стоп, папка скачанного, убрать
    /// законченное, очистить законченные, убрать таймер
    JobRow(String),
    JobFocus(String),
    JobStop(String),
    JobOpen(String),
    JobDismiss(String),
    JobsClear,
    JobTimerDel(u32),
    /// заметки: тело (двойной щелчок — правка, колесо — листать) и квадратик дела в строке
    NotesBody(u32),
    NotesCheck(u32, usize),
    /// всплывашка вентилятора: шкала C · A · 0…7 · F (тянуть или щёлкать)
    FanLevel,
    /// Wallhaven: искать, категория, чистота, порядок, «от/ровно», страница, картинка
    WhSearch,
    WhCat(usize),
    WhPurity(usize),
    WhOrder,
    WhExact,
    WhPage(i32),
    WhPick(String),
    /// свернуть большой просмотр обоев
    WallBigClose,
    /// раскрыть отбор Wallhaven
    WhTune,
    /// настройки → бар: плитка панели управления вкл/выкл
    /// плитка панели во вкладке: (номер места или с полки, ключ)
    /// индикатор приватности в баре: «mic», «screen», «cam» (наведение — кто)
    Privacy(&'static str),
    ReplySend,
    SModDel(usize, usize),
    /// свой шаблон программ: ✕ — спросить, «да» — в корзину (tmpltab.rs)
    STmplDel(usize),
    STmplTrash(usize),
    /// добавленный шаблон ждёт: включить или убрать (tmpltab.rs)
    STmplEnable(usize),
    STmplDrop(usize),
    SEdit,
    SField(&'static str),
    // меню
    Menu(usize),
    /// вариант в строке меню: строка, вариант
    MenuChip(usize, usize),
    MenuBack,
    // всплывашки
    CalMonth(i32),
    /// календарь всплывашки: выбрать день (номер дня от 1970-01-01), повторно — снять
    CalDay(i64),
    VolSlider,
    VolMute,
    Sink(String),
    /// разъём выхода (выход, разъём): колонки или наушники одной карты
    SinkPort(String, String),
    /// микрофон по умолчанию (всплывашка звука, #10)
    Source(String),
    MicSlider,
    MicMute,
    AppVol(u32),
    AppMute(u32),
    MediaPlay,
    Photo(u32),
    PhotoRemove(u32, String),
    WidgetMusicPage(u32, u8),
    WidgetMusicScroll(u32),
    WidgetMusicToggle(u32, u8),
    /// обложка карточки музыки: щелчок — пауза, колесо — трек
    Vinyl,
    /// плагины (plugins.rs): модуль бара, виджет, вкладка
    PlugBar(String),
    PlugWidget(String),
    PlugToggle(String),
    PlugRetry(String),
    /// дать или забрать разрешение (plugbox::PERMS)
    PlugGrant(String, &'static str),
    /// раскрыть настройки плагина
    PlugOpen(String),
    /// место модуля в баре: 0 нет, 1 слева, 2 по центру, 3 справа
    PlugPlace(String, u8),
    /// элемент интерфейса плагина (plugui.rs): чей, id, что с ним сделали
    PlugUi(String, String, crate::plugui::Val),
    PlugSlide(String, String),
    PlugInput(String, String),
    /// плитка плагина в панели управления
    PlugTile(String),
    PlugBarPlace(String),
    PlugWidgetAdd(String),
    PlugParam(String, String),
    PlugField(String, String),
    PlugDir,
    MediaRepeat,
    MediaShuffle,
    MediaNext,
    MediaPrev,
    /// перемотка по полосе позиции (тянуть; сама перемотка — при отпускании)
    MediaSeek,
    /// вид всплывашки музыки — следующий (#13)
    /// шапка всплывашки музыки: другой плеер (#24)
    MediaPlayer,
    /// окно показанного плеера — в фокус (обложка в плашке обзора)
    Wifi(bool),
    WifiNet(String),
    WifiRescan,
    WifiQr,
    NetEditor,
    BtPower(bool),
    BtDev(String),
    /// строка устройства: раскрыть кнопки (подключить, доверие, забыть)
    BtOpen(String),
    BtTrust(String),
    /// «подключать доверенные при включении Bluetooth»
    BtConnectOn,
    /// пустое место колонки устройств (true — «мои»): щелчок сворачивает, колесо листает
    BtList(bool),
    BtForget(String),
    BtScan,
    BakRestore(String),
    BakDel(String),
    /// полный менеджер bluetooth (blueman или bluetoothctl в терминале)
    BtManager,
    Dnd,
    NotifClear,
    NotifClearApp(String),
    NotifDismissStack(String),
    NotifMuteApp(String),
    NotifStackOpen(String),
    NotifStackMenu(String),
    NotifDel(u32),
    NotifAct(u32, String),
    NotifClick(u32),
    /// всплывашка звука: вкладка «звук»
    SoundTab,
    SysMon,
    /// заголовок окна настроек: тянуть — окно едет
    MDrag,
    // виджеты
    WDrag(u32),
    /// Середина стороны рамки: слева, сверху, справа, снизу.
    WResize(u32, u8),
    /// панель виджета: поле и значение (menu::MAct::Widget)
    WSet(u32, &'static str, &'static str),
    WFontFocus,
    WFont(u32, String),
    WidgetGridPreset(crate::widget_layout::Preset),
    WDel(u32),
    WMenu(u32),
    EditDone,
    /// редактор виджетов: пустое место стола
    EditDesk,
    /// вид в списке (None — назад к списку), вкладка плагинов, виджет из списка: его тащат на стол
    EditGroup(Option<usize>),
    EditPlugins(bool),
    EditNew(usize),
    /// прозрачный слой стола без значков (зажатие открывает редактор)
    DeskHold,
    /// папка приложений: раскрыть, запустить из закрытой, закрыть, приложение внутри
    FolderOpen(u32),
    FolderRun(u32, usize),
    FolderClose,
    FolderApp(usize),
    /// ручка панели редактора: тащить её по экрану
    EditBarDrag,
    DockItem(usize),
    DockLauncher,
    DockTrash,
    LockField,
    /// кнопка в поле пароля: войти
    LockGo,
}

impl Act {
    pub fn is_drag(&self) -> bool {
        matches!(
            self,
            Act::SSlider(..)
                | Act::Roll(_)
                | Act::PlugSlide(..)
                | Act::Ctl(crate::ctlpanel::CtlAct::Move(_) | crate::ctlpanel::CtlAct::Slide(_) | crate::ctlpanel::CtlAct::OsdPlace)
                | Act::CtlVol
                | Act::CtlBright
                | Act::FanLevel
                | Act::VolSlider
                | Act::MicSlider
                | Act::AppVol(_)
                | Act::Sound(crate::soundtab::SndAct::Vol(..) | crate::soundtab::SndAct::AppVol(..) | crate::soundtab::SndAct::EqBand(_))
                | Act::MediaSeek
                | Act::MDrag
                | Act::WDrag(_)
                | Act::EditNew(_)
                | Act::FolderApp(_)
                | Act::WResize(..)
                | Act::SModDrag(..)
                | Act::SModNew(_)
                | Act::SnapSlot(_)
                | Act::IslVol
                | Act::IslBright
                | Act::IslTile(_)
                | Act::IslSize(_)
                | Act::IslNew(_)
                | Act::IslMod(_)
                | Act::DeskItem(_)
                | Act::DeskBg
                | Act::DockItem(_)
                | Act::WatchTime
                | Act::LaunchDrag
        )
    }
}

impl hikari_px::ui::Action for Act {
    fn block() -> Self {
        Act::Block
    }
}
