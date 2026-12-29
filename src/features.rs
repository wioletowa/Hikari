// Модули, что собираются по выбору (cargo features, install.sh --fan --wallhaven …). Без фичи модуль
// выключен во всех входах: в баре, всплывашках, настройках, командах, нитях — его код недостижим, и
// компилятор (LTO) его выбрасывает из бинарника.

/// вентилятор ThinkPad (thfn-gtk): модуль бара и всплывашка
pub const FAN: bool = cfg!(feature = "fan");
/// Wallhaven: модуль бара, поиск и загрузка обоев
pub const WALLHAVEN: bool = cfg!(feature = "wallhaven");
/// рабочий стол: значки ~/Desktop, перетаскивание, буфер обмена файлов
pub const DESKTOP: bool = cfg!(feature = "desktop");
/// перекраска значков папок в акцент
pub const RECOLOR: bool = cfg!(feature = "recolor");
/// компоновщик (wm/): sway, Hyprland и umbriel — по фиче, иначе niri
pub const SWAY: bool = cfg!(feature = "sway");
pub const HYPRLAND: bool = cfg!(feature = "hyprland");
pub const UMBRIEL: bool = cfg!(feature = "umbriel");
pub const LABWC: bool = cfg!(feature = "labwc");
pub const NIRI: bool = !SWAY && !HYPRLAND && !UMBRIEL && !LABWC;
/// компоновщик присылает окна целиком: фокус, размеры, полный экран
pub const WINDOWS: bool = NIRI || UMBRIEL;
/// запись экрана (record.rs): скриншотилка и портал, который называет монитор
pub const RECORD: bool = SNAP && (NIRI || UMBRIEL);
/// эффекты обоев (wallfx.rs): осадки, туман, свет, часы за объектом, вырезка нейросетью (onnxruntime)
pub const WEATHER: bool = cfg!(feature = "weather");
/// встроенный лаунчер (launcher.rs): приложения, калькулятор, курсы, перевод
pub const LAUNCHER: bool = cfg!(feature = "launcher");
/// менеджер буфера обмена (clipboard.rs, бывший Vortex): история, закрепления, приват режим
pub const CLIPBOARD: bool = cfg!(feature = "clipboard");
/// скриншотилка (snap.rs, бывший ysnap): область, окно, экран, разметка, текст и QR
pub const SNAP: bool = cfg!(feature = "snap");

/// модуль бара собран
pub fn module_on(id: &str) -> bool {
    match id {
        "fan" => FAN,
        "wallhaven" => WALLHAVEN,
        _ => true,
    }
}

/// вид всплывашки собран
pub fn popup_on(kind: &str) -> bool {
    match kind {
        "fan" => FAN,
        "wallhaven" => WALLHAVEN,
        _ => true,
    }
}

/// собранные модули — для «о шелле» и `hikari version`
pub fn list() -> Vec<&'static str> {
    [
        ("sway", SWAY),
        ("hyprland", HYPRLAND),
        ("umbriel", UMBRIEL),
        ("labwc", LABWC),
        ("fan", FAN),
        ("wallhaven", WALLHAVEN),
        ("desktop", DESKTOP),
        ("recolor", RECOLOR),
        ("weather", WEATHER),
        ("launcher", LAUNCHER),
        ("clipboard", CLIPBOARD),
        ("snap", SNAP),
    ]
    .into_iter()
    .filter(|m| m.1)
    .map(|m| m.0)
    .collect()
}
