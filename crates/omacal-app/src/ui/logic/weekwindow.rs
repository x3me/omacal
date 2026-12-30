use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};

use crate::backend::commands::{DayColumn, WeekPayload};
use crate::backend::settings::WeekStart;
use omacal_core::Lane;

// ---------------------------------------------------------------------------
// weekstart.rs & weeknumbers.rs
// ---------------------------------------------------------------------------

const fn weekday_sun0(w: jiff::civil::Weekday) -> u8 {
    match w {
        jiff::civil::Weekday::Sunday => 0,
        jiff::civil::Weekday::Monday => 1,
        jiff::civil::Weekday::Tuesday => 2,
        jiff::civil::Weekday::Wednesday => 3,
        jiff::civil::Weekday::Thursday => 4,
        jiff::civil::Weekday::Friday => 5,
        jiff::civil::Weekday::Saturday => 6,
    }
}

const fn start_sun0(start: WeekStart) -> u8 {
    match start {
        WeekStart::Sunday => 0,
        WeekStart::Monday => 1,
        WeekStart::Saturday => 6,
    }
}

pub fn start_of_week_in(ms: i64, start: WeekStart, tz: &TimeZone) -> i64 {
    let z = Timestamp::from_millisecond(ms)
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_zoned(tz.clone());
    let dow = weekday_sun0(z.weekday()) as i64;
    let target = start_sun0(start) as i64;
    let diff = (dow - target + 7) % 7;
    let date = z.date().checked_sub(diff.days()).unwrap_or(z.date());
    date.at(0, 0, 0, 0)
        .to_zoned(tz.clone())
        .map_or(ms, |mid| mid.timestamp().as_millisecond())
}

pub fn rotate_weekdays<T: Clone>(monday_first: &[T], start: WeekStart) -> Vec<T> {
    if monday_first.is_empty() {
        return Vec::new();
    }
    let offset = ((start_sun0(start) + 6) % 7) as usize % monday_first.len();
    let mut out = monday_first[offset..].to_vec();
    out.extend_from_slice(&monday_first[..offset]);
    out
}

pub fn is_weekend_column(index: usize, start: WeekStart) -> bool {
    let weekday = (start_sun0(start) as usize + index) % 7;
    weekday == 0 || weekday == 6
}

pub fn iso_week_in(ms: i64, tz: &TimeZone) -> (i16, i8) {
    let z = Timestamp::from_millisecond(ms)
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_zoned(tz.clone());
    let iw = z.date().iso_week_date();
    (iw.year(), iw.week())
}

pub fn row_week_in(start_ms: i64, tz: &TimeZone) -> i8 {
    let z = Timestamp::from_millisecond(start_ms)
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_zoned(tz.clone());
    let dow = weekday_sun0(z.weekday()) as i64;
    let offset = (4 - dow + 7) % 7;
    let thursday = z.date().checked_add(offset.days()).unwrap_or(z.date());
    thursday.iso_week_date().week()
}

pub fn range_weeks_in(start_ms: i64, days: usize, tz: &TimeZone) -> String {
    let z_first = Timestamp::from_millisecond(start_ms)
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_zoned(tz.clone());
    let last_date = z_first
        .date()
        .checked_add((days.saturating_sub(1) as i64).days())
        .unwrap_or(z_first.date());
    let a = z_first.date().iso_week_date();
    let b = last_date.iso_week_date();
    if a.year() == b.year() && a.week() == b.week() {
        format!("Week {}", a.week())
    } else {
        format!("Weeks {}–{}", a.week(), b.week())
    }
}

// ---------------------------------------------------------------------------
// weekwindow.rs
// ---------------------------------------------------------------------------

pub const fn pad_for(visible: usize) -> usize {
    if visible + 2 > 3 { visible + 2 } else { 3 }
}

pub fn visible_index(days: &[DayColumn], visible_start_ms: i64) -> Option<usize> {
    days.iter().position(|d| d.start_ms == visible_start_ms)
}

pub fn slice_week(
    week: &WeekPayload,
    from: usize,
    count: usize,
    max_rows: usize,
) -> WeekPayload {
    if from == 0 && count >= week.days.len() && max_rows == usize::MAX {
        return week.clone();
    }
    let (lanes, mut hidden) = pack_band_lanes(&week.all_day, from, count, false, max_rows);
    hidden.extend_from_slice(&week.overflow);
    let end = (from + count).min(week.days.len());
    WeekPayload {
        days: week.days[from..end].to_vec(),
        all_day: lanes,
        all_day_events: week.all_day_events.clone(),
        overflow: hidden,
    }
}

pub fn filter_weekends_in(week: &WeekPayload, tz: &TimeZone) -> WeekPayload {
    let keep: Vec<bool> = week
        .days
        .iter()
        .map(|d| {
            let z = Timestamp::from_millisecond(d.start_ms)
                .unwrap_or(Timestamp::UNIX_EPOCH)
                .to_zoned(tz.clone());
            !matches!(
                z.weekday(),
                jiff::civil::Weekday::Saturday | jiff::civil::Weekday::Sunday
            )
        })
        .collect();
    if keep.iter().all(|&k| k) {
        return week.clone();
    }
    let mut new_index = std::collections::HashMap::new();
    let mut days = Vec::new();
    for (i, d) in week.days.iter().enumerate() {
        if keep[i] {
            new_index.insert(i, days.len());
            days.push(d.clone());
        }
    }
    let mut all_day = Vec::new();
    for l in &week.all_day {
        let mut start_col: Option<usize> = None;
        let mut end_col: usize = 0;
        for i in usize::from(l.start_col)..=usize::from(l.end_col) {
            if let Some(&mapped) = new_index.get(&i) {
                if start_col.is_none() {
                    start_col = Some(mapped);
                }
                end_col = mapped;
            }
        }
        if let Some(sc) = start_col {
            all_day.push(Lane {
                idx: l.idx,
                lane: l.lane,
                start_col: sc as u16,
                end_col: end_col as u16,
                cont_left: l.cont_left,
                cont_right: l.cont_right,
            });
        }
    }
    WeekPayload {
        days,
        all_day,
        all_day_events: week.all_day_events.clone(),
        overflow: week.overflow.clone(),
    }
}

pub fn skip_weekend_start_in(days: &[DayColumn], ms: i64, tz: &TimeZone) -> i64 {
    let Some(idx) = visible_index(days, ms) else {
        return ms;
    };
    for d in &days[idx..] {
        let z = Timestamp::from_millisecond(d.start_ms)
            .unwrap_or(Timestamp::UNIX_EPOCH)
            .to_zoned(tz.clone());
        if !matches!(
            z.weekday(),
            jiff::civil::Weekday::Saturday | jiff::civil::Weekday::Sunday
        ) {
            return d.start_ms;
        }
    }
    ms
}

pub fn step_day_in(ms: i64, dir: i8, skip_weekends: bool, tz: &TimeZone) -> i64 {
    let step = if dir < 0 { -1i64 } else { 1i64 };
    let z = Timestamp::from_millisecond(ms)
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_zoned(tz.clone());
    let mut date = z.date().checked_add(step.days()).unwrap_or(z.date());
    while skip_weekends
        && matches!(
            date.weekday(),
            jiff::civil::Weekday::Saturday | jiff::civil::Weekday::Sunday
        )
    {
        date = date.checked_add(step.days()).unwrap_or(date);
    }
    date.at(z.hour(), z.minute(), z.second(), z.subsec_nanosecond())
        .to_zoned(tz.clone())
        .map_or(ms, |next| next.timestamp().as_millisecond())
}

pub fn step_days_in(ms: i64, days: i64, skip_weekends: bool, tz: &TimeZone) -> i64 {
    let dir = if days < 0 { -1 } else { 1 };
    let mut out = ms;
    for _ in 0..days.abs() {
        out = step_day_in(out, dir, skip_weekends, tz);
    }
    out
}

pub const BAND_ROWS: usize = 4;

pub fn pack_band_lanes(
    lanes: &[Lane],
    from: usize,
    count: usize,
    extend: bool,
    max_rows: usize,
) -> (Vec<Lane>, Vec<usize>) {
    if count == 0 {
        return (Vec::new(), Vec::new());
    }
    let last = from + count - 1;
    let in_window = |l: &Lane| usize::from(l.end_col) >= from && usize::from(l.start_col) <= last;
    let by_start = |a: &&Lane, b: &&Lane| {
        a.start_col
            .cmp(&b.start_col)
            .then_with(|| a.end_col.cmp(&b.end_col))
            .then_with(|| a.idx.cmp(&b.idx))
    };

    let mut rows: Vec<Vec<(usize, usize)>> = Vec::new();
    let free = |row: &[(usize, usize)], s: usize, e: usize| {
        row.iter().all(|&(os, oe)| e < os || s > oe)
    };
    let mut place = |s: usize, e: usize, grow: bool| -> Option<usize> {
        for (r, row) in rows.iter_mut().enumerate() {
            if free(row, s, e) {
                row.push((s, e));
                return Some(r);
            }
        }
        if !grow || rows.len() >= max_rows {
            return None;
        }
        rows.push(vec![(s, e)]);
        Some(rows.len() - 1)
    };

    let mut window_lanes: Vec<&Lane> = lanes.iter().filter(|l| in_window(l)).collect();
    window_lanes.sort_by(by_start);

    let mut out = Vec::new();
    let mut hidden = Vec::new();
    for lane in window_lanes {
        let l_start = usize::from(lane.start_col);
        let l_end = usize::from(lane.end_col);
        let start_col = if extend {
            l_start
        } else {
            l_start.max(from) - from
        };
        let end_col = if extend {
            l_end
        } else {
            l_end.min(last) - from
        };
        let Some(row) = place(start_col, end_col, true) else {
            hidden.push(lane.idx);
            continue;
        };
        out.push(Lane {
            idx: lane.idx,
            lane: row as u8,
            start_col: start_col as u16,
            end_col: end_col as u16,
            cont_left: lane.cont_left || (!extend && l_start < from),
            cont_right: lane.cont_right || (!extend && l_end > last),
        });
    }

    if extend {
        let mut outside: Vec<&Lane> = lanes.iter().filter(|l| !in_window(l)).collect();
        outside.sort_by(by_start);
        for lane in outside {
            let l_start = usize::from(lane.start_col);
            let l_end = usize::from(lane.end_col);
            if let Some(row) = place(l_start, l_end, false) {
                out.push(Lane {
                    idx: lane.idx,
                    lane: row as u8,
                    start_col: lane.start_col,
                    end_col: lane.end_col,
                    cont_left: lane.cont_left,
                    cont_right: lane.cont_right,
                });
            }
        }
    }

    (out, hidden)
}

pub fn pan_commit(pan_days: f64) -> (i64, f64) {
    let whole = pan_days.trunc() as i64;
    let shift = if whole == 0 { 0 } else { -whole };
    (shift, pan_days - whole as f64)
}

pub fn window_held(
    days: &[DayColumn],
    visible_start_ms: i64,
    visible: usize,
    margin: usize,
) -> bool {
    let Some(i) = visible_index(days, visible_start_ms) else {
        return false;
    };
    i >= margin && i + visible + margin <= days.len()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanSample {
    pub t: f64,
    pub days: f64,
}

pub fn velocity_of(samples: &[PanSample], window_ms: f64) -> f64 {
    if samples.len() < 2 {
        return 0.0;
    }
    let last = samples[samples.len() - 1].t;
    let recent: Vec<&PanSample> = samples.iter().filter(|s| last - s.t <= window_ms).collect();
    if recent.len() < 2 {
        return 0.0;
    }
    let span = recent[recent.len() - 1].t - recent[0].t;
    if span <= 0.0 {
        return 0.0;
    }
    let days: f64 = recent[1..].iter().map(|s| s.days).sum();
    days / span
}

pub fn velocity_of_at(samples: &[PanSample], now_ms: f64, window_ms: f64) -> f64 {
    let Some(last) = samples.last() else {
        return 0.0;
    };
    if now_ms - last.t > VELOCITY_STALE_MS {
        return 0.0;
    }
    velocity_of(samples, window_ms)
}

pub const VELOCITY_STALE_MS: f64 = 60.0;
pub const FLING_TAU_MS: f64 = 160.0;
pub const FLING_MIN_V: f64 = 0.004;
pub const FLICK_MIN_PX_PER_MS: f64 = 0.65;
pub const PAGE_FLICK_PX_PER_MS: f64 = 0.25;
pub const STRONG_SWIPE_PX_PER_MS: f64 = 2.0;
pub const STRONG_SWIPE_MIN_PX: f64 = 40.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DecayRun {
    pub n: u32,
    pub from: f64,
    pub prev: f64,
    pub sign: f64,
}

pub const NO_DECAY: DecayRun = DecayRun {
    n: 0,
    from: 0.0,
    prev: 0.0,
    sign: 0.0,
};
pub const MOMENTUM_RUN: u32 = 5;
pub const MOMENTUM_DECAY: f64 = 0.9;
pub const MOMENTUM_GAP_MS: f64 = 50.0;

pub fn decay_step(run: DecayRun, dx: f64) -> DecayRun {
    let abs = dx.abs();
    let sign = if dx == 0.0 { 0.0 } else { dx.signum() };
    let decaying = sign != 0.0
        && sign == run.sign
        && run.prev > 0.0
        && abs <= run.prev + 1.0
        && abs >= run.prev * 0.8;
    if !decaying {
        DecayRun {
            n: 0,
            from: abs,
            prev: abs,
            sign,
        }
    } else {
        DecayRun {
            n: run.n + 1,
            from: run.from,
            prev: abs,
            sign,
        }
    }
}

pub fn momentum_begun(run: DecayRun) -> bool {
    run.n >= MOMENTUM_RUN && run.prev <= run.from * MOMENTUM_DECAY
}

pub fn momentum_tail(tail_sign: f64, tail_abs: f64, tail_at: f64, dx: f64, at: f64) -> bool {
    let abs = dx.abs();
    at - tail_at <= MOMENTUM_GAP_MS
        && (dx == 0.0 || dx.signum() == tail_sign)
        && abs <= tail_abs * 1.5 + 3.0
}

pub const RESIST_PX_PER_MS: f64 = 3.0;
pub const RESIST_GIVE: f64 = 0.25;
pub const RESIST_CAP: f64 = 0.3;

pub fn resist(x: f64, d: f64, limit: f64) -> f64 {
    let s = if limit == 0.0 { 0.0 } else { limit.signum() };
    if d == 0.0 || s == 0.0 || d.signum() != s {
        return d;
    }
    let line = limit.abs();
    let a = s * x;
    let b = s * (x + d);
    if b <= line || a > line + RESIST_CAP + 1e-6 {
        return d;
    }
    let from = a.max(line);
    let to = (line + RESIST_CAP).min(from + RESIST_GIVE * (b - from));
    s * a.max(to) - x
}

pub fn page_target(x: f64, dir: f64, page: f64, align: Option<f64>) -> f64 {
    if let Some(a) = align {
        let shown = (a / page).round();
        let lands = (if dir < 0.0 { shown + 1.0 } else { shown - 1.0 }) * page;
        return a - lands + 0.0;
    }
    let u = x / page;
    let mut next = if dir > 0.0 {
        (u + 1e-9).floor() + 1.0
    } else {
        (u - 1e-9).ceil() - 1.0
    };
    let passed = (next - dir) * page;
    if passed != 0.0
        && passed.signum() == dir
        && (x - passed).abs() <= RESIST_CAP + 1e-9
    {
        next -= dir;
    }
    next * page + 0.0
}

pub fn weekday_on_or_after_in(ms: i64, tz: &TimeZone) -> i64 {
    let z = Timestamp::from_millisecond(ms)
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_zoned(tz.clone());
    let mut date = z.date();
    while matches!(
        date.weekday(),
        jiff::civil::Weekday::Saturday | jiff::civil::Weekday::Sunday
    ) {
        date = date.checked_add(1.day()).unwrap_or(date);
    }
    date.at(z.hour(), z.minute(), z.second(), z.subsec_nanosecond())
        .to_zoned(tz.clone())
        .map_or(ms, |mid| mid.timestamp().as_millisecond())
}

pub fn weekdays_between_in(a: i64, b: i64, tz: &TimeZone) -> i64 {
    let dir: i64 = if b < a { -1 } else { 1 };
    let (start_ms, end_ms) = if dir > 0 { (a, b) } else { (b, a) };
    let mut d = Timestamp::from_millisecond(start_ms)
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_zoned(tz.clone())
        .date();
    let end = Timestamp::from_millisecond(end_ms)
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_zoned(tz.clone())
        .date();
    let mut n = 0i64;
    while d < end {
        if !matches!(
            d.weekday(),
            jiff::civil::Weekday::Saturday | jiff::civil::Weekday::Sunday
        ) {
            n += 1;
        }
        let next = d.checked_add(1.day()).unwrap_or(d);
        if next == d {
            break;
        }
        d = next;
    }
    dir * n
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SettleOpts {
    pub page: f64,
    pub pager: bool,
    pub min_v: f64,
    pub strong_v: Option<f64>,
    pub strong_x: Option<f64>,
    pub tau: Option<f64>,
    pub align: Option<f64>,
}

pub fn settle_target(x: f64, v: f64, o: SettleOpts) -> f64 {
    let page = o.page.max(1.0);
    let moving = v.abs() >= o.min_v;
    let strong = if o.pager {
        moving
    } else {
        o.strong_v.is_some_and(|sv| v.abs() >= sv) && x.abs() >= o.strong_x.unwrap_or(0.0)
    };
    if strong && o.align.is_some() && !o.pager {
        return page_target(x, v.signum(), page, o.align);
    }
    if strong {
        if o.pager {
            let u = x / page;
            let next = if v > 0.0 {
                (u + 1e-9).floor() + 1.0
            } else {
                (u - 1e-9).ceil() - 1.0
            };
            return next.clamp(-1.0, 1.0) * page + 0.0;
        }
        return page_target(x, v.signum(), page, None);
    }
    let near = x.round();
    if o.pager {
        return near.clamp(-1.0, 1.0) + 0.0;
    }
    let reach = if moving {
        v * o.tau.unwrap_or(FLING_TAU_MS)
    } else {
        0.0
    };
    let lim = (page - 1.0).max(1.0);
    (x + reach).round().clamp(near - lim, near + lim) + 0.0
}

pub const SPRING_OMEGA: f64 = 0.024;
pub const TOUCH_LIFT_WHEEL_MS: f64 = 60.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringPlan {
    pub a: f64,
    pub v0: f64,
    pub omega: f64,
    pub target: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringState {
    pub x: f64,
    pub v: f64,
    pub done: bool,
}

pub fn spring_plan(from: f64, target: f64, v: f64) -> SpringPlan {
    let a = from - target;
    let v0 = if v * (target - from) > 0.0 { v } else { 0.0 };
    let omega = if a == 0.0 {
        SPRING_OMEGA
    } else {
        SPRING_OMEGA.max((v0 / a).abs())
    };
    SpringPlan {
        a,
        v0,
        omega,
        target,
    }
}

pub fn spring_at(p: SpringPlan, t: f64) -> SpringState {
    let b = p.v0 + p.omega * p.a;
    let e = (-p.omega * t).exp();
    let off = (p.a + b * t) * e;
    let speed = (b - p.omega * (p.a + b * t)) * e;
    let done = (off.abs() < 1e-3 && speed.abs() < 1e-4) || t > 2000.0;
    SpringState {
        x: if done { p.target } else { p.target + off },
        v: if done { 0.0 } else { speed },
        done,
    }
}

// ---------------------------------------------------------------------------
// periodscroll.rs & periodpaging.rs
// ---------------------------------------------------------------------------

pub const PAGE_THRESHOLD_PX: f64 = 50.0;
pub const PAGE_LOCK_MS: f64 = 350.0;
pub const PAGE_IDLE_MS: f64 = 180.0;
pub const PAGE_SLIDE_MS: f64 = 260.0;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PageAccumulator {
    pub acc: f64,
    pub locked_until: f64,
}

pub fn wheel_page(a: PageAccumulator, dy: f64, now: f64) -> (PageAccumulator, i8) {
    if now < a.locked_until {
        return (
            PageAccumulator {
                acc: a.acc,
                locked_until: now + PAGE_IDLE_MS,
            },
            0,
        );
    }
    let acc = a.acc + dy;
    if acc.abs() < PAGE_THRESHOLD_PX {
        return (
            PageAccumulator {
                acc,
                locked_until: a.locked_until,
            },
            0,
        );
    }
    (
        PageAccumulator {
            acc: 0.0,
            locked_until: now + PAGE_LOCK_MS,
        },
        if acc > 0.0 { 1 } else { -1 },
    )
}

pub fn reset_accumulator(a: PageAccumulator) -> PageAccumulator {
    if a.acc == 0.0 {
        a
    } else {
        PageAccumulator {
            acc: 0.0,
            locked_until: a.locked_until,
        }
    }
}

pub fn swipe_page(travel_px: f64, samples: &[PanSample]) -> i8 {
    if travel_px.abs() < STRONG_SWIPE_MIN_PX {
        return 0;
    }
    if velocity_of(samples, 100.0).abs() < STRONG_SWIPE_PX_PER_MS {
        return 0;
    }
    if travel_px < 0.0 { 1 } else { -1 }
}

pub fn can_scroll_edge(scroll_top: f64, scroll_height: f64, client_height: f64, down: bool) -> bool {
    let max = scroll_height - client_height;
    if max <= 1.0 {
        return false;
    }
    if down {
        scroll_top < max - 1.0
    } else {
        scroll_top > 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::commands::UiEvent;

    fn day(start_ms: i64) -> DayColumn {
        DayColumn {
            start_ms,
            end_ms: start_ms + 86_400_000,
            events: vec![],
            placed: vec![],
        }
    }

    #[test]
    fn weekstart_and_weeknumbers() {
        let utc = TimeZone::UTC;
        // Wed 2026-09-09
        let wed = jiff::civil::date(2026, 9, 9)
            .at(12, 0, 0, 0)
            .to_zoned(utc.clone())
            .unwrap()
            .timestamp()
            .as_millisecond();
        let mon = start_of_week_in(wed, WeekStart::Monday, &utc);
        assert_eq!(
            Timestamp::from_millisecond(mon).unwrap().to_zoned(utc.clone()).date(),
            jiff::civil::date(2026, 9, 7)
        );
        let sat = start_of_week_in(wed, WeekStart::Saturday, &utc);
        assert_eq!(
            Timestamp::from_millisecond(sat).unwrap().to_zoned(utc.clone()).date(),
            jiff::civil::date(2026, 9, 5)
        );

        let labels = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
        assert_eq!(
            rotate_weekdays(&labels, WeekStart::Sunday),
            vec!["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
        );
        assert!(is_weekend_column(5, WeekStart::Monday));
        assert!(is_weekend_column(6, WeekStart::Monday));
        assert!(!is_weekend_column(4, WeekStart::Monday));
        assert!(is_weekend_column(0, WeekStart::Sunday));
        assert!(is_weekend_column(0, WeekStart::Saturday));

        assert_eq!(range_weeks_in(mon, 7, &utc), "Week 37");
        assert_eq!(range_weeks_in(mon, 10, &utc), "Weeks 37–38");
    }

    #[test]
    fn pack_band_lanes_and_slice_week_and_weekend_filter() {
        let ev = |id: i64| UiEvent {
            calendar_id: 1,
            all_day_dates: None,
            copies: vec![],
            id,
            title: format!("E{id}"),
            location: None,
            start_ms: 0,
            end_ms: 86_400_000,
            color: "#5b8def".into(),
            response: "accepted".into(),
            is_all_day: true,
            attendees: 0,
            recurring: false,
            conference: None,
            all_guests_declined: false,
            transparency: "opaque".into(),
            visibility: "default".into(),
        };
        let mut days = Vec::new();
        let base = jiff::civil::date(2026, 9, 7)
            .at(0, 0, 0, 0)
            .to_zoned(TimeZone::UTC)
            .unwrap()
            .timestamp()
            .as_millisecond();
        for i in 0..7 {
            days.push(day(base + i * 86_400_000));
        }
        let week = WeekPayload {
            days,
            all_day: vec![Lane {
                idx: 0,
                lane: 0,
                start_col: 0,
                end_col: 6,
                cont_left: false,
                cont_right: false,
            }],
            all_day_events: vec![ev(1)],
            overflow: vec![],
        };
        let sliced = slice_week(&week, 1, 3, BAND_ROWS);
        assert_eq!(sliced.days.len(), 3);
        assert!(sliced.all_day[0].cont_left);
        assert!(sliced.all_day[0].cont_right);
        assert_eq!((sliced.all_day[0].start_col, sliced.all_day[0].end_col), (0, 2));

        let no_wknd = filter_weekends_in(&week, &TimeZone::UTC);
        assert_eq!(no_wknd.days.len(), 5);
        assert_eq!((no_wknd.all_day[0].start_col, no_wknd.all_day[0].end_col), (0, 4));
    }

    #[test]
    fn wheel_pan_physics_and_period_scroll() {
        assert_eq!(pad_for(1), 3);
        assert_eq!(pad_for(7), 9);
        let (shift1, rem1) = pan_commit(2.4);
        assert_eq!(shift1, -2);
        assert!((rem1 - 0.4).abs() < 1e-12);
        let (shift2, rem2) = pan_commit(-1.6);
        assert_eq!(shift2, 1);
        assert!((rem2 + 0.6).abs() < 1e-12);

        let mut run = NO_DECAY;
        for dx in [100.0, 95.0, 90.0, 86.0, 82.0, 78.0] {
            run = decay_step(run, dx);
        }
        assert!(momentum_begun(run));
        assert!(!momentum_begun(NO_DECAY));

        let p = spring_plan(2.0, 0.0, -0.02);
        let mid = spring_at(p, 50.0);
        assert!(!mid.done);
        let end = spring_at(p, 2100.0);
        assert!(end.done);
        assert_eq!(end.x, 0.0);

        let mut acc = PageAccumulator::default();
        let (acc2, p1) = wheel_page(acc, 30.0, 100.0);
        assert_eq!(p1, 0);
        let (acc3, p2) = wheel_page(acc2, 30.0, 120.0);
        assert_eq!(p2, 1);
        // Tail inside lock is ignored and extends lock
        let (acc4, p3) = wheel_page(acc3, 100.0, 200.0);
        assert_eq!(p3, 0);
        assert_eq!(acc4.locked_until, 200.0 + PAGE_IDLE_MS);
        acc = reset_accumulator(acc2);
        assert_eq!(acc.acc, 0.0);

        // Stale velocity (after lull) returns 0 and snaps back under 0.5
        let samples = [
            PanSample { t: 0.0, days: 0.0 },
            PanSample { t: 50.0, days: 0.2 },
        ];
        assert!(velocity_of_at(&samples, 60.0, 100.0) > 0.0);
        assert_eq!(velocity_of_at(&samples, 170.0, 100.0), 0.0);
        let opts = SettleOpts {
            page: 7.0,
            pager: false,
            min_v: FLING_MIN_V,
            strong_v: None,
            strong_x: None,
            tau: None,
            align: None,
        };
        assert_eq!(settle_target(0.25, 0.0, opts), 0.0);
        assert_eq!(settle_target(0.25, 0.002, opts), 0.0);
        assert_eq!(settle_target(0.55, 0.0, opts), 1.0);
        assert_eq!(settle_target(-0.4, 0.0, opts), 0.0);
        assert_eq!(settle_target(-0.6, 0.0, opts), -1.0);
        // Year pager snaps back under 0.5 year and advances at >= 0.5 year
        let year_opts = SettleOpts {
            page: 1.0,
            pager: true,
            min_v: FLING_MIN_V,
            strong_v: None,
            strong_x: None,
            tau: None,
            align: None,
        };
        assert_eq!(settle_target(-0.3, 0.0, year_opts), 0.0);
        assert_eq!(settle_target(-0.6, 0.0, year_opts), -1.0);
        assert_eq!(settle_target(-0.1, -0.01, year_opts), -1.0);
    }
}
