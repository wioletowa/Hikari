//! Встроенные временные действия: штатный ночной свет и уже настроенная пластинка.
//! Сценарий не меняет `Settings`, не запускает плеер и не добавляет виджеты в раскладку.
use crate::app::{App, State};
use crate::config::{Settings, Widget};
use crate::flow::Action;
use crate::flow_platform::Platform;
use crate::gfx::R;
use crate::i18n::select;
use crate::widget_layout::{self as layout, Grid, Position};
use std::collections::HashMap;

type Frames = HashMap<u32, (String, R)>;
type Grids = HashMap<String, Grid>;

#[derive(Debug, PartialEq)]
enum Vinyl<'a> {
    AlreadyVisible,
    Reveal(u32, &'a str, R),
    Configure,
    NoFreeHome,
    HideAll,
}

fn is_vinyl(w: &Widget) -> bool {
    w.kind == "media" && crate::widgets::media_look(w) == "card" && crate::vinyl::has_disc(w)
}

fn projection<'a>(s: &'a Settings, grids: &Grids, frames: &Frames) -> Vinyl<'a> {
    if !s.widgets_shown {
        return Vinyl::HideAll;
    }
    let mut vinyl = s.widgets.iter().filter(|w| is_vinyl(w)).peekable();
    if vinyl.peek().is_none() {
        return Vinyl::Configure;
    }
    if vinyl.clone().any(|w| w.on && frames.contains_key(&w.id)) {
        return Vinyl::AlreadyVisible;
    }
    let Some(layout) = s.widget_grid.as_ref().filter(|l| l.version == 1) else {
        return Vinyl::NoFreeHome;
    };
    // Берём только свободную сохранённую рамку скрытой пластинки. Сначала
    // обычная раскладка; Flow не двигает плитки, не перекрывает их и не засевает новые.
    vinyl
        .filter(|w| !w.on)
        .filter_map(|w| {
            let entry = layout.entries.get(&w.id)?;
            let g = grids.get(&entry.output)?;
            let catalog = layout::catalog(w);
            let span = if matches!(entry.position, Position::Free { size: Some(_), .. }) {
                entry.span
            } else {
                layout::effective_span(g, &catalog, entry.span)?
            };
            let r = g.project(entry.position, span)?;
            if !catalog.content_fits(r.w, r.h)
                || frames.iter().any(|(&id, (output, placed))| {
                    output == &entry.output
                        && !placed.inter(&r).empty()
                        && s.widgets.iter().any(|other| other.id == id && other.on)
                })
            {
                return None;
            }
            Some((w.id, entry.output.as_str(), r))
        })
        // Не создаём несколько поверхностей, если сохранено несколько пластинок.
        .min_by_key(|&(id, _, _)| id)
        .map_or(Vinyl::NoFreeHome, |(id, out, r)| Vinyl::Reveal(id, out, r))
}

pub(crate) fn apply_vinyl(st: &State, grids: &Grids, frames: &mut Frames) {
    if st.locked || st.editing || !st.flow_platform.show_vinyl {
        return;
    }
    if let Vinyl::Reveal(id, out, r) = projection(&st.set, grids, frames) {
        frames.insert(id, (out.to_owned(), r));
    }
}

pub(crate) fn vinyl_revealed(st: &State, w: &Widget) -> bool {
    !w.on
        && !st.locked
        && !st.editing
        && st.flow_platform.show_vinyl
        && st.widget_frames.contains_key(&w.id)
        && is_vinyl(w)
}

pub(crate) fn unavailable(st: &State, action: &Action) -> Option<&'static str> {
    match action {
        Action::NightLight if !st.night.gamma_available => Some(select(
            "Компоновщик не предоставляет управление гаммой для ночного света",
            "The compositor does not provide gamma control for Night Light",
        )),
        Action::NightLight if !crate::proc::which("wlsunset") => Some(select(
            "Для ночного света нужен установленный wlsunset",
            "Night Light needs an installed wlsunset",
        )),
        Action::ShowVinyl => {
            match projection(st.runtime_settings(), &st.widget_grids, &st.widget_frames) {
                Vinyl::AlreadyVisible | Vinyl::Reveal(_, _, _) => None,
                Vinyl::Configure => Some(select(
                    "Добавь виджет «Музыка»: стиль «карточка», обложка-пластинка",
                    "Add a Music widget, choose Card style and a vinyl cover",
                )),
                Vinyl::NoFreeHome => Some(select(
                    "Нет свободной сохранённой рамки пластинки на подключённом экране",
                    "No free saved vinyl position on a connected output",
                )),
                Vinyl::HideAll => Some(select(
                    "Включи показ виджетов рабочего стола",
                    "Enable desktop widgets",
                )),
            }
        }
        _ => None,
    }
}

pub(crate) fn changed(app: &mut App, before: Platform, next: Platform) {
    if before.night_light != next.night_light && app.st.config_test.is_none() {
        app.night_sync();
    }
    if before.show_vinyl != next.show_vinyl {
        app.sync_widgets();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: u32, on: bool, disc: &str) -> Widget {
        Widget {
            id,
            on,
            kind: "media".into(),
            look: "card".into(),
            disc: disc.into(),
            ..Default::default()
        }
    }

    fn fixture() -> (Settings, Grids, Frames, R) {
        let bounds = R::new(0, 0, 1920, 1080);
        let g = Grid::new(layout::Preset::Medium, (1920, 1080), bounds).unwrap();
        let n = card(1, false, "big");
        let span = layout::catalog(&n).default;
        let pos = Position::Grid {
            col: 0,
            row: 0,
            cols: g.cols,
            rows: g.rows,
        };
        let r = g.project(pos, span).unwrap();
        let mut l = layout::Layout::default();
        l.apply(1, "A", span, pos);
        let s = Settings {
            widgets: vec![n, card(2, true, "cover")],
            widgets_shown: true,
            widget_grid: Some(l),
            ..Default::default()
        };
        let grids = HashMap::from([("A".to_owned(), g)]);
        let frames = HashMap::from([(2, ("A".to_owned(), R::new(1500, 200, 200, 100)))]);
        (s, grids, frames, r)
    }

    #[test]
    fn vinyl_reuses_hidden_widget_without_mutating_preferences_or_neighbours() {
        let (s, g, mut frames, r) = fixture();
        let saved = s.clone();
        let before = frames.clone();
        assert_eq!(projection(&s, &g, &frames), Vinyl::Reveal(1, "A", r));
        // Независимая проверка повторного вычисления на активном кадре.
        frames.insert(1, ("A".into(), r));
        assert_eq!(projection(&s, &g, &frames), Vinyl::Reveal(1, "A", r));
        frames.remove(&1);
        assert_eq!(before, frames);
        assert!(s == saved && !s.widgets[0].on);
    }

    #[test]
    fn vinyl_never_creates_moves_or_duplicates_widgets() {
        let (mut s, mut g, mut frames, r) = fixture();
        frames.insert(2, ("A".into(), r));
        assert_eq!(projection(&s, &g, &frames), Vinyl::NoFreeHome);
        s.widgets[1].disc = "corner".into();
        assert_eq!(projection(&s, &g, &frames), Vinyl::AlreadyVisible);
        s.widgets[1].disc = "cover".into();
        g.remove("A");
        assert_eq!(projection(&s, &g, &frames), Vinyl::NoFreeHome);
        s.widgets.remove(0);
        assert_eq!(projection(&s, &g, &frames), Vinyl::Configure);
        s.widgets_shown = false;
        assert_eq!(projection(&s, &g, &frames), Vinyl::HideAll);
    }
}
