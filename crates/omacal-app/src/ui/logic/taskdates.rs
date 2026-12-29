use jiff::tz::TimeZone;
use jiff::ToSpan;
#[cfg(test)]
use jiff::Timestamp;

use crate::backend::settings::{DateFormat, TaskSort, TimeFormat, WeekStart};
use crate::backend::tasks::TaskVm;

use super::format::{format_clock_in, short_month, short_weekday, zoned_at};
use super::weekwindow::start_of_week_in;

// ---------------------------------------------------------------------------
// taskwidth.ts
// ---------------------------------------------------------------------------

pub const TASKS_WIDTH_DEFAULT: i64 = 288;
pub const TASKS_WIDTH_MIN: i64 = 220;
pub const TASKS_WIDTH_MAX: i64 = 560;

pub fn clamp_tasks_width(px: f64) -> i64 {
    if !px.is_finite() {
        TASKS_WIDTH_DEFAULT
    } else {
        (px.round() as i64).clamp(TASKS_WIDTH_MIN, TASKS_WIDTH_MAX)
    }
}

// ---------------------------------------------------------------------------
// tasks.ts (status, priority, sort)
// ---------------------------------------------------------------------------

pub const STATUS_CHOICES: &[(&str, &str)] = &[
    ("needs-action", "Open"),
    ("in-process", "In progress"),
    ("cancelled", "Cancelled"),
];

pub const PRIORITY_CHOICES: &[(i64, &str)] = &[
    (0, "None"),
    (1, "High"),
    (5, "Medium"),
    (9, "Low"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PriorityLevel {
    High,
    Medium,
    Low,
}

impl PriorityLevel {
    pub const fn label(self) -> &'static str {
        match self {
            Self::High => "High",
            Self::Medium => "Medium",
            Self::Low => "Low",
        }
    }

    pub const fn marks(self) -> &'static str {
        match self {
            Self::High => "!!!",
            Self::Medium => "!!",
            Self::Low => "!",
        }
    }
}

pub const fn priority_label(raw: i64) -> Option<PriorityLevel> {
    match raw {
        1..=4 => Some(PriorityLevel::High),
        5 => Some(PriorityLevel::Medium),
        6..=9 => Some(PriorityLevel::Low),
        _ => None,
    }
}

pub const fn priority_option(raw: i64) -> i64 {
    match raw {
        1..=4 => 1,
        5 => 5,
        6..=9 => 9,
        _ => 0,
    }
}

pub fn sort_tasks_in_place(rows: &mut [TaskVm], mode: TaskSort) {
    let rank = |p: i64| if p == 0 { 10 } else { p };
    let due_key = |t: &TaskVm| t.due_ms.unwrap_or(i64::MAX);
    rows.sort_by(|a, b| match mode {
        TaskSort::Priority => rank(a.priority)
            .cmp(&rank(b.priority))
            .then_with(|| due_key(a).cmp(&due_key(b)))
            .then_with(|| a.summary.cmp(&b.summary)),
        TaskSort::Date => due_key(a)
            .cmp(&due_key(b))
            .then_with(|| rank(a.priority).cmp(&rank(b.priority)))
            .then_with(|| a.summary.cmp(&b.summary)),
    });
}

pub fn sorted_task_refs<'a>(rows: &'a [TaskVm], mode: TaskSort) -> Vec<&'a TaskVm> {
    let mut out: Vec<&'a TaskVm> = rows.iter().collect();
    let rank = |p: i64| if p == 0 { 10 } else { p };
    let due_key = |t: &TaskVm| t.due_ms.unwrap_or(i64::MAX);
    out.sort_by(|a, b| match mode {
        TaskSort::Priority => rank(a.priority)
            .cmp(&rank(b.priority))
            .then_with(|| due_key(a).cmp(&due_key(b)))
            .then_with(|| a.summary.cmp(&b.summary)),
        TaskSort::Date => due_key(a)
            .cmp(&due_key(b))
            .then_with(|| rank(a.priority).cmp(&rank(b.priority)))
            .then_with(|| a.summary.cmp(&b.summary)),
    });
    out
}

// ---------------------------------------------------------------------------
// taskdates.ts
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum When {
    Overdue,
    Today,
    Tomorrow,
    Week,
    Later,
    None,
}

pub const WHEN_ORDER: [When; 6] = [
    When::Overdue,
    When::Today,
    When::Tomorrow,
    When::Week,
    When::Later,
    When::None,
];

impl When {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Overdue => "Overdue",
            Self::Today => "Today",
            Self::Tomorrow => "Tomorrow",
            Self::Week => "This week",
            Self::Later => "Later",
            Self::None => "No date",
        }
    }
}

fn day_start_in(ms: i64, tz: &TimeZone) -> i64 {
    zoned_at(ms, tz)
        .date()
        .at(0, 0, 0, 0)
        .to_zoned(tz.clone())
        .map_or(ms, |z| z.timestamp().as_millisecond())
}

pub fn days_away_in(due_ms: i64, now_ms: i64, tz: &TimeZone) -> i64 {
    let d_due = zoned_at(due_ms, tz).date();
    let d_now = zoned_at(now_ms, tz).date();
    d_due
        .since((jiff::Unit::Day, d_now))
        .map_or(0, |s| s.get_days() as i64)
}

pub fn when_of_in(task: &TaskVm, now_ms: i64, week_start: WeekStart, tz: &TimeZone) -> When {
    let Some(due_ms) = task.due_ms else {
        return When::None;
    };
    let away = days_away_in(due_ms, now_ms, tz);
    if away < 0 {
        return if task.completed {
            When::Today
        } else {
            When::Overdue
        };
    }
    if away == 0 {
        return When::Today;
    }
    if away == 1 {
        return When::Tomorrow;
    }
    let week_start_ms = start_of_week_in(now_ms, week_start, tz);
    let next_week_date = zoned_at(week_start_ms, tz)
        .date()
        .checked_add(7.days())
        .unwrap_or_else(|_| zoned_at(week_start_ms, tz).date());
    if zoned_at(due_ms, tz).date() < next_week_date {
        When::Week
    } else {
        When::Later
    }
}

pub fn due_label_in(
    task: &TaskVm,
    now_ms: i64,
    time_format: TimeFormat,
    date_format: DateFormat,
    tz: &TimeZone,
) -> String {
    let Some(due_ms) = task.due_ms else {
        return String::new();
    };
    let away = days_away_in(due_ms, now_ms, tz);
    let time = if task.due_all_day {
        String::new()
    } else {
        format_clock_in(due_ms, time_format, tz)
    };
    if away == 0 {
        return if time.is_empty() { "Today".into() } else { time };
    }
    if away == 1 {
        return if time.is_empty() {
            "Tomorrow".into()
        } else {
            format!("Tomorrow {time}")
        };
    }
    let d = zoned_at(due_ms, tz).date();
    let day = if date_format != DateFormat::Locale {
        date_format.display(d)
    } else {
        format!("{} {}", short_weekday(d.weekday()), d.day())
    };
    if time.is_empty() {
        day
    } else {
        format!("{day} {time}")
    }
}

pub fn today_start_ms_in(now_ms: i64, tz: &TimeZone) -> i64 {
    day_start_in(now_ms, tz)
}

pub fn done_today_in(task: &TaskVm, now_ms: i64, tz: &TimeZone) -> bool {
    task.completed
        && task
            .completed_ms
            .is_some_and(|c| c >= day_start_in(now_ms, tz))
}

pub fn done_label_in(
    task: &TaskVm,
    now_ms: i64,
    date_format: DateFormat,
    tz: &TimeZone,
) -> String {
    let Some(completed_ms) = task.completed_ms else {
        return String::new();
    };
    let away = days_away_in(completed_ms, now_ms, tz);
    if away == 0 {
        return "Today".into();
    }
    if away == -1 {
        return "Yesterday".into();
    }
    let at = zoned_at(completed_ms, tz).date();
    if date_format != DateFormat::Locale {
        return date_format.display(at);
    }
    let now_year = zoned_at(now_ms, tz).year();
    if at.year() == now_year {
        format!("{} {}", short_month(at.month()), at.day())
    } else {
        format!("{} {}, {}", short_month(at.month()), at.day(), at.year())
    }
}

pub fn is_overdue_in(task: &TaskVm, now_ms: i64, tz: &TimeZone) -> bool {
    task.due_ms.is_some_and(|due_ms| {
        !task.completed && task.status != "cancelled" && days_away_in(due_ms, now_ms, tz) < 0
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickDueKind {
    Today,
    Tomorrow,
    NextWeek,
}

pub fn quick_due_in(kind: QuickDueKind, now_ms: i64, tz: &TimeZone) -> i64 {
    let d = zoned_at(now_ms, tz).date();
    let days_offset: i64 = match kind {
        QuickDueKind::Today => 0,
        QuickDueKind::Tomorrow => 1,
        QuickDueKind::NextWeek => {
            let sun0 = match d.weekday() {
                jiff::civil::Weekday::Sunday => 0,
                jiff::civil::Weekday::Monday => 1,
                jiff::civil::Weekday::Tuesday => 2,
                jiff::civil::Weekday::Wednesday => 3,
                jiff::civil::Weekday::Thursday => 4,
                jiff::civil::Weekday::Friday => 5,
                jiff::civil::Weekday::Saturday => 6,
            };
            let rem = (8 - sun0) % 7;
            if rem == 0 { 7 } else { rem }
        }
    };
    let target = d.checked_add(days_offset.days()).unwrap_or(d);
    target
        .at(0, 0, 0, 0)
        .to_zoned(tz.clone())
        .map_or(now_ms, |z| z.timestamp().as_millisecond())
}

pub fn date_input_value_in(ms: i64, tz: &TimeZone) -> String {
    zoned_at(ms, tz).date().to_string()
}

pub fn time_input_value_in(task: &TaskVm, tz: &TimeZone) -> String {
    let Some(due_ms) = task.due_ms.filter(|_| !task.due_all_day) else {
        return String::new();
    };
    let z = zoned_at(due_ms, tz);
    format!("{:02}:{:02}", z.hour(), z.minute())
}

pub fn due_from_inputs_in(date_str: &str, time_str: &str, tz: &TimeZone) -> (Option<i64>, bool) {
    let trimmed_date = date_str.trim();
    if trimmed_date.is_empty() {
        return (None, true);
    }
    let Ok(date) = trimmed_date.parse::<jiff::civil::Date>() else {
        return (None, true);
    };
    let trimmed_time = time_str.trim();
    if trimmed_time.is_empty() {
        let ms = date
            .at(0, 0, 0, 0)
            .to_zoned(tz.clone())
            .ok()
            .map(|z| z.timestamp().as_millisecond());
        return (ms, true);
    }
    let (hh, mm) = trimmed_time
        .split_once(':')
        .map(|(h, m)| (h.parse::<i8>().unwrap_or(0), m.parse::<i8>().unwrap_or(0)))
        .unwrap_or((0, 0));
    let ms = date
        .at(hh.clamp(0, 23), mm.clamp(0, 59), 0, 0)
        .to_zoned(tz.clone())
        .ok()
        .map(|z| z.timestamp().as_millisecond());
    (ms, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_task(over_due: Option<i64>) -> TaskVm {
        TaskVm {
            id: 1,
            calendar_id: 1,
            summary: "Task".into(),
            notes: None,
            due_ms: over_due,
            due_all_day: true,
            completed: false,
            completed_ms: None,
            status: "needs-action".into(),
            calendar: "Work".into(),
            color: None,
            priority: 0,
            can_write: true,
            repeats: false,
        }
    }

    #[test]
    fn taskdates_groups_and_labels_and_dst_quick_due() {
        let utc = TimeZone::UTC;
        let at = |day: i8, h: i8| {
            jiff::civil::date(2026, 9, day)
                .at(h, 0, 0, 0)
                .to_zoned(utc.clone())
                .unwrap()
                .timestamp()
                .as_millisecond()
        };
        let mon = at(7, 10);
        assert_eq!(when_of_in(&mk_task(None), mon, WeekStart::Monday, &utc), When::None);
        assert_eq!(when_of_in(&mk_task(Some(at(6, 9))), mon, WeekStart::Monday, &utc), When::Overdue);
        assert_eq!(when_of_in(&mk_task(Some(at(7, 9))), mon, WeekStart::Monday, &utc), When::Today);
        assert_eq!(when_of_in(&mk_task(Some(at(8, 9))), mon, WeekStart::Monday, &utc), When::Tomorrow);
        assert_eq!(when_of_in(&mk_task(Some(at(13, 9))), mon, WeekStart::Monday, &utc), When::Week);
        assert_eq!(when_of_in(&mk_task(Some(at(14, 9))), mon, WeekStart::Monday, &utc), When::Later);

        // Sunday on Sunday-start vs Monday-start
        let sun = at(13, 10);
        assert_eq!(when_of_in(&mk_task(Some(at(15, 9))), sun, WeekStart::Monday, &utc), When::Later);
        assert_eq!(when_of_in(&mk_task(Some(at(15, 9))), sun, WeekStart::Sunday, &utc), When::Week);

        let mut timed = mk_task(Some(at(10, 18)));
        timed.due_all_day = false;
        assert_eq!(due_label_in(&timed, mon, TimeFormat::H24, DateFormat::Locale, &utc), "Thu 10 18:00");
        assert_eq!(due_label_in(&timed, mon, TimeFormat::H12, DateFormat::Locale, &utc), "Thu 10 6:00 PM");

        // DST 25h day in Europe/Sofia: 2026-10-25
        let sofia = TimeZone::get("Europe/Sofia").unwrap();
        let sofia_sun = jiff::civil::date(2026, 10, 25)
            .at(10, 0, 0, 0)
            .to_zoned(sofia.clone())
            .unwrap()
            .timestamp()
            .as_millisecond();
        let tmr = quick_due_in(QuickDueKind::Tomorrow, sofia_sun, &sofia);
        let z_tmr = Timestamp::from_millisecond(tmr).unwrap().to_zoned(sofia.clone());
        assert_eq!((z_tmr.date(), z_tmr.hour()), (jiff::civil::date(2026, 10, 26), 0));

        assert_eq!(due_from_inputs_in("", "18:00", &utc), (None, true));
        assert_eq!(clamp_tasks_width(f64::NAN), TASKS_WIDTH_DEFAULT);
        assert_eq!(clamp_tasks_width(100.0), TASKS_WIDTH_MIN);
        assert_eq!(clamp_tasks_width(900.0), TASKS_WIDTH_MAX);
        assert_eq!(priority_label(2), Some(PriorityLevel::High));
        assert_eq!(priority_option(7), 9);
    }
}
