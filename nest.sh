#!/bin/sh
# Шелл во вложенном niri (окно на текущем столе) — проверить правку без установки.
#   ./nest.sh start          — собрать (без оптимизаций), поднять niri в окне и шелл в нём
#   ./nest.sh reload         — пересобрать и перезапустить только шелл
#   ./nest.sh shot [файл]    — снимок вложенного экрана (по умолчанию target/nest/shot.png)
#   ./nest.sh msg …          — hikari msg … во вложенный шелл
#   ./nest.sh niri …         — niri msg … во вложенный niri (action spawn, outputs…)
#   ./nest.sh log            — хвост лога шелла (паники, eprintln)
#   ./nest.sh stop           — закрыть
# Всё своё: XDG-папки в target/nest (настройки при первом запуске копируются из ~/.config),
# отдельная сессия D-Bus — уведомления и трей настоящего шелла не трогаются.
# FEATURES=desktop,recolor ./nest.sh start — другие модули (по умолчанию full).
# WM=umbriel ./nest.sh start — вложенный umbriel и сборка под него (./nest.sh umbriel … — его команды);
# остальные команды сами видят, какой компоновщик поднят.
# NEST=base ./nest.sh start — отдельная песочница с пустыми настройками (target/nest-base) на копии уже
# собранного шелла: в ней собирают настройки по умолчанию. С NEST=base — и остальные команды к ней.
set -eu

cd "$(dirname "$0")"
root="$PWD"
base="${NEST:-}"
nest="$root/target/nest${base:+-$base}"
# вне $HOME: иначе порталы (doc, gvfs) вложенного сеанса монтируются сюда и лезут в файловый менеджер
# своя папка у каждой копии проекта (worktree): иначе `start` в одной стирает сокеты другой
run="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/hikari-nest-$(printf %s "$root" | cksum | cut -d' ' -f1)${base:+-$base}"
bin="$root/target/debug/hikari"
[ -n "$base" ] && bin="$nest/hikari"
features="${FEATURES:-full}"
# какой вложенный компоновщик: из WM или по тому, что уже поднято
wm="${WM:-$(cat "$nest/wm" 2>/dev/null || echo niri)}"
[ "$wm" = umbriel ] && features="$features,umbriel"

host_display="${WAYLAND_DISPLAY:-wayland-1}"
case "$host_display" in
    /*) ;;
    *) host_display="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/$host_display" ;;
esac

sandbox_env() {
    export XDG_RUNTIME_DIR="$run"
    export XDG_CONFIG_HOME="$nest/config"
    export XDG_STATE_HOME="$nest/state"
    export XDG_CACHE_HOME="$nest/cache"
    export XDG_DATA_HOME="$nest/data"
    # «обновление» шелла ставит сюда, а не в ~/.local/bin (update.rs)
    export HIKARI_PREFIX="$nest/bin"
}

# все шеллы песочницы, и осиротевшие (их niri упал, shell.pid уже перезаписан): только процессы
# нашего бинарника, у которых XDG_CONFIG_HOME — папка песочницы. Настоящий сеанс так не задеть,
# даже если он запущен из той же сборки
nest_shells() {
    for d in /proc/[0-9]*; do
        [ "$(readlink "$d/exe" 2>/dev/null)" = "$bin" ] || continue
        tr '\0' '\n' <"$d/environ" 2>/dev/null | grep -qx "XDG_CONFIG_HOME=$nest/config" || continue
        echo "${d#/proc/}"
    done
}

kill_nest_shells() {
    for p in $(nest_shells); do
        kill "$p" 2>/dev/null || true
    done
    i=0
    while [ -n "$(nest_shells)" ] && [ $i -lt 30 ]; do sleep 0.1; i=$((i + 1)); done
    for p in $(nest_shells); do
        kill -9 "$p" 2>/dev/null || true
    done
}

niri_sock() {
    ls "$run"/niri.*.sock 2>/dev/null | head -n1
}

umbriel_sock() {
    ls "$run"/umbriel-*.sock 2>/dev/null | head -n1
}

# команды вложенному компоновщику — только по его живому сокету. Пустой сокет нельзя: клиент
# umbriel (и niri) тогда идёт на сокет по умолчанию — в НАСТОЯЩИЙ сеанс (так однажды ушёл
# session-quit и закрыл сеанс пользователя)
nest_umbriel() {
    s="$(umbriel_sock)"
    case "$s" in "$run"/*) ;; *) echo "вложенный umbriel не запущен" >&2; return 1 ;; esac
    [ -S "$s" ] || { echo "вложенный umbriel не запущен" >&2; return 1; }
    UMBRIEL_SOCKET="$s" umbriel "$@"
}

nest_niri() {
    s="$(niri_sock)"
    case "$s" in "$run"/*) ;; *) echo "вложенный niri не запущен" >&2; return 1 ;; esac
    [ -S "$s" ] || { echo "вложенный niri не запущен" >&2; return 1; }
    NIRI_SOCKET="$s" niri "$@"
}

wm_sock() {
    if [ "$wm" = umbriel ]; then umbriel_sock; else niri_sock; fi
}

# команда шелла внутри: пишет свой pid и лог
shell_cmd() {
    echo "echo \$\$ >'$nest/shell.pid'; RUST_BACKTRACE=1 exec '$bin' >>'$nest/shell.log' 2>&1"
}

build() {
    mkdir -p "$nest"
    # своя копия: правки и пересборки проекта эту песочницу не трогают, свежую берут start и reload
    if [ -n "$base" ]; then
        cp "$root/target/debug/hikari" "$bin.new" && mv -f "$bin.new" "$bin"
        return
    fi
    if cargo build --features "$features" >"$nest/build.log" 2>&1; then
        grep -E '^warning:' -A5 "$nest/build.log" || true
    else
        status=$?
        cat "$nest/build.log" >&2
        exit "$status"
    fi
}

# шелл внутри: через niri, чтобы получил его окружение (дисплей, сокет niri, D-Bus)
spawn_shell() {
    if [ "$wm" = umbriel ]; then
        # spawn umbriel — одна строка для sh -c: команду шелла — в скрипт рядом
        shell_cmd >"$nest/shell.sh"
        nest_umbriel msg spawn sh "$nest/shell.sh" >/dev/null
        return
    fi
    nest_niri msg action spawn -- sh -c "echo \$\$ >'$nest/shell.pid'; RUST_BACKTRACE=1 exec '$bin' >>'$nest/shell.log' 2>&1" >/dev/null
}

start_umbriel() {
    shell_cmd >"$nest/shell.sh"
    # в XDG-папке песочницы: туда же шелл пишет свои подключаемые файлы (цвета, курсор, приватность)
    mkdir -p "$nest/config/umbriel"
    cat >"$nest/config/umbriel/config.toml" <<EOF
[general]
show_cheatsheet = false
autostart = ["sh $nest/shell.sh"]
[appearance]
prefer_no_csd = true
[keybinds]
"Mod+S" = "spawn $bin msg settings"
"Mod+Escape" = "spawn $bin msg power"
"Mod+Q" = "window-close"
"Mod+T" = "spawn foot"
EOF
    (
        sandbox_env
        export WAYLAND_DISPLAY="$host_display"
        unset UMBRIEL_SOCKET NIRI_SOCKET DISPLAY
        exec setsid dbus-run-session -- umbriel >"$nest/niri.log" 2>&1
    ) &
}

case "${1:-}" in
    start)
        build
        # pid не пустой: dash на «kill -0 ""» отвечает успехом
        npid="$(cat "$nest/niri.pid" 2>/dev/null || true)"
        if [ -n "$(wm_sock)" ] && [ -n "$npid" ] && kill -0 "$npid" 2>/dev/null; then
            echo "уже запущен: ./nest.sh reload"
            exit 0
        fi
        # шелл от прошлого запуска мог пережить свой niri и копить память — убрать
        kill_nest_shells
        rm -rf "$run"
        mkdir -p -m 700 "$run"
        mkdir -p "$nest/config" "$nest/state" "$nest/cache" "$nest/data"
        if [ -z "$base" ] && [ ! -e "$nest/config/hikari" ] && [ -d "$HOME/.config/hikari" ]; then
            cp -r "$HOME/.config/hikari" "$nest/config/hikari"
        fi
        echo "$wm" >"$nest/wm"
        if [ "$wm" = umbriel ]; then
            start_umbriel
            echo $! >"$nest/niri.pid"
            i=0
            while [ -z "$(umbriel_sock)" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
            [ -n "$(umbriel_sock)" ] || { echo "umbriel не поднялся, см. $nest/niri.log"; exit 1; }
            echo "вложенный umbriel: $(umbriel_sock)"
            exit 0
        fi
        cat >"$nest/niri.kdl" <<EOF
hotkey-overlay { skip-at-startup; }
prefer-no-csd
input {
    keyboard {
        xkb {
            layout "us,ru"
        }
    }
}
screenshot-path null
spawn-at-startup "sh" "-c" "echo \$\$ >'$nest/shell.pid'; RUST_BACKTRACE=1 exec '$bin' >>'$nest/shell.log' 2>&1"
debug {
    // свои имена на своей шине (dbus-run-session): без них портал не отдаёт сочетания и запись экрана
    dbus-interfaces-in-non-session-instances
}
binds {
    Mod+Shift+F8 repeat=false {
        press { spawn "$bin" "annotate" "press"; }
        release { spawn "$bin" "annotate" "release"; }
    }
    Mod+S { spawn "$bin" "msg" "settings"; }
    Mod+Escape { spawn "$bin" "msg" "power"; }
    Mod+Q { close-window; }
    Mod+T { spawn "foot"; }
}
EOF
        # Старые версии niri принимают отдельные сочетания, но не press/release.
        if ! niri validate -c "$nest/niri.kdl" >/dev/null 2>&1; then
            sed -i '/Mod+Shift+F8 repeat=false {/,/^    }/c\    Mod+Shift+F8 { spawn "'"$bin"'" "annotate"; }\n    Mod+Shift+F9 { spawn "'"$bin"'" "annotate" "clear"; }' "$nest/niri.kdl"
            niri validate -c "$nest/niri.kdl" || exit 1
        fi
        (
            sandbox_env
            export WAYLAND_DISPLAY="$host_display"
            unset NIRI_SOCKET DISPLAY
            exec setsid dbus-run-session -- niri -c "$nest/niri.kdl" >"$nest/niri.log" 2>&1
        ) &
        echo $! >"$nest/niri.pid"
        # сокет niri и первый кадр шелла
        i=0
        while [ -z "$(niri_sock)" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
        [ -n "$(niri_sock)" ] || { echo "niri не поднялся, см. $nest/niri.log"; exit 1; }
        echo "вложенный niri: $(niri_sock)"
        ;;
    reload)
        build
        sandbox_env
        "$bin" msg quit >/dev/null 2>&1 || true
        # прошлый должен уйти совсем: живой сокет — и новый решит, что шелл уже запущен. Только
        # свой, по номеру из shell.pid: тот же бинарник может работать и в настоящем сеансе
        pid="$(cat "$nest/shell.pid" 2>/dev/null || true)"
        if [ -n "$pid" ]; then
            i=0
            while kill -0 "$pid" 2>/dev/null && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
            kill -9 "$pid" 2>/dev/null || true
        fi
        rm -f "$run/hikari.sock"
        spawn_shell
        # отвечает — значит, готов принимать msg
        i=0
        while ! "$bin" msg ping >/dev/null 2>&1 && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done
        ;;
    pointer)
        # курсор вложенного композитора (wlrctl, виртуальный указатель): ./nest.sh pointer move DX DY …
        # только в сокет под $run — пустой или чужой сокет ушёл бы в настоящий сеанс
        sandbox_env
        [ -S "$run/wayland-1" ] || { echo "вложенный композитор не запущен" >&2; exit 1; }
        shift
        WAYLAND_DISPLAY="$run/wayland-1" wlrctl pointer "$@"
        ;;
    shot)
        out="${2:-$nest/shot.png}"
        sandbox_env
        disp=wayland-1
        if [ "$wm" = umbriel ]; then
            sock="$(umbriel_sock)"
            [ -n "$sock" ] || { echo "вложенный umbriel не запущен" >&2; exit 1; }
            disp="$(basename "$sock" .sock)"
            disp="${disp#umbriel-}"
        fi
        WAYLAND_DISPLAY="$disp" grim "$out"
        echo "$out"
        ;;
    msg)
        shift
        sandbox_env
        exec "$bin" msg "$@"
        ;;
    niri)
        shift
        nest_niri msg "$@"
        ;;
    umbriel)
        shift
        nest_umbriel "$@"
        ;;
    log)
        tail -n "${2:-40}" "$nest/shell.log"
        ;;
    stop)
        pid="$(cat "$nest/niri.pid" 2>/dev/null || true)"
        # номер мог уйти чужому процессу: трогать, только если это наш dbus-run-session
        if [ -n "$pid" ] && tr '\0' ' ' <"/proc/$pid/cmdline" 2>/dev/null | grep -q '^dbus-run-session'; then
            # без quit-команд компоновщику: только сигнал своей группе процессов (setsid при запуске)
            kill -- "-$pid" 2>/dev/null || kill "$pid" 2>/dev/null || true
        fi
        # шелл запускает сам niri — он не в группе процессов выше и переживал остановку
        kill_nest_shells
        rm -f "$nest/niri.pid" "$nest/wm" "$nest/shell.pid"
        ;;
    *)
        sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'
        ;;
esac
