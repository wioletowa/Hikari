#!/bin/sh
# Сборка hikari с нужными модулями и установка в ~/.local/bin.
#   ./install.sh                         — меню: модули, компоновщик, потоки (без терминала — только ядро)
#   ./install.sh --fan --desktop         — ядро и выбранные модули
#   ./install.sh --all                   — всё, кроме --fan (его — отдельно)
#   ./install.sh --sway --all            — под sway (--hyprland, --umbriel, --labwc — под них; без них — niri)
#   ./install.sh --all --no-install      — только собрать (target/release/hikari)
set -eu

usage() {
    cat <<'EOF'
hikari installer

  no options    interactive menu (without a terminal: core only)

  --fan         ThinkPad fan control in the bar (thfn-gtk daemon)
  --wallhaven   Wallhaven wallpaper search and download
  --desktop     desktop icons from ~/Desktop, drag and drop, file clipboard
  --recolor     recolor folder icons to the accent (Papirus, Neuwaita)
  --privacy     hide app windows from screencasts (bar lock)
  --weather     wallpaper effects: weather (snow, rain, fog, light), clock behind
                an object, AI object cutout (needs onnxruntime)
  --launcher    built-in launcher: apps, calculator, currency, translation (curl, wl-copy)
  --clipboard   clipboard history: text, code, colours, images, files, pins, private mode
  --snap        screenshots: area with markup, window with frame and shadow, text and QR (wl-copy)
  --all         every module above except --fan (enable it separately)

  --sway        build for sway instead of niri
  --hyprland    build for Hyprland instead of niri
  --umbriel     build for umbriel instead of niri
  --labwc       build for labwc instead of niri
                (privacy needs niri or umbriel: it is left out of sway, Hyprland and labwc builds)

  --prefix DIR  install into DIR (default ~/.local/bin)
  --rename      move settings from the old name yami-lite (on by itself while traces remain)
  --no-install  only build
  -h, --help    this help
EOF
}

features=""
prefix="${HOME}/.local/bin"
install=1
wm=""
add() { features="${features:+$features,}$1"; }

# меню без флагов: модули, компоновщик, потоки сборки, ставить ли. С флагами и без терминала
# (обновлялка шелла) не открывается.
modules="wallhaven desktop recolor privacy weather launcher clipboard snap fan"

# описание модуля — в $text (не через $(…): подпроцесс на каждую строку тормозит кадр)
about() {
    case "$1" in
        wallhaven) text="wallpaper search and download" ;;
        desktop) text="desktop icons, drag and drop, file clipboard" ;;
        recolor) text="folder icons in the accent color" ;;
        privacy) text="hide windows from screencasts (niri, umbriel)" ;;
        weather) text="wallpaper effects, AI cutout (onnxruntime)" ;;
        launcher) text="apps, calculator, currency, translation" ;;
        clipboard) text="clipboard history" ;;
        snap) text="screenshots with markup, text and QR" ;;
        fan) text="ThinkPad fan control, thfn-gtk (do not install)" ;;
    esac
}

# следующее или предыдущее слово по кругу: cycle ТЕКУЩЕЕ ШАГ СЛОВА…
cycle() {
    cur=$1 step=$2
    shift 2
    n=0 at=0
    for w in "$@"; do
        [ "$w" = "$cur" ] && at=$n
        n=$((n + 1))
    done
    shift $(((at + step + n) % n))
    echo "$1"
}

# строка кадра: дописать и стереть хвост прошлой
line() { frame="$frame$1$esc[K$nl"; }

# полоска у строки под курсором — в $bar, цвет имени — в $name
focus() {
    if [ "$1" = "$pos" ]; then
        bar="$accent▌$off" name=$bold
    else
        bar=' ' name=
    fi
}

# строка выбора: choice НОМЕР ПОДПИСЬ ВЫБРАННОЕ СЛОВА…; выбранное — плашкой
choice() {
    focus "$1"
    pad='             '
    while [ ${#pad} -gt $((13 - ${#2})) ]; do pad=${pad#?}; done
    out="  $bar $name$2$off$pad"
    if [ "$1" = "$pos" ]; then pill=$esc'[1;7;35m'; else pill=$esc'[7m'; fi
    picked=$3
    shift 3
    for w in "$@"; do
        case "$w" in
            half) label="half · $half" ;;
            all) label="all · $cpus" ;;
            one) label=1 ;;
            *) label=$w ;;
        esac
        if [ "$w" = "$picked" ]; then
            out="$out$pill $label $off"
        else
            out="$out$dim $label $off"
        fi
    done
    line "$out"
}

# кадр собирается целиком и выводится одним printf поверх прошлого, без стирания экрана —
# иначе моргает; ?2026 — синхронный вывод там, где терминал его умеет
draw() {
    frame=
    line ''
    line "  $accent█ █ █ █▄▀ ▄▀█ █▀█ █$off"
    line "  $accent█▀█ █ █ █ █▀█ █▀▄ █$off   ${dim}installer $version$off"
    line ''
    on=0
    for m in $modules; do
        case "$sel" in *" $m "*) on=$((on + 1)) ;; esac
    done
    line "  ${bold}modules$off  $dim$on of $count$off"
    i=0
    for m in $modules; do
        focus "$i"
        about "$m"
        case "$sel" in
            *" $m "*) mark="$accent●$off" ;;
            *) mark="$dim○$off" name=$dim$name ;;
        esac
        pad='           '
        while [ ${#pad} -gt $((11 - ${#m})) ]; do pad=${pad#?}; done
        line "  $bar $mark $name$m$off$pad$dim$text$off"
        i=$((i + 1))
    done
    line ''
    line "  ${bold}build$off"
    choice "$i" compositor "$comp" niri sway hyprland umbriel labwc
    choice $((i + 1)) threads "$jobs" one half all
    choice $((i + 2)) install "$put" yes no
    line ''
    frame="$frame  $accent↑↓$off$dim move  $off${accent}space$off$dim toggle  $off$accent←→$off$dim change  $off${accent}a$off$dim all/none  $off${accent}enter$off$dim build  $off${accent}q$off$dim quit$off$esc[K"
    printf '%s' "$esc[?2026h$esc[H$frame$esc[J$esc[?2026l"
}

restore() {
    stty "$saved"
    printf '\033[?7h\033[?25h\033[?1049l'
}

menu() {
    # всё, кроме fan
    sel=" ${modules% fan} "
    comp=niri jobs=all put=yes pos=0
    cpus=$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN)
    half=$((cpus > 1 ? cpus / 2 : 1))
    count=0
    for m in $modules; do count=$((count + 1)); done
    esc=$(printf '\033')
    nl='
'
    # цвета из палитры терминала — меню в его теме
    accent=$esc'[35m' bold=$esc'[1m' dim=$esc'[2m' off=$esc'[0m'
    version=$(sed -n '/^version = /{s/.*"\(.*\)"/\1/p;q;}' "$(dirname "$0")/Cargo.toml" 2>/dev/null || true)

    saved=$(stty -g)
    trap restore EXIT
    trap 'exit 130' INT TERM HUP
    stty -icanon -echo min 1 time 0
    # ?7l — без переноса: в узком окне строки обрезаются, а не ломают кадр
    printf '\033[?1049h\033[?25l\033[?7l'

    while :; do
        draw
        key=$(dd bs=1 count=1 2>/dev/null)
        # стрелки приходят тремя байтами; одиночный Esc — выход
        if [ "$key" = "$esc" ]; then
            stty min 0 time 1
            key=$esc$(dd bs=2 count=1 2>/dev/null)
            stty min 1 time 0
        fi
        step=0
        case "$key" in
            "$esc[A" | "${esc}OA" | k) pos=$(((pos + count + 2) % (count + 3))) ;;
            "$esc[B" | "${esc}OB" | j) pos=$(((pos + 1) % (count + 3))) ;;
            "$esc[C" | "${esc}OC" | l) step=1 ;;
            "$esc[D" | "${esc}OD" | h) step=-1 ;;
            ' ')
                if [ "$pos" -lt "$count" ]; then
                    # shellcheck disable=SC2086
                    set -- $modules
                    shift "$pos"
                    case "$sel" in
                        *" $1 "*) sel="${sel%% "$1" *} ${sel#* "$1" }" ;;
                        *) sel="$sel$1 " ;;
                    esac
                else
                    step=1
                fi ;;
            a)
                # всё (кроме fan) ↔ ничего; fan — только вручную
                case "$sel" in *[a-z]*) sel=" " ;; *) sel=" ${modules% fan} " ;; esac ;;
            '') break ;; # enter
            q | "$esc") exit 130 ;;
        esac
        if [ "$step" != 0 ]; then
            case $((pos - count)) in
                0) comp=$(cycle "$comp" "$step" niri sway hyprland umbriel labwc) ;;
                1) jobs=$(cycle "$jobs" "$step" one half all) ;;
                2) put=$(cycle "$put" "$step" yes no) ;;
            esac
        fi
    done

    restore
    trap - EXIT INT TERM HUP

    for m in $modules; do
        case "$sel" in *" $m "*) add "$m" ;; esac
    done
    [ "$comp" = niri ] || wm=$comp
    [ "$put" = yes ] || install=0
    case "$jobs" in
        one) CARGO_BUILD_JOBS=1 ;;
        half) CARGO_BUILD_JOBS=$half ;;
        all) CARGO_BUILD_JOBS=$cpus ;;
    esac
    export CARGO_BUILD_JOBS
}

if [ $# -eq 0 ] && [ -t 0 ] && [ -t 1 ]; then
    menu
fi

while [ $# -gt 0 ]; do
    case "$1" in
        --fan) add fan ;;
        --wallhaven) add wallhaven ;;
        --desktop) add desktop ;;
        --recolor) add recolor ;;
        --privacy) add privacy ;;
        --weather | --walldepth) add weather ;;
        --launcher) add launcher ;;
        --clipboard) add clipboard ;;
        --snap) add snap ;;
        # модуль убран в 1.1.1; старые шеллы ещё передают его при обновлении
        --visualizer) ;;
        --all) add full ;;
        --sway | --hyprland | --umbriel | --labwc)
            if [ -n "$wm" ] && [ "$wm" != "${1#--}" ]; then
                echo "--sway, --hyprland, --umbriel and --labwc are mutually exclusive" >&2
                exit 2
            fi
            wm="${1#--}" ;;
        --prefix) shift; prefix="$1" ;;
        --rename) add rename ;;
        --no-install) install=0 ;;
        -h | --help) usage; exit 0 ;;
        *) echo "unknown option: $1" >&2; usage >&2; exit 2 ;;
    esac
    shift
done

[ -n "$wm" ] && add "$wm"

cd "$(dirname "$0")"
# следы старого имени — собрать с переездом настроек (src/rename.rs); потом фича выключится сама
case ",$features," in *,rename,*) ;; *)
    for old in "${XDG_CONFIG_HOME:-$HOME/.config}/yami-lite" "${XDG_DATA_HOME:-$HOME/.local/share}/yami-lite" \
               "${XDG_CACHE_HOME:-$HOME/.cache}/yami-lite" "${XDG_STATE_HOME:-$HOME/.local/state}/yami-lite" \
               "$prefix/yami-lite" "${XDG_DATA_HOME:-$HOME/.local/share}/icons/yami-icons" \
               "${XDG_DATA_HOME:-$HOME/.local/share}"/icons/hicolor/*/apps/yami-* \
               "${XDG_STATE_HOME:-$HOME/.local/state}"/hikari/yami-* \
               "${XDG_STATE_HOME:-$HOME/.local/state}"/hikari/pam/yami-*; do
        if [ -e "$old" ] || [ -L "$old" ]; then
            add rename
            echo "migrating from yami (old name)"
            break
        fi
    done ;;
esac
echo "building hikari for ${wm:-niri} with: ${features:-core only}"
if [ -n "$features" ]; then
    cargo build --release --features "$features"
else
    cargo build --release
fi
# обновлялка шелла под старым именем (≤ 1.1.2) забирает target/release/yami-lite: отдать ей
# hikari под этим именем — запустившись, он сам переселится в hikari (src/rename.rs)
case ",$features," in *,rename,*) cp -f target/release/hikari target/release/yami-lite ;; esac

if [ "$install" = 1 ]; then
    mkdir -p "$prefix"
    # заменить файл, а не писать в него: запущенный шелл держит старый бинарник
    cp target/release/hikari "$prefix/hikari.new"
    mv -f "$prefix/hikari.new" "$prefix/hikari"
    echo "installed: $prefix/hikari"
    # значок и ярлык: `hikari` запускает шелл, а работающему открывает настройки
    # (окно настроек, app-id hikari-settings, — со своим значком)
    data="${XDG_DATA_HOME:-$HOME/.local/share}"
    mkdir -p "$data/icons/hicolor/scalable/apps" "$data/applications"
    cp assets/hikari.svg "$data/icons/hicolor/scalable/apps/hikari.svg"
    cp assets/hikari.desktop "$data/applications/hikari.desktop"
    rm -f "$data/applications/hikari-settings.desktop"
    # лаунчеры и тема значков подхватят сразу, без перезахода
    command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q "$data/applications" || true
    command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t "$data/icons/hicolor" || true
    echo "desktop entry: $data/applications/hikari.desktop (icon hikari)"
    "$prefix/hikari" version
    # запустить новый бинарник в фоне: работающий шелл перезапускается сам (exec на месте —
    # остаётся ребёнком компоновщика), иначе — новый сеанс без терминала, вывод в никуда
    if [ -n "${WAYLAND_DISPLAY:-}" ]; then
        # шелл под старым именем (yami-lite) слушает свой сокет — остановить, чтобы не было двух
        if [ -f "$prefix/yami-lite" ] && [ ! -L "$prefix/yami-lite" ] \
            && "$prefix/yami-lite" msg ping >/dev/null 2>&1; then
            "$prefix/yami-lite" msg quit || true
            sleep 0.5
            echo "old yami-lite shell stopped; hikari moves its settings on start"
        fi
        if "$prefix/hikari" msg ping >/dev/null 2>&1; then
            "$prefix/hikari" restart && echo "shell restarted" || echo "shell not restarted: hikari restart --force"
        else
            setsid -f "$prefix/hikari" </dev/null >/dev/null 2>&1
            echo "shell started in background"
        fi
    fi
fi
