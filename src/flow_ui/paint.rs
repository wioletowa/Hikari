use super::*;
use crate::font::{px, PX};
use crate::gfx::{BoxStyle, C};
use crate::ui::{Cur, Tone};

fn button(ui: &mut Ui, r: R, label: &str, icon: &str, a: UiAct, primary: bool, ready: bool) {
    ui.button(
        r,
        label,
        icon,
        if primary { Tone::Primary } else { Tone::Plain },
        false,
        ready,
        act(a),
    );
}

fn text(ui: &mut Ui, r: R, label: &str, c: C) {
    // Статус и длинный список симуляции остаются доступны колесом, хотя не являются кнопками.
    ui.cv.reach = ui.cv.reach.max(r.bottom());
    ui.text_in(PX, r, label, c);
}

fn status(ui: &mut Ui, b: R, y: i32, s: &Editor) -> i32 {
    let Some((bad, m)) = &s.status else {
        return y;
    };
    let c = if *bad { ui.t.warn } else { ui.t.ok };
    ui.cv.fill(R::new(b.x, y + 3, 2, 18), c);
    // Ошибка разбора импортированного файла может содержать длинное чужое поле.
    // Это не команды в pinned-review; их измеряем и показываем отдельно и целиком.
    let mut chars = m.chars().filter(|ch| {
        !ch.is_control()
            && !matches!(ch,
        '\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{200b}'..='\u{200f}')
    });
    let mut shown: String = chars.by_ref().take(360).collect();
    if chars.next().is_some() {
        shown.push('…');
    }
    note(ui, R::new(b.x + 9, y, b.w - 11, b.h), y, &shown, c)
}

pub(crate) fn tab(ui: &mut Ui, st: &State, b: R) {
    let s = &st.flow_ui;
    let mut y = crate::settings::title(
        ui,
        b.x,
        b.y,
        b.w,
        l("автоматизация · Flow", "Automation · Flow"),
    );
    if let Some((review, opened)) = &s.launch_review {
        let key = review.key();
        let fresh = opened.elapsed() <= REVIEW_LIFETIME && review_key(st, key.node) == Some(key);
        spotify_review_page(
            ui,
            b,
            y,
            SpotifyDetails {
                key,
                program: review.program(),
                argv: review.argv(),
            },
            fresh,
        );
        return;
    }
    if s.transfer.is_some() {
        transfer(ui, st, b, y);
        return;
    }
    if let Some(r) = &s.draft {
        if s.confirm_discard {
            discard_page(ui, b, y);
            return;
        }
        editor(ui, st, b, y, r);
        return;
    }
    text(
        ui,
        R::new(b.x, y, b.w, 19),
        l(
            "Событие, условие, действие. Всё остаётся на этом устройстве.",
            "Trigger, condition, action. Everything stays on this device.",
        ),
        ui.t.text_dim,
    );
    y += 27;
    let w = (b.w - 8) / 2;
    button(
        ui,
        R::new(b.x, y, w, 28),
        l("Новое правило", "New rule"),
        "plus",
        UiAct::New,
        true,
        true,
    );
    button(
        ui,
        R::new(b.x + w + 8, y, b.w - w - 8, 28),
        l("Импорт JSON", "Import JSON"),
        "down",
        UiAct::Import,
        false,
        true,
    );
    y += 39;
    y = status(ui, b, y, s);
    if st.flow.error.is_some() {
        let c = ui.t.warn;
        text(
            ui,
            R::new(b.x, y, b.w, 22),
            l(
                "Хранилище правил не читается. Оно не будет перезаписано.",
                "Rules storage cannot be read. Flow will not overwrite it.",
            ),
            c,
        );
        y += 27;
    }

    if !st.flow.rules.is_empty() {
        y = crate::settings::title(ui, b.x, y, b.w, l("мои правила", "My rules"));
        for r in &st.flow.rules {
            let at = R::new(b.x, y, b.w, 33);
            button(ui, at, &r.name, "faders", UiAct::Open(r.id), false, true);
            let pill = R::new(at.right() - 104, at.y + 5, 96, 23);
            ui.cv.fill(pill, ui.t.surface);
            let label = if r.enabled {
                l("включено", "Enabled")
            } else {
                l("выключено", "Disabled")
            };
            ui.text_center(
                PX,
                pill,
                label,
                if r.enabled { ui.t.ok } else { ui.t.text_dim },
            );
            y += 38;
        }
        y += 8;
    }
    y = crate::settings::title(ui, b.x, y, b.w, l("шаблоны", "Templates"));
    for (i, (icon, title, note)) in [
        (
            "play",
            l("Игра", "Gaming"),
            l(
                "Скрыть панели и убрать отвлечения",
                "Hide panels and reduce interruptions",
            ),
        ),
        (
            "battery",
            l("Мало заряда", "Low battery"),
            l("Экономия только без зарядки", "Save power while unplugged"),
        ),
        (
            "snow",
            l("После заката", "After sunset"),
            l(
                "Ночной свет и настройка вечера",
                "Night light and evening setup",
            ),
        ),
        (
            "speaker",
            l("В наушниках", "On headphones"),
            l("Сценарий для музыки", "A starting point for music"),
        ),
        (
            "screen",
            l("Демонстрация", "Screen sharing"),
            l(
                "Уведомления и фото-виджеты Hikari",
                "Notifications and Hikari photo widgets",
            ),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let r = R::new(b.x, y, b.w, 43);
        ui.cv.pxbox(
            r,
            &BoxStyle::new(
                if ui.hover(r) {
                    ui.t.surface_hi
                } else {
                    ui.t.surface
                },
                ui.t.border,
            ),
        );
        ui.cv
            .icon_in(icon, R::new(r.x + 8, r.y + 8, 26, 26), 2, ui.t.red);
        text(
            ui,
            R::new(r.x + 40, r.y + 3, r.w - 53, 20),
            title,
            ui.t.text,
        );
        text(
            ui,
            R::new(r.x + 40, r.y + 21, r.w - 53, 18),
            note,
            ui.t.text_dim,
        );
        ui.zone(r, act(UiAct::Template(i)), Cur::Pointer);
        y += 49;
    }
    text(
        ui,
        R::new(b.x, y + 4, b.w, 22),
        l(
            "Новые и импортированные правила сначала выключены.",
            "New and imported rules start disabled.",
        ),
        ui.t.text_dim,
    );
}

fn transfer(ui: &mut Ui, st: &State, b: R, mut y: i32) {
    let e = &st.flow_ui;
    let importing = e.transfer == Some(Transfer::Import);
    y = crate::settings::title(
        ui,
        b.x,
        y,
        b.w,
        if importing {
            l("импорт правила", "Import rule")
        } else {
            l("экспорт правила", "Export rule")
        },
    );
    text(
        ui,
        R::new(b.x, y, b.w, 22),
        if importing {
            l(
                "Правило не включится само. Просмотри все действия.",
                "The rule stays disabled. Review every action.",
            )
        } else {
            l(
                "Существующий файл не будет перезаписан.",
                "Existing files are never overwritten.",
            )
        },
        ui.t.text_dim,
    );
    y += 30;
    ui.field(
        R::new(b.x, y, b.w, 29),
        &e.path,
        l("/полный/путь/правило.json", "/absolute/path/rule.json"),
        st.field_focus == Some(PATH),
        false,
        act(UiAct::FocusPath),
    );
    y += 39;
    let width = (b.w - 8) / 2;
    button(
        ui,
        R::new(b.x, y, width, 28),
        l("Назад", "Back"),
        "left",
        UiAct::CancelPath,
        false,
        true,
    );
    button(
        ui,
        R::new(b.x + width + 8, y, b.w - width - 8, 28),
        if importing {
            l("Импортировать", "Import")
        } else {
            l("Записать новый файл", "Write new file")
        },
        if importing { "down" } else { "save" },
        UiAct::SubmitPath,
        true,
        !e.path.text.trim().is_empty(),
    );
    let _ = status(ui, b, y + 36, e);
}

/// Данные только для рисования. Не являются доказательством для approve().
struct SpotifyDetails<'a> {
    key: LaunchKey,
    program: &'a str,
    argv: &'a [&'a str],
}

fn note(ui: &mut Ui, b: R, mut y: i32, body: &str, c: C) -> i32 {
    let line = ui.f.line(PX).max(15);
    for line_text in ui.f.wrap(PX, body, b.w.max(1), body.chars().count().max(1)) {
        let r = R::new(b.x, y, b.w, line);
        text(ui, r, &line_text, c);
        y += line;
    }
    y + 5
}

fn full_in_clip(ui: &Ui, r: R) -> bool {
    let real = R::new(r.x + ui.cv.ox, r.y + ui.cv.oy, r.w, r.h);
    real.inter(&ui.cv.clip_rect()) == real
}

fn spotify_review_page(ui: &mut Ui, b: R, mut y: i32, details: SpotifyDetails<'_>, fresh: bool) {
    y = section(
        ui,
        b,
        y,
        l("Проверка запуска Spotify", "Review Spotify launch"),
    );
    y = note(
        ui,
        b,
        y,
        l(
            "Проверенная локальная установка",
            "Verified local installation",
        ),
        ui.t.text_dim,
    );

    // Строки программы и аргументов выводятся целиком. Если это невозможно
    // в текущем размере окна, зона «Разрешить» не создаётся.
    let mut literal = Vec::with_capacity(details.argv.len() + 2);
    literal.push(details.program.to_owned());
    if details.argv.is_empty() {
        literal.push(l("Аргументы: нет", "Arguments: none").to_owned());
    } else {
        for (i, arg) in details.argv.iter().enumerate() {
            literal.push(crate::tf!(
                "Аргумент {}: {:?}",
                "Argument {}: {:?}",
                i + 1,
                arg
            ));
        }
    }
    let line = ui.f.line(PX).max(15);
    let code = R::new(b.x, y, b.w, 16 + line * literal.len() as i32);
    ui.cv.pxbox(code, &BoxStyle::new(ui.t.code_bg, ui.t.border));
    let exact = literal.iter().all(|l| ui.f.width(PX, l) <= code.w - 25) && full_in_clip(ui, code);
    ui.cv.push_clip(code.inset(2));
    for (i, line) in literal.iter().enumerate() {
        // Не применяем i18n-трансляцию к имени программы или аргументам.
        let r = R::new(
            code.x + 9,
            code.y + 7 + i as i32 * ui.f.line(PX).max(15),
            code.w - 18,
            ui.f.line(PX).max(15),
        );
        ui.cv.text_in(ui.f, PX, r, line, ui.t.text);
        ui.cv.reach = ui.cv.reach.max(r.bottom());
    }
    ui.cv.pop_clip();
    y = code.bottom() + 8;
    y = note(
        ui,
        b,
        y,
        l(
            "Spotify останется открытым после выхода из правила.",
            "Spotify stays open after this rule stops.",
        ),
        ui.t.warn,
    );
    let binding = crate::tf!(
        "Правило №{} · версия {} · блок №{}.",
        "Rule #{} · revision {} · node #{}.",
        details.key.rule,
        details.key.revision,
        details.key.node
    );
    y = note(ui, b, y, &binding, ui.t.text_dim);
    y = note(
        ui,
        b,
        y,
        l(
            "Правка сохранённого правила, выключение или перезапуск Hikari отзывают разрешение.",
            "Saving edits, disabling the rule, or restarting Hikari revokes approval.",
        ),
        ui.t.text_dim,
    );
    y = note(
        ui,
        b,
        y,
        l(
            "Подтверждение не запускает Spotify и не включает правило.",
            "Approval does not launch Spotify or enable the rule.",
        ),
        ui.t.text_dim,
    );
    if !fresh {
        y = note(
            ui,
            b,
            y,
            l(
                "Проверка устарела. Отмени её и открой снова.",
                "Review expired. Cancel and open it again.",
            ),
            ui.t.warn,
        );
    } else if !exact {
        y = note(
            ui,
            b,
            y,
            l(
                "Увеличь окно или прокрути вверх, чтобы увидеть всю программу и аргументы.",
                "Enlarge the window or scroll up to show the full program and arguments.",
            ),
            ui.t.warn,
        );
    }
    let cancel = l("Отмена", "Cancel");
    let approve = l("Разрешить до выключения", "Approve until disabled");
    let cancel_w = icon_button_width(ui, cancel);
    let approve_w = icon_button_width(ui, approve);
    let stack = b.w < cancel_w + approve_w + 9;
    button(
        ui,
        R::new(b.x, y, cancel_w.min(b.w), 27),
        cancel,
        "close",
        UiAct::CancelSpotify,
        false,
        true,
    );
    let row = R::new(
        if stack { b.x } else { b.right() - approve_w },
        if stack { y + 33 } else { y },
        approve_w.min(b.w),
        27,
    );
    button(
        ui,
        row,
        approve,
        "check",
        UiAct::GrantSpotify(details.key),
        true,
        fresh && exact && row.w >= approve_w && full_in_clip(ui, row),
    );
}

#[cfg(test)]
pub(super) fn draw_spotify_review_fixture(
    ui: &mut Ui,
    b: R,
    program: &str,
    argv: &[&str],
    fresh: bool,
    key: LaunchKey,
) {
    let y = section(
        ui,
        b,
        b.y,
        l("Условный пример интерфейса", "Synthetic UI fixture"),
    );
    spotify_review_page(ui, b, y, SpotifyDetails { key, program, argv }, fresh);
}

fn icon_button_width(ui: &mut Ui, label: &str) -> i32 {
    // Кнопка Canvas добавляет 14 px на значок, 7 px до текста и отступы.
    ui.f.width(PX, (ui.tr)(label)) + 34
}

fn discard_page(ui: &mut Ui, b: R, mut y: i32) {
    y = section(ui, b, y, l("Несохранённые изменения", "Unsaved changes"));
    y = note(ui, b, y, l("Сохранить правки перед выходом к списку правил?", "Save your edits before returning to the rules list?"), ui.t.text);
    for (label, icon, action, primary) in [
        (l("Продолжить редактирование", "Keep editing"), "left", UiAct::KeepEditing, false),
        (l("Сохранить и выйти", "Save and leave"), "save", UiAct::Save, true),
        (l("Выйти без сохранения", "Leave without saving"), "close", UiAct::Discard, false),
    ] {
        button(ui, R::new(b.x, y + 3, b.w, 29), label, icon, action, primary, true);
        y += 35;
    }
}

fn editor(ui: &mut Ui, st: &State, b: R, mut y: i32, r: &Rule) {
    let e = &st.flow_ui;
    let back = l("Правила", "Rules");
    let save = l("Сохранить", "Save");
    let left = icon_button_width(ui, back);
    let right = icon_button_width(ui, save);
    button(
        ui,
        R::new(b.x, y, left, 30),
        back,
        "left",
        UiAct::Back,
        false,
        true,
    );
    ui.field(
        R::new(b.x + left + 7, y, b.w - left - right - 14, 30),
        &e.title,
        l("Название правила", "Rule name"),
        st.field_focus == Some(TITLE),
        false,
        act(UiAct::FocusTitle),
    );
    button(
        ui,
        R::new(b.right() - right, y, right, 30),
        save,
        "save",
        UiAct::Save,
        true,
        e.dirty || r.id == 0,
    );
    y += 37;
    let pending = st.flow.needs_disable_retry(r.id);
    let left = if pending {
        l(
            "Выключено в сеансе, не записано",
            "Disabled for this session, not saved",
        )
    } else if r.id == 0 {
        l("Черновик · не запускается", "Draft · never runs")
    } else if e.dirty && r.enabled {
        l(
            "Работает только сохранённая версия",
            "Only the saved version is active",
        )
    } else if e.dirty {
        l("Есть несохранённые изменения", "Unsaved edits")
    } else if r.enabled {
        l("Правило включено", "Rule is enabled")
    } else {
        l("Правило выключено", "Rule is disabled")
    };
    let enable = if pending {
        l("Записать выкл.", "Save disabled")
    } else if r.enabled {
        l("Выключить", "Disable")
    } else {
        l("Включить", "Enable")
    };
    let export = l("Экспорт", "Export");
    let ew = icon_button_width(ui, enable);
    let xw = icon_button_width(ui, export);
    let tail = if r.id > 0 { ew + xw + 14 } else { 0 };
    text(
        ui,
        R::new(b.x, y, (b.w - tail).max(28), 22),
        left,
        if r.enabled && !e.dirty {
            ui.t.ok
        } else {
            ui.t.text_dim
        },
    );
    if r.id > 0 {
        button(
            ui,
            R::new(b.right() - xw - ew - 7, y, ew, 23),
            enable,
            "power",
            if !pending && !r.enabled && needs_local_enable(r) {
                UiAct::EnableLocal
            } else {
                UiAct::Enable
            },
            false,
            !e.dirty,
        );
        button(
            ui,
            R::new(b.right() - xw, y, xw, 23),
            export,
            "save",
            UiAct::Export,
            false,
            !e.dirty,
        );
    }
    y += 31;
    let canvas = R::new(b.x, y, b.w, 241);
    graph(ui, st, canvas, r);
    y = canvas.bottom() + 7;

    let status_text = if e.link.is_some() {
        l(
            "Выбран выход: щёлкни на другом блоке или потяни к его входу.",
            "Output selected: choose another block or drag to its input.",
        )
    } else {
        l(
            "Блоки перетаскиваются. Связь: выход → вход.",
            "Drag nodes. Connect an output → an input.",
        )
    };
    text(ui, R::new(b.x, y, b.w - 96, 22), status_text, ui.t.text_dim);
    if e.link.is_some() {
        button(
            ui,
            R::new(b.right() - 92, y, 92, 22),
            l("Разъединить", "Unlink"),
            "",
            UiAct::Disconnect,
            false,
            true,
        );
    } else {
        button(
            ui,
            R::new(b.right() - 92, y, 92, 22),
            l("Проверить", "Validate"),
            "",
            UiAct::Validate,
            false,
            true,
        );
    }
    y += 28;

    let w = (b.w - 16) / 3;
    let add = r.nodes.len() < MAX_NODES;
    button(
        ui,
        R::new(b.x, y, w, 26),
        l("Условие", "Condition"),
        "plus",
        UiAct::AddCondition,
        false,
        add,
    );
    button(
        ui,
        R::new(b.x + w + 8, y, w, 26),
        l("Действие", "Action"),
        "plus",
        UiAct::AddAction,
        false,
        add,
    );
    button(
        ui,
        R::new(b.x + 2 * w + 16, y, b.w - 2 * w - 16, 26),
        l("Симуляция", "Simulate"),
        "play",
        UiAct::RunPreview,
        false,
        true,
    );
    y += 34;
    y = status(ui, b, y, e);

    if e.preview != Preview::Closed {
        y = preview(ui, st, b, y);
    } else if let Some(node) = e.node() {
        y = inspector(ui, st, b, y, node);
    } else {
        text(
            ui,
            R::new(b.x, y, b.w, 24),
            l(
                "Выбери блок, чтобы изменить его параметры.",
                "Select a node to change its settings.",
            ),
            ui.t.text_dim,
        );
        y += 27;
    }

    if r.nodes
        .iter()
        .any(|n| matches!(n.kind, Kind::Do(Action::PowerSaver | Action::Performance)))
    {
        if let Some(message) = st.flow_power.status().message() {
            let label = crate::tf!("Питание сейчас: {}", "Power now: {}", message);
            text(ui, R::new(b.x, y, b.w, 22), &label, ui.t.text_dim);
            y += 25;
        }
    }

    if needs_local_enable(r) {
        y=note(ui,b,y,l(
            "После перезапуска Hikari правила с яркостью, громкостью или запуском Spotify нужно включить вручную.",
            "After restarting Hikari, manually enable rules that change brightness or volume, or launch Spotify."),
            ui.t.text_dim);
    }
    let volume = r
        .nodes
        .iter()
        .any(|n| matches!(n.kind, Kind::Do(Action::Volume(_))));
    let brightness = r
        .nodes
        .iter()
        .any(|n| matches!(n.kind, Kind::Do(Action::Brightness(_))));
    if volume || brightness {
        y = note(
            ui,
            b,
            y,
            l(
                "При принудительном завершении Hikari прежние уровни могут не восстановиться.",
                "If Hikari is forcibly killed, the previous levels may not be restored.",
            ),
            ui.t.text_dim,
        );
    }
    if volume {
        if let Some(message) = st.flow_volume.status().message() {
            y = note(
                ui,
                b,
                y,
                &crate::tf!("Звук сейчас: {}", "Audio now: {}", message),
                ui.t.text_dim,
            );
        }
    }
    if brightness {
        if let Some(message) = st.flow_brightness.status().message() {
            y = note(
                ui,
                b,
                y,
                &crate::tf!("Яркость сейчас: {}", "Brightness now: {}", message),
                ui.t.text_dim,
            );
        }
    }
    if spotify_nodes(r).next().is_some() {
        if let Some(message) = st.flow_launch.status().message() {
            y = note(
                ui,
                b,
                y,
                &crate::tf!("Spotify сейчас: {}", "Spotify now: {}", message),
                ui.t.text_dim,
            );
        }
    }

    if r.id != 0 {
        let w = if e.confirm_remove { 150 } else { 112 };
        let label = if e.confirm_remove {
            l("Подтвердить удаление", "Confirm removal")
        } else {
            l("Удалить правило", "Delete rule")
        };
        button(
            ui,
            R::new(b.x, y + 9, w, 23),
            label,
            "trash",
            if e.confirm_remove {
                UiAct::Remove
            } else {
                UiAct::AskRemove
            },
            false,
            true,
        );
    }
}

fn section(ui: &mut Ui, b: R, y: i32, label: &str) -> i32 {
    text(ui, R::new(b.x, y, b.w, 20), label, ui.t.text);
    ui.cv.fill(R::new(b.x, y + 23, b.w, 1), ui.t.border);
    y + 29
}

// Для узкого окна сначала сокращаем число колонок. Если даже одна колонка мала,
// обрезаем подпись внутри кнопки, а не поверх соседней зоны.
fn picker_columns(width: i32, widest: i32, limit: i32) -> i32 {
    ((width + 6) / (widest + 18).max(1)).clamp(1, limit)
}

fn picker_cell(b: R, y: i32, i: i32, cols: i32) -> R {
    let col = i % cols;
    let x = col * (b.w + 6) / cols;
    let right = (col + 1) * (b.w + 6) / cols - 6;
    R::new(b.x + x, y + i / cols * 28, (right - x).max(1), 24)
}

fn picker_button(ui: &mut Ui, r: R, label: &str, a: UiAct, selected: bool, enabled: bool) {
    let label = ui.f.elide(PX, label, (r.w - 12).max(0));
    button(ui, r, &label, "", a, selected && enabled, enabled);
}

fn inspector(ui: &mut Ui, st: &State, b: R, mut y: i32, n: &Node) -> i32 {
    let e = &st.flow_ui;
    let key = match kind_type(&n.kind) {
        0 => l("когда", "When"),
        1 => l("если", "If"),
        _ => l("сделать", "Do"),
    };
    y = section(ui, b, y, key);
    let change = describe(&n.kind);
    let remove = !matches!(n.kind, Kind::When(_));
    let cut = if remove { 92 } else { 0 };
    button(
        ui,
        R::new(b.x, y, b.w - cut, 29),
        &change,
        "down",
        UiAct::OpenPicker,
        false,
        true,
    );
    if remove {
        button(
            ui,
            R::new(b.right() - 86, y, 86, 29),
            l("Убрать", "Remove"),
            "trash",
            UiAct::RemoveNode,
            false,
            true,
        );
    }
    y += 36;
    if e.picker {
        let event_picker = matches!(n.kind, Kind::When(_));
        let catalog: Vec<_> = choices(&n.kind).into_iter().enumerate()
            .map(|(i, k)| {
                let selected = same_choice(&k, &n.kind);
                let label = describe(if selected { &n.kind } else { &k });
                (i, label, selected, !picker_unsupported(&k), when_group(&k))
            }).collect();
        let names = [
            l("Система", "System"),
            l("Окна", "Windows"),
            l("Рабочий стол", "Desktop"),
            l("Устройства", "Devices"),
            l("Медиа", "Media"),
            l("Время", "Time"),
        ];
        // Сетка обеих секций общая: смена категории не двигает границы колонок.
        let mut widest = catalog.iter().map(|(_, label, ..)| ui.w(PX, label)).max().unwrap_or(0);
        if event_picker {
            widest = widest.max(names.iter().map(|name| ui.w(PX, name)).max().unwrap_or(0));
        }
        let cols = picker_columns(b.w, widest, if event_picker { 3 } else { 2 });
        if event_picker {
            for (i, name) in names.into_iter().enumerate() {
                picker_button(ui, picker_cell(b, y, i as i32, cols), name,
                    UiAct::PickGroup(i as u8), e.pick_group == i as u8, true);
            }
            y += ((names.len() as i32 + cols - 1) / cols) * 28 + 2;
            ui.cv.fill(R::new(b.x, y, b.w, 1), ui.t.border.fade(0.55));
            y += 8;
        }
        let options: Vec<_> = catalog.iter()
            .filter(|(_, _, _, _, group)| !event_picker || *group == e.pick_group)
            .collect();
        for (row, (i, label, selected, enabled, _)) in options.iter().enumerate() {
            picker_button(ui, picker_cell(b, y, row as i32, cols), label,
                UiAct::Pick(*i), *selected, *enabled);
        }
        y += ((options.len() as i32 + cols - 1) / cols) * 28;
        if options.iter().any(|o| !o.3) {
            y = note(ui, b, y, l("Полноэкранный режим недоступен: Flow не получает точное событие от композитора.",
                "Fullscreen is unavailable: Flow does not receive an exact transition from the compositor."), ui.t.text_dim);
        }
    } else {
        if let Kind::When(trigger) = &n.kind {
            if let Some(reason) = crate::flow_platform::trigger_unavailable(st, trigger) {
                y = note(ui, b, y, reason, ui.t.warn);
            }
        }
        if let Kind::When(Trigger::Event(event)) = &n.kind {
            if let Some((_, placeholder)) = event.field() {
                ui.field(R::new(b.x, y, b.w, 27), &e.value, placeholder,
                    st.field_focus == Some(VALUE), false, act(UiAct::FocusValue));
                y += 32;
            }
            y = note(ui, b, y, l(
                "Срабатывает один раз на событие. Временные действия действуют 10 секунд.",
                "Fires once per event. Temporary actions last 10 seconds.",
            ), ui.t.text_dim);
            if matches!(event, crate::flow_when::Event::Locked | crate::flow_when::Event::Woke) {
                y = note(ui, b, y, l("Если экран заблокирован, сработает после разблокировки.",
                    "While locked, the event is deferred until unlock."), ui.t.text_dim);
            }
            if matches!(event, crate::flow_when::Event::Timer(_)) {
                y = note(ui, b, y, l("Отсчёт начинается заново после блокировки или сна.",
                    "The countdown restarts after lock or sleep."), ui.t.text_dim);
            }
            if matches!(event, crate::flow_when::Event::Manual) {
                if let Some(rule) = e.draft.as_ref().filter(|r| r.enabled && r.id != 0 && !e.dirty) {
                    button(ui, R::new(b.x, y, b.w.min(240), 26), l("Запустить сейчас", "Run now"),
                        "play", UiAct::RunManual(rule.id), false, true);
                    y += 31;
                    y = note(ui, b, y, &format!("hikari msg flow-run {}", rule.id), ui.t.text_dim);
                }
            }
        }
        if amount(&mut n.kind.clone()).is_some() {
            text(ui, R::new(b.x, y, b.w - 98, 23), &change, ui.t.text_dim);
            button(
                ui,
                R::new(b.right() - 84, y, 38, 23),
                "−5",
                "",
                UiAct::Step(-5),
                false,
                true,
            );
            button(
                ui,
                R::new(b.right() - 38, y, 38, 23),
                "+5",
                "",
                UiAct::Step(5),
                false,
                true,
            );
            y += 29;
        }
        if matches!(
            n.kind,
            Kind::Do(Action::Theme(_) | Action::NightWallpaper(_))
        ) {
            ui.field(
                R::new(b.x, y, b.w, 27),
                &e.value,
                if matches!(n.kind, Kind::Do(Action::Theme(_))) {
                    l("Имя сохранённой темы", "Saved theme name")
                } else {
                    l(
                        "Абсолютный путь к локальным обоям",
                        "Absolute path to a local wallpaper",
                    )
                },
                st.field_focus == Some(VALUE),
                false,
                act(UiAct::FocusValue),
            );
            y += 32;
        }
    }
    if matches!(n.kind, Kind::Do(Action::StartSpotify)) && !e.picker {
        if let Some(key) = review_key(st, n.id) {
            if st.flow_launch.approved(key) {
                y = note(
                    ui,
                    b,
                    y,
                    l(
                        "Запуск разрешён только этой версии и этому блоку.",
                        "Launch is approved only for this revision and this node.",
                    ),
                    ui.t.ok,
                );
            }
            let label = l("Проверить запуск Spotify", "Review Spotify launch");
            let w = icon_button_width(ui, label).min(b.w);
            button(
                ui,
                R::new(b.x, y, w, 26),
                label,
                "eye",
                UiAct::ReviewSpotify(n.id),
                false,
                true,
            );
            y += 32;
        } else {
            y = note(
                ui,
                b,
                y,
                l(
                    "Сохрани и выключи правило, чтобы проверить запуск Spotify.",
                    "Save and disable the rule to review the Spotify launch.",
                ),
                ui.t.text_dim,
            );
        }
        return y;
    }
    if let Kind::Do(a) = &n.kind {
        let why = if matches!(
            a,
            Action::Shell(_) | Action::Plugin(_) | Action::HidePrivateWindows
        ) {
            Some(l(
                "Это действие нельзя включить.",
                "This action cannot be enabled.",
            ))
        } else {
            crate::flow_platform::unavailable(st, a)
        };
        if let Some(why) = why {
            y = note(ui, b, y, why, ui.t.warn);
        }
    }
    y
}

fn preview(ui: &mut Ui, st: &State, b: R, mut y: i32) -> i32 {
    let e = &st.flow_ui;
    y = section(
        ui,
        b,
        y,
        l(
            "симуляция · без запуска действий",
            "Simulation · never runs actions",
        ),
    );
    let states = [
        (e.snapshot.game, l("Игра", "Game")),
        (e.snapshot.unplugged, l("Без сети", "Unplugged")),
        (e.snapshot.sunset, l("Заход солнца", "Sunset")),
        (e.snapshot.headphones, l("Наушники", "Headphones")),
        (e.snapshot.sharing, l("Демонстрация", "Sharing")),
    ];
    let w = (b.w - 12) / 3;
    for (i, (v, name)) in states.into_iter().enumerate() {
        let label = format!(
            "{name}: {}",
            match v {
                Some(true) => l("да", "yes"),
                Some(false) => l("нет", "no"),
                None => "?",
            }
        );
        let r = R::new(b.x + i as i32 % 3 * (w + 6), y + i as i32 / 3 * 27, w, 23);
        button(
            ui,
            r,
            &label,
            "",
            UiAct::ToggleSense(i as u8),
            v == Some(true),
            true,
        );
    }
    let bat = e.snapshot.battery.map_or("—".into(), |v| format!("{v}%"));
    let x = b.x + 2 * (w + 6);
    let at = y + 27;
    text(
        ui,
        R::new(x, at, w - 82, 23),
        &format!("{}{bat}", l("Заряд ", "Charge ")),
        ui.t.text_dim,
    );
    for (i, (s, d)) in [("−", -10), ("?", 0), ("+", 10)].into_iter().enumerate() {
        button(
            ui,
            R::new(x + w - 81 + i as i32 * 27, at, 25, 23),
            s,
            "",
            UiAct::Battery(d),
            false,
            true,
        );
    }
    y += 60;
    if e.draft.as_ref().and_then(Flow::rule_event).is_some() {
        let title = match e.snapshot.event {
            Some(true) => l("Событие: произошло", "Event: occurred"),
            Some(false) => l("Событие: не произошло", "Event: did not occur"),
            None => l("Событие: ?", "Event: ?"),
        };
        button(ui, R::new(b.x, y, b.w.min(240), 24), title, "",
            UiAct::ToggleSense(5), e.snapshot.event == Some(true), true);
        y += 31;
    }
    button(
        ui,
        R::new(b.x, y, 118, 26),
        l("Закрыть", "Close"),
        "close",
        UiAct::ClosePreview,
        false,
        true,
    );
    button(
        ui,
        R::new(b.right() - 143, y, 143, 26),
        l("Проверить план", "Preview plan"),
        "play",
        UiAct::RunPreview,
        true,
        true,
    );
    y += 31;
    if e.preview == Preview::Result {
        if e.trace.is_empty() {
            text(
                ui,
                R::new(b.x, y, b.w, 23),
                l(
                    "Для этих данных действий нет.",
                    "No actions match these inputs.",
                ),
                ui.t.text_dim,
            );
            y += 24;
        } else {
            for a in &e.trace {
                ui.cv.fill(R::new(b.x + 2, y + 9, 4, 4), ui.t.ok);
                text(
                    ui,
                    R::new(b.x + 12, y, b.w - 12, 22),
                    &action_name(a),
                    ui.t.text,
                );
                y += 22;
            }
        }
    }
    y
}

fn port(r: R, p: Port) -> (i32, i32) {
    (
        r.right(),
        match p {
            Port::Next => r.cy(),
            Port::Yes => r.y + r.h / 3,
            Port::No => r.y + 2 * r.h / 3,
        },
    )
}

fn port_color(ui: &Ui, p: Port) -> C {
    match p {
        Port::Next => ui.t.red,
        Port::Yes => ui.t.ok,
        Port::No => ui.t.warn,
    }
}

fn hline(ui: &mut Ui, a: i32, b: i32, y: i32, c: C) {
    ui.cv.fill(R::new(a.min(b), y, (a - b).abs() + 1, 1), c);
}

fn vline(ui: &mut Ui, a: i32, b: i32, x: i32, c: C) {
    ui.cv.fill(R::new(x, a.min(b), 1, (a - b).abs() + 1), c);
}

fn wire(ui: &mut Ui, p: (i32, i32), q: (i32, i32), a: R, c: C) {
    let (x, y) = p;
    let (xx, yy) = q;
    if xx > x + 20 {
        let mid = (x + xx) / 2;
        hline(ui, x, mid, y, c);
        vline(ui, y, yy, mid, c);
        hline(ui, mid, xx, yy, c);
    } else {
        let r = (x + 11).min(a.right() - 5);
        let l = (xx - 11).max(a.x + 5);
        let mid = (if yy >= y { (y + yy) / 2 } else { y - 25 }).clamp(a.y + 5, a.bottom() - 5);
        hline(ui, x, r, y, c);
        vline(ui, y, mid, r, c);
        hline(ui, r, l, mid, c);
        vline(ui, mid, yy, l, c);
        hline(ui, l, xx, yy, c);
    }
}

fn port_tap(r: R, port_kind: Option<Port>) -> R {
    let (x, y) = port_kind.map_or((r.x, r.cy()), |p| port(r, p));
    let mut tap = R::new(x - 8, y - 8, 17, 17);
    let split = (port(r, Port::Yes).1 + port(r, Port::No).1 + 1) / 2;
    match port_kind {
        Some(Port::Yes) => tap.h = tap.h.min((split - y + 8).max(1)),
        Some(Port::No) if tap.y < split => {
            tap.h -= split - tap.y;
            tap.y = split;
        }
        _ => {}
    }
    tap
}

fn draw_port(ui: &mut Ui, p: (i32, i32), tap: R, c: C, active: bool, action: UiAct) {
    let (x, y) = p;
    let hot = ui.hover(tap);
    let n = if hot || active { 9 } else { 7 };
    ui.cv.fill(R::new(x - n / 2, y - n / 2, n, n), ui.t.code_bg);
    ui.cv.outline(R::new(x - n / 2, y - n / 2, n, n), c, 1);
    if hot || active {
        ui.cv.fill(R::new(x - 2, y - 2, 5, 5), c);
    }
    ui.zone(tap, act(action), Cur::Pointer);
}

fn graph(ui: &mut Ui, st: &State, a: R, r: &Rule) {
    let e = &st.flow_ui;
    let g = Graph { area: a.inset(13) };
    if !ui.cv.probe {
        e.graph.set(Some(g));
    }
    ui.cv.pxbox(a, &BoxStyle::new(ui.t.code_bg, ui.t.border));
    ui.cv.push_clip(a.inset(1));
    ui.zone(a, act(UiAct::ClearSelection), Cur::Default);
    for y in (a.y + 9..a.bottom() - 6).step_by(12) {
        for x in (a.x + 9..a.right() - 6).step_by(12) {
            ui.cv.fill(R::new(x, y, 1, 1), ui.t.border.fade(0.7));
        }
    }
    for edge in &r.edges {
        let Some(f) = r.nodes.iter().find(|n| n.id == edge.from) else {
            continue;
        };
        let Some(t) = r.nodes.iter().find(|n| n.id == edge.to) else {
            continue;
        };
        let (f, t) = (g.card(f), g.card(t));
        wire(
            ui,
            port(f, edge.port),
            (t.x, t.cy()),
            a,
            port_color(ui, edge.port).fade(0.76),
        );
    }
    if let Some((id, p)) = e.link {
        if let (Some(n), Some((x, y))) = (r.nodes.iter().find(|n| n.id == id), ui.ptr) {
            if a.contains(x, y) {
                let v = g.card(n);
                wire(
                    ui,
                    port(v, p),
                    (x as i32, y as i32),
                    a,
                    port_color(ui, p).fade(0.63),
                );
            }
        }
    }

    for n in &r.nodes {
        let r = g.card(n);
        let selected = e.selected == Some(n.id);
        let c = match kind_type(&n.kind) {
            0 => ui.t.red,
            1 => ui.t.warn,
            _ => ui.t.ok,
        };
        let bg = if selected {
            ui.t.surface_hi
        } else {
            ui.t.surface
        };
        ui.cv.pxbox(
            r,
            &BoxStyle::new(bg, if selected { c } else { ui.t.border }),
        );
        ui.cv.fill(
            R::new(r.x + 1, r.y + 1, r.w - 2, 2),
            c.fade(if selected { 1.0 } else { 0.52 }),
        );
        let k = match kind_type(&n.kind) {
            0 => l("КОГДА", "WHEN"),
            1 => l("ЕСЛИ", "IF"),
            _ => l("СДЕЛАТЬ", "DO"),
        };
        let face = px(if r.w < 111 { 10 } else { 12 });
        ui.text_in(face, R::new(r.x + 9, r.y + 5, r.w - 20, 13), k, c);
        ui.text_in(
            face,
            R::new(
                r.x + 9,
                r.y + 20,
                r.w - if matches!(n.kind, Kind::If(_)) {
                    44
                } else {
                    16
                },
                18,
            ),
            &describe(&n.kind),
            ui.t.text,
        );
        ui.zone(r, act(UiAct::Node(n.id)), Cur::Grab);
        if !matches!(n.kind, Kind::When(_)) {
            draw_port(
                ui,
                (r.x, r.cy()),
                port_tap(r, None),
                ui.t.text_dim,
                e.link.is_some(),
                UiAct::Input(n.id),
            );
        }
        for p in [Port::Next, Port::Yes, Port::No]
            .into_iter()
            .filter(|&p| output(&n.kind, p))
        {
            let pos = port(r, p);
            let c = port_color(ui, p);
            if p != Port::Next {
                let s = if p == Port::Yes {
                    l("ДА", "YES")
                } else {
                    l("НЕТ", "NO")
                };
                ui.text_in(px(9), R::new(r.right() - 34, pos.1 - 7, 25, 14), s, c);
            }
            draw_port(
                ui,
                pos,
                port_tap(r, Some(p)),
                c,
                e.link == Some((n.id, p)),
                UiAct::Output(n.id, p),
            );
        }
    }
    ui.cv.pop_clip();
}
