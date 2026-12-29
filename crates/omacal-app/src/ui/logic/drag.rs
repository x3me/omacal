use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};

pub const DRAG_THRESHOLD_PX: f64 = 4.0;
pub const SNAP_MS: i64 = 15 * 60_000;
pub const RESIZE_EDGE_PX: f64 = 6.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeEdge {
    Start,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start_ms: i64,
    pub end_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SweepAsk {
    Timed { start_ms: i64, end_ms: i64 },
    AllDay { first_day_ms: i64, last_day_ms: i64 },
}

pub fn began_drag(dx: f64, dy: f64, threshold: f64) -> bool {
    dx.hypot(dy) >= threshold
}

pub fn has_resize_edges(height: f64, band: f64) -> bool {
    height >= band * 3.0
}

pub fn edge_at(offset_y: f64, height: f64, band: f64) -> Option<ResizeEdge> {
    if !has_resize_edges(height, band) {
        return None;
    }
    if offset_y <= band {
        Some(ResizeEdge::Start)
    } else if offset_y >= height - band {
        Some(ResizeEdge::End)
    } else {
        None
    }
}

pub fn cols_moved(dx: f64, col_width: f64) -> i64 {
    if col_width <= 0.0 {
        return 0;
    }
    let cols = dx / col_width;
    let n = if cols < 0.0 {
        -((-cols).round() as i64)
    } else {
        cols.round() as i64
    };
    if n == 0 { 0 } else { n }
}

/// Snaps `ms` to the nearest `interval_ms` boundary in local wall-clock minutes
/// past the hour (ties round up), matching `drag.ts::snapMs`.
pub fn snap_ms_in(ms: i64, interval_ms: i64, tz: &TimeZone) -> i64 {
    let interval_min = (interval_ms / 60_000).max(1) as f64;
    let Ok(ts) = Timestamp::from_millisecond(ms) else {
        return ms;
    };
    let z = ts.to_zoned(tz.clone());
    let within = f64::from(z.minute())
        + f64::from(z.second()) / 60.0
        + f64::from(z.subsec_nanosecond()) / 60_000_000_000.0;
    let rounded_min = (within / interval_min).round() * interval_min;
    let delta_ms = ((rounded_min - within) * 60_000.0).round() as i64;
    ms + delta_ms
}

fn add_civil_days_in(ms: i64, days: i64, tz: &TimeZone) -> i64 {
    if days == 0 {
        return ms;
    }
    Timestamp::from_millisecond(ms)
        .ok()
        .map(|ts| ts.to_zoned(tz.clone()))
        .and_then(|z| z.checked_add(days.days()).ok())
        .map_or(ms + days * 86_400_000, |z| z.timestamp().as_millisecond())
}

pub fn span_for_move_in(
    origin: Span,
    dy_frac: f64,
    day_ms: i64,
    day_cols: usize,
    dx_cols: i64,
    snap_interval: i64,
    tz: &TimeZone,
) -> Span {
    let duration = origin.end_ms - origin.start_ms;
    let max_cols = (day_cols as i64).saturating_sub(1);
    let cols = dx_cols.clamp(-max_cols, max_cols);
    let moved = if dy_frac == 0.0 && cols == 0 {
        origin.start_ms
    } else {
        let shifted = origin.start_ms + (dy_frac * day_ms as f64).round() as i64;
        add_civil_days_in(snap_ms_in(shifted, snap_interval, tz), cols, tz)
    };
    Span {
        start_ms: moved,
        end_ms: moved + duration,
    }
}

pub fn span_for_resize_in(
    origin: Span,
    edge: ResizeEdge,
    dy_frac: f64,
    day_ms: i64,
    snap_interval: i64,
    tz: &TimeZone,
) -> Span {
    let minimum = snap_interval;
    match edge {
        ResizeEdge::Start => {
            let wanted = snap_ms_in(
                origin.start_ms + (dy_frac * day_ms as f64).round() as i64,
                snap_interval,
                tz,
            );
            Span {
                start_ms: wanted.min(origin.end_ms - minimum),
                end_ms: origin.end_ms,
            }
        }
        ResizeEdge::End => {
            let wanted = snap_ms_in(
                origin.end_ms + (dy_frac * day_ms as f64).round() as i64,
                snap_interval,
                tz,
            );
            Span {
                start_ms: origin.start_ms,
                end_ms: wanted.max(origin.start_ms + minimum),
            }
        }
    }
}

pub fn span_for_sweep_in(
    day_start_ms: i64,
    day_ms: i64,
    from_frac: f64,
    to_frac: f64,
    snap_interval: i64,
    tz: &TimeZone,
) -> Span {
    let instant_at = |frac: f64| {
        let offset = (frac.clamp(0.0, 1.0) * day_ms as f64).round() as i64;
        snap_ms_in(day_start_ms + offset, snap_interval, tz)
    };
    let a = instant_at(from_frac);
    let b = instant_at(to_frac);
    let start_ms = a.min(b);
    let end_ms = a.max(b).max(start_ms + snap_interval);
    Span { start_ms, end_ms }
}

pub fn sweep_ask_in(
    days: &[(i64, i64)],
    from: usize,
    cols: i64,
    from_frac: f64,
    to_frac: f64,
    snap_interval: i64,
    tz: &TimeZone,
) -> Option<SweepAsk> {
    let &(day_start_ms, day_end_ms) = days.get(from)?;
    if cols == 0 {
        let span = span_for_sweep_in(
            day_start_ms,
            day_end_ms - day_start_ms,
            from_frac,
            to_frac,
            snap_interval,
            tz,
        );
        return Some(SweepAsk::Timed {
            start_ms: span.start_ms,
            end_ms: span.end_ms,
        });
    }
    let to = (from as i64 + cols).clamp(0, (days.len() as i64) - 1) as usize;
    let (a, b) = if from <= to { (from, to) } else { (to, from) };
    Some(SweepAsk::AllDay {
        first_day_ms: days[a].0,
        last_day_ms: days[b].0,
    })
}

// ---------------------------------------------------------------------------
// position.ts — Popover and dropdown placement
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub top: f64,
    pub left: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub top: f64,
    pub left: f64,
}

pub fn place_popover(anchor: Rect, popover: Size, viewport: Size, gap: f64) -> Point {
    let right = anchor.left + anchor.width + gap;
    let mut left = if right + popover.width + gap > viewport.width {
        anchor.left - popover.width - gap
    } else {
        right
    };
    left = left.min(viewport.width - popover.width - gap).max(gap);
    let top = anchor
        .top
        .min(viewport.height - popover.height - gap)
        .max(gap);
    Point { top, left }
}

pub fn place_dropdown(
    field: Rect,
    popup: Size,
    viewport: Size,
    gap: f64,
    margin: f64,
) -> Point {
    let below = field.top + field.height + gap;
    let above = field.top - gap - popup.height;
    let mut top = if below + popup.height + margin > viewport.height && above >= margin {
        above
    } else {
        below
    };
    top = top
        .min(viewport.height - popup.height - margin)
        .max(margin);
    let left = field
        .left
        .min(viewport.width - popup.width - margin)
        .max(margin);
    Point { top, left }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_threshold_edges_and_cols() {
        assert!(!began_drag(2.0, 2.0, DRAG_THRESHOLD_PX));
        assert!(began_drag(3.0, 3.0, DRAG_THRESHOLD_PX));

        assert!(!has_resize_edges(17.9, RESIZE_EDGE_PX));
        assert!(has_resize_edges(18.0, RESIZE_EDGE_PX));
        assert_eq!(edge_at(3.0, 12.0, RESIZE_EDGE_PX), None);
        assert_eq!(edge_at(3.0, 40.0, RESIZE_EDGE_PX), Some(ResizeEdge::Start));
        assert_eq!(edge_at(36.0, 40.0, RESIZE_EDGE_PX), Some(ResizeEdge::End));
        assert_eq!(edge_at(20.0, 40.0, RESIZE_EDGE_PX), None);

        assert_eq!(cols_moved(0.0, 100.0), 0);
        assert_eq!(cols_moved(-50.0, 100.0), -1);
        assert_eq!(cols_moved(50.0, 100.0), 1);
        assert_eq!(cols_moved(-10.0, 100.0), 0);
        assert_eq!(cols_moved(20.0, 0.0), 0);
    }

    #[test]
    fn snap_move_resize_sweep_across_dst_and_kathmandu() {
        let ktm = TimeZone::get("Asia/Kathmandu").unwrap(); // +05:45
        let base = jiff::civil::date(2026, 9, 7)
            .at(9, 29, 0, 0)
            .to_zoned(ktm.clone())
            .unwrap()
            .timestamp()
            .as_millisecond();
        let snapped = snap_ms_in(base, SNAP_MS, &ktm);
        let z = Timestamp::from_millisecond(snapped).unwrap().to_zoned(ktm.clone());
        assert_eq!((z.hour(), z.minute()), (9, 30));

        // 09:00 across Sofia spring-forward (2026-03-29, 23h day) keeps civil 09:00
        let sofia = TimeZone::get("Europe/Sofia").unwrap();
        let sat = jiff::civil::date(2026, 3, 28)
            .at(9, 0, 0, 0)
            .to_zoned(sofia.clone())
            .unwrap()
            .timestamp()
            .as_millisecond();
        let moved = span_for_move_in(
            Span { start_ms: sat, end_ms: sat + 3_600_000 },
            0.0,
            24 * 3_600_000,
            7,
            1,
            SNAP_MS,
            &sofia,
        );
        let sun_z = Timestamp::from_millisecond(moved.start_ms)
            .unwrap()
            .to_zoned(sofia.clone());
        assert_eq!((sun_z.day(), sun_z.hour(), sun_z.minute()), (29, 9, 0));

        // No-op move returns exact instants
        let noop = span_for_move_in(
            Span { start_ms: sat + 12_345, end_ms: sat + 3_612_345 },
            0.0,
            24 * 3_600_000,
            7,
            0,
            SNAP_MS,
            &sofia,
        );
        assert_eq!(noop.start_ms, sat + 12_345);

        // Resize clamp
        let res = span_for_resize_in(
            Span { start_ms: sat, end_ms: sat + 3_600_000 },
            ResizeEdge::Start,
            0.5,
            24 * 3_600_000,
            SNAP_MS,
            &sofia,
        );
        assert_eq!(res.end_ms - res.start_ms, SNAP_MS);

        // Sweep backwards & sideways
        let days = [(sat, sat + 24 * 3_600_000), (sat + 24 * 3_600_000, sat + 47 * 3_600_000)];
        let timed = sweep_ask_in(&days, 0, 0, 0.5, 0.25, SNAP_MS, &sofia).unwrap();
        assert!(matches!(timed, SweepAsk::Timed { start_ms, end_ms } if end_ms > start_ms));
        let all_day = sweep_ask_in(&days, 1, -1, 0.5, 0.5, SNAP_MS, &sofia).unwrap();
        assert_eq!(
            all_day,
            SweepAsk::AllDay {
                first_day_ms: days[0].0,
                last_day_ms: days[1].0,
            }
        );
    }

    #[test]
    fn popover_and_dropdown_placement() {
        let vp = Size { width: 800.0, height: 600.0 };
        let p = place_popover(
            Rect { top: 100.0, left: 700.0, width: 80.0, height: 40.0 },
            Size { width: 200.0, height: 150.0 },
            vp,
            8.0,
        );
        assert_eq!(p.left, 492.0);
        assert_eq!(p.top, 100.0);

        let d = place_dropdown(
            Rect { top: 520.0, left: 50.0, width: 120.0, height: 30.0 },
            Size { width: 150.0, height: 100.0 },
            vp,
            4.0,
            8.0,
        );
        assert_eq!(d.top, 416.0);
    }
}
