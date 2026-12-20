# Как писать плагины для hikari (гайд для ИИ-агентов и людей)

Этот файл шелл кладёт в папку плагинов сам и обновляет вместе с версией: правки в нём
пропадут. Свои заметки держи в папке своего плагина.

hikari — шелл для Wayland (бар, док, виджеты, лаунчер). Плагин — это **папка** в
`~/.config/hikari/plugins/<имя>/` с файлом `plugin.toml` и **любой программой**. Шелл
запускает программу и говорит с ней **строками JSON**: события идут ей в stdin, а что
показать, она пишет в stdout. Язык программы любой: Python, sh, Node, Rust, Go…

Плагин подхватывается на лету. Шелл заглядывает в папку раз в 2 секунды: новая папка —
плагин запущен, папку убрали — остановлен, поменялся `plugin.toml` или файл программы —
перезапущен. Перезапускать шелл не нужно.

## Структура

```
~/.config/hikari/plugins/
  weather/              ← имя папки = id плагина (латиница, без «:»)
    plugin.toml
    main.py             ← то, что указано в exec
```

## plugin.toml — все поля

```toml
name = "Погода"                 # подпись во вкладке «плагины» (по-русски)
name_en = "Weather"             # для английского интерфейса; можно не писать
description = "температура в баре"
description_en = "temperature in the bar"
exec = "main.py"                # путь ВНУТРИ папки плагина (без «..» и «/» в начале)
events = ["track", "notify", "workspace"]   # на что подписаться; можно не писать

[[bar]]                         # модуль бара; таких блоков может быть несколько
id = "temp"
name = "температура"
name_en = "temperature"

[[widget]]                      # виджет рабочего стола; тоже сколько угодно
id = "card"
name = "прогноз"
# Размеры в клетках рабочего стола; старому плагину объявления не нужны.
# Ширина 1–4, высота 1–3. default_span входит в список allowed_spans.
allowed_spans = [[2, 1], [3, 1], [2, 2]]
default_span = [2, 1]

[launcher]                      # ответы в лаунчере; блок не нужен — не пиши
prefix = "w "                   # запросы, начинающиеся с префикса (он отрезается);
name = "погода"                 # пустой префикс — плагину уходит КАЖДЫЙ запрос

[[param]]                       # настройки: шелл сам рисует их во вкладке «плагины»
key = "city"
name = "город"
name_en = "city"
type = "text"                   # "text" | "bool" | "choice"
default = "Moscow"

[[param]]
key = "units"
name = "единицы"
type = "choice"
choices = ["°C", "°F"]
default = "°C"

[[param]]
key = "feels"
name = "ощущается как"
type = "bool"
default = false
```

**Запуск.** Рабочая папка — папка плагина. Исполняемый файл (`chmod +x`, с шебангом)
запускается сам. Если флага `+x` нет, программа выбирается по расширению: `.py` —
`python3 -u`, `.js` — `node`, остальное — `sh`. Переменные окружения: `HIKARI_LANG`
(`ru` или `en`) и `HIKARI_PLUGIN` (имя папки).

## Шелл → плагин (читай stdin построчно)

Одна строка — один JSON-объект с полем `event`:

| event | поля | когда |
|---|---|---|
| `start` | `lang`, `params` | сразу после запуска, всегда первым |
| `params` | `params` | пользователь поменял настройку во вкладке |
| `click` | `bar` или `widget` (id), `button`: `left` / `right` / `middle` | щелчок по модулю или виджету |
| `scroll` | `bar`, `dir`: `up` / `down` | колесо над модулем бара |
| `query` | `text` (уже без префикса) | ввод в лаунчере; на каждую букву |
| `pick` | `id` | в лаунчере выбрали твой пункт с полем `"id"` |
| `track` | `title`, `artist`, `status` (`Playing` / `Paused` / …) | сменился трек или пауза (нужен `events = ["track"]`) |
| `notify` | `app`, `summary`, `body` | пришло уведомление (`"notify"` в events) |
| `workspace` | `idx`, `name` | сменился рабочий стол (`"workspace"` в events) |

`params` — объект «ключ → значение» по всем `[[param]]`: строка для `text` и `choice`,
true / false для `bool`. После `start` подписанный плагин сразу получает нынешние трек
и рабочий стол.

**stdin закрылся (EOF) — немедленно выходи.** Так шелл выключает плагин. Если не выйти
сам, через 2 секунды придёт SIGTERM, затем SIGKILL, всей группе процессов.

## Плагин → шелл (пиши в stdout, одна строка JSON, сразу flush)

**Модуль бара** — значок и/или текст; пустые `text` и `icon` скрывают модуль:
```json
{"bar": "temp", "text": "−3°", "icon": "snow", "color": "accent"}
```

**Виджет стола** — все поля по желанию:
```json
{"widget": "card", "title": "Москва", "text": "−3°", "lines": ["ветер 4 м/с", "снег"], "value": 0.4, "color": "ok"}
```
`title` — мелкая серая строка сверху, `text` — крупно, `lines` — до 12 строк (что не
влезло в размер виджета, обрежется), `value` от 0 до 1 — полоска внизу.

**Ответ лаунчеру** — `results` равен тексту запроса, на который отвечаешь (ответ на
устаревший запрос не показывается); до 30 пунктов:
```json
{"results": "моск", "items": [
  {"title": "Москва −3°", "sub": "скопировать", "copy": "Москва −3°"},
  {"title": "Открыть прогноз", "open": "https://example.com"},
  {"title": "Обновить", "sub": "сейчас", "id": "refresh"},
  {"title": "Терминал", "exec": ["kitty"], "icon": "utilities-terminal", "keywords": "term"}
]}
```
Действие по Enter: `copy` — в буфер, `open` — ссылку в браузере, `exec` — запустить
argv, `id` — прислать тебе `pick`. `icon` — имя значка из темы значков (freedesktop).

**Всплывающее уведомление:**
```json
{"notify": {"title": "Погода", "body": "обновлено"}}
```

Писать можно когда угодно, не только в ответ на событие: например, обновлять бар по
таймеру из своего потока.

### Цвета (`color`)
`accent` (акцент темы), `dim`, `ok` (зелёный), `warn` (жёлтый), `red`, `text`
(по умолчанию) или `#rrggbb`. В модуле бара цвет красит значок, а если значка нет —
текст.

### Значки бара (`icon`) — только эти пиксельные имена
```
keys copy send stop plus gear close max restore min search down up left right check
folder trash pin drop image power user bolt leaf gauge lock speaker mute mic float tile
coffee moon sun calc qr term reboot exit top shade sticky wifi net cloud cloudsun rain
snow storm fog lan dev_mouse dev_kbd dev_headphones dev_headset dev_pad dev_tablet
dev_phone dev_pc dev_speaker dev_tv dev_printer dev_camera bt play pause next prev bell
bellx cpu fan temp ram clock cal grid drag eye repeat shuffle music vinyl about chart
menu dots camera cursor pen rect arrow marker mosaic count text window screen timer
rotl rotr fliph fit one full zoomin zoomout crop save slides redo
```

## Правила, которые нельзя нарушать

1. **В stdout — только JSON, одна строка на сообщение, и flush после каждой**
   (Python: `print(json.dumps(o, ensure_ascii=False), flush=True)` или `python3 -u`).
   Строку, которая не разбирается как JSON, шелл пропускает и пишет в свой лог.
2. **Отладка и логи — только в stderr.** Шелл пишет их в свой лог с пометкой
   `plugin <имя>:`, а последнюю непустую строку показывает, если плагин упал.
3. **Не блокируй чтение stdin.** Медленную работу (сеть, тяжёлые команды) делай в
   отдельном потоке и пиши результат, когда будет готов. Для `query` отвечай быстро:
   запросы идут на каждую букву.
4. **Выходи по EOF на stdin.**
5. **Не падай.** Если программа выходит сама, шелл поднимает её снова. После трёх
   падений за минуту плагин помечается «упал» и ждёт кнопки «перезапуск».
6. Модуль бара — короткий: несколько символов или слово. Это бар, а не окно.
7. Секретов в `plugin.toml` не храни: параметры лежат открытым текстом в
   `~/.config/hikari/settings.json`.

## Как пользователь включает части плагина

Вкладка настроек **«плагины»** (раздел «инструменты»):
- переключатель включает и выключает плагин целиком;
- «бар: <имя>» — щелчками выбирается место модуля: слева → по центру → справа → нет;
- «+ на стол: <имя>» — поставить виджет; потом его двигают в режиме расстановки
  виджетов, ПКМ меняет размер, цвет и подложку;
- параметры из `[[param]]`;
- лаунчеру ничего включать не нужно: работает, пока плагин запущен.

## Проверка без шелла

Программу можно погонять руками:
```sh
cd ~/.config/hikari/plugins/weather
printf '%s\n' '{"event":"start","lang":"ru","params":{"city":"Moscow"}}' \
              '{"event":"click","bar":"temp","button":"left"}' \
              '{"event":"query","text":"моск"}' | ./main.py
```
Каждая строка вывода должна разбираться `jq -c .`. Статус и ошибку плагина видно во
вкладке «плагины».

## Минимальный рабочий пример (Python)

`plugin.toml`:
```toml
name = "Часы с секундами"
exec = "main.py"
[[bar]]
id = "sec"
name = "секунды"
```

`main.py` (`chmod +x main.py`):
```python
#!/usr/bin/env python3
import json, sys, threading, time

def send(o):
    print(json.dumps(o, ensure_ascii=False), flush=True)

def tick():
    while True:
        send({"bar": "sec", "text": time.strftime("%S"), "icon": "clock", "color": "accent"})
        time.sleep(1)

threading.Thread(target=tick, daemon=True).start()
for line in sys.stdin:                      # события; конец stdin — выход
    ev = json.loads(line)
    if ev.get("event") == "click":
        send({"notify": {"title": "время", "body": time.strftime("%H:%M:%S")}})
```

Полный пример со всем сразу (бар, виджет, лаунчер, события, параметры трёх типов) —
`examples/plugins/demo` в репозитории hikari.
