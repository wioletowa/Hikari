# Что нового · What's new

<!--
Журнал вшит в шелл (src/news.rs) и показан в настройках: «о шелле → что нового».
  ## 1.0.0 — 2026-12-14          — релиз (новые сверху)
  ### Бар · Bar                  — раздел: русское · английское (в шелле не показан)
  - ru: текст | en: text         — новое
  - ~ ru: текст | en: text       — стало иначе
  - ! ru: текст | en: text       — исправлено
Начало строки до «: », «. », « — » или «; » в шелле жирное, `код` — цветной.
Ссылка: [слово](адрес) — видно только подчёркнутое слово, при наведении подсказка «куда
ведёт». Адреса — таблица TARGETS в src/news.rs.
-->

## 1.0.3 — 2027-01-01

### Рабочий стол и бар · Desktop and bar
- ru: [Погода](bar.weather): виджет на стол, модуль бара с прогнозом, плитка панели управления и строка на экране блокировки — укажи свой город | en: [Weather](bar.weather): a desktop widget, a bar module with a forecast, a control panel tile and a line on the lock screen — just set your city
- ru: Док: карточки открытых окон над значком под курсором | en: Dock: cards of open windows above the icon under the cursor
- ~ ru: [Карман](bar.shelf): открывается и из середины левого или правого края, там карты лежат компактной стопкой, а место выбирают на мини-экране | en: [Pocket](bar.shelf): also opens from the middle of the left or right edge, where cards sit in a compact stack; pick the place on a mini screen
- ~ ru: Редактор виджетов: бар и док уезжают за край и выезжают обратно, а окна плавно растворяются | en: Widget editor: the bar and dock slide off the edge and back, and windows fade smoothly
- ~ ru: Раскладка в баре: одна ширина для всех языков, соседние модули не сдвигаются | en: Keyboard layout in the bar: one width for every language, so the modules next to it stay put

### Запись и скриншоты · Recording and screenshots
- ru: Запись экрана: пишет звук системы и микрофон, каждый можно отключить прямо во время записи | en: Screen recording: captures system sound and the microphone, and you can mute either while recording
- ru: Точка записи: маленькая, поверх экрана вместо таблетки в баре; наведи — раскроются время, звук и остановка. При записи всего экрана видна и на видео | en: Recording dot: a small one over the screen instead of the pill in the bar; hover it for the time, sound and stop. When recording the whole screen it shows in the video too
- ru: [Текст со снимка](tab.snap): читает PaddleOCR, модели качаются кнопкой в настройках; tesseract остался запасным | en: [Text from a screenshot](tab.snap): read by PaddleOCR, with models downloaded by a button in settings; tesseract stays as a fallback
- ~ ru: Окошко записи: выбор формата, звук системы, микрофон и кнопка «начать запись» | en: Recording popup: a choice of format, system sound, microphone and a "start recording" button
- ~ ru: Перевод на снимке: открывается сверху вниз, а не вразнобой | en: Translation on a screenshot: appears from top to bottom, not in random order

### Остальное · Everything else
- ~ ru: Настройки: окно помнит размер, который ты ему дал | en: Settings: the window remembers the size you gave it
- ! ru: Редактор виджетов: рамка стола не рябит, а выход больше не обрывается на полпути | en: Widget editor: the desktop frame no longer shimmers, and closing no longer cuts off halfway
- ! ru: Открытые настройки: после редактора виджетов остаются на своём столе и не забирают фокус | en: Open settings: stay on their own workspace after the widget editor and do not take focus
- ! ru: Карман: вторая копия карты не зависает при перетаскивании | en: Pocket: a second copy of the card no longer hangs while you drag it

## 1.0.2 — 2027-01-01

### Исправлено · Fixes
- ! ru: Сон и закрытая крышка: шелл больше не падает под замком, и после пробуждения виден экран с паролем, а не чернота с курсором | en: Sleep and a closed lid: the shell no longer crashes while locked, so you wake up to the password screen instead of black with a cursor
- ! ru: Калькулятор: процент после плюса и минуса берётся от числа слева — `129−5%` теперь 122.55 | en: Calculator: a percent after plus or minus is taken from the number on the left — `129−5%` is now 122.55
- ! ru: Режим питания: переключается из панели управления, а не только из окошка батареи | en: Power mode: switches from the control panel, not only from the battery popup
- ! ru: Панель управления: у нижнего бара плитки снова нажимаются после того, как открыл и закрыл окошко | en: Control panel: with a bottom bar the tiles respond again after you open and close a sheet
- ~ ru: Панель управления: плавно растёт и по высоте, если окошко выше неё, а у нижнего бара не подпрыгивает | en: Control panel: grows smoothly in height too when a sheet is taller, and no longer jumps with a bottom bar

## 1.0.1 — 2027-01-01

### Бар и панели · Bar and panels
- ru: Калькулятор вернулся: модуль бара и плитка панели управления, с вводом с клавиатуры и историей | en: The calculator is back: a bar module and a control panel tile, with keyboard input and history
- ru: Сеть: плитка и бар показывают LTE, 5G и кабель, а не только Wi-Fi; внутри — список подключений | en: Network: the tile and the bar show LTE, 5G and ethernet, not only Wi-Fi; inside is the list of connections
- ~ ru: Панель управления: сжимается на пустые ряды и столбцы и плавно расширяется под окошко | en: Control panel: shrinks over empty rows and columns and widens smoothly for a sheet
- ! ru: [Карман](bar.shelf): открывается из самого угла экрана, даже если там стоит бар | en: [Pocket](bar.shelf): opens from the very corner of the screen, even when the bar is there

### Уведомления и блокировка · Notifications and lock screen
- ru: [Уведомления](tab.notif): крестик у каждого чата в списке и на экране блокировки | en: [Notifications](tab.notif): a close button on every chat in the list and on the lock screen
- ! ru: Часы на экране блокировки и часы с засечками на столе: ночью 03:02, а не 3:02 | en: The lock screen clock and the serif desktop clock: 03:02 at night, not 3:02

### Остальное · Everything else
- ru: AppImage: закрепи запущенную программу в доке, и шелл сам сделает ей ярлык с именем и значком | en: AppImage: pin a running app to the dock and the shell makes a shortcut with its name and icon
- ru: Значки громкости и Wi-Fi: в баре показывают уровень — чем громче или сильнее сигнал, тем больше ярких дуг | en: Volume and Wi-Fi icons: show the level in the bar — the louder or stronger the signal, the more arcs light up
- ru: Шаблоны matugen: можно включить свой конфиг matugen, и он получит цвета шелла | en: matugen templates: turn on your own matugen config and it gets the shell's colours
- ~ ru: Память: в покое шелл возвращает её системе, а под полноэкранным окном не держит большую картинку обоев | en: Memory: when idle the shell gives it back to the system and keeps no large wallpaper picture under a fullscreen window
- ~ ru: Место на диске: если `/home` на отдельном разделе, считается он, а не корень | en: Disk space: if `/home` is a separate partition, it is measured instead of the root
- ~ ru: Панель управления: замок и шестерёнка в шапке поменялись местами | en: Control panel: the lock and the gear in the header have swapped places
- ! ru: Док: больше не принимает одну программу за другую из-за похожего имени окна | en: Dock: no longer mistakes one app for another because of a similar window name
- ! ru: Новые программы: появляются в доке со своим значком сразу, без перезапуска шелла | en: New apps: show up in the dock with their icon right away, without restarting the shell
- ! ru: Обновление из своей папки: больше не собирает вместо неё старую копию | en: Updating from your own folder: no longer builds an old copy instead of it
- ! ru: [Буфер обмена](tab.clipboard): положение «в центре» переведено на английский | en: [Clipboard](tab.clipboard): the "center" position is now translated

## 1.0.0 — 2026-12-30

### Главное · Highlights
- ru: Полный редизайн. Весь шелл нарисован заново в духе Nothing OS: гладкие формы, круглые плитки, спокойные тёмные и светлые цвета, один шрифт и ни одного пикселя | en: A full redesign. The whole shell is redrawn in the spirit of Nothing OS: smooth shapes, round tiles, calm dark and light colours, one font and not a single pixel
- ru: Новое [окно настроек](tab.color): всё по вкладкам, с поиском и живыми образцами | en: A new [settings window](tab.color): everything in tabs, with search and live previews
- ru: Экран блокировки: крупные часы из цвета обоев, аватар и живой ввод пароля. Esc отменяет проверку, если ошибся | en: Lock screen: a large clock tinted by the wallpaper, an avatar and a lively password field. Esc cancels the check if you mistyped
- ru: [Атмосфера обоев](tab.wallpaper): на столе картинка расплывается в мягкие пятна её цветов | en: [Wallpaper atmosphere](tab.wallpaper): on the desktop the picture melts into soft patches of its own colours

### Стол и виджеты · Desktop and widgets
- ru: Новый [редактор виджетов](tab.widgets): задержи кнопку мыши на столе, перетаскивай из списка и меняй размер за углы | en: A new [widget editor](tab.widgets): hold the mouse button on the desktop, drag widgets from the list and resize them by the corners
- ru: Новые виджеты. Папка приложений, визуализатор звука, часы с засечками, циферблат и плеер в нескольких видах | en: New widgets. An app folder, a sound visualizer, serif and dial clocks, and a player in several looks
- ru: [Эффекты обоев](tab.wallfx) сглажены: круглые снежинки, тонкие струи дождя, листья и лепестки | en: [Wallpaper effects](tab.wallfx) are smooth now: round snowflakes, thin rain, leaves and petals

### Бар и панели · Bar and panels
- ru: Панель управления плитками: Wi-Fi, Bluetooth, звук, яркость и питание. Плитки можно переставить и сменить им размер | en: A tiled control panel: Wi-Fi, Bluetooth, sound, brightness and power. Tiles can be moved and resized
- ru: [Карман](bar.shelf): файлы лежат веером карт в углу экрана, там же их можно сжать или сменить формат | en: [Pocket](bar.shelf): files sit as a fan of cards in the screen corner, where you can compress or convert them
- ru: [Уведомления](tab.notif): собраны рядом с календарём, а на сообщение можно ответить прямо в карточке | en: [Notifications](tab.notif): live next to the calendar, and you can reply to a message right in its card
- ru: Громкость и яркость на экране — [новые столбики](tab.osd) с живым динамиком и солнцем | en: On-screen volume and brightness are [new sliders](tab.osd) with a lively speaker and sun

### Инструменты · Tools
- ru: [Лаунчер](tab.launcher): сам переводит длинный текст и угадывает валюты с первых букв | en: The [launcher](tab.launcher): translates long text by itself and guesses currencies from the first letters
- ru: [Скриншоты](tab.snap) и [буфер обмена](tab.clipboard): новый вид в общем стиле | en: [Screenshots](tab.snap) and [clipboard](tab.clipboard): a new look to match the rest
- ru: [Автоматизация](tab.flow): читается как фраза: когда, если, сделать | en: [Automation](tab.flow): reads like a sentence: when, if, do
- ru: [Плагины](tab.plugins): работают в песочнице, и каждому доступно только то, что ты разрешил | en: [Plugins](tab.plugins): run in a sandbox, and each one gets only what you allow
- ru: umbriel: работают запись экрана, экранное время и снимок окна целиком | en: umbriel: screen recording, screen time and whole-window screenshots now work

## 2.2.0 — 2026-12-26

### Полка · Shelf
- ru: Новая [полка](bar.shelf) под баром: поднеси файл к бару — он растечётся вниз и подержит файл под рукой. Колесо листает, а чтобы забрать файл, потяни его вниз, в любое окно. Без мыши — «hikari msg shelf» | en: A new [shelf](bar.shelf) under the bar: drag a file to the bar and it flows down and keeps the file at hand. The wheel scrolls; to take a file out, pull it down into any window. Without a mouse: «hikari msg shelf»
- ru: Щелчок по файлу на полке выпускает капли форматов: видео, звук и картинки конвертируются на месте, а исходный файл остаётся. Нужны ffmpeg и ImageMagick | en: Click a file on the shelf to release drops with formats: video, sound and pictures are converted right there, and the original stays. Needs ffmpeg and ImageMagick
- ru: Картинку можно бросить на полку прямо из браузера: она скачается в «Загрузки» или в папку из настроек | en: Drop a picture on the shelf straight from the browser: it is saved to Downloads or to the folder from settings
- ru: Видео, снятые за сеанс, собираются на второй странице полки | en: Videos recorded this session are collected on the shelf's second page

### Бар и док · Bar and dock
- ! ru: Кнопка «стоп» записи экрана стоит в начале правой группы, и модули от неё больше не сдвигаются | en: The screen recording «stop» button sits at the start of the right group, so modules no longer shift
- ! ru: Бар, появившийся заново, больше не укорачивается из-за дока у соседнего края | en: A bar that reappears is no longer shortened by a dock at the adjacent edge

### Рабочий стол · Desktop
- ru: Значок, удалённый в корзину, рассыпается на месте | en: An icon moved to the trash crumbles where it stood

### Скриншоты · Screenshots
- ~ ru: Каждый снимок начинается с «выделения»: прошлый инструмент больше не запоминается, а цвет и толщина — по-прежнему да | en: Every shot starts with «select»: the last tool is no longer remembered, colour and thickness still are

## 2.1.1 — 2026-12-25

### Звук · Sound
- ru: «Запрет авто снижения громкости» [в настройках звука](tab.sound), на странице «микрофон»: браузеры и Discord больше не убавляют микрофон сами. Нужен PipeWire | en: «Block automatic volume lowering» [in sound settings](tab.sound), on the «microphone» page: browsers and Discord no longer turn the microphone down by themselves. Needs PipeWire

### Док · Dock
- ! ru: Док слева или справа с выключенным увеличением больше не обрезан снизу | en: A dock on the left or right with magnification off is no longer cut off at the bottom

## 2.1.0 — 2026-12-24

### Звук · Sound
- ru: Новая вкладка [«звук»](tab.sound) вместо pavucontrol: громкость программ и устройств, режимы карт, уровень микрофона | en: A new [«sound»](tab.sound) tab replaces pavucontrol: volume of apps and devices, card profiles, microphone level
- ru: У каждой программы свой выход и свой микрофон. Выбор запоминается; если устройство отключено, берётся основное | en: Each app can have its own output and microphone. The choice is remembered; if the device is unplugged, the default one is used
- ru: Эквалайзер на 10 полос, свой у каждого устройства, с готовыми и своими пресетами. Нужен WirePlumber 0.5 или новее | en: A 10-band equalizer, separate for each device, with built-in and custom presets. Needs WirePlumber 0.5 or newer
- ru: Можно послушать себя через микрофон, а если звук или bluetooth сломались — перезапустить их кнопкой | en: You can hear yourself through the microphone, and restart sound or bluetooth with a button if they break

### Виджеты · Widgets
- ru: Три готовые подложки с образцами: плитка (как у календаря 1×1, заряда Bluetooth и фото), стекло и рамка. Углы, заливка и тень — в «настроить вручную» | en: Three ready-made panels with previews: tile (like the 1×1 calendar, Bluetooth battery and photo), glass and frame. Corners, fill and shadow are under «customize»
- ! ru: Часы, таймеры и секунды больше не прыгают от смены цифр, какой бы шрифт ни стоял | en: Clocks, timers and seconds no longer jump when digits change, whatever the font

### Бар и док · Bar and dock
- ! ru: С умным скрытием бар и док больше не застывают полурассыпанными над окном, развёрнутым на весь экран, и снова вызываются у края | en: With smart hiding, the bar and dock no longer freeze half-dissolved over a window maximized to the whole screen, and can be called back from the edge

### Настройки · Settings
- ~ ru: Разделы собраны по смыслу: OSD теперь в «уведомлениях», плеер в обзоре — в «плеерах», копии — в «конфигурации» | en: Sections are grouped by meaning: OSD is now under «notifications», the overview player under «players», backups under «configuration»

## 2.0.4 — 2026-12-23

### Скриншоты · Screenshots
- ~ ru: Панель короче и в два ряда: сверху инструменты и кнопки, снизу — параметры только выбранного инструмента. «Сохранить как» и распознавание текста — в меню «ещё», рядом с «отменить» появилась «вернуть» | en: The toolbar is shorter and has two rows: tools and buttons on top, the chosen tool's options below. «Save as» and text recognition moved to the «more» menu, and «redo» now sits next to «undo»
- ru: Тулбар настраивается: [в настройках скриншотов](tab.snap) инструменты и кнопки можно перетащить на другое место или убрать | en: The toolbar is customisable: drag tools and buttons to another place or remove them [in screenshot settings](tab.snap)
- ru: Новый инструмент «лупа»: обведи место — и оно увеличится в 2, 3 или 4 раза прямо на снимке | en: New «magnifier» tool: outline a spot and it is enlarged 2, 3 or 4 times right on the shot
- ru: Новые клавиши: буквы выбирают инструмент (V P R A M B N I Z), цифры 1–9 — место в тулбаре, [ и ] — толщину, O распознаёт текст, G переводит, ctrl+a выделяет весь экран, ctrl+r начинает запись. Буквы работают в любой раскладке | en: New keys: letters pick a tool (V P R A M B N I Z), digits 1–9 pick a place in the toolbar, [ and ] set the thickness, O recognises text, G translates, ctrl+a selects the whole screen, ctrl+r starts recording. Letters work in any keyboard layout
- ru: Инструмент, цвет и толщина запоминаются до следующего снимка, а толщина действует и на маркер | en: The tool, colour and thickness are remembered for the next shot, and thickness now applies to the marker too
- ! ru: Рамка записи появляется сразу и не пропадает, пока открыт запрос на запись экрана | en: The recording frame appears at once and stays while the screen recording request is open

### Плагины · Plugins
- ru: [Плагины](tab.plugins) добавляют в скриншотилку свои инструменты и кнопки. Снимок уходит плагину, только когда ты сам применил его инструмент или нажал его кнопку | en: [Plugins](tab.plugins) can add their own tools and buttons to the screenshot toolbar. A shot goes to a plugin only when you use its tool or press its button
- ru: Новые примеры в examples/plugins: таймер «помодоро» для рабочего стола и инструменты скриншота — линейка, штамп, штриховка | en: New samples in examples/plugins: a pomodoro timer for the desktop and screenshot tools — ruler, stamp, hatching
- ! ru: Плагины надёжнее: битый вывод не обрывает их работу, зависший или болтливый плагин не занимает память, ответ на своё же уведомление не зацикливается, а при выключении у плагина есть 2 секунды, чтобы закончить дела | en: Plugins are more robust: broken output no longer stops them, a stuck or chatty plugin does not eat memory, replying to its own notification does not loop, and a plugin gets 2 seconds to finish when it is turned off
- ~ ru: Плагины отмечены как эксперимент: о сбоях пиши на GitHub | en: Plugins are marked experimental: report bugs on GitHub
- ! ru: В лаунчере запрос с префиксом плагина сразу выбирает его ответ, а повторный запрос не показывает старый | en: In the launcher a query with a plugin's prefix selects its answer right away, and repeating a query no longer shows an old one

## 2.0.3 — 2026-12-23

### Автоматизация · Automation
- ! ru: Действие «яркость» работает без прав root: яркость меняется так же, как ползунком | en: The «brightness» action works without root: it changes brightness the same way the slider does

### Лог · Log
- ru: Шелл записывает свои ошибки в «~/.local/state/hikari/hikari.log». Команда «hikari log» покажет последние строки, а кнопка «скопировать лог» в «о шелле» — чтобы приложить их к сообщению о сбое. Буфера обмена, запросов и уведомлений там нет | en: The shell writes its errors to «~/.local/state/hikari/hikari.log». «hikari log» shows the latest lines, and the «copy log» button in «about» is for attaching them to a bug report. It holds no clipboard contents, queries or notifications

## 2.0.2 — 2026-12-23

### Бар · Bar
- ! ru: Список «добавить» в настройках бара показывает все модули, а не два, когда вкладка пролистана | en: The «add» list in bar settings shows every module, not just two, when the tab is scrolled
- ~ ru: Настройки модуля открываются над его шестерёнкой и закрываются вместе с окном настроек | en: Module settings open above their gear and close together with the settings window
- ~ ru: umbriel: пустой стол за занятыми виден тусклым | en: umbriel: the empty workspace after the busy ones is shown dimmed

### Музыка · Music
- ~ ru: Эквалайзеры идут плавно, в частоту монитора; без анимаций — как раньше | en: Equalizers move smoothly at the monitor's refresh rate; with animations off they work as before
- ~ ru: На пластинке крупнее обложка | en: The vinyl shows a larger cover

### Эмодзи · Emoji
- ! ru: Видны эмодзи из векторных цветных шрифтов — новый Noto Color Emoji, Segoe UI Emoji, Twemoji: раньше клетки были пустыми | en: Emoji from vector colour fonts now show up — the new Noto Color Emoji, Segoe UI Emoji, Twemoji: the cells used to be empty

### Настройки · Settings
- ~ ru: «Автоматизация» и «конфигурация» отмечены как эксперимент: о сбоях пиши на GitHub | en: «Automation» and «configuration» are marked experimental: report bugs on GitHub

### Установка · Install
- ru: «./install.sh» без флагов открывает меню: модули, компоновщик, число потоков сборки | en: «./install.sh» without flags opens a menu: modules, compositor, build threads

## 2.0.1 — 2026-12-22

### Музыка · Music
- ! ru: Музыка или видео, которые играли до запуска шелла, видны сразу, а не после первой паузы | en: Music or video that was already playing before the shell started shows up at once, not after the first pause
- ~ ru: У прямых эфиров вместо пустой полосы — метка «эфир» | en: Live streams show a «live» mark instead of an empty progress bar
- ~ ru: Полоса в виджете музыки движется плавно: при перемотке вперёд волна растягивается, как нить, а пиксельная волна подпрыгивает в такт басу. В «обложке» — змейка по всей пройденной части | en: The music widget's progress bar moves smoothly: seeking forward stretches the wave like a thread, and the pixel wave jumps to the bass. The «cover» look has a snake along the whole played part
- ! ru: После перемотки бегунок не прыгает на прежнее место | en: The handle no longer jumps back after seeking

### Рабочий стол · Desktop
- ! ru: Стол и заметки не забирают фокус у окна при запуске шелла | en: The desktop and notes no longer take focus from a window when the shell starts

### Обновление · Update
- ! ru: Обновление после возврата к прошлой версии ставится как надо и не падает с «Text file busy», а сам возврат сразу запускает прошлую версию | en: Updating after a rollback installs correctly and no longer fails with «Text file busy», and the rollback itself starts the previous version right away

## 2.0.0 — 2026-12-22

### Бар · Bar
- ru: Бар встаёт и к левому или правому краю — столбцом: модули сверху, посередине и снизу, часы часами над минутами, вместо подписей значки, нагрузка — столбиками. Плоский, парящий, капсула и раздельный работают и сбоку (раздельный — по всей высоте), а всплывашки, меню, док, OSD, уведомления и виджеты не заходят на бар ни с какого края. [Край выбирается](bar.pos) плитками в настройках бара. Идея и часть кода — из yami (спасибо Trendorin) | en: The bar also goes to the left or right edge as a column: modules at the top, middle and bottom, the clock as hours over minutes, icons instead of labels, load as small bars. Flat, floating, capsule and split work on a side too (split spans the full height), and popups, menus, the dock, OSD, notifications and widgets keep clear of the bar at any edge. [Pick the edge](bar.pos) with the tiles in bar settings. Idea and part of the code come from yami (thanks to Trendorin)

### Автоматизация · Automation
- ru: Новая вкладка [«автоматизация»](tab.flow): правила-карточки, которые читаются как фраза «когда · если · сделать», у каждого свой переключатель | en: New «automation» tab: rule cards that read like a sentence "when · if · do", each with its own switch
- ru: «Когда» — промежуток «с … по …» (в том числе через полночь) по дням недели, темнота, игра, открытая программа, наушники, Wi-Fi, батарея, показ экрана, простой; или событие — вход, разблокировка, пробуждение, время, закат и рассвет, питание, монитор | en: "When" — a "from … to …" range (also past midnight) on chosen weekdays, darkness, a game, an open app, headphones, Wi-Fi, battery, screen sharing, idle; or an event — login, unlock, wake, a time, sunset and sunrise, AC, a monitor
- ru: Действия «на это время» (громкость, яркость, профиль питания, спрятать бар и док, уведомления в историю…) снимаются сами; «один раз» — запустить любую установленную программу, поменять обои, показать уведомление | en: "For the duration" actions (volume, brightness, power profile, hiding the bar and dock, notifications to history…) undo themselves; "once" actions launch any installed app, change the wallpaper or show a notification
- ru: Ручной запуск — из модуля бара или командой «hikari msg flow-run N» на горячую клавишу | en: Manual run — from a bar module or with «hikari msg flow-run N» bound to a key

### Обои · Wallpaper
- ru: [Свои обои](tab.wallpaper) и [эффекты](tab.wallfx) для каждого монитора; монитор для палитры и часов выбирается отдельно (спасибо maplyusha07-pixel) | en: Separate wallpaper and effects for each monitor; the output for the palette and clock is chosen separately (thanks to maplyusha07-pixel)
- ru: Команды «hikari msg wallpaper-output» и «wallpapers» меняют обои мониторов из скриптов | en: The «hikari msg wallpaper-output» and «wallpapers» commands change per-monitor wallpaper from scripts

### Рабочий стол · Desktop
- ru: Новый [редактор расстановки виджетов](tab.widgets): до отпускания кнопки меняется только предпросмотр, шаги можно отменить | en: A new widget layout editor: only the preview changes until you release the button, and steps can be undone
- ru: [Новые часы](widget.clock): жирные в духе StandBy, терминальная матрица и плитки | en: New clocks: bold StandBy-style, a terminal matrix and tiles
- ru: Виджеты фотографий и заряда Bluetooth-устройств, два новых оформления музыкального виджета | en: Photo and Bluetooth battery widgets, two new looks for the music widget
- ru: Экранное время — почасовая статистика за последние 30 дней | en: Screen time — hourly stats for the last 30 days

### Скриншоты · Screenshots
- ru: [Запись области экрана](tab.snap) в niri, в трёх форматах | en: Record an area of the screen in niri, in three formats
- ru: Живая разметка поверх окон | en: Live annotation over windows
- ru: Перевод выделенного текста и чтение QR-кода в выделении; текст со снимка распознаётся точнее | en: Translate selected text and read a QR code in the selection; text from screenshots is recognised more accurately

### Настройки · Settings
- ru: [Импорт и экспорт настроек](tab.config) с живой проверкой: изменения сначала видны на баре, доке и виджетах и сохраняются, только когда подтвердишь (спасибо Im-onecane-btw) | en: Settings import and export with a live test: changes show on the bar, dock and widgets first and are saved only once you confirm (thanks to Im-onecane-btw)
- ru: [Модуль GPU](tab.bar) в баре настраивается: нагрузка, температура, видеопамять, значок вместо подписи (спасибо maplyusha07-pixel) | en: The bar's GPU module is configurable: load, temperature, VRAM, an icon instead of the label (thanks to maplyusha07-pixel)
- ru: [Цвет → программы](tab.color): свои шаблоны конфигов в ~/.config/hikari/templates | en: Colour → apps: your own config templates in ~/.config/hikari/templates
- ru: Живой макет [уведомлений](tab.notif) в их настройках и свой цвет папок в теме значков | en: A live notification preview in their settings and your own folder colour in the icon theme

### Система · System
- ru: Поделиться текущей сетью Wi-Fi через QR-код | en: Share the current Wi-Fi network with a QR code
- ru: [История заряда батареи](bar.battery) за сутки в её панели | en: A day of battery history in the battery panel
- ! ru: Запрос к nvidia-smi ограничен по времени и не оставляет зависших процессов (спасибо Im-onecane-btw) | en: nvidia-smi queries are time-limited and leave no hung processes behind (thanks to Im-onecane-btw)
- ~ ru: Лаунчер сам обновляет ярлыки программ, а курсы гривны и рубля берёт из официальных источников, если основной не ответил | en: The launcher refreshes app entries by itself and falls back to official UAH and RUB rates when the main source is down

### Окна · Windows
- ru: [Картинка в картинке](tab.pip) на всех рабочих столах: окно PiP браузера переезжает за тобой на каждый стол, другие окна можно поймать прицелом | en: [Picture-in-picture](tab.pip) on all workspaces: the browser's PiP window follows you to every workspace, other windows can be caught with the picker


## 1.5.7 — 2026-12-20

### Umbriel
- ! ru: Снимок окна больше не захватывает весь экран при промахе | en: Window capture no longer falls back to the full screen
- ! ru: Настройки помещаются на небольших экранах, в том числе с дробным масштабом | en: Settings fit smaller displays, including at fractional scales
- ! ru: Лаунчер и панели учитывают смену активного монитора | en: The launcher and panels follow changes to the focused output

## 1.5.6 — 2026-12-18

### Бар · Bar
- ru: При входе в обзор квадрат активного стола плавно сплющивается в полоску, при выходе — обратно | en: Entering the overview, the active workspace square smoothly flattens into a dash, and back on leaving
- ru: Эквалайзер музыки в баре рисуется выбранным видом: столбики, линия, клетки, волна или точки | en: The music equalizer in the bar uses the chosen style: bars, line, blocks, wave or dots
- ~ ru: Окно настроек модуля — по размеру своих строк, без пустоты | en: A module's settings box fits its rows, with no empty space

## 1.5.5 — 2026-12-18

### Hyprland
- ! ru: Hyprland с конфигом на Lua: окна, столы и мониторы снова слушаются шелла (спасибо Im-onecane-btw) | en: Hyprland with a Lua config: windows, workspaces and monitors obey the shell again (thanks to Im-onecane-btw)

### Рабочий стол · Desktop
- ~ ru: Файлы без миниатюры показываются значком своего типа из темы, как в файловом менеджере | en: Files without a thumbnail show their type icon from your theme, like in a file manager

## 1.5.4 — 2026-12-18

### Батарея · Battery
- ru: В меню батареи появился предел заряда — 60, 80, 90 или 100%: ноутбук, который почти всегда от сети, перестаёт заряжаться на пороге и меньше изнашивает батарею. Видно только на ноутбуках, которые это умеют | en: The battery menu has a charge limit — 60, 80, 90 or 100%: a laptop that is mostly on AC stops charging at the limit and wears the battery less. Shown only on laptops that support it

### Рабочий стол · Desktop
- ! ru: Файлы без своего значка в теме (html и подобные) показываются листом, а не пустой плашкой | en: Files with no icon in your theme (html and the like) show a page instead of an empty tile

## 1.5.3 — 2026-12-17

### Эффекты обоев · Wallpaper effects
- ~ ru: Вкладка переделана: сверху живое превью эффекта на твоих обоях, тем же движком, что на столе | en: The tab is redone: a live preview of the effect on your wallpaper at the top, drawn by the same engine as the desktop
- ~ ru: Каждая подвкладка показывает в кадре свой эффект, даже если он сейчас не идёт | en: Each subtab shows its own effect in the preview, even if it is not running now
- ru: Значки на кадре: найденный объект и глубина, кадр без эффекта, пауза | en: Buttons on the frame: the found object and depth, the frame without the effect, pause
- ~ ru: Редкие настройки спрятаны под «ещё настройки», лишние подписи убраны | en: Rare settings are tucked under «more settings», extra captions are gone

### Бар · Bar
- ~ ru: Спрятанный бар выезжает по наведению на край за четверть секунды, а не почти за секунду | en: A hidden bar slides out a quarter second after you touch the edge, not almost a second
- ~ ru: Нижний бар тоже выезжает по наведению на край; если там же док — выезжают оба | en: A bottom bar slides out from the edge too; if the dock is there as well, both appear

### Док · Dock
- ! ru: Полоска показа скрытого дока следует за его размером и отступом и не теряет курсор на пути к доку | en: The hidden dock's trigger strip follows its size and margin and keeps the pointer on the way to the dock
- ! ru: На стыке заливки и рамки гладкого дока больше не просвечивают обои | en: The wallpaper no longer shows through where the smooth dock's fill meets its border

### Надёжность · Reliability
- ~ ru: Шелл держит меньше памяти: миниатюры стола, выключенные эффекты, снег под окнами, история буфера обмена, размытие в скриншотах | en: The shell holds less memory: desktop thumbnails, disabled effects, snow under windows, clipboard history, screenshot blur
- ~ ru: Меньше лишней перерисовки: секундный тик и мигание курсора на замке будят только то, что меняется | en: Less needless redrawing: the per-second tick and the lock screen cursor blink wake only what changes

## 1.5.2 — 2026-12-17

### Бар · Bar
- ~ ru: Вкладка бара переделана: сверху живое превью настоящего бара на твоих обоях, модули по вкладкам «начало / центр / конец» с образцом каждого модуля | en: The bar tab is redone: a live preview of your real bar on your wallpaper at the top, modules in «start / centre / end» tabs with a sample of each module
- ru: Модуль можно перетащить на вкладку другой зоны — он уедет в её конец | en: Drag a module onto another zone's tab to move it to the end of that zone
- ~ ru: Край, автоскрытие и середина выбираются плитками, размеры и отступы — ползунками | en: Edge, autohide and centre are picked with tiles, sizes and paddings with sliders
- ~ ru: Отступ показывается только у плавающего бара; вариант «за началом» убран | en: The margin is shown only for a floating bar; the «after start» option is gone

### Рабочий стол · Desktop
- ru: Пробел на файле открывает предпросмотр GNOME Sushi, если он установлен; есть и пункт в меню | en: Space on a file opens a GNOME Sushi preview when it is installed; there is a menu item too

### Надёжность · Reliability
- ! ru: Если компоновщик упал, шелл сразу выходит, а не копит память | en: If the compositor crashes, the shell exits right away instead of piling up memory
- ! ru: Пока окна не на экране, буферы кадров больше не растут без предела | en: Frame buffers no longer grow without limit while nothing is on screen

## 1.5.1 — 2026-12-17

### Панель управления · Control panel
- ~ ru: Часы во всю ширину, внизу толстые ползунки звука и яркости со значком внутри и плитки | en: Full-width clock, with thick volume and brightness sliders (icon inside) and tiles below
- ru: Шестерёнка в углу открывает настройки, а если они открыты — переводит на них фокус | en: The gear in the corner opens settings, or focuses them if they are already open
- ru: Своя вкладка в настройках: живое превью, плитки перетаскиваются мышью, выбор страниц, ползунков и того, что показывать на главной | en: Its own settings tab: live preview, drag tiles with the mouse, pick pages, sliders and what the main page shows
- ~ ru: У ночного света свой значок — лампочка | en: Night light has its own icon — a bulb

### Док · Dock
- ! ru: Переполненный док уменьшается целиком и всегда помещается на экран | en: An overflowing dock shrinks as a whole and always fits on screen
- ~ ru: Вкладка дока переделана: плитки-образцы для края, прятанья, фона и подписи, разделы по смыслу | en: The dock tab is redone: sample tiles for edge, hiding, background and label, sections that make sense
- ~ ru: Радиус углов — от 0 до 16 px, образцы углов показывают его без преувеличения | en: Corner radius is 0–16 px, and the corner samples show it without exaggeration

### Бар · Bar
- ru: Часы можно поставить ровно по центру экрана, остальные модули середины встают по бокам | en: The clock can sit exactly at the screen centre, with the other centre modules on its sides
- ! ru: Шестерёнка и кнопка питания больше не слипаются | en: The gear and power buttons no longer stick together

### Значки и курсор · Icons and cursor
- ru: Во вкладке «шрифт и значки» крупные образцы значков из дока и шести курсоров темы | en: The «font and icons» tab shows large samples of your dock icons and six cursors of the theme

## 1.5.0 — 2026-12-15

### Экран · Display
- ru: При смене яркости экрана или подсветки клавиатуры появляется шкала с её уровнем | en: Changing screen brightness or keyboard backlight shows a bar with its level

### Цвета · Colors
- ru: Ghostty берёт палитру Hikari и перекрашивается на лету | en: Ghostty picks up the Hikari palette and recolors on the fly
- ru: Рамки окон Hyprland окрашиваются в цвета темы, конфиги при этом не правятся | en: Hyprland window borders follow the theme colors without editing your configs

### Док и бар · Dock and bar
- ! ru: Автоскрытие больше не залипает, когда курсор уходит с края или окно под ним закрывается | en: Autohide no longer gets stuck when the pointer leaves the edge or the window under it closes

### Надёжность · Reliability
- ! ru: Восстановление копии настроек больше не может удалить выбранную копию и оставить шелл без настроек | en: Restoring a settings backup can no longer delete the chosen backup and leave the shell without settings
- ! ru: Сохранение файлов не трогает соседние файлы, перенос на столе не затирает одноимённые | en: Saving a file never touches its neighbours, and moving on the desktop never overwrites a file with the same name
- ! ru: Шелл и «hikari config» не теряют правки друг друга; ошибка записи настроек видна и повторяется | en: The shell and «hikari config» no longer lose each other's changes; a failed settings write is shown and retried
- ! ru: Испорченный settings.json не превращается молча в настройки по умолчанию | en: A broken settings.json no longer silently turns into the defaults
- ! ru: Заметка, изменённая в другом редакторе, не затирается — твоя версия сохраняется рядом | en: A note edited in another editor is no longer overwritten — your version is saved next to it
- ! ru: История буфера обмена не теряет вложения при сбое записи | en: Clipboard history keeps its attachments when a write fails
- ! ru: Меню дока и окон больше не копят память | en: Dock and window menus no longer leak memory

## 1.4.3 — 2026-12-15

### Бар · Bar
- ! ru: Часы стоят ровно посередине своей плашки, точка непрочитанных уведомлений их больше не сдвигает | en: The clock sits exactly in the middle of its plate; the unread-notifications dot no longer pushes it aside

## 1.4.2 — 2026-12-15

### Бар · Bar
- ~ ru: Скрытый модуль в настройках бара помечен закрытым глазом, а не прочерком | en: A hidden bar module is marked with a closed eye instead of a dash

### Виджеты · Widgets
- ~ ru: Спрятанный виджет — тоже закрытый глаз: в панели, меню и в режиме расстановки | en: A hidden widget gets the closed eye too: in the panel, the menu and while arranging

### Док · Dock
- ~ ru: Значок запущенной программы мягко приземляется, а не обрывает прыжок, когда открылось окно | en: A launching app's icon lands softly instead of cutting its bounce short when the window opens

## 1.4.1 — 2026-12-15

### Виджеты · Widgets
- ! ru: Часы не вылезают за рамку с любым шрифтом виджетов (Monocraft и другие широкие) | en: The clock no longer sticks out of its frame with any widget font (Monocraft and other wide ones)
- ~ ru: Дата под часами, если не влезает, сокращается: «вт, 15 декабря», «15 декабря», «15.12» | en: The date under the clock shortens when it doesn't fit: «Tu, 15 December», «15 December», «15.12»

### Обновление · Update
- ~ ru: Шелл обновляется с нового адреса репозитория — wioletowa/Hikari | en: The shell updates from the new repository address — wioletowa/Hikari

## 1.4.0 — 2026-12-15

### Виджеты · Widgets
- ! ru: Виджет при перетаскивании едет ровно за курсором, без рывков | en: A dragged widget follows the cursor exactly, without jerks
- ru: Замедлился, чтобы поставить ровно, — появляется призрак: туда виджет встанет, когда отпустишь | en: Slow down to place it precisely and a ghost appears: the widget lands there when you let go
- ~ ru: Рамка с ручками на время перетаскивания прячется | en: The frame and handles hide while dragging

### Тема и цвет · Theme & color
- ru: В цветах палитры теперь и VS Code, Zed, Neovim, tmux, Yazi, bat, btop, Discord, Telegram, Zen и Firefox, Spotify (Spicetify) | en: VS Code, Zed, Neovim, tmux, Yazi, bat, btop, Discord, Telegram, Zen and Firefox, Spotify (Spicetify) now follow the palette too
- ru: Свои шаблоны: файл в ~/.config/hikari/templates с {{accent}}, {{bg}}… — шелл перепишет его в цвета палитры | en: Own templates: a file in ~/.config/hikari/templates with {{accent}}, {{bg}}… — the shell renders it in the palette colours

### Бар · Bar
- ! ru: В раздельном баре кнопки больше не вылезают за края плашек | en: In the split bar buttons no longer stick out of the plates

### Рабочий стол · Desktop
- ! ru: У значков с прозрачностью больше нет полоски тени снизу | en: Icons with transparency no longer get a shadow strip underneath

## 1.3.3 — 2026-12-15

### Эффекты обоев · Wallpaper effects
- ru: Новые модели вырезки: «Среднее» и «Высокое» качество находят объекты точнее и держат волосы | en: New cutout models: «Medium» and «High» quality find objects more precisely and keep the hair
- ~ ru: Модели подписаны просто: Низкое, Среднее и Высокое качество — с размером | en: Models are now simply Low, Medium and High quality — with their size
- ~ ru: Если нейросеть не нашла объект (мост, здание на весь кадр), он вырезается по глубине | en: When the network finds no object (a bridge, a building filling the frame), it is cut out by depth
- ru: Ползунки «край объекта» и «мягкость края» убирают светлый ореол вокруг объекта | en: «Object edge» and «edge softness» sliders remove the light halo around the object
- ~ ru: После установки модуля все эффекты выключены — включай нужные сам | en: After installing the module all effects are off — turn on the ones you want

## 1.3.2 — 2026-12-15

### Виджеты · Widgets
- ! ru: Рамка и ручки выбранного виджета при расстановке больше не лезут поверх окон | en: The selected widget's frame and handles no longer show on top of windows while arranging
- ~ ru: У панели «виджеты» и окна настроек виджета — значок ≡; окно настроек теперь можно утащить за шапку | en: The «widgets» panel and the widget settings window got a ≡ grip; the settings window can now be dragged by its header

### Музыка · Music
- ! ru: Неквадратная обложка (16:9 у видео) обрезается по центру до квадрата, а не растягивается | en: Non-square cover art (16:9 from videos) is center-cropped to a square instead of stretched

## 1.3.1 — 2026-12-15

### Бар · Bar
- ru: Новая форма бара «раздельный»: начало, середина и конец — три отдельные плашки, каждая со своим фоном | en: New bar shape «split»: start, middle and end are three separate plates, each with its own background
- ru: Сам по себе прижат к краю и углам экрана; с «плавающим» и «капсулой» плашки получают их форму и сходятся по ширине бара | en: On its own it hugs the screen edge and corners; with «floating» and «capsule» the plates take that shape and gather within the bar width
- ~ ru: Кнопка «островок» убрана из формы бара — он по-прежнему переключается вверху вкладки | en: The «island» button is gone from the bar shape row — it's still switched at the top of the tab

## 1.3.0 — 2026-12-15

### Музыка · Music
- ru: У виджета «музыка» новый стиль «карточка»: обложка, название, полоса и кнопки плеера | en: The music widget has a new card style: cover, title, progress bar and player buttons
- ru: Полоса карточки — змейка, плоская или пиксельная волна; змейка бежит, пока играет, и плавно выпрямляется на паузе | en: The card's bar is a snake, flat or a pixel wave; the snake moves while playing and smoothly straightens on pause
- ~ ru: Пластинка теперь вариант карточки: выглядывает из угла или крупно слева, полоса выходит из-под диска. Старые пластинки переходят сами | en: The vinyl is now a card option: peeking from the corner or close-up on the left, with the bar coming out from under the disc. Old vinyl widgets move over by themselves
- ru: Пиксельную обложку можно выключить — тогда она гладкая, и в центре пластинки тоже | en: The pixel cover can be turned off for a smooth one, in the middle of the vinyl too
- ru: Без обложки — пиксельная кассета цветом виджета; с подложкой обложка встаёт вплотную к её краям | en: With no cover there's a pixel cassette in the widget colour; with a plate the cover sits flush to its edges
- ~ ru: Кнопки как во всплывашке плеера, пауза — цветом виджета | en: Buttons match the player popup, with pause in the widget colour

### Виджеты · Widgets
- ru: Редактор виджетов, стили подложки, цвет из обоев, 12-часовые часы и вкладка стола | en: Widget editor, plate styles, wallpaper tint, 12-hour clock and a desktop tab
- ! ru: Смена слоя часов без мигания, ручки растяжения всегда поверх виджетов | en: Switching the clock layer without flicker, resize handles always on top of widgets

## 1.2.3 — 2026-12-15

### Эмодзи · Emoji
- ru: Под поиском эмодзи — строка недавних между двумя тонкими полосками | en: A recents row sits under the emoji search, between two thin lines
- ru: Ряд категорий: «все» и группы Unicode — смайлы, люди, животные, еда, места, активности, предметы, символы, флаги | en: A category row: all plus the Unicode groups — smileys, people, animals, food, places, activities, objects, symbols, flags
- ru: Ctrl+Tab и Ctrl+Shift+Tab листают категории, фильтр остаётся и при поиске | en: Ctrl+Tab and Ctrl+Shift+Tab cycle categories, the filter stays while searching

## 1.2.2 — 2026-12-14

### Новое имя · New name
- ~ ru: Старое имя yami убрано отовсюду: тема значков теперь hikari-icons, слои шелла — hikari-* (поправьте layer-rule в конфиге niri) | en: The old yami name is gone everywhere: the icon theme is now hikari-icons, shell layers are hikari-* (update layer-rule in your niri config)
- ~ ru: Остатки старых программ yami (значки yami-files, yami-play, yami-view и их закрепы в доке) убираются сами | en: Leftovers of the old yami apps (yami-files, yami-play, yami-view icons and their dock pins) are removed by themselves
- ! ru: Обновление прямо со старых версий yami-lite доходит до Hikari | en: Updating straight from old yami-lite versions lands on Hikari

## 1.2.1 — 2026-12-14

### Обновление · Update
- ! ru: Обновление из старого шелла (yami-lite) теперь доходит до Hikari: кнопка «установить» ставит новую версию, и та сама переезжает на новое имя | en: Updating from the old shell (yami-lite) now reaches Hikari: the install button puts the new version in place and it moves to the new name by itself

## 1.2.0 — 2026-12-14

### Новое имя · New name
- ~ ru: Шелл теперь называется Hikari (光, «свет») — новое имя, команда `hikari` и пиксельный значок | en: The shell is now called Hikari (光, "light"): new name, the `hikari` command and a pixel icon
- ~ ru: Настройки, кеш и данные переезжают из yami-lite сами при первом запуске, старые бинарник и ярлык убираются | en: Settings, cache and data move over from yami-lite by themselves on first start, the old binary and shortcut are removed
- ~ ru: Если в ваших конфигах осталось yami-lite, откроется терминал со списком строк — замените их на hikari | en: If your configs still mention yami-lite, a terminal opens listing those lines, replace them with hikari

## 1.1.2 — 2026-12-14

### Обновление · Update
- ! ru: Обновление со старых версий снова собирается: убранный модуль визуализатора больше не ломает сборку | en: Updating from older versions builds again: the removed visualizer module no longer breaks the build

## 1.1.1 — 2026-12-14

### Настройки · Settings
- ~ ru: Убраны лишние подписи под пунктами — вкладки стали короче и чище | en: Removed redundant hints under options, tabs are shorter and cleaner
- ~ ru: Из настроек дока убран ряд закреплённых значков — закрепы меняются перетаскиванием в самом доке | en: The pinned icons row is gone from the dock settings, pin and reorder by dragging in the dock

### Убрано · Removed
- ~ ru: Убран ореол вокруг объекта на обоях | en: Removed the halo around the wallpaper object
- ~ ru: Убран визуализатор звука по краям экрана (и модуль --visualizer) | en: Removed the edge sound visualizer (and the --visualizer module)
- ~ ru: Значки стола больше не открываются одним щелчком — только двойным | en: Desktop icons no longer open with a single click — double-click only

### Виджеты · Widgets
- ! ru: Плашка плеера прячется, пока расставляешь виджеты, и не закрывает их кнопки | en: The player strip hides while you arrange widgets, so it no longer covers their controls

## 1.1.0 — 2026-12-14

### Док · Dock
- ru: Значки перетаскиваются курсором: соседи расходятся, за черту — закрепить, унести от дока — открепить | en: Drag icons with the cursor: neighbours make room, past the line pins, dragging away unpins
- ~ ru: Пункты «левее» и «правее» в меню значка убраны — порядок теперь задаёт перетаскивание | en: The «move left / right» menu items are gone, drag to reorder instead
- ru: [Запретить изменения](dock.lock): закреплённые не двигаются и не открепляются | en: [Lock the dock](dock.lock): pinned icons can't be moved or unpinned
- ! ru: Щелчок по значку больше не попадает в соседний, если только что открылось окно | en: A click no longer hits the neighbouring icon right after a window opens

### Уведомления · Notifications
- ~ ru: Кнопки действий переносятся в несколько рядов и растягиваются по ширине, ровные отступы | en: Action buttons wrap into rows and stretch to fill, with even padding
- ru: Кнопка «Прочитано» у уведомлений | en: «Mark as read» button on notifications

## 1.0.1 — 2026-12-14

### Обновление · Update
- ~ ru: Вентилятор больше не входит в «all» и install.sh --all — его включают отдельно | en: The fan module is no longer part of «all» or install.sh --all, enable it separately
- ! ru: «О шелле» показывает сборку под labwc | en: «About» lists the labwc build

## 1.0.0 — 2026-12-14

### Бар · Bar
- ru: [Батарея](bar.battery.time) показывает оставшееся время (4ч42м) вместо процентов | en: [Battery](bar.battery.time) shows time left (4h42m) instead of percent
- ~ ru: Окно [батареи](bar.battery) стало компактнее — без подписей под профилями | en: The [battery](bar.battery) popup is shorter, no hints under profiles
- ru: Вкладка [бара](tab.bar) в три колонки: у каждого модуля свои настройки, можно прятать и добавлять | en: Three-column [bar](tab.bar) tab: per-module settings, hide and add modules
- ru: Режим [динамического острова](bar.island): плитки, живые события, редактор | en: [Dynamic island](bar.island) mode: tiles, live events, editor
- ru: Пиксельное [скругление углов](bar.corners) бара | en: Pixel [corner rounding](bar.corners) for the bar
- ru: Модули [погода](bar.weather), [вентилятор](bar.fan), [кофеин](bar.caffeine), [выбор обоев](bar.wallpaper) | en: [Weather](bar.weather), [fan](bar.fan), [caffeine](bar.caffeine), [wallpaper picker](bar.wallpaper) modules
- ru: [Индикаторы приватности](bar.privacy): микрофон, запись экрана, камера | en: [Privacy indicators](bar.privacy): mic, screen sharing, camera
- ru: Меню по ПКМ на модулях, [пункт управления](bar.control) на пустом месте бара | en: Right-click menus on modules, [control panel](bar.control) on empty bar space
- ru: [Умные часы](bar.smartclock): колесо задач и таймеры из лаунчера | en: [Smart clock](bar.smartclock): task wheel and timers from the launcher

### Пункт управления · Control panel
- ru: Вкладки: wifi, bluetooth, музыка, мини-btop, погода, календарь | en: Tabs: wifi, bluetooth, music, mini btop, weather, calendar
- ru: Вкладки калькулятора и часов (таймер, секундомер) | en: Calculator and clock tabs (timer, stopwatch)
- ru: Bluetooth: доверенные устройства подключаются сами | en: Bluetooth: trusted devices auto-connect

### Док · Dock
- ru: [Увеличение под курсором](dock.magnify) как в macOS, значки остаются кликабельными | en: macOS-style [magnification](dock.magnify), magnified icons stay clickable
- ru: Настройки [вида панели](dock.look): фон, углы, огоньки, размытие | en: [Panel look](dock.look) settings: background, corners, dots, blur

### Рабочий стол · Desktop
- ru: [Виджеты](tab.widgets): каталог, живые превью, стили, слой, сетка и магниты | en: [Widgets](tab.widgets): catalog, live previews, styles, layer, grid and magnets
- ru: Виджеты [таймер](widget.timer), [заметки](widget.notes), [винил](widget.vinyl), [часы со стилями](widget.clock) | en: [Timer](widget.timer), [notes](widget.notes), [vinyl](widget.vinyl), [clock styles](widget.clock) widgets
- ru: [Значки на столе](tab.desktop) из ~/Desktop | en: [Desktop icons](tab.desktop) from ~/Desktop
- ru: [Эффекты обоев](tab.wallfx): вырезка объекта, погода, часы за объектом, [снег](wallfx.snow) | en: [Wallpaper effects](tab.wallfx): object cutout, weather, clock behind object, [snow](wallfx.snow)
- ru: Пиксельная [смена обоев](tab.wallpaper) и Wallhaven прямо в выборе | en: Pixel [wallpaper transition](tab.wallpaper) and Wallhaven in the picker
- ru: Визуализатор по краям экрана | en: Edge visualizer

### Инструменты · Tools
- ru: Встроенный [лаунчер](tab.launcher) и [эмодзи](launcher.emoji) с поиском по-русски и по-английски | en: Built-in [launcher](tab.launcher) and [emoji picker](launcher.emoji) with ru/en search
- ru: [Буфер обмена](tab.clipboard) в пиксельном стиле | en: Pixel [clipboard](tab.clipboard) manager
- ru: [Скриншоты](tab.snap) встроены в шелл | en: Built-in [screenshots](tab.snap)
- ru: [Умная пауза](tab.smartpause) плееров | en: Player [smart pause](tab.smartpause)
- ru: [Плагины](tab.plugins) на любых скриптах | en: Script [plugins](tab.plugins)
- ru: [Обновление](tab.update) шелла с GitHub прямо из настроек: модули, компоновщик, лог сборки, откат | en: Shell [updates](tab.update) from GitHub right in settings: modules, compositor, build log, rollback
- ru: [Резервные копии](tab.backups) настроек | en: Settings [backups](tab.backups)

### Уведомления и OSD · Notifications & OSD
- ru: Карточки выезжают с края и растворяются, цветные эмодзи | en: Cards slide in and dissolve, colour emoji
- ru: Авто-«не беспокоить» во время записи экрана, скрытие окон при трансляции | en: Auto DND while casting, window privacy for screencasts
- ru: [Углы OSD](tab.osd) и время уведомлений | en: [OSD corners](tab.osd) and notification timing

### Блокировка · Lock
- ru: Плеер и уведомления на [экране блокировки](tab.lock), блокировка перед сном | en: Player and notifications on the [lock screen](tab.lock), lock before sleep
- ru: [Смена раскладки](lock.layout) на экране блокировки | en: [Keyboard layout switch](lock.layout) on the lock screen

### Внешний вид · Look
- ru: [Шрифты](tab.fonts): любой установленный, отдельный для виджетов, размер интерфейса | en: [Fonts](tab.fonts): any installed family, separate widget font, UI size
- ru: Цвета из обоев со вторым акцентом, [стили значков](tab.icons) | en: Wallpaper colours with a second accent, [icon styles](tab.icons)
- ru: Настройки — настоящее окно с размытием | en: Settings is a real window with blur

### Система · System
- ru: Сборка под niri, sway, Hyprland, umbriel и labwc | en: Builds for niri, sway, Hyprland, umbriel and labwc
- ru: Английский для всех строк | en: English for every string
