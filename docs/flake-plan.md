# План: Nix flake для hikari

Просьба: «пакет и модуль». Какой модуль нужен, просивший не знает; у шеллов часто есть и NixOS, и
Home Manager. Делаем оба и hjem. Всё в ветке `flake-test`.

## Состояние

`flake.lock` создан, все пять пакетов, `devShell` и модули NixOS, Home Manager и hjem вычисляются
(nix 2.34, 31.12.2026). Сам пакет в nix **ещё ни разу не собирался**, проверка в виртуальной машине не
запускалась.

## Файлы

| файл | что в нём |
| --- | --- |
| `flake.nix`, `flake.lock` | `packages`, `overlays.default`, `nixosModules`, `homeModules`, `hjemModules`, `devShells`, `checks` |
| `nix/package.nix` | сборка |
| `nix/nixos.nix`, `nix/home.nix`, `nix/hjem.nix` | модули |
| `nix/common.nix`, `nix/options.json` | общие опции и список настроек; список пишет тест `src/nix_options.rs` |

Системы: `x86_64-linux`, `aarch64-linux`.

## 1. Пакет

- `rustPlatform.buildRustPackage`, `cargoLock.lockFile` (git-зависимостей в `Cargo.lock` нет).
- Параметры: `compositor` (`niri` по умолчанию, `sway`, `hyprland`, `umbriel`, `labwc`) и `features`
  (по умолчанию `[ "full" ]`; `fan` только вручную).
- Выходы: `hikari` (niri), `hikari-sway`, `hikari-hyprland`, `hikari-umbriel`, `hikari-labwc`.
- Сборка: `pkg-config`, `makeWrapper`; библиотеки `pam`, `libxkbcommon`, `wayland`. Точный список
  покажет первая сборка.
- Установить `assets/hikari.desktop` и `assets/hikari.svg`, как `install.sh`.
- Внешние программы добавить в `PATH` обёрткой (`--suffix`, чтобы системные были главнее): `curl`,
  `ffmpeg`, `ffmpegthumbnailer`, `imagemagick`, `wl-clipboard`, `wtype`, `grim`, `zbar`,
  `tesseract`, `playerctl`, `pulseaudio` (pactl, parec), `pipewire`, `wlsunset`, `bubblewrap`,
  `sqlite`, `bat`, `glib` (gio, gsettings), `fontconfig`, `xdg-utils`, `xdg-user-dirs`,
  `networkmanager`, gstreamer с плагинами.
- `weather`: `ORT_DYLIB_PATH` на `onnxruntime` из nixpkgs. CUDA и ROCm не тянуть.
- Тесты в пакете выключены (`doCheck = false`): им нужны шрифты и окружение.

## 2. Правки в коде

- `build.rs`: брать `HIKARI_COMMIT` из окружения, если он задан. В песочнице nix нет `.git`,
  flake передаст `self.rev`.
- Обновление (`src/update.rs`): для сборки из nix выключить проверку и кнопки. Сейчас шелл
  попробует собрать себя `cargo` и записать в `/nix/store`. Вместо этого написать «обновляется
  через nix». Признак — путь бинарника в `/nix/store`.
- `hikari restart` после `nixos-rebuild switch` запустит старый бинарник из store. Проверить и при
  необходимости брать `hikari` из `PATH`.
- Проверить поиск шрифтов, значков и `pacman` (источник задач, на NixOS его нет).

## 3. Модули

Общие опции `programs.hikari`: `enable`, `package`, `settings` (объявленное), `initialSettings` (начальное).

`systemd.enable` — пользовательская служба от `graphical-session.target`, есть во всех трёх модулях.

- **NixOS**: пакет в `systemPackages`.
  По умолчанию сервисы, от которых зависят виджеты (`upower`, `power-profiles-daemon`, bluetooth,
  NetworkManager), не включать.
- **Home Manager** (`homeModules.default`): `home.packages`, `settings`.
- **hjem** (`hjemModules.default`): `packages` и файл настроек через `xdg.config.files`.

### `settings.json`

Шелл сам пишет этот файл из окна настроек. Запись идёт через временный файл и переименование, так
что симлинк из store будет заменён обычным файлом, а следующая активация на нём споткнётся.

Поэтому объявленное лежит отдельно, в `hikari-declared.json` (`/etc/xdg` у NixOS, `~/.config` у Home
Manager и hjem; своё главнее общего), и шелл накладывает его поверх `settings.json` при каждом чтении
(`config::current_object`). Менять его в окне настроек нельзя, значение сразу возвращается.
`initialSettings` копируется в `settings.json`, только пока того нет.

### Блокировка

Шелл пишет свой PAM-файл в папку состояния и открывает его через `pam_start_confdir`, так что
`security.pam.services.hikari-lock` не нужен. `pam_unix` на NixOS должен проверять пароль через
`/run/wrappers/bin/unix_chkpwd`, но это надо проверить **в виртуальной машине** до того, как кто-то
заблокирует настоящий экран.

## 4. Проверка

На этой машине nix не установлен. Нужно одно из двух: поставить nix или отдать ветку тому, кто
просил.

1. `nix flake check`, `nix build .#hikari` и остальные четыре.
2. `checks`: по `nixosTest` на модуль — опции применяются, файлы на месте.
3. `nixos-rebuild build-vm`: шелл под niri, блокировка и разблокировка, лаунчер, скриншот.

## 5. Порядок

1. `package.nix` и `flake.nix`.
2. Правки `build.rs` и обновления, затем `./check.sh`.
3. Модуль NixOS.
4. Home Manager и hjem.
5. `README.md`: как подключить.
