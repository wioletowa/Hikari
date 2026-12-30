![Hikari — пиксельный шелл для Wayland в одном бинарнике: niri, Hyprland, sway, labwc, umbriel](assets/readme/hero.png)

<p align="center">
  <a href="#установка">Установка</a> ·
  <a href="#модули">Модули</a> ·
  <a href="CHANGELOG.md">Что нового</a> ·
  <a href="https://github.com/Trendorin/yami">Оригинальный проект: yami</a>
</p>

## Один цвет на всё

Hikari берёт акцент из обоев и красит им себя и программы: VS Code, Neovim, Discord,
Telegram, Firefox, Ghostty и другие.

![Акцент: цвет берётся из обоев и красит программы](assets/readme/accent.png)

## Живые обои

Погода идёт прямо на обоях, а часы могут прятаться за объектом на картинке.
У каждого монитора свои обои и свои эффекты.

![Погода на обоях: снег, дождь, гроза, туман](assets/readme/weather.png)

## Скриншоты

Выдели область, порисуй поверх и скопируй. Ещё можно распознать и перевести текст,
прочитать QR-код, а в niri записать видео.

![Скриншоты: выделить, разметить, скопировать или сохранить](assets/readme/snap.png)

## Автоматизация

Правила читаются как фраза: когда, если, сделать. Например, вечером включить ночной свет,
а в игре спрятать бар и док.

![Автоматизация: когда, если, сделать](assets/readme/flow.png)

## Модули

| флаг | что даёт |
|---|---|
| `--launcher` | лаунчер: приложения, калькулятор, курсы и единицы, перевод |
| `--clipboard` | история буфера обмена: текст, код, цвета, картинки, файлы |
| `--snap` | скриншоты: область с разметкой, окно, монитор, текст и QR |
| `--desktop` | значки на рабочем столе |
| `--weather` | эффекты обоев: погода, часы за объектом (нужен onnxruntime) |
| `--wallhaven` | поиск и загрузка обоев с wallhaven.cc |
| `--recolor` | значки папок цвета акцента (Papirus, Neuwaita) |
| `--fan` | вентилятор ThinkPad через thfn-gtk, в `--all` не входит |

## Установка

```sh
git clone https://github.com/wioletowa/Hikari hikari
cd hikari
./install.sh
```

Понадобится Rust (`cargo`)
| клавиша | что делает |
|---|---|
| `↑` `↓` | выбрать строку |
| `пробел` | включить или выключить модуль |
| `←` `→` | сменить WM, потоки, установку |
| `a` | все модули или ни одного |
| `Enter` | собрать |
| `q`, `Esc` | выйти |

Hikari встанет в `~/.local/bin`, появится в меню приложений и сразу запустится. Если он уже
работает, перезапустится сам. Обновиться — `git pull` и снова `./install.sh` или же в настройках в пункте `обновление`

Без меню — флагами:

```sh
./install.sh --all                 # все модули, niri
./install.sh --all --hyprland      # или --sway, --labwc, --umbriel
./install.sh --launcher --snap     # только выбранные модули
./install.sh --all --no-install    # собрать, но не ставить
```

Другая папка — `--prefix ПАПКА`, все флаги — `./install.sh --help`.

<img src="assets/readme/made.gif" align="right" width="180" alt="I made-">

Автозапуск в niri, `~/.config/niri/config.kdl`:

```kdl
spawn-at-startup "hikari"
```

Все команды: `hikari help`.

MIT, шрифты — OFL, цифры Geometric Digits — Public Domain (`fonts/`).
