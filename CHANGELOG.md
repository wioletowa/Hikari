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
