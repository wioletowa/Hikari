//! Чистая модель истории: не превращаем отсутствие замеров в ровную линию.

pub(super) const DAY: u32 = 24 * 60 * 60;
// UPower пишет точки при изменениях. Большой интервал без замеров не доказывает
// ни сон, ни постоянный заряд; оставляем его пустым, а не угадываем.
const MAX_LINK: u32 = 30 * 60;

pub(super) type Row = (u32, f64, u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Charge,
    Discharge,
    Idle,
    Mixed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Point {
    pub at: u32,
    pub pct: f64,
    pub mode: Mode,
    pub break_before: bool,
}

pub(super) fn clean(mut rows: Vec<Row>, now: u32) -> Vec<Point> {
    rows.retain(|(at, _, _)| (now.saturating_sub(DAY)..=now).contains(at));
    // Маркер неизвестного состояния в ту же секунду, что и замер, разрывает
    // линию ПЕРЕД этой секундой, но не удаляет сам замер.
    rows.sort_by_key(|(at, _, state)| (*at, u32::from(*state != 0)));
    let mut points = Vec::<Point>::with_capacity(rows.len());
    let mut broken = true;
    for (at, pct, state) in rows {
        let mode = match state {
            1 => Mode::Charge,
            2 => Mode::Discharge,
            3..=6 => Mode::Idle,
            _ => {
                broken = true;
                continue;
            }
        };
        if !pct.is_finite() || !(0.0..=100.0).contains(&pct) {
            broken = true;
            continue;
        }
        if let Some(last) = points.last_mut().filter(|last| last.at == at) {
            last.pct = pct;
            last.mode = mode;
            last.break_before |= broken;
        } else {
            points.push(Point {
                at,
                pct,
                mode,
                break_before: broken || points.last().is_none_or(|last| at - last.at > MAX_LINK),
            });
        }
        broken = false;
    }
    points
}

pub(super) struct Battery {
    pub wh: Option<f64>,
    pub points: Vec<Point>,
}

pub struct History {
    pub(super) now: u32,
    pub(super) batteries: usize,
    pub(super) points: Vec<Point>,
}

fn at(points: &[Point], ts: u32) -> Option<(f64, Mode)> {
    match points.binary_search_by_key(&ts, |p| p.at) {
        Ok(i) => Some((points[i].pct, points[i].mode)),
        Err(i) if i > 0 => {
            let (a, b) = (points[i - 1], *points.get(i)?);
            (!b.break_before).then(|| {
                let k = (ts - a.at) as f64 / (b.at - a.at) as f64;
                (a.pct + (b.pct - a.pct) * k, a.mode)
            })
        }
        Err(_) => None,
    }
}

fn covers(points: &[Point], left: u32, right: u32) -> bool {
    let i = points.partition_point(|p| p.at <= left);
    i > 0
        && points
            .get(i)
            .is_some_and(|p| !p.break_before && p.at >= right)
}

pub(super) fn combine(now: u32, mut all: Vec<Battery>) -> Option<History> {
    let batteries = all.len();
    if batteries == 0 || all.iter().any(|b| b.points.is_empty()) {
        return None;
    }
    if batteries == 1 {
        return Some(History {
            now,
            batteries,
            points: all.pop()?.points,
        });
    }
    // Текущая EnergyFull — вес, а не исторический замер ёмкости. Показываем
    // оценку только там, где есть данные ВСЕХ системных батарей.
    let weights = all
        .iter()
        .map(|b| b.wh.filter(|e| e.is_finite() && *e > 0.0))
        .collect::<Option<Vec<_>>>()?;
    let sum = weights.iter().sum::<f64>();
    if !sum.is_finite() {
        return None;
    }
    let mut times: Vec<_> = all
        .iter()
        .flat_map(|b| b.points.iter().map(|p| p.at))
        .collect();
    times.sort_unstable();
    times.dedup();
    let mut points = Vec::<Point>::new();
    let mut broken = true;
    for ts in times {
        let mut pct = 0.0;
        let mut count = 0;
        let mut mode = None;
        for (battery, wh) in all.iter().zip(&weights) {
            let Some((value, kind)) = at(&battery.points, ts) else {
                break;
            };
            pct += value * (wh / sum);
            count += 1;
            mode = Some(if mode.is_none_or(|m| m == kind) {
                kind
            } else {
                Mode::Mixed
            });
        }
        if count != batteries {
            broken = true;
            continue;
        }
        points.push(Point {
            at: ts,
            pct: pct.clamp(0.0, 100.0),
            mode: mode?,
            break_before: broken
                || points
                    .last()
                    .is_none_or(|p| all.iter().any(|b| !covers(&b.points, p.at, ts))),
        });
        broken = false;
    }
    (!points.is_empty()).then_some(History {
        now,
        batteries,
        points,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u32 = 100_000;

    #[test]
    fn graph_sorts_crops_and_breaks_at_unknown_or_long_blank() {
        let p = clean(
            vec![
                (NOW + 1, 80., 2),
                (NOW, 70., 2),
                (NOW - 4000, 50., 2),
                (NOW - 4090, 60., 1),
                (NOW - 4000, 0., 0),
                (12, 100., 2),
                (NOW - 3980, 49., 2),
            ],
            NOW,
        );
        assert_eq!(
            p.iter()
                .map(|p| (p.mode, p.break_before))
                .collect::<Vec<_>>(),
            vec![
                (Mode::Charge, true),
                (Mode::Discharge, true),
                (Mode::Discharge, false),
                (Mode::Discharge, true),
            ]
        );
    }

    #[test]
    fn one_battery_does_not_need_energy_full() {
        let h = combine(
            NOW,
            vec![Battery {
                wh: None,
                points: clean(vec![(NOW, 69., 1)], NOW),
            }],
        )
        .unwrap();
        assert_eq!(h.now, NOW);
        assert_eq!(h.batteries, 1);
        assert_eq!(h.points[0].pct, 69.);
    }

    #[test]
    fn two_batteries_weight_and_mark_mixed_only_in_the_overlap() {
        let h = combine(
            NOW,
            vec![
                Battery {
                    wh: Some(20.),
                    points: clean(
                        vec![(NOW - 50, 20., 1), (NOW - 30, 40., 1), (NOW, 70., 1)],
                        NOW,
                    ),
                },
                Battery {
                    wh: Some(60.),
                    points: clean(vec![(NOW - 40, 80., 2), (NOW - 20, 60., 2)], NOW),
                },
            ],
        )
        .unwrap();
        assert_eq!(h.batteries, 2);
        assert_eq!(
            h.points
                .iter()
                .map(|p| (NOW - p.at, p.pct, p.mode, p.break_before))
                .collect::<Vec<_>>(),
            vec![
                (40, 67.5, Mode::Mixed, true),
                (30, 62.5, Mode::Mixed, false),
                (20, 57.5, Mode::Mixed, false),
            ]
        );
    }

    #[test]
    fn a_gap_in_either_battery_splits_the_combined_graph() {
        let h = combine(
            NOW,
            vec![
                Battery {
                    wh: Some(10.),
                    points: clean(
                        vec![(NOW - 60, 70., 2), (NOW - 30, 68., 2), (NOW, 67., 2)],
                        NOW,
                    ),
                },
                Battery {
                    wh: Some(20.),
                    points: clean(
                        vec![(NOW - 60, 90., 2), (NOW - 10, 0., 0), (NOW, 80., 2)],
                        NOW,
                    ),
                },
            ],
        )
        .unwrap();
        assert_eq!(
            h.points
                .iter()
                .map(|p| (NOW - p.at, p.break_before))
                .collect::<Vec<_>>(),
            vec![(60, true), (0, true)]
        );
    }

    #[test]
    fn no_partial_graph_for_multiple_batteries() {
        for (wh, rows) in [
            (None, vec![(NOW, 5., 2)]),
            (Some(20.), vec![]),
            (Some(20.), vec![(NOW, f64::NAN, 2)]),
            (Some(20.), vec![(NOW - 4000, 5., 2)]),
        ] {
            assert!(combine(
                NOW,
                vec![
                    Battery {
                        wh: Some(10.),
                        points: clean(vec![(NOW, 5., 2)], NOW)
                    },
                    Battery {
                        wh,
                        points: clean(rows, NOW)
                    },
                ]
            )
            .is_none());
        }
    }
}
