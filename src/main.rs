// HIKARI // личный шелл для niri на Rust, один бинарник: бар, док, питание, настройки,
// уведомления, трей, всплывашки (календарь, звук, сеть, bluetooth, система), виджеты рабочего
// стола, блокировка. Рисует сам, пикселями, в shm — без тулкитов.
//
//   hikari                 запустить (так зовёт niri)
//   hikari <команда>       справка — `hikari help` (cmd.rs)

pub use hikari_px::{font, gfx, icons, theme};

mod about;
mod app;
mod appimage;
mod appthemes;
mod air;
mod atmo;
mod audio;
mod btsheet;
mod barnew;
mod status;
mod loadmod;
mod barpop;
mod bars;
mod wallnew;
mod glide;
mod style;
mod quick;
#[cfg(feature = "connect-preview")]
mod connect_ui;
mod aboutnew;
mod aboutpages;
mod backups;
mod bar;
mod batlimit;
mod battery_history;
mod bartab;
mod ctlpanel;
mod blur;
mod bundle;
mod caffeine;
mod keyrepeat;
mod calc;
mod camera;
mod cli;
mod click;
mod clipboard;
mod clipnew;
mod clipstore;
mod clipwatch;
mod clock;
mod cmd;
mod config;
mod config_plan;
mod config_test;
mod config_ui;
mod control;
mod screen_time;
mod screen_time_ui;
mod cursor;
mod cutout;
mod dbus;
mod debug;
mod desk;
mod desknew;
mod dnd;
mod dock;
mod dock_preview;
mod dropdown;
mod emoji;
mod fan;
mod features;
mod fileops;
mod fonttab;
mod widget_fonts;
mod fxnew;
mod fxprev;
mod fxset;
mod flow;
mod flow_when;
mod flow_when_sources;
mod flow_time;
mod flow_extras;
mod flow_ui;
mod flownew;
mod flow_platform;
mod flow_power;
mod flow_brightness;
mod flow_volume;
mod games;
mod pip;
mod i18n;
mod icontheme;
mod icontheme_app;
mod input;
mod ipc;
mod island;
mod islnew;
mod jobs;
mod keys;
mod launcher;
mod launchnew;
mod launchset;
mod leds;
mod lock;
mod media;
mod menu;
mod motion;
mod msgs;
mod news;
mod update;
mod net;
mod reopen;
mod record;
mod record_dot;
mod record_draft;
mod record_frame;
mod record_portal;
mod record_permission;
mod record_encode;
mod record_opts;
mod record_sound;
mod night;
mod notes;
mod notelist;
mod notif;
mod notifnew;
mod ocr;
mod cardfan;
mod fan_pop;
mod shelf;
mod shelfnew;
mod shelf_web;
mod pam;
mod panels;
mod peek;
mod plugbox;
mod plugins;
mod plugnew;
mod plugui;
mod popups;
mod power;
mod prefs;
mod privacy;
mod proc;
#[cfg(feature = "rename")]
mod rename;
mod profiles;
// конфиг niri разбирает только его сборка
#[cfg_attr(feature = "umbriel", allow(dead_code))]
mod re;
mod recolor;
mod render;
mod reply;
mod setclick;
mod setnew;
mod settings;
mod shellsurf;
mod sleep;
mod smartpause;
mod smooth;
mod annotate;
mod snap;
mod snapbar;
mod snapcap;
mod snapdraw;
mod snapplug;
mod snapqr;
mod snaptranslate;
mod snapnew;
mod snapniri;
mod snow;
mod sound;
mod soundfx;
mod soft;
mod soundnew;
mod soundtab;
mod sysnew;
mod timenew;
mod sys;
mod taskbar;
mod taskview;
mod tick;
mod tmpltab;
mod timer;
mod ui;
mod vinyl;
mod wall;
mod wall_worker;
mod wallclock;
mod wallbig;
mod wallhaven;
mod wallobj;
mod walls;
mod wayland;
mod weather;
mod weather_ui;
mod widget_layout;
mod widget_clock_tiles;
mod widget_clock_dial;
mod widget_clock_matrix;
mod widget_clock_serif;
mod widget_clock_contrast;
mod widget_clock_bold;
mod widget_media_styles;
mod widget_music_pages;
mod widget_photo;
mod widget_bt_battery;
mod widget_viz;
mod widget_runtime;
mod widget_editor;
mod widget_folder;
mod widgets;
#[cfg(feature = "umbriel")]
mod wincap;
// конфиг niri разбирает только его сборка
#[cfg_attr(feature = "umbriel", allow(dead_code))]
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
