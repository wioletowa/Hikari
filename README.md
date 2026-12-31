![Hikari — шелл для Wayland в одном бинарнике: niri, Hyprland, sway, labwc, umbriel](assets/readme/hero.png)

<p align="center">
  <a href="#установка">Установка</a> ·
  <a href="#модули">Модули</a> ·
  <a href="CHANGELOG.md">Что нового</a> ·
  <a href="https://github.com/Trendorin/yami">Оригинальный проект: yami</a>
</p>

Бар, док, виджеты, лаунчер, уведомления, экран блокировки и настройки — одной программой.
Версия 1.0.0 нарисована заново в духе Nothing OS: гладкие формы, круглые плитки, точечные знаки.

## Один цвет на всё

Hikari берёт акцент из обоев и красит им себя и программы: VS Code, Neovim, Discord,
Telegram, Firefox, Ghostty и другие.

![Акцент: цвет берётся из обоев и красит программы](assets/readme/accent.png)

## Живые обои

Погода идёт прямо на обоях, а часы могут прятаться за объектом на картинке.
Включи «атмосферу», и картинка расплывётся по столу мягкими пятнами своих цветов.
У каждого монитора свои обои и свои эффекты.

![Погода на обоях: снег, дождь, гроза, туман](assets/readme/weather.png)

## Скриншоты

Выдели область, порисуй поверх и скопируй. Ещё можно распознать и перевести текст,
прочитать QR-код, а в niri и umbriel записать видео.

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

Понадобится Rust (`cargo`). Без флагов откроется меню:

| клавиша | что делает |
|---|---|
| `↑` `↓` | выбрать строку |
| `пробел` | включить или выключить модуль |
| `←` `→` | сменить WM, потоки, установку |
| `a` | все модули или ни одного |
| `Enter` | собрать |
| `q`, `Esc` | выйти |

Hikari встанет в `~/.local/bin`, появится в меню приложений и сразу запустится. Если он уже
работает, перезапустится сам. Обновиться — `git pull` и снова `./install.sh` или в настройках: «О шелле» → «Обновление».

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

### Nix

```nix
inputs.hikari.url = "github:wioletowa/Hikari";
```

Модуль: `hikari.nixosModules.default`, `hikari.homeModules.default` или
`hikari.hjemModules.default`.

```nix
programs.hikari = {
  enable = true;
  # под sway, Hyprland, umbriel, labwc: hikari.packages.${system}.hikari-sway и т. д.

  # задано здесь — главнее окна настроек; остальное меняется в нём как обычно
  settings = {
    lang = "ru";
    barPos = "bottom";
    barRight = [ "tray" "net" "vol" "bat" "calc" "shade" ];
    glass = 0.6;
  };

  # кладётся один раз, пока файла настроек нет
  initialSettings.light = true;
};
```

Ключи — как в `~/.config/hikari/settings.json`, все с типами и значениями по умолчанию: `nix/options.json`.
Удобно настроить шелл мышью и перенести: `hikari config list` помечает изменённое звёздочкой.
Всё из `settings` видно всем в `/nix/store`: ключ Wallhaven туда не пиши.

MIT, шрифты — OFL, цифры Geometric Digits — Public Domain (`fonts/`).
