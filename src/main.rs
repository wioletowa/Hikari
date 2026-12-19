// HIKARI // личный шелл для niri на Rust, один бинарник: бар, док, питание, настройки,
// уведомления, трей, всплывашки (календарь, звук, сеть, bluetooth, система), виджеты рабочего
// стола, блокировка. Рисует сам, пикселями, в shm — без тулкитов.
//
//   hikari                 запустить (так зовёт niri)
//   hikari <команда>       справка — `hikari help` (cmd.rs)

pub use hikari_px::{font, gfx, icons, theme};

mod app;
mod appthemes;
mod atmo;
mod audio;
mod bttab;
mod backups;
mod bar;
mod batlimit;
mod bartab;
mod ctltab;
mod blur;
mod bundle;
mod caffeine;
mod calc;
mod camera;
mod cli;
mod click;
mod clipboard;
mod clipstore;
mod clipwatch;
mod clock;
mod cmd;
mod config;
mod control;
mod cursor;
mod cutout;
mod dbus;
mod desk;
mod dnd;
mod dock;
mod dock_preview;
mod dropdown;
mod emoji;
mod fan;
mod features;
mod fileops;
mod fonttab;
mod fxprev;
mod fxset;
mod games;
mod hide;
mod i18n;
mod icontheme;
mod icontheme_app;
mod input;
mod ipc;
mod island;
mod jobs;
mod keys;
mod launcher;
mod launchset;
mod leds;
mod lock;
mod media;
mod menu;
mod msgs;
mod news;
mod update;
mod net;
mod wifiqr;
mod record;
mod record_draft;
mod record_frame;
mod record_portal;
mod record_permission;
mod record_encode;
mod record_opts;
mod night;
mod notes;
mod notif;
mod ocr;
mod ovmedia;
mod pam;
mod panels;
mod peek;
mod plugins;
mod popups;
mod power;
mod prefs;
mod privacy;
mod proc;
#[cfg(feature = "rename")]
mod rename;
mod profiles;
mod re;
mod recolor;
mod render;
mod reply;
mod setclick;
mod setsearch;
mod settabs;
mod settings;
mod shellsurf;
mod sleep;
mod smartpause;
mod annotate;
mod snap;
mod snapcap;
mod snapdraw;
mod snaptranslate;
mod snapniri;
mod snow;
mod sound;
mod sys;
mod themetab;
mod tick;
mod timer;
mod ui;
mod vinyl;
mod wall;
mod wallclock;
mod wallfx;
mod wallhaven;
mod wallobj;
mod walls;
mod watch;
mod wayland;
mod weather;
mod widgets;
mod winshot;
mod wm;
mod wpanel;

fn main() {
    // большие буферы (обои, скриншоты, обложки) — сразу через mmap и обратно системе при
    // освобождении: иначе glibc поднимает порог и держит их в куче нитей после каждого декода
    // (musl так не делает, и настроек этих у него нет)
    #[cfg(target_env = "gnu")]
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 256 << 10);
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }
    #[cfg(feature = "rename")]
    rename::adopt();
    #[cfg(feature = "rename")]
    let renamed = match config::settings_lock() {
        Ok(_guard) => rename::migrate() | rename::cleanup(),
        Err(e) => {
            eprintln!("hikari: {e}");
            false
        }
    };
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 1 {
        // один экземпляр: шелл уже работает — открыть его настройки (ярлык в лаунчере), иначе стартовать
        if ipc::send("settings") {
            return;
        }
        #[cfg(feature = "rename")]
        if renamed {
            rename::report();
        }
        app::run();
        return;
    }
    std::process::exit(cmd::run(&args[1..]))
}
