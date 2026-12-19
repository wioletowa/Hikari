# hikari

Пиксельный шелл для niri в одном бинарнике, основан на [yami](https://github.com/Trendorin/yami).

## Установка

```sh
git clone https://github.com/wioletowa/Hikari hikari
cd hikari
./install.sh --desktop --privacy   # ядро и выбранные модули, в ~/.local/bin
```

Без флагов собирается только ядро. `./install.sh --all` — все модули, `--prefix DIR` — другая
папка, `--no-install` — только собрать. Без скрипта то же самое:
`cargo build --release --features desktop,privacy` (все — `--features full`).

Что делает скрипт после сборки:

- кладёт бинарник в `~/.local/bin` — заменой файла, так что работающий шелл не падает;
- ставит значок `hikari` и ярлык `hikari.desktop` в `~/.local/share`: из лаунчера
  `hikari` запускает шелл, а если он уже работает — открывает настройки, второй не стартует;
- запускает шелл в фоне: работающий перезапускается на месте (в игре или полноэкранном окне —
  нет, тогда `hikari restart --force`), не запущенный стартует через `setsid`, без терминала.

Автозапуск при входе — за niri (`spawn-at-startup` ниже), в его конфиг скрипт не пишет.

## Модули

| флаг | фича | что даёт |
|---|---|---|
| `--fan` | `fan` | вентилятор thfn-gtk |
| `--wallhaven` | `wallhaven` | поиск и загрузка обоев с wallhaven.cc |
| `--desktop` | `desktop` | рабочий стол |
| `--recolor` | `recolor` | значки папок цвета акцента (Papirus, Neuwaita) |
| `--privacy` | `privacy` | Приватность окон при демонстрации экрана |
| `--weather` | `weather` | эффекты обоев: погода (снег, дождь, гроза, туман, свет), часы за объектом, вырезка объектов нейросетью (нужен onnxruntime) |
| `--visualizer` | `visualizer` | пиксельный визуализатор звука по краям экрана |
| `--launcher` | `launcher` | встроенный лаунчер: приложения, калькулятор, курсы и единицы, перевод (бывший dart) |
| `--clipboard` | `clipboard` | история буфера обмена: текст, код, цвета, картинки, файлы, закрепления, приват режим (бывший Vortex) |
| `--snap` | `snap` | скриншоты: область с разметкой, окно с рамкой и тенью, монитор, текст и QR (бывший ysnap) |

Что собрано — `hikari version` и настройки → «о шелле».

## sway, Hyprland, umbriel и labwc

По умолчанию шелл собирается под niri. Под другой компоновщик — флагом, вместе с любыми модулями:

| флаг | фича | компоновщик |
|---|---|---|
| `--sway` | `sway` | sway (i3-IPC, `$SWAYSOCK`) |
| `--hyprland` | `hyprland` | Hyprland (сокеты `$HYPRLAND_INSTANCE_SIGNATURE`) |
| `--umbriel` | `umbriel` | umbriel (`$UMBRIEL_SOCKET`) |
| `--labwc` | `labwc` | labwc ≥ 0.9 (протоколы Wayland, своего IPC нет) |

```sh
./install.sh --sway --all
```

Флаги взаимоисключающие. В такой сборке нет того, что умеет только niri: обзора, индикатора и цели
показа экрана, приватности окон (`--privacy` пропускается), рамок niri в перекраске. Свёрнутые окна
уходят в scratchpad (sway) или на спрятанный `special:hikari` (Hyprland), «развернуть» у sway — на весь
экран. Автозапуск — `exec hikari` в конфиге sway или `exec-once = hikari` у Hyprland.

umbriel умеет почти всё, что и niri: обзор, цель трансляции (`screencast-set-*`), приватность окон.
Отличия:

- свёрнутое окно — родное свёрнутое umbriel (он сворачивает только плавающие: плитка на это время
  становится плавающей); свёрнутое клавишей umbriel бар тоже прячет
- «скрыть из трансляции» прячет приложение окна в фокусе (прицела, как у niri, нет); правило
  `block_capture` прячет окно и из снимков экрана
- кто показывает экран, umbriel не говорит — в подсказке «через портал»
- шелл пишет рядом с `~/.config/umbriel/config.toml` свои файлы и подключает их в
  `[include.optional]`: `hikari-colors.toml` (перекраска → umbriel), `hikari-cursor.toml`,
  `hikari-hidden.toml`; перед первой правкой config.toml — копия `config.toml.hikari-bak`

Автозапуск — `autostart = ["hikari"]` в `[general]`, хоткеи — в `[keybinds]`:
`"Mod+D" = { action = "spawn hikari msg launcher", repeat = false }`.

У labwc своего IPC нет: шелл узнаёт окна по `wlr-foreign-toplevel-management` (заголовок, app-id,
фокус, свернуть, развернуть, закрыть), а столы — по `ext-workspace` (нужен labwc 0.9 или новее).
Отличия:

- протоколы не говорят, на каком столе окно: шелл помнит стол, где окно было в фокусе последним
- перенести окно на другой стол, сделать плавающим, переключить раскладку клавиатуры из шелла нельзя
- свёрнутое окно — родное свёрнутое labwc
- курсор шелл пишет в `~/.config/labwc/environment` (`XCURSOR_THEME`, `XCURSOR_SIZE`), он применится
  со следующим входом в labwc
- app-id окна (для правил и закреплённых) удобно смотреть через `lswt`
- «выйти из сеанса» в лаунчере — `labwc --exit`

Автозапуск — строка `hikari &` в `~/.config/labwc/autostart`.

В `~/.config/niri/config.kdl`:

```kdl
spawn-at-startup "hikari"

binds {
    Mod+S      { spawn "hikari" "msg" "settings"; }
    Mod+Escape { spawn "hikari" "msg" "power"; }
    Mod+L      { spawn "hikari" "msg" "lock"; }
}
```

С `--clipboard` — история буфера (`Mod+Shift+V`) и пауза записи, например перед паролями:

```kdl
binds {
    Mod+Shift+V      { spawn "hikari" "clipboard"; }
    Mod+Shift+Ctrl+V { spawn "hikari" "clipboard" "private"; }
}
```

История — в `~/.local/share/hikari/clipboard`; при первом запуске туда переносится история
Vortex (нужен `sqlite3`). Сам Vortex после этого не нужен: уберите его `spawn-at-startup` и бинд.

С `--snap` — скриншоты (нужен `wl-copy`; по желанию `tesseract`, `zbarimg`, `zenity` или `kdialog`):

```kdl
binds {
    Print      { spawn "hikari" "snap"; }            // область с разметкой
    Alt+Print  { spawn "hikari" "snap" "window"; }   // окно в фокусе с рамкой и тенью
    Ctrl+Print { spawn "hikari" "snap" "screen"; }   // монитор в фокусе
}
```

Enter — готово · Esc — выйти · пробел — лупа · 1–8 — инструменты · колесо — толщина · Tab — режим ·
Ctrl+Z / Ctrl+Shift+Z — отменить / вернуть · Ctrl+C — в буфер · Ctrl+S — сохранить как…
Настройки — вкладка «скриншоты»; при первом запуске туда переносится `~/.config/ysnap.json`.
Снимок окна с украшениями niri есть только в сборке под niri; у остальных компоновщиков —
область и монитор.

С `--visualizer` кайма по краям лежит над обоями, и в обзоре обе остаются на месте во весь экран —
если пустить их в фон обзора (столы при этом прозрачные):

```kdl
layout {
    background-color "transparent"
}
layer-rule {
    match namespace="^hikari-(wall|edge)$"
    place-within-backdrop true
}
```

## Кофеин и размер шрифта

ПКМ по пустому месту бара открывает панель управления. Кнопка «кофеин» рядом со временем
работы системы временно отключает автоблокировку и гашение экрана в шелле. Шелл также
просит компоновщик Wayland и logind не переводить систему в простой. Доступность этих
механизмов зависит от окружения. Вручную заблокировать экран или отправить компьютер
в сон можно по-прежнему. Повторный щелчок или выход из шелла выключает режим.

В настройки бара можно добавить модуль «кофеин» (`caffeine`). Та же команда для клавиши —
`hikari msg caffeine`.

Настройки → «шрифты и значки» → «размер шрифта» меняют основной текст интерфейса
от 12 до 20 логических пикселей (по умолчанию 16). Пример для командной строки —
`hikari config set fontSize 18`. У крупных часов и заголовков свои размеры.

## Питание, игры и лаунчер

- По щелчку на батарее можно выбрать профиль питания. Шелл показывает доступные
  режимы из power-profiles-daemon или совместимой службы, например tuned-ppd.
- Настройки → «игры» позволяют отметить приложения из списка .desktop
  (`gameDesktops`). Учитываются ID файла и StartupWMClass. В поле `gameApps`
  по-прежнему можно задать свои app-id и шаблоны.
- В настройках встроенного лаунчера выбери список или сетку (`launcher.view.style`
  принимает `list` и `grid`) и включи или скрой описания (`launcher.view.descriptions`).
  В сетке пустой запрос показывает все приложения. Стрелки перемещают выбор,
  Enter запускает приложение. Смешанные результаты и команды показываются списком.

## Цвета рамок Hyprland

В сборке `--hyprland` открой «Тема и цвет» → «Программы» и включи Hyprland.
Активная рамка получит акцент палитры, остальные — цвет границ. Hikari меняет
параметры работающего компоновщика через IPC и повторяет настройку после
перечитывания конфигурации. Ryoku и дополнительные файлы не нужны.

При выключении hikari возвращает запомненные цвета и градиенты только у тех
рамок, которые всё ещё окрашены им. Если получить исходное значение не удалось,
соответствующая рамка останется без изменений.

## Цвета Ghostty

В «Тема и цвет» → «Программы» включи Ghostty. Шелл подключает `hikari-colors.ghostty`
через [config-file](https://ghostty.org/docs/config/reference#config-file) в
`$XDG_CONFIG_HOME/ghostty/config.ghostty` или в существующем `ghostty/config`.
При отключении убирает подключение и свой файл. Если терминал не перечитал цвета
автоматически, нажми `Ctrl+Shift+,` (стандартная комбинация Ghostty в Linux).

## Подсветка и тачпад в OSD

Яркость экрана и подсветка клавиатуры показываются отдельными шкалами. Шелл
следит за уровнями в `/sys/class/backlight` и `/sys/class/leds` (`kbd_backlight`,
`kbd_zoned_backlight-*`), поэтому сочетание клавиш может быть любым. Если клавиатура
меняет подсветку только внутри устройства и не сообщает уровень Linux, шкалы не будет.
В существующем конфиге включи «подсветка клавиш» в настройках OSD или в событиях
островка (`kbd` в `osdKinds` или `islandEvents`). По умолчанию OSD появляется внизу.

После переключения тачпада скрипт или компоновщик может передать новое состояние
командой `hikari msg touchpad on` или `hikari msg touchpad off`. Команда
показывает состояние. Переключение устройства выполняет сам скрипт или компоновщик.
В существующем конфиге включи «тачпад» в настройках OSD или в событиях островка.

Все команды: `hikari help`.

MIT, шрифты — OFL (`fonts/`).

### Local lyrics in the dynamic island (opt-in)

With the island enabled, set `"islandLyricsDir": "/absolute/path/to/lyrics"` in
`~/.config/hikari/settings.json`. Add a UTF-8 LRC named exactly
`Artist - Title.lrc` (or `Title.lrc` when the player has no artist). For example:

```text
[00:03.10] First timed line
[00:07.500] Second timed line
[00:11.00]
```

For optional online lookup, set `"islandLyricsOnline": true` (off by default).
If there is no local LRC for a playing track, Hikari sends its title and artist
to [LRCLIB](https://lrclib.net/docs), without login or playback history. It uses
local MPRIS metadata to identify supported music players and services, including
Spotify, SoundCloud and YouTube Music. Regular YouTube videos and unsupported
browser sources do not trigger lookup. Browser playback can be classified only
when it publishes an identifiable source. URLs and player IDs are not sent to
LRCLIB. A synchronized result must exist in the catalog; remixes and rarities
may not match. Up to 12 results and 192 KiB of lyrics are cached in RAM only.
Offline mode and unmatched tracks fall back to the standard island.

Hikari uses its existing MPRIS player and playback clock;
players without usable track IDs or position are unsupported. Pausing, locking,
opening the island, and normal temporary island events take precedence. No LRC
or no active cue falls back to the usual island. Clear the setting to disable it.
If you edit the LRC during playback, switch tracks to reload it.

### Collapsed island pages (optional)

Set `"barIsland": true` and `"islandPageSwipe": true` in the Hikari settings
JSON to use horizontal two-finger scrolling or a horizontal wheel/tilt on
the ordinary clickable area of the **collapsed** island. The default page is
your existing modules/clock strip, followed by lyrics when a timed line is
resolved, and a compact player when a track is playing or paused. Click still
opens the island; module clicks, workspace and vertical scrolling, expanded
tile interactions, and temporary events keep their usual behavior. The
selection is in-memory only. Disable `islandPageSwipe` to restore the previous
behavior (including automatic lyrics when configured).


### Lyrics display

Under Bar → Lyrics, choose a layout (Line, Scroll, Word by word), then toggle
letter highlighting independently. Adjust the timing slider if the words are
consistently late or early (+ shows them earlier). Scroll only moves overflowing text and
respects disabled animations. The width slider limits the rendered text, and
online lookup is a separate, opt-in toggle. Ordinary line-synced lyrics
estimate word timing; Enhanced LRC inline `<mm:ss.xx>` tags use exact times.

### Wallpaper picker layouts

The same `hikari msg walls` command (including an existing shortcut) opens the
saved layout. Choose **Grid**, **Mosaic**, or **Search cards** under
Settings → Wallpapers. Grid is the default; Mosaic shows two tight rows
of unlabeled thumbnails, while Search cards show four named previews at a time
and filter filenames in the current folder. Tab or Up/Down selects results; Enter opens a folder or applies the selected wallpaper, and Esc clears a nonempty query before closing. The query is temporary. File
activation and the wallpaper store are unchanged.

Mosaic opens as a view of the Dynamic Island when its bar is visible; otherwise
it uses the regular picker. Search cards keep the backdrop separate from the
picker. If Hyprland applies a global layer-slide animation, use a scoped Lua
layer rule to keep Hikari's own transitions without changing other layers:

```lua
hl.layer_rule({
  match = { namespace = "^hikari-(dim|walls|island)$" },
  no_anim = true,
})
```

Hikari doesn't change compositor rules itself.
