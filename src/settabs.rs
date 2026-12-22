// Настройки: рисование простых вкладок (цвет, виджеты, вид, система, уведомления, док,
// о программе). Вкладки побольше — в своих файлах (bartab, games, wall); клики — setclick.rs.

use crate::app::State;
use crate::font::PX;
use crate::gfx::{BoxStyle, C, R};
use crate::settings::{num_btn, opt_btn, title};
use crate::theme::{parse_hex, PRESETS, WHITE};
use crate::ui::{Act, Cur, Tone, Ui};

pub(crate) fn tab_color(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let s = &st.set;
    // два раздела: палитра и программы в цветах палитры (#17)
    // кнопки разделов справа налево, каждая по своей надписи (по-английски она короче)
    let mut x = b.right();
    for (i, (name, icon, act)) in [
        ("палитра", "drop", "color_page_pal"),
        ("программы", "term", "color_page_apps"),
    ]
    .into_iter()
    .enumerate()
    .rev()
    {
        let bw = ui.w(PX, name) + 36;
        x -= bw;
        ui.button(
            R::new(x, b.y - 3, bw, 22),
            name,
            icon,
            Tone::Ghost,
            st.color_page == i as u8,
            true,
            Act::SCycle(act),
        );
        x -= 6;
    }
    let tw = x - b.x - 6;
    match st.color_page {
        1 => return app_themes(ui, st, b, tw),
        _ => {}
    }
    let mut y = title(
        ui,
        b.x,
        b.y,
        tw,
        "палитра — шелл и выбранные программы сразу",
    );
    let cw = (b.w - 6 * 8) / 7;
    for (i, p) in PRESETS.iter().enumerate() {
        let r = R::new(b.x + i as i32 * (cw + 8), y, cw, 64);
        let sel = s.accent.is_empty() && s.palette == p.id;
        let hov = ui.hover(r);
        ui.cv.pxbox(
            r,
            &BoxStyle::new(
                if sel { t.selection } else { t.surface },
                if sel {
                    t.ember
                } else if hov {
                    t.red
                } else {
                    t.border
                },
            )
            .bevel(true)
            .shadow(2),
        );
        let sw = R::new(r.x + 8, r.y + 8, r.w - 16, 26);
        let c = C(0xff000000 | p.accent);
        ui.cv
            .pxbox(sw, &BoxStyle::new(c, c.lerp(WHITE, 0.3)).bevel(true));
        ui.text_center(
            PX,
            R::new(r.x, r.y + 38, r.w, 22),
            p.name,
            if sel { t.text_hi } else { t.text_dim },
        );
        ui.zone(r, Act::SPreset(i), Cur::Pointer);
    }
    y += 76;
    // палитра из обоев (#26): акцент из картинки, от него фон, панели, рамки и 16 цветов терминала;
    // та же галочка, что во вкладке «обои», пресет её снимает
    ui.toggle(
        R::new(b.x, y, b.w, 26),
        "палитра из обоев",
        "",
        s.wall_accent,
        Act::SWall("accent"),
    );
    y += 36;
    // цвета обоев по весу: щелчок запоминает этот акцент для файла; справа — второй
    if !st.wall_cands.is_empty() {
        ui.text_in(PX, R::new(b.x, y, 150, 30), "цвета обоев", t.text_dim);
        let picked = parse_hex(&s.accent);
        for (i, c) in st.wall_cands.iter().enumerate() {
            let r = R::new(b.x + 150 + i as i32 * 44, y, 36, 30);
            let sel = s.wall_accent && picked == Some(*c);
            let hov = ui.hover(r);
            let cc = C(0xff000000 | c);
            ui.cv.pxbox(
                r,
                &BoxStyle::new(
                    cc,
                    if sel {
                        t.text_hi
                    } else if hov {
                        t.red
                    } else {
                        t.border
                    },
                )
                .bevel(true),
            );
            if sel {
                ui.cv
                    .fill(R::new(r.x + 4, r.bottom() - 6, r.w - 8, 2), t.text_hi);
            }
            ui.zone(r, Act::SWallPick(i, st.wall_cands_job), Cur::Pointer);
        }
        let x2 = b.x + 150 + 5 * 44 + 20;
        ui.text_in(PX, R::new(x2, y, 80, 30), "второй", t.text_dim);
        let c2 = t.accent2;
        ui.cv.pxbox(
            R::new(x2 + 70, y, 36, 30),
            &BoxStyle::new(c2, t.border).bevel(true),
        );
        y += 42;
    }
    y = title(ui, b.x, y, b.w, "свой цвет");
    let ok = parse_hex(&st.hex.text).is_some();
    let focused = st.field_focus == Some("hex");
    ui.field(
        R::new(b.x, y, 200, 30),
        &st.hex,
        "#rrggbb",
        focused,
        false,
        Act::SField("hex"),
    );
    if let Some(h) = parse_hex(&st.hex.text) {
        let c = C(0xff000000 | h);
        ui.cv.pxbox(
            R::new(b.x + 210, y, 30, 30),
            &BoxStyle::new(c, t.border).bevel(true),
        );
    }
    ui.button(
        R::new(b.x + 250, y + 2, 110, 26),
        "применить",
        "check",
        Tone::Primary,
        false,
        ok,
        Act::SCycle("hex_apply"),
    );
    ui.text_in(
        PX,
        R::new(b.x + 370, y, b.w - 370, 30),
        if s.wall_accent {
            "сейчас: из обоев"
        } else if s.accent.is_empty() {
            "сейчас: пресет"
        } else {
            "сейчас: свой"
        },
        t.text_faint,
    );
    y += 46;
    y = title(ui, b.x, y, b.w, "оттенки");
    // по два ползунка в ряд: цвет фона слева, прозрачность справа
    let hw = (b.w - 24) / 2;
    let (lx, rx) = (b.x, b.x + hw + 24);
    let pct = |v: f32| format!("{:.0}%", v * 100.0);
    ui.slider(
        R::new(lx, y, hw, 40),
        "насыщенность фона",
        s.tint / 2.0,
        &format!("{:.1}", s.tint),
        12,
        Act::SSlider("tint", 0.0, 2.0, 20),
    );
    ui.slider(
        R::new(rx, y, hw, 40),
        "плотность панелей",
        (s.glass - 0.15) / 0.85,
        &pct(s.glass),
        12,
        Act::SSlider("glass", 0.15, 1.0, 17),
    );
    y += 50;
    ui.toggle(
        R::new(b.x, y, b.w, 26),
        "без прозрачности",
        "",
        s.opaque,
        Act::SBool("opaque"),
    );
    y += 36;
    ui.slider(
        R::new(lx, y, hw, 40),
        "яркость панелей",
        s.lift,
        &pct(s.lift),
        12,
        Act::SSlider("lift", 0.0, 1.0, 20),
    );
    ui.slider(
        R::new(rx, y, hw, 40),
        "карточки и графики",
        (s.inner - 0.2) / 0.8,
        &pct(s.inner),
        12,
        Act::SSlider("inner", 0.2, 1.0, 16),
    );
    y += 50;
    ui.slider(
        R::new(lx, y, hw, 40),
        "затемнение под меню",
        s.dim / 0.8,
        &pct(s.dim),
        12,
        Act::SSlider("dim", 0.0, 0.8, 16),
    );
    // тема: тёмная или светлая — та же палитра
    ui.text_in(PX, R::new(rx, y, hw, 20), "тема", t.text);
    let bw = (hw - 8) / 2;
    ui.button(
        R::new(rx, y + 20, bw, 24),
        "тёмная",
        "moon",
        Tone::Plain,
        !s.light,
        true,
        Act::SCycle("theme_dark"),
    );
    ui.button(
        R::new(rx + bw + 8, y + 20, bw, 24),
        "светлая",
        "sun",
        Tone::Plain,
        s.light,
        true,
        Act::SCycle("theme_light"),
    );
    y += 54;
    // образец
    let r = R::new(b.x, y, b.w, (b.bottom() - y).min(70));
    if r.h > 30 {
        ui.cv.pxbox(r, &BoxStyle::new(t.glass_panel(), t.border));
        let mut x = r.x + 10;
        for c in [
            t.bg,
            t.panel,
            t.surface,
            t.surface_hi,
            t.border,
            t.dim,
            t.blood,
            t.red,
            t.glow,
            t.ember,
            t.text_dim,
            t.text,
        ] {
            ui.cv.pxbox(
                R::new(x, r.y + 10, 26, r.h - 20),
                &BoxStyle::new(c, t.border),
            );
            x += 32;
        }
    }
}

/// чужие программы в цветах палитры (themeApps): только цвета, файл рядом с конфигом и одна строка
/// подключения в нём; выключенная — строка уходит, остальной конфиг не тронут
fn app_themes(ui: &mut Ui, st: &State, b: R, tw: i32) {
    let t = ui.t;
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let mut y = title(ui, b.x, b.y, tw, "программы в цветах палитры");
    for (i, (id, name, hint)) in crate::recolor::apps().enumerate() {
        let on = s.theme_apps.iter().any(|a| a == id);
        let x = if i % 2 == 0 { b.x } else { b.x + half + 20 };
        ui.toggle(R::new(x, y, half, 40), name, hint, on, Act::SThemeApp(id));
        if i % 2 == 1 {
            y += 46;
        }
    }
    if crate::recolor::apps().count() % 2 == 1 {
        y += 46;
    }
    ui.wrap(PX, R::new(b.x, y, b.w, 60), "файл цветов — hikari-colors.* рядом с конфигом и строка подключения; где строкой нельзя — тема Hikari, её выбирают в самой программе. Выключил — наши файлы и строки уходят", t.text_faint, 3);
    if s.theme_apps.iter().any(|a| a == "templates") {
        crate::tmpltab::section(ui, st, b, y + 70);
    }
}

/// раздел «виджеты» вкладки «рабочий стол»: строка — подпись с пояснением слева, управление
/// справа. Сами виджеты правятся на столе в редакторе. Возвращает низ
pub(crate) fn desk_widgets(ui: &mut Ui, st: &State, b: R) -> i32 {
    let t = ui.t;
    let s = &st.set;
    let mut y = title(ui, b.x, b.y, b.w, "виджеты");
    let row = |ui: &mut Ui, y: i32, name: &str, hint: &str| {
        ui.text_in(PX, R::new(b.x, y, b.w - 200, 20), name, t.text_hi);
        ui.text_in(PX, R::new(b.x, y + 20, b.w - 200, 18), hint, t.text_faint);
    };
    row(ui, y, "виджеты на столе", "показывать виджеты на рабочем столе");
    ui.toggle(
        R::new(b.right() - 44, y + 8, 44, 24),
        "",
        "",
        s.widgets_shown,
        Act::SBool("widgets_shown"),
    );
    y += 50;
    ui.text_in(PX, R::new(b.x, y, b.w, 20), "плотность сетки", t.text_hi);
    let active = s.widget_grid.as_ref().map(|l| l.preset).unwrap_or_default();
    let bw = ((b.w - 12) / 3).clamp(35, 110);
    use crate::widget_layout::Preset;
    for (i, p) in [Preset::Large, Preset::Medium, Preset::Dense].into_iter().enumerate() {
        let (cols, rows) = p.dims();
        ui.button(
            R::new(b.x + (bw + 6) * i as i32, y + 24, bw, 28),
            &format!("{cols}×{rows}"), "",
            if active == p { Tone::Primary } else { Tone::Plain },
            false, true, Act::WidgetGridPreset(p),
        );
    }
    let preview_x = b.x + 3 * (bw + 6) + 10;
    if b.right() - preview_x >= 90 {
        crate::widget_editor::draw_miniature(ui, st, R::new(preview_x, y, b.right() - preview_x, 54));
    }
    y += 66;
    row(ui, y, "редактор виджетов", "добавлять, двигать, растягивать и настраивать");
    ui.button(
        R::new(b.right() - 180, y + 6, 180, 28),
        "открыть редактор",
        "drag",
        Tone::Primary,
        false,
        true,
        Act::SEdit,
    );
    // «в тон обоям» — у каждого виджета в его панели (wpanel.rs); общего переключателя нет
    y += 50;
    y += crate::fonttab::row(ui, st, R::new(b.x, y, b.w, 26), "font_widgets", "шрифт виджетов") + 8;
    let n = s.widgets.len();
    ui.text_in(
        PX,
        R::new(b.x, y, b.w, 18),
        &crate::tf!("на столе: {}", "on desktop: {}", n),
        t.text_faint,
    );
    y + 26
}

pub(crate) fn tab_look(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let mut y = title(ui, b.x, b.y, b.w, "шрифт");
    y += crate::fonttab::row(ui, st, R::new(b.x, y, b.w, 26), "font_shell", "шрифт шелла") + 8;
    ui.slider(
        R::new(b.x, y, b.w, 40),
        "размер шрифта",
        (s.font_size as f32 - 12.0) / 8.0,
        &format!("{} px", s.font_size),
        8,
        Act::SSlider("font_size", 12.0, 20.0, 8),
    );
    y += 58;

    const GAP: i32 = 20;
    if b.w >= 500 {
        let w = (b.w - GAP) / 2;
        look_icons(ui, st, R::new(b.x, y, w, 0));
        look_cursor(ui, st, R::new(b.x + w + GAP, y, w, 0));
    } else {
        // При узком окне полям нужны полноразмерные подписи и значения.
        let bottom = look_icons(ui, st, R::new(b.x, y, b.w, 0));
        look_cursor(ui, st, R::new(b.x, bottom + GAP, b.w, 0));
    }
}

// Обе витрины используют одинаковую сетку 3×2; свободные поля делятся поровну.
fn look_preview(ui: &mut Ui, col: R, name: &str) -> (R, [R; 6]) {
    let y = title(ui, col.x, col.y, col.w, name);
    let cell = ((col.w - 16) / 3).clamp(0, 84);
    let r = R::new(col.x, y, col.w, 2 * cell + 16);
    let t = ui.t;
    ui.cv.pxbox(r, &BoxStyle::new(t.surface, t.border));
    let x = r.x + (r.w - 3 * cell) / 2;
    let cells = std::array::from_fn(|i| {
        let i = i as i32;
        R::new(x + (i % 3) * cell, r.y + 8 + (i / 3) * cell, cell, cell)
    });
    (r, cells)
}

fn look_icons(ui: &mut Ui, st: &State, col: R) -> i32 {
    let s = &st.set;
    let (preview, cells) = look_preview(ui, col, "значки");
    // Значки из дока; если их мало, дополняем привычными программами.
    let mut names = Vec::new();
    for it in &st.dock_items {
        let icon = it.icon.as_str();
        if !icon.is_empty() && !names.contains(&icon) && names.len() < 6 {
            names.push(icon);
        }
    }
    for nm in [
        "firefox",
        "org.gnome.Nautilus",
        "kitty",
        "code",
        "spotify",
        "telegram",
    ] {
        if names.len() < 6 && !names.contains(&nm) {
            names.push(nm);
        }
    }
    for (c, nm) in cells.into_iter().zip(names) {
        let size = (c.w - 16).max(0);
        if size == 0 {
            continue;
        }
        if let Some(img) = ui.ic.app(nm, size) {
            ui.cv
                .image(&img, c.x + (c.w - img.w) / 2, c.y + (c.h - img.h) / 2, 1.0);
        }
    }

    let y = preview.bottom() + 8;
    let style = match s.icon_style.as_str() {
        "color" => "цветные",
        "tinted" => "два тона",
        "themed" => "в цвет акцента",
        "mono" => "монохром",
        "glass" => "стекло",
        "ring" => "с кольцом",
        _ => "как в теме",
    };
    opt_btn(
        ui,
        R::new(col.x, y, col.w, 26),
        "стиль",
        style,
        Act::Drop("icon_style"),
    );
    ui.toggle(
        R::new(col.x, y + 32, col.w, 26),
        "пиксельные значки",
        "",
        s.icon_pixel,
        Act::SBool("icon_pixel"),
    );
    ui.toggle(
        R::new(col.x, y + 58, col.w, 26),
        "значки в цвет палитры",
        "",
        s.icon_tint,
        Act::SBool("icon_tint"),
    );
    let y = y + 84;
    let hint = if st.icons_job.is_some() {
        "собираю тему значков для системы…"
    } else if s.icon_pixel && s.icon_style != "orig" {
        "пиксельные значки перекрывают выбранный стиль"
    } else {
        return y;
    };
    ui.wrap(
        hikari_px::font::px(12),
        R::new(col.x, y, col.w, 40),
        hint,
        ui.t.text_dim,
        3,
    );
    y + 40
}

fn look_cursor(ui: &mut Ui, st: &State, col: R) {
    let s = &st.set;
    let (theme, size) = if s.cursor_theme.is_empty() {
        crate::cursor::current()
    } else {
        (s.cursor_theme.clone(), s.cursor_size)
    };
    let (preview, cells) = look_preview(ui, col, "курсор");
    const SHAPES: [&[&str]; 6] = [
        &["default", "left_ptr", "arrow"],
        &["pointer", "hand2", "hand1", "pointing_hand"],
        &["text", "xterm", "ibeam"],
        &["wait", "watch", "progress", "left_ptr_watch"],
        &["move", "fleur", "all-scroll", "grabbing"],
        &[
            "nwse-resize",
            "size_fdiag",
            "bottom_right_corner",
            "se-resize",
        ],
    ];
    let sample_theme = if theme.is_empty() { "default" } else { &theme };
    for (c, names) in cells.into_iter().zip(SHAPES) {
        if let Some(img) = crate::cursor::shot(sample_theme, names, 48) {
            // Крупно, но всегда с полями относительно соседних образцов.
            let k = ((c.w - 32).max(0) as f32 / img.w.max(img.h) as f32).min(1.0);
            let (w, h) = (
                (img.w as f32 * k).round() as i32,
                (img.h as f32 * k).round() as i32,
            );
            ui.cv.image_smooth(
                &img,
                R::new(c.x + (c.w - w) / 2, c.y + (c.h - h) / 2, w, h),
                1.0,
            );
        } else {
            ui.text_center(PX, c, "—", ui.t.text_faint);
        }
    }
    let y = preview.bottom() + 8;
    opt_btn(
        ui,
        R::new(col.x, y, col.w, 26),
        "тема",
        if theme.is_empty() { "—" } else { &theme },
        Act::Drop("cursor_theme"),
    );
    num_btn(
        ui,
        R::new(col.x, y + 32, col.w, 26),
        "размер",
        size,
        "cursor_size",
    );
}

/// анимации и эффекты поверх панелей
pub(crate) fn tab_anim(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let mut y = title(ui, b.x, b.y, b.w, "анимации");
    ui.toggle(
        R::new(b.x, y, half, 26),
        "анимации",
        "",
        s.animations,
        Act::SBool("animations"),
    );
    ui.toggle(
        R::new(b.x + half + 20, y, half, 26),
        "анимация закрытия",
        "",
        s.anim_close,
        Act::SBool("anim_close"),
    );
    y += 34;
    ui.slider(
        R::new(b.x, y, b.w, 40),
        "скорость анимаций (меньше — быстрее)",
        (s.anim_speed - 0.3) / 1.7,
        &format!("×{:.1}", s.anim_speed),
        17,
        Act::SSlider("anim_speed", 0.3, 2.0, 17),
    );
    y += 50;
    opt_btn(
        ui,
        R::new(b.x, y, half, 26),
        "появление",
        reveal_name(&s.reveal),
        Act::Drop("reveal"),
    );
    num_btn(
        ui,
        R::new(b.x + half + 20, y, half, 26),
        "размер клеток",
        s.num("reveal_grain"),
        "reveal_grain",
    );
    y += 46;
    y = title(ui, b.x, y, b.w, "панели");
    // размытие рисует компоновщик (ext-background-effect), если оно включено в его конфиге
    ui.toggle(
        R::new(b.x, y, b.w, 26),
        "размытие под панелями",
        "",
        s.blur_shell,
        Act::SBool("blur_shell"),
    );
    y += 34;
    ui.toggle(
        R::new(b.x, y, b.w, 26),
        "строки развёртки",
        "",
        s.scanlines,
        Act::SBool("scanlines"),
    );
}

/// подпись узора проявления (gfx::Reveal)
pub(crate) fn reveal_name(id: &str) -> &'static str {
    match id {
        "scan" => "развёртка",
        "noise" => "шум",
        "wipe" => "диагональ",
        "blocks" => "блоки",
        _ => "дизеринг",
    }
}

pub(crate) fn tab_system(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let (lx, rx) = (b.x, b.x + half + 20);
    let mut y = title(ui, b.x, b.y, b.w, "простой");
    let mins = |m: u32| {
        if m == 0 {
            "никогда".to_string()
        } else {
            crate::tf!("{m} мин", "{m} min")
        }
    };
    ui.slider(
        R::new(lx, y, half, 40),
        "заблокировать через",
        s.lock_after as f32 / 60.0,
        &mins(s.lock_after),
        12,
        Act::SSlider("lock_after", 0.0, 60.0, 20),
    );
    ui.slider(
        R::new(rx, y, half, 40),
        "погасить экран через",
        s.screen_off_after as f32 / 60.0,
        &mins(s.screen_off_after),
        12,
        Act::SSlider("screen_off_after", 0.0, 60.0, 20),
    );
    y += 52;
    y = title(ui, b.x, y, b.w, "сейчас");
    let bw = (b.w - 12) / 3;
    for (i, (label, icon, act)) in [
        ("заблокировать", "lock", Act::SCycle("do_lock")),
        ("процессы", "cpu", Act::SysMon),
        ("перечитать", "reboot", Act::SCycle("reload")),
    ]
    .into_iter()
    .enumerate()
    {
        ui.button(
            R::new(b.x + i as i32 * (bw + 6), y, bw, 28),
            label,
            icon,
            Tone::Plain,
            false,
            true,
            act,
        );
    }
    crate::screen_time_ui::draw_settings(ui, st, R::new(b.x, y + 46, b.w, (b.bottom() - y - 46).max(0)));
}

/// одно место на всё: ночной свет по солнцу и погода
pub(crate) fn tab_place(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let (lx, rx) = (b.x, b.x + half + 20);
    // ночной свет: wlsunset; по координатам — от заката до восхода, иначе по часам
    let mut y = title(ui, b.x, b.y, b.w, "ночной свет: по солнцу или по часам");
    let has = crate::proc::which("wlsunset");
    ui.toggle(
        R::new(lx, y, half, 40),
        "теплее вечером",
        if has {
            "ночной режим экрана через wlsunset"
        } else {
            "нужен wlsunset"
        },
        s.night,
        Act::SBool("night"),
    );
    num_btn(
        ui,
        R::new(rx, y + 6, half, 26),
        "температура, K",
        s.num("night_temp"),
        "night_temp",
    );
    y += 46;
    // координаты есть — по закату и восходу, часы тогда не нужны
    let gf = st.field_focus == Some("night_geo");
    let by_sun = crate::night::geo(&s.night_geo).is_some();
    ui.field(
        R::new(lx, y, half, 26),
        &st.geo_field,
        if s.night_geo.is_empty() {
            "широта, долгота — по солнцу"
        } else {
            &s.night_geo
        },
        gf,
        false,
        Act::SField("night_geo"),
    );
    if by_sun {
        ui.text_in(
            PX,
            R::new(rx + 8, y, half - 8, 26),
            "по закату и восходу",
            ui.t.text_faint,
        );
    } else {
        let qw = (half - 8) / 2;
        num_btn(
            ui,
            R::new(rx, y, qw, 26),
            "с",
            s.num("night_on_h"),
            "night_on_h",
        );
        num_btn(
            ui,
            R::new(rx + qw + 8, y, qw, 26),
            "до",
            s.num("night_off_h"),
            "night_off_h",
        );
    }
    y += 40;
    // погода — вкладка панели управления, осадки на обоях и часы за объектом
    y = title(ui, b.x, y, b.w, "погода");
    let wf = st.field_focus == Some("weather_city");
    ui.field(
        R::new(lx, y, half, 26),
        &st.weather_field,
        if s.weather_city.is_empty() {
            "город или широта, долгота"
        } else {
            &s.weather_city
        },
        wf,
        false,
        Act::SField("weather_city"),
    );
    opt_btn(
        ui,
        R::new(rx, y, half, 26),
        "единицы",
        if s.weather_units == "f" {
            "°F, mph"
        } else {
            "°C, м/с"
        },
        Act::SCycle("weather_units"),
    );
}

/// плееры: обложки, умная пауза, микшер
pub(crate) fn tab_media(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let mut y = title(ui, b.x, b.y, b.w, "плееры");
    ui.toggle(
        R::new(b.x, y, half, 26),
        "обложки из сети",
        "",
        s.media_art_net,
        Act::SBool("media_art_net"),
    );
    y = smart_pause(ui, st, R::new(b.x, y, b.w, 0), half);
    y = title(ui, b.x, y, b.w, "звук");
    ui.button(
        R::new(b.x, y, half, 28),
        "микшер",
        "speaker",
        Tone::Plain,
        false,
        true,
        Act::Pavu,
    );
    pip(ui, st, R::new(b.x, y + 44, b.w, 0), half);
}

/// картинка в картинке (pip.rs): переключатель, «поймать окно» и свои пойманные окна
fn pip(ui: &mut Ui, st: &State, b: R, half: i32) {
    let s = &st.set;
    let (lx, rx) = (b.x, b.x + half + 20);
    let mut y = title(ui, b.x, b.y, b.w, "картинка в картинке");
    ui.toggle(
        R::new(lx, y, half, 40),
        "на всех рабочих столах",
        "едет за тобой по столам",
        s.pip_follow,
        Act::SBool("pip_follow"),
    );
    if !s.pip_follow {
        return;
    }
    // браузеры ловятся по заголовку сами; прицел — для остальных окон
    ui.button(
        R::new(rx, y + 6, half, 28),
        "поймать окно",
        "window",
        Tone::Plain,
        false,
        true,
        Act::SCycle("pip_pick"),
    );
    y += 48;
    for (i, p) in s.pip_windows.iter().enumerate() {
        let name = match (p.app_id.is_empty(), p.title.is_empty()) {
            (false, false) => format!("{} — {}", p.app_id, p.title),
            (true, _) => p.title.clone(),
            (_, true) => p.app_id.clone(),
        };
        ui.text_in(PX, R::new(lx, y + 4, half, 18), &name, ui.t.text);
        ui.button(R::new(rx, y, half, 26), "забыть", "trash",
            Tone::Plain, false, true, Act::SPipForget(i));
        y += 32;
    }
}

/// язык, фоновые службы и файл настроек
pub(crate) fn tab_svc(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let (lx, rx) = (b.x, b.x + half + 20);
    let mut y = title(ui, b.x, b.y, b.w, "язык");
    let lang = match s.lang.as_str() {
        "ru" => "Русский", // i18n-ok: name of the language
        "en" => "English",
        _ => "авто",
    };
    opt_btn(ui, R::new(lx, y, half, 26), "язык", lang, Act::Drop("lang"));
    y += 40;
    y = title(ui, b.x, y, b.w, "службы");
    ui.toggle(
        R::new(lx, y, half, 26),
        "сервер уведомлений",
        "",
        s.agent_notif,
        Act::SBool("agent_notif"),
    );
    ui.toggle(
        R::new(rx, y, half, 26),
        "трей",
        "",
        s.agent_tray,
        Act::SBool("agent_tray"),
    );
    y += 36;
    // для тех, кто правит руками: файл открывается в редакторе, справка — hikari config
    y = title(ui, b.x, y, b.w, "файл настроек");
    ui.button(
        R::new(lx, y, half, 28),
        "открыть в редакторе",
        "pen",
        Tone::Plain,
        false,
        true,
        Act::SCycle("open_config"),
    );
}

/// умная пауза (smartpause.rs): переключатель справа от обложек; включена — задержка. Возвращает y под блоком
fn smart_pause(ui: &mut Ui, st: &State, b: R, half: i32) -> i32 {
    use crate::smartpause::Run;
    let s = &st.set;
    let (lx, rx) = (b.x, b.x + half + 20);
    let mut y = b.y;
    let hint = match (s.smart_pause, st.spause) {
        (true, Run::Busy) => "занята: работает другой шелл или демон",
        (true, Run::NoBus) => "нет сессионной шины",
        _ => "",
    };
    ui.toggle(
        R::new(rx, y, half, 40),
        "умная пауза",
        hint,
        s.smart_pause,
        Act::SBool("smart_pause"),
    );
    y += 48;
    if !s.smart_pause {
        return y;
    }
    let d = s.smart_pause_delay;
    let dt = if d <= 0.0 {
        crate::tf!("сразу", "at once")
    } else {
        crate::tf!("{d:.1} с", "{d:.1} s")
    };
    ui.slider(
        R::new(lx, y, half, 40),
        "продолжить прошлый через",
        d / 5.0,
        &dt,
        50,
        Act::SSlider("smart_pause_delay", 0.0, 5.0, 50),
    );
    y + 52
}

/// уведомления: когда приходят, сколько висят и где; OSD — на что отвечает, где и сколько висит
pub(crate) fn tab_notif(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let (lx, rx) = (b.x, b.x + half + 20);
    let settings = crate::notif_settings::draw(ui, st, b);
    let mut y = title(ui, b.x, settings, b.w, "когда показывать");
    ui.toggle(
        R::new(lx, y, half, 26),
        "не беспокоить",
        "",
        s.dnd,
        Act::SBool("dnd"),
    );
    ui.toggle(
        R::new(rx, y, half, 26),
        "тихо при демонстрации",
        "",
        s.cast_dnd,
        Act::SBool("cast_dnd"),
    );
    y += 34;
    y = title(ui, b.x, y, b.w, "сколько висят");
    ui.slider(
        R::new(lx, y, half, 40),
        "время на экране",
        (s.notif_timeout as f32 - 2.0) / 28.0,
        &crate::tf!("{} с", "{} s", s.notif_timeout),
        14,
        Act::SSlider("notif_timeout", 2.0, 30.0, 14),
    );
    ui.toggle(
        R::new(rx, y, half, 26),
        "пауза под курсором",
        "",
        s.notif_hover_pause,
        Act::SBool("notif_hover_pause"),
    );
    y += 48;
    ui.toggle(
        R::new(lx, y, half, 26),
        "срочные — до закрытия",
        "",
        s.notif_critical_stay,
        Act::SBool("notif_critical_stay"),
    );
    y += 36;
    y = title(ui, b.x, y, b.w, "история уведомлений");
    opt_btn(
        ui,
        R::new(lx, y, half, 26),
        "в истории",
        &s.notif_history.to_string(),
        Act::Drop("notif_history"),
    );
    if !s.notif_history_only.is_empty() {
        y = title(ui, b.x, y + 36, b.w, "только в истории");
        for (key, name) in &s.notif_history_only {
            ui.text_in(PX, R::new(lx, y + 4, half, 18), name, ui.t.text);
            ui.button(R::new(rx, y, half, 26), "снова показывать", "bell",
                Tone::Plain, false, true, Act::NotifMuteApp(key.clone()));
            y += 32;
        }
    }
}

/// OSD: на что отвечает, где и сколько висит
pub(crate) fn tab_osd(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let (lx, rx) = (b.x, b.x + half + 20);
    let mut y = title(ui, b.x, b.y, b.w, "на что показывать");
    let cw = (b.w - 24) / 3;
    for (i, (k, name)) in crate::notif::OSD_KINDS.iter().enumerate() {
        let on = s.osd_kinds.iter().any(|x| x == k);
        let r = R::new(
            b.x + (i as i32 % 3) * (cw + 12),
            y + (i as i32 / 3) * 32,
            cw,
            26,
        );
        ui.toggle(r, name, "", on, Act::SOsd(k));
    }
    y += crate::notif::OSD_KINDS.len().div_ceil(3) as i32 * 32 + 6;
    y = title(ui, b.x, y, b.w, "как");
    ui.slider(
        R::new(lx, y, half, 40),
        "время на экране",
        (s.osd_time - 0.5) / 4.5,
        &crate::tf!("{:.1} с", "{:.1} s", s.osd_time),
        9,
        Act::SSlider("osd_time", 0.5, 5.0, 9),
    );
    opt_btn(
        ui,
        R::new(rx, y + 8, half, 26),
        "место",
        crate::widgets::name_of(crate::notif::OSD_POS, &s.osd_pos),
        Act::Drop("osd_pos"),
    );
    y += 48;
    ui.button(
        R::new(lx, y, half, 26),
        "показать",
        "eye",
        Tone::Plain,
        false,
        true,
        Act::SCycle("osd_test"),
    );
    if s.osd_pos != "center" {
        num_btn(
            ui,
            R::new(rx, y, half, 26),
            "отступ",
            s.num("osd_offset"),
            "osd_offset",
        );
    }
}

pub(crate) fn tab_dock(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let (lx, rx) = (b.x, b.x + half + 20);
    let y = crate::dock_preview::draw(ui, st, b);
    // ползунок по половине ширины (10 делений)
    let slider = |ui: &mut Ui, x: i32, y: i32, label: &str, v: f32, lo: f32, hi: f32, text: String, key: &'static str| {
        ui.slider(
            R::new(x, y, half, 40),
            label,
            (v - lo) / (hi - lo),
            &text,
            10,
            Act::SSlider(key, lo, hi, 10),
        );
    };
    let toggle = |ui: &mut Ui, x: i32, y: i32, label: &str, on: bool, act: Act| {
        ui.toggle(R::new(x, y, half, 26), label, "", on, act);
    };

    // расположение: край и прятанье плитками, расстояние от края
    let mut y = title(ui, b.x, y + 16, b.w, "расположение");
    let yl = crate::dock_preview::pick_row(
        ui,
        R::new(lx, y, half, 46),
        "край экрана",
        "dock_side",
        &s.dock_side,
        &[("bottom", "снизу"), ("top", "сверху"), ("left", "слева"), ("right", "справа")],
    );
    let yr = crate::dock_preview::pick_row(
        ui,
        R::new(rx, y, half, 46),
        "прятать",
        "dock_hide",
        &s.dock_hide,
        &[("never", "никогда"), ("smart", "умно"), ("always", "всегда")],
    );
    y = yl.max(yr) + 10;
    let edge = match s.dock_side.as_str() {
        "top" => "расстояние сверху",
        "left" => "расстояние слева",
        "right" => "расстояние справа",
        _ => "расстояние снизу",
    };
    // шаг 1 px: 16 делений на 0–16
    ui.slider(
        R::new(lx, y, half, 40),
        edge,
        s.dock_margin as f32 / 16.0,
        &format!("{} px", s.dock_margin),
        16,
        Act::SSlider("dock_margin", 0.0, 16.0, 16),
    );
    toggle(ui, rx, y + 10, "показывать док", s.dock, Act::SBool("dock"));
    y += 52;

    // значки: размер, увеличение, промежутки, анимации
    y = title(ui, b.x, y, b.w, "значки");
    slider(
        ui,
        lx,
        y,
        "размер",
        s.dock_size as f32,
        24.0,
        64.0,
        format!("{} px", s.dock_size),
        "dock_size",
    );
    let magnify = s.dock_anim == "magnify";
    if magnify {
        ui.slider(
            R::new(rx, y, half, 40),
            "увеличение до",
            (s.dock_magnify_size as f32 - 32.0) / (crate::config::MAG_MAX as f32 - 32.0),
            &format!("{} px", s.dock_magnify_size),
            12,
            Act::SSlider("dock_magnify_size", 32.0, crate::config::MAG_MAX as f32, 12),
        );
    } else {
        let dim = ui.t.text_faint;
        ui.text_in(PX, R::new(rx, y, half, 18), "увеличение выключено", dim);
    }
    y += 50;
    slider(
        ui,
        lx,
        y,
        "между значками",
        s.dock_gap as f32,
        0.0,
        32.0,
        format!("{} px", s.dock_gap),
        "dock_gap",
    );
    slider(
        ui,
        rx,
        y,
        "поля",
        s.dock_pad as f32,
        4.0,
        24.0,
        format!("{} px", s.dock_pad),
        "dock_pad",
    );
    y += 52;
    toggle(
        ui,
        lx,
        y,
        "увеличение под курсором",
        magnify,
        Act::SPick("dock_anim", if magnify { "none" } else { "magnify" }),
    );
    toggle(ui, rx, y, "названия", s.dock_labels, Act::SBool("dock_labels"));
    y += 34;
    toggle(ui, lx, y, "анимировать запуск", s.dock_bounce, Act::SBool("dock_bounce"));
    toggle(
        ui,
        rx,
        y,
        "прыжок при запросе внимания",
        s.dock_urgent_bounce,
        Act::SBool("dock_urgent_bounce"),
    );
    y += 40;

    // панель: фон и подпись плитками, непрозрачность, эффекты
    y = title(ui, b.x, y, b.w, "панель");
    let yl = crate::dock_preview::pick_row(
        ui,
        R::new(lx, y, half, 46),
        "фон",
        "dock_bg",
        &s.dock_bg,
        &[("glass", "стекло"), ("solid", "сплошной"), ("none", "без фона")],
    );
    let yr = crate::dock_preview::pick_row(
        ui,
        R::new(rx, y, half, 46),
        "подпись",
        "dock_label_style",
        &s.dock_label_style,
        &[("box", "плашка"), ("round", "круглая"), ("plain", "с тенью")],
    );
    y = yl.max(yr) + 10;
    slider(
        ui,
        lx,
        y,
        "непрозрачность",
        s.dock_opacity,
        0.1,
        1.0,
        format!("{}%", (s.dock_opacity * 100.0).round()),
        "dock_opacity",
    );
    if s.dock_shape == "pixel" {
        // у фаски свой шаг, радиус на неё не действует
        let dim = ui.t.text_faint;
        ui.text_in(PX, R::new(rx, y, half, 18), "радиус — у гладких и ступеней", dim);
    } else {
        // шаг 1 px: 16 делений на 0–16; больше не нужно — док в 24 px уже капсула
        ui.slider(
            R::new(rx, y, half, 40),
            "радиус углов",
            s.dock_radius.min(16) as f32 / 16.0,
            &format!("{} px", s.dock_radius),
            16,
            Act::SSlider("dock_radius", 0.0, 16.0, 16),
        );
    }
    y += 52;
    let third = (b.w - 40) / 3;
    for (i, (label, on, key)) in [
        ("размытие", s.dock_blur, "dock_blur"),
        ("рамка", s.dock_border, "dock_border"),
        ("тень", s.dock_shadow, "dock_shadow"),
    ]
    .into_iter()
    .enumerate()
    {
        let x = b.x + i as i32 * (third + 20);
        ui.toggle(R::new(x, y, third, 26), label, "", on, Act::SBool(key));
    }
    y += 40;

    // что лежит в доке
    y = title(ui, b.x, y, b.w, "содержимое");
    toggle(ui, lx, y, "открытые программы", s.dock_running, Act::SBool("dock_running"));
    toggle(ui, rx, y, "кнопка лаунчера", s.dock_launcher, Act::SBool("dock_launcher"));
    y += 34;
    toggle(ui, lx, y, "корзина", s.dock_trash, Act::SBool("dock_trash"));
    toggle(ui, rx, y, "разделитель", s.dock_sep, Act::SBool("dock_sep"));
    y += 34;
    toggle(
        ui,
        lx,
        y,
        "закреплённые не менять",
        s.dock_locked,
        Act::SBool("dock_locked"),
    );
}

/// плашка плеера в обзоре niri (ovmedia.rs)
pub(crate) fn tab_ovm(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let mut y = title(ui, b.x, b.y, b.w, "плеер в обзоре");
    let (lx, rx) = (b.x, b.x + half + 20);
    ui.toggle(
        R::new(lx, y, half, 26),
        "показывать",
        "",
        s.ovm,
        Act::SBool("ovm"),
    );
    ui.toggle(
        R::new(rx, y, half, 26),
        "оставлять на паузе",
        "",
        s.ovm_paused,
        Act::SBool("ovm_paused"),
    );
    y += 34;
    ui.toggle(
        R::new(lx, y, half, 26),
        "обложка",
        "",
        s.ovm_art,
        Act::SBool("ovm_art"),
    );
    ui.toggle(
        R::new(rx, y, half, 26),
        "перемотка",
        "",
        s.ovm_seek,
        Act::SBool("ovm_seek"),
    );
    y += 34;
    ui.toggle(
        R::new(lx, y, half, 26),
        "громкость",
        "",
        s.ovm_vol,
        Act::SBool("ovm_vol"),
    );
    ui.toggle(
        R::new(rx, y, half, 26),
        "выбор плеера",
        "",
        s.ovm_players,
        Act::SBool("ovm_players"),
    );
    y += 34;
    ui.toggle(
        R::new(lx, y, half, 26),
        "на пустом рабочем столе",
        "",
        s.ovm_desk,
        Act::SBool("ovm_desk"),
    );
    y += 34;
    let name =
        |l: &[(&str, &'static str)], v: &str| l.iter().find(|x| x.0 == v).map_or(l[0].1, |x| x.1);
    opt_btn(
        ui,
        R::new(b.x, y, b.w, 26),
        "где",
        name(crate::ovmedia::SIDES, &s.ovm_side),
        Act::Drop("ovm_side"),
    );
    y += 32;
    opt_btn(
        ui,
        R::new(b.x, y, b.w, 26),
        "ширина",
        name(crate::ovmedia::WIDTHS, &s.ovm_width),
        Act::Drop("ovm_width"),
    );
    y += 34;
    ui.slider(
        R::new(b.x, y, b.w, 40),
        "отступ от бара или края",
        s.ovm_gap as f32 / 120.0,
        &format!("{} px", s.ovm_gap),
        12,
        Act::SSlider("ovm_gap", 0.0, 120.0, 12),
    );
}

pub(crate) fn tab_about(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let mut y = b.y;
    let face = crate::font::px(32);
    ui.text(face, b.x, y, "HIKARI", t.red);
    y += ui.f.line(face) + 4;
    let mods = crate::features::list();
    let mods = if mods.is_empty() {
        crate::i18n::tr("только ядро").to_string()
    } else {
        mods.join(", ")
    };
    ui.text_in(
        PX,
        R::new(b.x, y, b.w, 20),
        &format!("hikari {} · {}", env!("CARGO_PKG_VERSION"), mods),
        t.text_dim,
    );
    y += 34;
    let up = st.started.elapsed().as_secs();
    let rows = [
        ("память шелла", crate::tf!("{:.1} МБ", "{:.1} MB", st.rss)),
        (
            "работает",
            crate::tf!("{} ч {} мин", "{} h {} min", up / 3600, up / 60 % 60),
        ),
        ("окон", st.wm.wins.len().to_string()),
        ("уведомлений в истории", st.notifs.history.len().to_string()),
        ("настройки", "~/.config/hikari/settings.json".to_string()),
        ("команды", "hikari help".to_string()),
        ("лог", "~/.local/state/hikari/hikari.log".to_string()),
    ];
    for (k, v) in rows {
        ui.text_in(PX, R::new(b.x, y, 200, 22), k, t.text_faint);
        ui.text_in(PX, R::new(b.x + 210, y, b.w - 210, 22), &v, t.text);
        y += 26;
    }
    y += 10;
    // шкала памяти: шелл против бюджета 64 МБ
    ui.cv.gauge(
        R::new(b.x, y, b.w, 12),
        32,
        (st.rss / 64.0).min(1.0),
        t.red,
        t.surface.lerp(t.border, 0.3),
        2,
    );
    y += 28;
    let bw = ui.w(PX, "скопировать лог") + 44;
    ui.button(R::new(b.x, y, bw, 28), "скопировать лог", "copy", Tone::Plain, false, true, Act::CopyLog);
}

