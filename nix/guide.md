# Настройки hikari в nix

<!-- Файл собирается сам: вступление — nix/guide.md, таблицы — src/nix_options.rs -->

`programs.hikari.settings` — те же ключи, что в `~/.config/hikari/settings.json`. Задавай только то, что
хочешь закрепить: остальное меняется в окне настроек.

## Как найти нужное

### Проще всего: мышью

1. Настрой шелл в его окне настроек.
2. Посмотри, что изменилось. Звёздочка — отличается от значения по умолчанию:

   ```sh
   hikari config list | grep '^\*'
   ```

   ```
   * barPos = "bottom"
   * barRight = ["tray","net","vol"]
   * glass = 0.6
   ```

3. Перенеси нужные строки в `settings`. В списках убери запятые, в конце строки поставь `;`:

   ```nix
   programs.hikari.settings = {
     barPos = "bottom";
     barRight = [ "tray" "net" "vol" ];
     glass = 0.6;
   };
   ```

### По названию

```sh
hikari config list | grep -i dock   # всё про док
hikari config get barRight          # одно значение
```

Или ищи по этой странице: Ctrl+F понимает и ключ, и русское описание.

### Средствами nix

- Home Manager: `man home-configuration.nix`, искать `programs.hikari`.
- NixOS: `nixos-option programs.hikari.settings.barPos`.

## JSON → nix

| в `config list` | в nix |
| --- | --- |
| `["a","b"]` | `[ "a" "b" ]` |
| `{"DP-1":"/a.png"}` | `{ "DP-1" = "/a.png"; }` |
| `true`, `12`, `0.6`, `"текст"` | так же |

Большое (виджеты, плитки островка) можно вставить как есть:

```nix
widgets = builtins.fromJSON ''[{"id":1,"kind":"clock","x":40,"y":40}]'';
```

## Автозапуск

Шелл может запускаться службой вместе с графической сессией. Одинаково в NixOS, Home Manager и hjem:

```nix
programs.hikari.systemd.enable = true;
```

Запуск hikari из конфига компоновщика тогда убери: второй шелл не запустится, и служба будет падать. Служба держится за
`graphical-session.target`: её поднимает, например, `niri-session`. Журнал — `journalctl --user -u hikari`.

## Цвета от Matugen

Шелл может брать всю палитру у Matugen (или у своей замены ему) вместо собственных тонов. Включается
внизу вкладки «Тема и цвет» или так:

```nix
programs.hikari.settings.matugen = true;
```

Палитру шелл ждёт в `~/.local/state/hikari/matugen.json` и перечитывает сам, когда файл меняется. Писать
его должен Matugen при каждой генерации: `/nix/store` только для чтения. Шаблон —
`examples/matugen/hikari.json`, в окне настроек его копирует кнопка:

```toml
[templates.hikari]
input_path = "~/.config/matugen/templates/hikari.json"
output_path = "~/.local/state/hikari/matugen.json"
```

Чтобы палитра менялась вместе с обоями, задай команду: шелл запустит её сам, когда обои сменятся.
`{path}` — картинка, `{mode}` — `dark` или `light`. Если шелл запущен службой, пиши полный путь к программе.
Без `--source-color-index` matugen 4 спрашивает цвет в терминале, а из шелла завершается ошибкой.

```nix
programs.hikari.settings.matugenCmd = "${pkgs.matugen}/bin/matugen image {path} --source-color-index 0";
```

Шаблон не обязателен: подходит вывод `matugen image ОБОИ --source-color-index 0 --json hex` и простой список вида
`{"primary": "#a1c9fd", "surface": "#111418"}`. Обязательна только роль `primary`.

## Что важно знать

- Объявленное в окне настроек не меняется: значение сразу вернётся.
- Наборы (`{ }`) сливаются по ключам, списки заменяются целиком.
- Убрал ключ из nix — может остаться последнее значение, но его снова можно менять мышью. Вернуть исходное:
  `hikari config reset КЛЮЧ`.
- Неверный тип — ошибка при сборке системы. Неизвестный вариант (`barPos = "middle"`) шелл заменит
  значением по умолчанию.
- Ключа нет в таблице — его всё равно можно задать, проверки типа не будет.
- `/nix/store` читают все пользователи системы: не пиши туда `wallhavenKey`.
- `initialSettings` — те же ключи, но кладутся один раз, пока файла настроек нет.

## Все настройки
