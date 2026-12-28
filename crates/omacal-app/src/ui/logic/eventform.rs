use std::collections::{HashMap, HashSet};

use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};

use omacal_store::CalendarRow;
use crate::backend::commands::{BigYearPayload, DayColumn, MonthPayload, UiEvent, WeekPayload};
use crate::backend::events::EventDetail;
use crate::backend::settings::DateFormat;
use crate::backend::write::{
    ConferenceInput, EventInput as WireEventInput, Guest as WireGuest, ReminderInput,
    RemindersInput, RepeatEnd as WireRepeatEnd, Transparency, Visibility,
    WeekdayCode as WireWeekdayCode, WhenInput as WireWhenInput,
};
use omacal_core::{Lane, Placed};

use super::daylayout::{lay_out_day, Interval};
use super::format::{short_month, zoned_at};
use super::location::{meeting_provider, meeting_url};

pub const REPEAT_OPTIONS: &[(&str, &str)] = &[
    ("never", "Does not repeat"),
    ("daily", "Daily"),
    ("weekdays", "Every weekday (Mon–Fri)"),
    ("weekly", "Weekly"),
    ("monthly", "Monthly"),
    ("yearly", "Yearly"),
];

pub const CUSTOM_REPEAT: &str = "custom";
pub const MAX_REPEAT_INTERVAL: u32 = 999;

pub fn repeat_interval_unit(repeat: &str) -> Option<(&'static str, &'static str)> {
    match repeat {
        "daily" => Some(("day", "days")),
        "weekly" => Some(("week", "weeks")),
        "monthly" => Some(("month", "months")),
        "yearly" => Some(("year", "years")),
        _ => None,
    }
}

pub fn takes_interval(repeat: &str) -> bool {
    repeat_interval_unit(repeat).is_some()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WeekdayCode {
    Su,
    Mo,
    Tu,
    We,
    Th,
    Fr,
    Sa,
}

impl WeekdayCode {
    pub const ALL: [Self; 7] = [
        Self::Su,
        Self::Mo,
        Self::Tu,
        Self::We,
        Self::Th,
        Self::Fr,
        Self::Sa,
    ];

    pub const fn code(self) -> &'static str {
        match self {
            Self::Su => "SU",
            Self::Mo => "MO",
            Self::Tu => "TU",
            Self::We => "WE",
            Self::Th => "TH",
            Self::Fr => "FR",
            Self::Sa => "SA",
        }
    }

    pub const fn short(self) -> &'static str {
        match self {
            Self::Su => "S",
            Self::Mo => "M",
            Self::Tu => "T",
            Self::We => "W",
            Self::Th => "R",
            Self::Fr => "F",
            Self::Sa => "S",
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Su => "Sunday",
            Self::Mo => "Monday",
            Self::Tu => "Tuesday",
            Self::We => "Wednesday",
            Self::Th => "Thursday",
            Self::Fr => "Friday",
            Self::Sa => "Saturday",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.code() == code)
    }

    pub(crate) const fn into_wire(self) -> WireWeekdayCode {
        match self {
            Self::Su => WireWeekdayCode::Su,
            Self::Mo => WireWeekdayCode::Mo,
            Self::Tu => WireWeekdayCode::Tu,
            Self::We => WireWeekdayCode::We,
            Self::Th => WireWeekdayCode::Th,
            Self::Fr => WireWeekdayCode::Fr,
            Self::Sa => WireWeekdayCode::Sa,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepeatEnd {
    Never,
    On { date: String },
    After { count: u32 },
}

impl RepeatEnd {
    pub(crate) fn to_wire(&self) -> WireRepeatEnd {
        match self {
            Self::Never => WireRepeatEnd::Never,
            Self::On { date } => WireRepeatEnd::On { date: date.clone() },
            Self::After { count } => WireRepeatEnd::After { count: *count },
        }
    }

    pub(crate) fn from_wire(w: &WireRepeatEnd) -> Self {
        match w {
            WireRepeatEnd::Never => Self::Never,
            WireRepeatEnd::On { date } => Self::On { date: date.clone() },
            WireRepeatEnd::After { count } => Self::After { count: *count },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    This,
    All,
    Following,
}

impl Scope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::This => "this",
            Self::All => "all",
            Self::Following => "following",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendUpdates {
    All,
    None,
}

impl SendUpdates {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::None => "none",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditReach {
    Organizer,
    OwnCopy,
    Shared,
}

pub fn edit_reach(is_organizer: bool, guests_can_modify: bool) -> EditReach {
    if is_organizer {
        EditReach::Organizer
    } else if guests_can_modify {
        EditReach::Shared
    } else {
        EditReach::OwnCopy
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoProvider {
    GoogleMeet,
    Zoom,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoSource {
    Conference,
    Location,
    New,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoCall {
    pub provider: VideoProvider,
    pub uri: Option<String>,
    pub source: VideoSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guest {
    pub email: String,
    pub optional: bool,
    pub display_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmailReminder {
    pub method: String,
    pub minutes: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormShowAs {
    Busy,
    Free,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormVisibility {
    Default,
    Public,
    Private,
    Confidential,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EventFormValue {
    pub title: String,
    pub date: String,
    pub end_date: String,
    pub start: String,
    pub end: String,
    pub source_start_ms: Option<i64>,
    pub source_end_ms: Option<i64>,
    pub is_all_day: bool,
    pub location: String,
    pub description: String,
    pub video_call: Option<VideoCall>,
    pub calendar_id: Option<i64>,
    pub repeat: String,
    pub weekly_days: Vec<WeekdayCode>,
    pub repeat_interval: Option<u32>,
    pub repeat_end: RepeatEnd,
    pub recurrence: Option<String>,
    pub guests: Vec<Guest>,
    pub organizer_email: Option<String>,
    pub self_email: Option<String>,
    pub popup_reminders: Vec<i64>,
    pub email_reminders: Vec<EmailReminder>,
    pub reminders_were_default: bool,
    pub is_edit: bool,
    pub is_recurring: bool,
    pub is_organizer: bool,
    pub guests_can_modify: bool,
    pub show_as: FormShowAs,
    pub visibility: FormVisibility,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WhenInput {
    Timed { start_ms: Option<i64>, end_ms: Option<i64> },
    AllDay { start_date: String, end_date: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConferenceActionInput {
    GoogleMeet,
    None,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EventInput {
    pub summary: Option<String>,
    pub location: Option<String>,
    pub description: Option<String>,
    pub when: WhenInput,
    pub tz: String,
    pub repeat: Option<String>,
    pub weekly_days: Option<Vec<WeekdayCode>>,
    pub repeat_interval: Option<u32>,
    pub repeat_end: Option<RepeatEnd>,
    pub guests: Option<Vec<Guest>>,
    pub reminders: Option<RemindersSpec>,
    pub conference: Option<ConferenceActionInput>,
    pub transparency: Option<FormShowAs>,
    pub visibility: Option<FormVisibility>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RemindersSpec {
    pub use_default: bool,
    pub overrides: Vec<EmailReminder>,
}

impl EventInput {
    pub(crate) fn into_wire(self) -> Result<WireEventInput, String> {
        let when = match self.when {
            WhenInput::Timed {
                start_ms: Some(s),
                end_ms: Some(e),
            } => WireWhenInput::Timed {
                start_ms: s,
                end_ms: e,
            },
            WhenInput::Timed { .. } => return Err("Enter valid start and end times.".into()),
            WhenInput::AllDay {
                start_date,
                end_date,
            } => WireWhenInput::AllDay {
                start_date,
                end_date,
            },
        };
        let transparency = self.transparency.map(|s| match s {
            FormShowAs::Busy => Transparency::Opaque,
            FormShowAs::Free => Transparency::Transparent,
        });
        let visibility = self.visibility.and_then(|v| match v {
            FormVisibility::Default => Some(Visibility::Default),
            FormVisibility::Public => Some(Visibility::Public),
            FormVisibility::Private => Some(Visibility::Private),
            FormVisibility::Confidential => None,
        });
        let conference = self.conference.map(|c| match c {
            ConferenceActionInput::GoogleMeet => ConferenceInput::GoogleMeet,
            ConferenceActionInput::None => ConferenceInput::None,
        });
        Ok(WireEventInput {
            summary: self.summary,
            location: self.location,
            description: self.description,
            when,
            tz: self.tz,
            repeat: self.repeat,
            weekly_days: self
                .weekly_days
                .map(|days| days.into_iter().map(WeekdayCode::into_wire).collect()),
            repeat_end: self.repeat_end.map(|r| r.to_wire()),
            repeat_interval: self.repeat_interval,
            guests: self.guests.map(|gs| {
                gs.into_iter()
                    .map(|g| WireGuest {
                        email: g.email,
                        optional: g.optional,
                        display_name: g.display_name,
                    })
                    .collect()
            }),
            reminders: self.reminders.map(|r| RemindersInput {
                use_default: r.use_default,
                overrides: r
                    .overrides
                    .into_iter()
                    .map(|o| ReminderInput {
                        method: o.method,
                        minutes: o.minutes,
                    })
                    .collect(),
            }),
            conference,
            transparency,
            visibility,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EventFormResult {
    pub calendar_id: i64,
    pub scope: Scope,
    pub fields: EventInput,
    pub value: EventFormValue,
    pub notify: SendUpdates,
}

const MIN_MS: i64 = 60_000;
const HALF_HOUR_MS: i64 = 30 * MIN_MS;
const DEFAULT_EVENT_MINUTES: i64 = 60;
const ALL_DAY_START: &str = "09:00";
const ALL_DAY_END: &str = "10:00";
const DAY_MS: i64 = 24 * 3_600_000;

// --- Guests ---------------------------------------------------------------

fn same_address(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

pub fn is_address(address: &str) -> bool {
    let at = address.trim();
    if at.chars().any(char::is_whitespace) {
        return false;
    }
    let Some((local, domain)) = at.split_once('@') else {
        return false;
    };
    if local.is_empty() || domain.is_empty() || domain.contains('@') {
        return false;
    }
    let labels: Vec<&str> = domain.split('.').collect();
    labels.len() >= 2 && labels.iter().all(|l| !l.is_empty())
}

pub fn is_calendar_address(address: &str) -> bool {
    let at = address.trim();
    if at.is_empty() || at.chars().any(char::is_whitespace) {
        return false;
    }
    if is_address(at) {
        return true;
    }
    let Some((scheme, rest)) = at.split_once(':') else {
        return false;
    };
    !rest.is_empty()
        && scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
}

pub fn add_guest(guests: &[Guest], address: &str, display_name: Option<&str>) -> Option<Vec<Guest>> {
    let email = address.trim();
    if email.is_empty() || guests.iter().any(|g| same_address(&g.email, email)) {
        return None;
    }
    let mut next = guests.to_vec();
    let name = display_name.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    next.push(Guest {
        email: email.to_string(),
        optional: false,
        display_name: name,
    });
    Some(next)
}

pub fn renamed_guest(guests: &[Guest], email: &str, name: &str) -> Vec<Guest> {
    guests
        .iter()
        .map(|g| {
            if same_address(&g.email, email) {
                Guest {
                    email: g.email.clone(),
                    optional: g.optional,
                    display_name: if name.trim().is_empty() {
                        None
                    } else {
                        Some(name.to_string())
                    },
                }
            } else {
                g.clone()
            }
        })
        .collect()
}

pub fn remove_guest(guests: &[Guest], email: &str) -> Vec<Guest> {
    guests
        .iter()
        .filter(|g| !same_address(&g.email, email))
        .cloned()
        .collect()
}

pub fn removable_guest(email: &str, organizer_email: Option<&str>) -> bool {
    organizer_email.is_none_or(|org| !same_address(email, org))
}

pub fn toggled_guest_optional(guests: &[Guest], email: &str) -> Vec<Guest> {
    guests
        .iter()
        .map(|g| {
            if same_address(&g.email, email) {
                Guest {
                    optional: !g.optional,
                    ..g.clone()
                }
            } else {
                g.clone()
            }
        })
        .collect()
}

pub fn same_guests(a: &[Guest], b: &[Guest]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().all(|g| {
        b.iter().any(|h| {
            same_address(&g.email, &h.email)
                && g.optional == h.optional
                && g.display_name == h.display_name
        })
    })
}

pub fn mailable_guests(value: &EventFormValue, initial: &EventFormValue) -> usize {
    let mut mailable = HashSet::new();
    let iter = value
        .guests
        .iter()
        .chain(if value.is_edit {
            initial.guests.iter()
        } else {
            [].iter()
        });
    for g in iter {
        if value
            .self_email
            .as_deref()
            .is_some_and(|s| same_address(&g.email, s))
        {
            continue;
        }
        mailable.insert(g.email.trim().to_ascii_lowercase());
    }
    mailable.len()
}

// --- Civil date & instant helpers -----------------------------------------

pub fn date_of_in(ms: i64, tz: &TimeZone) -> String {
    zoned_at(ms, tz).date().to_string()
}

pub fn time_of_in(ms: i64, tz: &TimeZone) -> String {
    let z = zoned_at(ms, tz);
    format!("{:02}:{:02}", z.hour(), z.minute())
}

pub fn to_ms_in(date: &str, time: &str, tz: &TimeZone) -> Option<i64> {
    let d = date.trim().parse::<jiff::civil::Date>().ok()?;
    let time_str = if time.trim().is_empty() { "00:00" } else { time.trim() };
    let (hh_s, mm_s) = time_str.split_once(':')?;
    let hh = hh_s.parse::<i8>().ok()?;
    let mm = mm_s.parse::<i8>().ok()?;
    if !(0..=23).contains(&hh) || !(0..=59).contains(&mm) {
        return None;
    }
    d.at(hh, mm, 0, 0)
        .to_zoned(tz.clone())
        .ok()
        .map(|z| z.timestamp().as_millisecond())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormGhost {
    Timed {
        start_ms: i64,
        end_ms: i64,
        color: Option<String>,
    },
    AllDay {
        first_date: String,
        last_date: String,
        color: Option<String>,
    },
}

pub fn preview_span_in(value: &EventFormValue, tz: &TimeZone) -> Option<(i64, i64)> {
    if value.is_all_day || value.start.is_empty() || value.end.is_empty() {
        return None;
    }
    let start_ms = to_ms_in(&value.date, &value.start, tz)?;
    let end_date = if value.end_date.is_empty() {
        &value.date
    } else {
        &value.end_date
    };
    let end_ms = to_ms_in(end_date, &value.end, tz)?;
    (end_ms > start_ms).then_some((start_ms, end_ms))
}

pub fn preview_ghost_in(
    value: &EventFormValue,
    color: Option<String>,
    tz: &TimeZone,
) -> Option<FormGhost> {
    if value.is_all_day {
        if value.date.is_empty() {
            return None;
        }
        let last = if value.end_date.is_empty() {
            value.date.clone()
        } else {
            value.end_date.clone()
        };
        if last < value.date {
            return None;
        }
        return Some(FormGhost::AllDay {
            first_date: value.date.clone(),
            last_date: last,
            color,
        });
    }
    let (start_ms, end_ms) = preview_span_in(value, tz)?;
    Some(FormGhost::Timed {
        start_ms,
        end_ms,
        color,
    })
}

fn add_days_ymd(date: &str, days: i64) -> Option<String> {
    let d = date.parse::<jiff::civil::Date>().ok()?;
    Some(d.checked_add(days.days()).ok()?.to_string())
}

pub fn weekday_code_for_date(date: &str) -> WeekdayCode {
    let Ok(d) = date.parse::<jiff::civil::Date>() else {
        return WeekdayCode::Mo;
    };
    match d.weekday() {
        jiff::civil::Weekday::Sunday => WeekdayCode::Su,
        jiff::civil::Weekday::Monday => WeekdayCode::Mo,
        jiff::civil::Weekday::Tuesday => WeekdayCode::Tu,
        jiff::civil::Weekday::Wednesday => WeekdayCode::We,
        jiff::civil::Weekday::Thursday => WeekdayCode::Th,
        jiff::civil::Weekday::Friday => WeekdayCode::Fr,
        jiff::civil::Weekday::Saturday => WeekdayCode::Sa,
    }
}

pub fn normalized_weekly_days(days: &[WeekdayCode]) -> Vec<WeekdayCode> {
    WeekdayCode::ALL
        .into_iter()
        .filter(|d| days.contains(d))
        .collect()
}

pub fn same_weekly_days(a: &[WeekdayCode], b: &[WeekdayCode]) -> bool {
    normalized_weekly_days(a) == normalized_weekly_days(b)
}

pub fn repeat_interval_problem(value: &EventFormValue) -> Option<String> {
    if !takes_interval(&value.repeat) {
        return None;
    }
    match value.repeat_interval {
        Some(n) if (1..=MAX_REPEAT_INTERVAL).contains(&n) => None,
        _ => Some(format!(
            "Repeat every must be a whole number from 1 to {MAX_REPEAT_INTERVAL}."
        )),
    }
}

pub fn repeat_end_problem(value: &EventFormValue) -> Option<String> {
    if value.repeat == "never" || value.repeat == CUSTOM_REPEAT {
        return None;
    }
    match &value.repeat_end {
        RepeatEnd::Never => None,
        RepeatEnd::After { count } => {
            if *count >= 1 {
                None
            } else {
                Some("End after must be at least 1 occurrence.".into())
            }
        }
        RepeatEnd::On { date } => {
            let Ok(end) = date.parse::<jiff::civil::Date>() else {
                return Some("Choose a valid repeat end date.".into());
            };
            let Ok(start) = value.date.parse::<jiff::civil::Date>() else {
                return Some("Choose a valid repeat end date.".into());
            };
            if end < start {
                Some("The repeat end date cannot be before the event starts.".into())
            } else {
                None
            }
        }
    }
}

pub fn shifted_end_date(from: &str, to: &str, end_date: &str) -> String {
    let (Ok(f), Ok(t), Ok(e)) = (
        from.parse::<jiff::civil::Date>(),
        to.parse::<jiff::civil::Date>(),
        end_date.parse::<jiff::civil::Date>(),
    ) else {
        return end_date.to_string();
    };
    let span = e.since((jiff::Unit::Day, f)).map(|s| s.get_days()).unwrap_or(-1);
    if span < 0 {
        return end_date.to_string();
    }
    t.checked_add((span as i64).days())
        .map_or_else(|_| end_date.to_string(), |d| d.to_string())
}

pub fn toggled_weekly_day(value: &EventFormValue, code: WeekdayCode) -> EventFormValue {
    let selected = value.weekly_days.contains(&code);
    if selected && value.weekly_days.len() == 1 {
        return value.clone();
    }
    let mut next_days: Vec<WeekdayCode> = if selected {
        value.weekly_days.iter().copied().filter(|&d| d != code).collect()
    } else {
        let mut v = value.weekly_days.clone();
        v.push(code);
        v
    };
    next_days = normalized_weekly_days(&next_days);
    let current_code = weekday_code_for_date(&value.date);
    if next_days.contains(&current_code) {
        return EventFormValue {
            weekly_days: next_days,
            ..value.clone()
        };
    }
    let cur_idx = WeekdayCode::ALL
        .iter()
        .position(|&d| d == current_code)
        .unwrap_or(1) as i64;
    let min_offset = next_days
        .iter()
        .filter_map(|&d| {
            let idx = WeekdayCode::ALL.iter().position(|&c| c == d)? as i64;
            let off = (idx - cur_idx + 7) % 7;
            (off > 0).then_some(off)
        })
        .min()
        .unwrap_or(0);
    let next_date = add_days_ymd(&value.date, min_offset).unwrap_or_else(|| value.date.clone());
    let next_end_date = shifted_end_date(&value.date, &next_date, &value.end_date);
    let next_repeat_end = match &value.repeat_end {
        RepeatEnd::On { date } => RepeatEnd::On {
            date: shifted_end_date(&value.date, &next_date, date),
        },
        other => other.clone(),
    };
    EventFormValue {
        weekly_days: next_days,
        date: next_date,
        end_date: next_end_date,
        repeat_end: next_repeat_end,
        ..value.clone()
    }
}

pub const fn next_half_hour(now_ms: i64) -> i64 {
    now_ms.div_euclid(HALF_HOUR_MS) * HALF_HOUR_MS + HALF_HOUR_MS
}

pub fn blank_value_at_in(
    start_ms: i64,
    calendar_id: Option<i64>,
    end_ms: Option<i64>,
    duration_minutes: i64,
    tz: &TimeZone,
) -> EventFormValue {
    let end = end_ms.unwrap_or(start_ms + duration_minutes * MIN_MS);
    let start_date = date_of_in(start_ms, tz);
    EventFormValue {
        title: String::new(),
        date: start_date.clone(),
        end_date: date_of_in(end, tz),
        start: time_of_in(start_ms, tz),
        end: time_of_in(end, tz),
        source_start_ms: Some(start_ms),
        source_end_ms: Some(end),
        is_all_day: false,
        location: String::new(),
        description: String::new(),
        video_call: None,
        calendar_id,
        repeat: "never".into(),
        weekly_days: vec![weekday_code_for_date(&start_date)],
        repeat_interval: Some(1),
        repeat_end: RepeatEnd::Never,
        recurrence: None,
        guests: Vec::new(),
        organizer_email: None,
        self_email: None,
        popup_reminders: Vec::new(),
        email_reminders: Vec::new(),
        reminders_were_default: true,
        is_edit: false,
        is_recurring: false,
        is_organizer: true,
        guests_can_modify: false,
        show_as: FormShowAs::Busy,
        visibility: FormVisibility::Default,
    }
}

pub fn blank_all_day_value_in(
    first_day_ms: i64,
    last_day_ms: i64,
    calendar_id: Option<i64>,
    duration_minutes: i64,
    tz: &TimeZone,
) -> EventFormValue {
    let mut base = blank_value_at_in(first_day_ms, calendar_id, None, duration_minutes, tz);
    base.is_all_day = true;
    base.date = date_of_in(first_day_ms, tz);
    base.end_date = date_of_in(last_day_ms, tz);
    base
}

pub fn blank_value_in(
    now_ms: i64,
    calendar_id: Option<i64>,
    day_start_ms: Option<i64>,
    duration_minutes: Option<i64>,
    tz: &TimeZone,
) -> EventFormValue {
    let dur = duration_minutes.unwrap_or(DEFAULT_EVENT_MINUTES);
    let at = blank_value_at_in(next_half_hour(now_ms), calendar_id, None, dur, tz);
    let Some(day_ms) = day_start_ms else {
        return at;
    };
    let day_ymd = date_of_in(day_ms, tz);
    let start_ms = to_ms_in(&day_ymd, &at.start, tz).unwrap_or(day_ms);
    blank_value_at_in(start_ms, calendar_id, None, dur, tz)
}

pub fn occurrence_date(date: Option<&str>, row_ms: i64, occurrence_ms: i64) -> Result<String, String> {
    let Some(d) = date.filter(|s| !s.is_empty()) else {
        return Err("an all-day event with no date: an EventDetail carries both or neither".into());
    };
    let shift = ((occurrence_ms - row_ms) as f64 / DAY_MS as f64).round() as i64;
    Ok(add_days_ymd(d, shift).unwrap_or_else(|| d.to_string()))
}

pub fn value_from_detail_in(
    detail: &EventDetail,
    start_ms: i64,
    end_ms: i64,
    tz: &TimeZone,
) -> Result<EventFormValue, String> {
    let displayed_date = if detail.is_all_day {
        occurrence_date(detail.start_date.as_deref(), detail.start_ms, start_ms)?
    } else {
        date_of_in(start_ms, tz)
    };
    let end_date = if detail.is_all_day {
        occurrence_date(detail.end_date.as_deref(), detail.end_ms, end_ms)?
    } else {
        date_of_in(end_ms, tz)
    };

    let video_call = if let Some(uri) = detail.conference_uri.as_deref() {
        let p = meeting_provider(Some(uri));
        Some(VideoCall {
            provider: match p {
                Some("Google Meet") => VideoProvider::GoogleMeet,
                Some("Zoom") => VideoProvider::Zoom,
                _ => VideoProvider::Other,
            },
            uri: Some(uri.to_string()),
            source: VideoSource::Conference,
        })
    } else if let Some(loc_uri) = meeting_url(detail.location.as_deref()) {
        let p = meeting_provider(Some(&loc_uri));
        Some(VideoCall {
            provider: match p {
                Some("Google Meet") => VideoProvider::GoogleMeet,
                Some("Zoom") => VideoProvider::Zoom,
                _ => VideoProvider::Other,
            },
            uri: Some(loc_uri),
            source: VideoSource::Location,
        })
    } else {
        None
    };

    let weekly_days = {
        let parsed: Vec<WeekdayCode> = detail
            .weekly_days
            .iter()
            .filter_map(|s| WeekdayCode::from_code(s))
            .collect();
        if parsed.is_empty() {
            vec![weekday_code_for_date(&displayed_date)]
        } else {
            normalized_weekly_days(&parsed)
        }
    };

    let effective_reminders = if detail.reminders.use_default {
        &detail.calendar_default_reminders
    } else {
        &detail.reminders.overrides
    };

    let guests: Vec<Guest> = detail
        .attendees
        .iter()
        .map(|a| Guest {
            email: a.email.clone(),
            optional: a.optional,
            display_name: a.display_name.clone(),
        })
        .collect();
    let self_email = detail
        .attendees
        .iter()
        .find(|a| a.is_self)
        .map(|a| a.email.clone());

    let visibility = match detail.visibility.as_str() {
        "public" => FormVisibility::Public,
        "private" => FormVisibility::Private,
        "confidential" => FormVisibility::Confidential,
        _ => FormVisibility::Default,
    };

    Ok(EventFormValue {
        title: detail.title.clone().unwrap_or_default(),
        date: displayed_date,
        end_date,
        start: if detail.is_all_day {
            ALL_DAY_START.into()
        } else {
            time_of_in(start_ms, tz)
        },
        end: if detail.is_all_day {
            ALL_DAY_END.into()
        } else {
            time_of_in(end_ms, tz)
        },
        source_start_ms: (!detail.is_all_day).then_some(start_ms),
        source_end_ms: (!detail.is_all_day).then_some(end_ms),
        is_all_day: detail.is_all_day,
        location: detail.location.clone().unwrap_or_default(),
        description: detail.description.clone().unwrap_or_default(),
        video_call,
        calendar_id: Some(detail.calendar_id),
        repeat: detail.repeat.clone(),
        weekly_days,
        repeat_interval: Some(detail.repeat_interval),
        repeat_end: RepeatEnd::from_wire(&detail.repeat_end),
        recurrence: detail.recurrence.clone(),
        guests,
        organizer_email: detail.organizer_email.clone(),
        self_email,
        popup_reminders: effective_reminders
            .iter()
            .filter(|r| r.method == "popup")
            .map(|r| r.minutes)
            .collect(),
        email_reminders: effective_reminders
            .iter()
            .filter(|r| r.method == "email")
            .map(|r| EmailReminder {
                method: r.method.clone(),
                minutes: r.minutes,
            })
            .collect(),
        reminders_were_default: detail.reminders.use_default,
        is_edit: true,
        is_recurring: detail.is_recurring,
        is_organizer: detail.is_organizer,
        guests_can_modify: detail.guests_can_modify,
        show_as: if detail.transparency == "transparent" {
            FormShowAs::Free
        } else {
            FormShowAs::Busy
        },
        visibility,
    })
}

pub fn pasted_value(copied: &EventFormValue, blank: &EventFormValue) -> EventFormValue {
    EventFormValue {
        title: copied.title.clone(),
        location: copied.location.clone(),
        description: copied.description.clone(),
        show_as: copied.show_as,
        visibility: if copied.visibility == FormVisibility::Confidential {
            FormVisibility::Private
        } else {
            copied.visibility
        },
        guests: copied
            .guests
            .iter()
            .filter(|g| {
                copied
                    .self_email
                    .as_deref()
                    .is_none_or(|s| !same_address(&g.email, s))
            })
            .cloned()
            .collect(),
        is_all_day: copied.is_all_day,
        start: copied.start.clone(),
        end: copied.end.clone(),
        end_date: shifted_end_date(&copied.date, &blank.date, &copied.end_date),
        source_start_ms: None,
        source_end_ms: None,
        ..blank.clone()
    }
}

pub fn duplicated_value(copied: &EventFormValue, blank: &EventFormValue) -> EventFormValue {
    let mut anchored_blank = blank.clone();
    anchored_blank.date = copied.date.clone();
    let mut out = pasted_value(copied, &anchored_blank);
    out.source_start_ms = copied.source_start_ms;
    out.source_end_ms = copied.source_end_ms;
    out.video_call = copied.video_call.as_ref().map(|vc| VideoCall {
        provider: vc.provider,
        uri: vc.uri.clone(),
        source: VideoSource::New,
    });
    out
}

fn instant_of_in(source: Option<i64>, date: &str, time: &str, tz: &TimeZone) -> Option<i64> {
    if let Some(src) = source {
        if date_of_in(src, tz) == date && time_of_in(src, tz) == time {
            return Some(src);
        }
    }
    to_ms_in(date, time, tz)
}

pub fn when_of_in(value: &EventFormValue, tz: &TimeZone) -> WhenInput {
    if value.is_all_day {
        WhenInput::AllDay {
            start_date: value.date.clone(),
            end_date: add_days_ymd(&value.end_date, 1).unwrap_or_default(),
        }
    } else {
        WhenInput::Timed {
            start_ms: instant_of_in(value.source_start_ms, &value.date, &value.start, tz),
            end_ms: instant_of_in(value.source_end_ms, &value.end_date, &value.end, tz),
        }
    }
}

pub fn toggled_all_day(value: &EventFormValue, is_all_day: bool) -> EventFormValue {
    EventFormValue {
        is_all_day,
        ..value.clone()
    }
}

/// True when `date` + `time` falls inside a spring-forward gap in `tz`
/// (i.e. does not round-trip back to the same civil time).
pub fn skipped_local_time_in(date: &str, time: &str, tz: &TimeZone) -> bool {
    let Ok(d) = date.trim().parse::<jiff::civil::Date>() else {
        return false;
    };
    let Some((hh_s, mm_s)) = time.trim().split_once(':') else {
        return false;
    };
    let (Ok(hh), Ok(mm)) = (hh_s.parse::<i8>(), mm_s.parse::<i8>()) else {
        return false;
    };
    if !(0..=23).contains(&hh) || !(0..=59).contains(&mm) {
        return false;
    }
    let dt = d.at(hh, mm, 0, 0);
    let Ok(z) = dt.to_zoned(tz.clone()) else {
        return false;
    };
    z.hour() != hh || z.minute() != mm
}

pub fn ambiguous_local_time_in(date: &str, time: &str, tz: &TimeZone) -> bool {
    let Some(ms) = to_ms_in(date, time, tz) else {
        return false;
    };
    let other = ms + 60 * MIN_MS;
    date_of_in(other, tz) == date && time_of_in(other, tz) == time
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeProblem {
    pub field: &'static str,
    pub message: String,
}

pub fn time_problem_in(value: &EventFormValue, tz: &TimeZone) -> Option<TimeProblem> {
    if value.is_all_day {
        return None;
    }
    let say = |which: &str, time: &str, date: &str| {
        format!(
            "The {which} time {time} does not exist on {date} — the clocks go forward that day. Pick a later time."
        )
    };
    if skipped_local_time_in(&value.date, &value.start, tz) {
        return Some(TimeProblem {
            field: "start",
            message: say("start", &value.start, &value.date),
        });
    }
    if skipped_local_time_in(&value.end_date, &value.end, tz) {
        return Some(TimeProblem {
            field: "end",
            message: say("end", &value.end, &value.end_date),
        });
    }
    None
}

pub fn end_after_start_in(value: &EventFormValue, tz: &TimeZone) -> bool {
    match when_of_in(value, tz) {
        WhenInput::AllDay {
            start_date,
            end_date,
        } => {
            let Ok(s) = start_date.parse::<jiff::civil::Date>() else {
                return false;
            };
            let Ok(e) = end_date.parse::<jiff::civil::Date>() else {
                return false;
            };
            e > s
        }
        WhenInput::Timed {
            start_ms: Some(s),
            end_ms: Some(e),
        } => e > s,
        _ => false,
    }
}

fn conference_change(
    value: &EventFormValue,
    initial: &EventFormValue,
) -> Option<ConferenceActionInput> {
    let current = value.video_call.as_ref();
    if !value.is_edit {
        return match current {
            Some(c) if c.provider == VideoProvider::GoogleMeet && c.uri.is_none() => {
                Some(ConferenceActionInput::GoogleMeet)
            }
            _ => None,
        };
    }
    if value.video_call == initial.video_call
        || matches!((current, initial.video_call.as_ref()), (Some(a), Some(b)) if a.provider == b.provider && a.uri == b.uri)
    {
        return None;
    }
    if let Some(c) = current {
        if c.provider == VideoProvider::GoogleMeet && c.uri.is_none() {
            return Some(ConferenceActionInput::GoogleMeet);
        }
    }
    if initial
        .video_call
        .as_ref()
        .is_some_and(|c| c.source == VideoSource::Conference)
    {
        return Some(ConferenceActionInput::None);
    }
    None
}

fn without_call(raw: &str, call: Option<&VideoCall>) -> String {
    let Some(c) = call.filter(|c| c.source == VideoSource::Location) else {
        return raw.trim().to_string();
    };
    let Some(uri) = c.uri.as_deref().filter(|u| raw.contains(u)) else {
        return raw.trim().to_string();
    };
    let mut s = raw.replace(uri, "");
    let label = match c.provider {
        VideoProvider::Zoom => Some("Zoom"),
        VideoProvider::GoogleMeet => Some("Google Meet"),
        VideoProvider::Other => None,
    };
    if let Some(lbl) = label {
        let lower = s.to_ascii_lowercase();
        let needle = lbl.to_ascii_lowercase();
        if let Some(idx) = lower.find(&needle) {
            let mut end = idx + lbl.len();
            if s[end..].starts_with(':') {
                end += 1;
            }
            s.replace_range(idx..end, "");
        }
    }
    s.trim_matches(|ch: char| ch.is_whitespace() || matches!(ch, ',' | ';' | ':' | '·' | '–' | '—' | '-'))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn location_for_video_call(
    raw: &str,
    current: Option<&VideoCall>,
    initial: Option<&VideoCall>,
) -> String {
    let same = match (current, initial) {
        (None, None) => true,
        (Some(a), Some(b)) => a.provider == b.provider && a.uri == b.uri,
        _ => false,
    };
    if same {
        return raw.trim().to_string();
    }
    let clean = without_call(raw, initial);
    let Some(cur) = current else {
        return clean;
    };
    let Some(uri) = cur.uri.as_deref().filter(|_| cur.source != VideoSource::Conference) else {
        return clean;
    };
    if clean.contains(uri) {
        return clean;
    }
    let label = match cur.provider {
        VideoProvider::Zoom => "Zoom",
        VideoProvider::GoogleMeet => "Google Meet",
        VideoProvider::Other => "Video call",
    };
    if clean.is_empty() {
        format!("{label}: {uri}")
    } else {
        format!("{clean} · {label}: {uri}")
    }
}

pub fn video_call_problem(value: &EventFormValue, calendar_provider: &str) -> Option<String> {
    let call = value.video_call.as_ref()?;
    if call.provider == VideoProvider::GoogleMeet
        && call.uri.is_none()
        && calendar_provider != "google"
    {
        return Some("Google Meet can only be added to a Google calendar.".into());
    }
    if call.provider == VideoProvider::Zoom {
        let Some(uri) = call.uri.as_deref().filter(|u| !u.is_empty()) else {
            return Some("Paste the Zoom meeting link before creating the event.".into());
        };
        if meeting_provider(Some(uri)) != Some("Zoom") {
            return Some("That is not a Zoom meeting link.".into());
        }
    }
    None
}

fn same_reminders(a: &[i64], b: &[i64]) -> bool {
    let mut sa = a.to_vec();
    let mut sb = b.to_vec();
    sa.sort_unstable();
    sb.sort_unstable();
    sa == sb
}

pub fn to_event_input_in(
    value: &EventFormValue,
    initial: &EventFormValue,
    zone: &str,
    tz: &TimeZone,
) -> EventInput {
    let blank = |s: &str| -> Option<String> {
        (!s.trim().is_empty()).then(|| s.to_string())
    };
    let repeat_changed = value.repeat != initial.repeat
        || (value.repeat == "weekly" && !same_weekly_days(&value.weekly_days, &initial.weekly_days))
        || (takes_interval(&value.repeat) && value.repeat_interval != initial.repeat_interval)
        || (value.repeat != "never"
            && value.repeat != CUSTOM_REPEAT
            && value.repeat_end != initial.repeat_end);

    let send_repeat = if value.is_edit {
        repeat_changed
    } else {
        value.repeat != "never"
    };
    let (repeat, weekly_days, repeat_interval, repeat_end) = if send_repeat {
        let r = Some(value.repeat.clone());
        let wd = (value.repeat == "weekly").then(|| normalized_weekly_days(&value.weekly_days));
        let ri = if takes_interval(&value.repeat) {
            value.repeat_interval.filter(|&n| n > 1)
        } else {
            None
        };
        let re = (value.repeat != "never"
            && value.repeat != CUSTOM_REPEAT
            && value.repeat_end != RepeatEnd::Never)
            .then(|| value.repeat_end.clone());
        (r, wd, ri, re)
    } else {
        (None, None, None, None)
    };

    let loc = location_for_video_call(
        &value.location,
        value.video_call.as_ref(),
        if value.is_edit {
            initial.video_call.as_ref()
        } else {
            None
        },
    );
    let conference = conference_change(value, initial);

    let guests = if value.is_edit {
        (!same_guests(&value.guests, &initial.guests)).then(|| value.guests.clone())
    } else {
        (!value.guests.is_empty()).then(|| value.guests.clone())
    };

    let send_no_reminders = if value.is_edit {
        same_reminders(&value.popup_reminders, &initial.popup_reminders)
    } else {
        value.popup_reminders.is_empty() && value.email_reminders.is_empty()
    };
    let reminders = if send_no_reminders {
        None
    } else {
        let mut overrides: Vec<EmailReminder> = value
            .popup_reminders
            .iter()
            .map(|&m| EmailReminder {
                method: "popup".into(),
                minutes: m,
            })
            .collect();
        overrides.extend(value.email_reminders.iter().cloned());
        Some(RemindersSpec {
            use_default: false,
            overrides,
        })
    };

    let show_as_changed = if value.is_edit {
        value.show_as != initial.show_as
    } else {
        value.show_as != FormShowAs::Busy
    };
    let visibility_changed = if value.is_edit {
        value.visibility != initial.visibility
    } else {
        value.visibility != FormVisibility::Default
    };

    EventInput {
        summary: blank(&value.title),
        location: blank(&loc),
        description: blank(&value.description),
        when: when_of_in(value, tz),
        tz: zone.to_string(),
        repeat,
        weekly_days,
        repeat_interval,
        repeat_end,
        guests,
        reminders,
        conference,
        transparency: show_as_changed.then_some(value.show_as),
        visibility: (visibility_changed && value.visibility != FormVisibility::Confidential)
            .then_some(value.visibility),
    }
}

pub fn only_show_as_changed_in(
    value: &EventFormValue,
    initial: &EventFormValue,
    zone: &str,
    scope: Scope,
    tz: &TimeZone,
) -> bool {
    if !value.is_edit || scope == Scope::Following {
        return false;
    }
    if value.show_as == initial.show_as && value.visibility == initial.visibility {
        return false;
    }
    if value.calendar_id != initial.calendar_id {
        return false;
    }
    let mut rest = value.clone();
    rest.show_as = initial.show_as;
    rest.visibility = initial.visibility;
    to_event_input_in(&rest, initial, zone, tz) == to_event_input_in(initial, initial, zone, tz)
}

// --- ruleInWords ----------------------------------------------------------

const MAX_RULE_LENGTH: usize = 200;

fn freq_words(freq: &str) -> Option<(&'static str, &'static str)> {
    match freq {
        "SECONDLY" => Some(("Every second", "seconds")),
        "MINUTELY" => Some(("Every minute", "minutes")),
        "HOURLY" => Some(("Hourly", "hours")),
        "DAILY" => Some(("Daily", "days")),
        "WEEKLY" => Some(("Weekly", "weeks")),
        "MONTHLY" => Some(("Monthly", "months")),
        "YEARLY" => Some(("Yearly", "years")),
        _ => None,
    }
}

fn day_word(code: &str) -> Option<&'static str> {
    match code {
        "MO" => Some("Monday"),
        "TU" => Some("Tuesday"),
        "WE" => Some("Wednesday"),
        "TH" => Some("Thursday"),
        "FR" => Some("Friday"),
        "SA" => Some("Saturday"),
        "SU" => Some("Sunday"),
        _ => None,
    }
}

fn day_in_words(token: &str) -> Option<String> {
    let t = token.trim();
    if t.len() < 2 {
        return None;
    }
    let (prefix, code_part) = t.split_at(t.len() - 2);
    let upper_code = code_part.to_ascii_uppercase();
    let day = day_word(&upper_code)?;
    if prefix.is_empty() {
        return Some(day.to_string());
    }
    let ord = prefix.parse::<i32>().ok()?;
    let word = match ord {
        1 => "the first",
        2 => "the second",
        3 => "the third",
        4 => "the fourth",
        5 => "the fifth",
        -1 => "the last",
        -2 => "the second-to-last",
        _ => return None,
    };
    Some(format!("{word} {day}"))
}

fn until_in_words(value: &str, date_format: DateFormat) -> Option<String> {
    let t = value.trim();
    let date_part = if t.len() == 8 {
        t
    } else if (t.len() == 15 || (t.len() == 16 && t.ends_with('Z'))) && t.as_bytes()[8] == b'T' {
        &t[..8]
    } else {
        return None;
    };
    if !date_part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let y: i16 = date_part[0..4].parse().ok()?;
    let mo: i8 = date_part[4..6].parse().ok()?;
    let d: i8 = date_part[6..8].parse().ok()?;
    let date = jiff::civil::Date::new(y, mo, d).ok()?;
    Some(match date_format {
        DateFormat::Locale => format!("{} {}, {}", short_month(date.month()), date.day(), date.year()),
        _ => date_format.display(date),
    })
}

fn list_in_words(items: &[String]) -> String {
    match items.len() {
        0 => String::new(),
        1 => items[0].clone(),
        _ => format!("{} and {}", items[..items.len() - 1].join(", "), items[items.len() - 1]),
    }
}

fn rrule_body_in_words(body: &str, date_format: DateFormat) -> Option<String> {
    let mut parts: HashMap<String, String> = HashMap::new();
    for part in body.split(';') {
        if part.trim().is_empty() {
            continue;
        }
        let eq = part.find('=')?;
        if eq == 0 {
            return None;
        }
        let key = part[..eq].trim().to_ascii_uppercase();
        if !matches!(
            key.as_str(),
            "FREQ" | "INTERVAL" | "BYDAY" | "COUNT" | "UNTIL" | "WKST"
        ) || parts.contains_key(&key)
        {
            return None;
        }
        parts.insert(key, part[eq + 1..].trim().to_string());
    }

    let freq = freq_words(&parts.get("FREQ")?.to_ascii_uppercase())?;
    if let Some(wkst) = parts.get("WKST") {
        day_word(&wkst.to_ascii_uppercase())?;
    }
    let interval: u32 = parts
        .get("INTERVAL")
        .map(|s| s.parse().ok())
        .unwrap_or(Some(1))?;
    if interval < 1 {
        return None;
    }
    let mut words = if interval > 1 {
        format!("Every {interval} {}", freq.1)
    } else {
        freq.0.to_string()
    };

    if let Some(byday) = parts.get("BYDAY") {
        let mut days = Vec::new();
        for tok in byday.split(',') {
            days.push(day_in_words(tok)?);
        }
        words.push_str(" on ");
        words.push_str(&list_in_words(&days));
    }

    if let Some(count_str) = parts.get("COUNT") {
        let n: u32 = count_str.parse().ok()?;
        if n < 1 {
            return None;
        }
        words.push_str(&format!(", {n} time{}", if n == 1 { "" } else { "s" }));
    }

    if let Some(until_str) = parts.get("UNTIL") {
        let when = until_in_words(until_str, date_format)?;
        words.push_str(&format!(", until {when}"));
    }

    Some(words)
}

fn dates_listed(line: &str) -> Option<(bool, usize)> {
    let upper = line.to_ascii_uppercase();
    let is_rdate = if upper.starts_with("EXDATE;") || upper.starts_with("EXDATE:") {
        false
    } else if upper.starts_with("RDATE;") || upper.starts_with("RDATE:") {
        true
    } else {
        return None;
    };
    let colon = line.find(':')?;
    if upper[..colon].contains("VALUE=PERIOD") {
        return None;
    }
    let values: Vec<&str> = line[colon + 1..].split(',').map(str::trim).collect();
    let valid = values.iter().all(|v| {
        let b = v.as_bytes();
        (b.len() == 8 && b.iter().all(u8::is_ascii_digit))
            || ((b.len() == 15 || (b.len() == 16 && b[15] == b'Z'))
                && b[..8].iter().all(u8::is_ascii_digit)
                && b[8] == b'T'
                && b[9..15].iter().all(u8::is_ascii_digit))
    });
    valid.then_some((is_rdate, values.len()))
}

pub fn rule_in_words(rule: Option<&str>, date_format: DateFormat) -> String {
    let Some(raw) = rule.map(str::trim).filter(|s| !s.is_empty()) else {
        return String::new();
    };
    let verbatim = if raw.chars().count() > MAX_RULE_LENGTH {
        let clipped: String = raw.chars().take(MAX_RULE_LENGTH).collect();
        format!("{clipped}…")
    } else {
        raw.to_string()
    };

    let lines: Vec<&str> = raw.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.len() == 1 {
        let line = lines[0];
        if line.len() > MAX_RULE_LENGTH {
            return verbatim;
        }
        let body = if line.len() >= 6 && line[..6].eq_ignore_ascii_case("rrule:") {
            &line[6..]
        } else {
            line
        };
        return rrule_body_in_words(body, date_format).unwrap_or(verbatim);
    }

    let mut rule_body: Option<&str> = None;
    let mut added = 0usize;
    let mut except = 0usize;
    for line in lines {
        if line.len() >= 6 && line[..6].eq_ignore_ascii_case("rrule:") {
            if rule_body.is_some() || line.len() > MAX_RULE_LENGTH {
                return verbatim;
            }
            rule_body = Some(&line[6..]);
            continue;
        }
        let Some((is_rdate, count)) = dates_listed(line) else {
            return verbatim;
        };
        if is_rdate {
            added += count;
        } else {
            except += count;
        }
    }

    let Some(body) = rule_body else {
        return verbatim;
    };
    let Some(mut words) = rrule_body_in_words(body, date_format) else {
        return verbatim;
    };
    if added > 0 {
        words.push_str(&format!(
            ", plus {added} added date{}",
            if added == 1 { "" } else { "s" }
        ));
    }
    if except > 0 {
        words.push_str(&format!(
            ", except {except} date{}",
            if except == 1 { "" } else { "s" }
        ));
    }
    words
}

// --- organizer.ts, owndecline.ts, showas.ts, combined.ts ------------------

pub fn is_machine_address(email: &str) -> bool {
    let Some((_, domain)) = email.rsplit_once('@') else {
        return false;
    };
    matches!(
        domain.trim().to_ascii_lowercase().as_str(),
        "group.calendar.google.com" | "resource.calendar.google.com"
    )
}

pub fn human_organizer_email(organizer_email: Option<&str>) -> Option<&str> {
    let trimmed = organizer_email?.trim();
    if trimmed.is_empty() || is_machine_address(trimmed) {
        None
    } else {
        Some(trimmed)
    }
}

pub fn is_organizer_guest(guest_email: &str, organizer_email: Option<&str>) -> bool {
    human_organizer_email(organizer_email)
        .is_some_and(|org| guest_email.trim().eq_ignore_ascii_case(org))
}

pub fn guest_role_suffix(is_self: bool, is_organizer: bool) -> &'static str {
    match (is_self, is_organizer) {
        (true, true) => " (you, organizer)",
        (true, false) => " (you)",
        (false, true) => " (organizer)",
        (false, false) => "",
    }
}

pub fn left_out_by_your_no(detail: &EventDetail) -> Vec<&omacal_store::Attendee> {
    if !detail.is_organizer || !detail.mails_guests {
        return Vec::new();
    }
    detail
        .attendees
        .iter()
        .filter(|a| !a.is_self && a.response_status != "declined" && !is_machine_address(&a.email))
        .collect()
}

pub fn is_free(ev: &UiEvent) -> bool {
    ev.transparency == "transparent"
}

pub fn is_private(ev: &UiEvent) -> bool {
    ev.visibility == "private" || ev.visibility == "confidential"
}

#[derive(Debug, Clone, PartialEq)]
pub struct ColorSegment {
    pub color: String,
    pub left: f32,
    pub width: f32,
}

pub fn contains_placement(outer: &Placed, inner: &Placed) -> bool {
    inner.top >= outer.top - 1e-6 && inner.top + inner.height <= outer.top + outer.height + 1e-6
}

// --- pendingedit.ts, pendingqueue.ts, pendingview.ts ----------------------

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EditPatch {
    pub title: Option<String>,
    pub location: Option<Option<String>>,
    pub color: Option<String>,
    pub calendar_id: Option<i64>,
    pub attendees: Option<u32>,
    pub clear_conference: bool,
    pub transparency: Option<String>,
    pub visibility: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EditWhen {
    pub all_day: bool,
    pub start_ms: i64,
    pub end_ms: i64,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub(crate) struct Occurrence {
    pub detail: std::sync::Arc<EventDetail>,
    pub start_ms: i64,
    pub end_ms: i64,
}

#[derive(Debug, Clone)]
pub enum PendingChange {
    Move {
        id: i64,
        occurrence_start_ms: i64,
        scope: Scope,
        start_ms: i64,
        end_ms: i64,
    },
    Delete {
        id: i64,
        occurrence_start_ms: i64,
        scope: Scope,
    },
    Edit {
        id: i64,
        occurrence_start_ms: i64,
        scope: Scope,
        when: Option<EditWhen>,
        patch: EditPatch,
        description: Option<Option<String>>,
        guests: Option<Vec<Guest>>,
    },
    Create {
        id: i64,
        event: Option<UiEvent>,
    },
}

pub const fn is_unsaved(ev: &UiEvent) -> bool {
    ev.id < 0
}

pub fn covers(change: &PendingChange, ev: &UiEvent) -> bool {
    if !ev.copies.is_empty() {
        return false;
    }
    let (id, occ_start, scope) = match change {
        PendingChange::Create { .. } => return false,
        PendingChange::Move {
            id,
            occurrence_start_ms,
            scope,
            ..
        }
        | PendingChange::Delete {
            id,
            occurrence_start_ms,
            scope,
        }
        | PendingChange::Edit {
            id,
            occurrence_start_ms,
            scope,
            ..
        } => (*id, *occurrence_start_ms, *scope),
    };
    if ev.id != id {
        return false;
    }
    match scope {
        Scope::All => true,
        Scope::Following => ev.start_ms >= occ_start,
        Scope::This => ev.start_ms == occ_start,
    }
}

pub fn locks(change: &PendingChange, id: i64, start_ms: i64) -> bool {
    match change {
        PendingChange::Create { id: cid, .. } => id == *cid,
        PendingChange::Delete {
            id: did,
            occurrence_start_ms,
            scope,
        } => {
            if id != *did {
                return false;
            }
            match scope {
                Scope::All => true,
                Scope::Following => start_ms >= *occurrence_start_ms,
                Scope::This => start_ms == *occurrence_start_ms,
            }
        }
        PendingChange::Move {
            id: mid,
            occurrence_start_ms,
            scope,
            start_ms: land_start,
            ..
        } => {
            if id != *mid {
                return false;
            }
            match scope {
                Scope::All => true,
                Scope::Following => start_ms >= (*occurrence_start_ms).min(*land_start),
                Scope::This => start_ms == *occurrence_start_ms || start_ms == *land_start,
            }
        }
        PendingChange::Edit {
            id: eid,
            occurrence_start_ms,
            scope,
            when,
            ..
        } => {
            if id != *eid {
                return false;
            }
            let land_start = when.as_ref().map(|w| w.start_ms);
            match scope {
                Scope::All => true,
                Scope::Following => {
                    let from = land_start
                        .map_or(*occurrence_start_ms, |l| l.min(*occurrence_start_ms));
                    start_ms >= from
                }
                Scope::This => {
                    start_ms == *occurrence_start_ms || land_start == Some(start_ms)
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditRequest {
    pub id: i64,
    pub occurrence_start_ms: i64,
    pub was_all_day: bool,
    pub is_recurring: bool,
    pub calendar_id: Option<i64>,
}

pub fn drawn_when_in(when: &WhenInput, tz: &TimeZone) -> Option<EditWhen> {
    match when {
        WhenInput::Timed {
            start_ms: Some(s),
            end_ms: Some(e),
        } => Some(EditWhen {
            all_day: false,
            start_ms: *s,
            end_ms: *e,
        }),
        WhenInput::Timed { .. } => None,
        WhenInput::AllDay {
            start_date,
            end_date,
        } => {
            let s = to_ms_in(start_date, "00:00", tz)?;
            let e = to_ms_in(end_date, "00:00", tz)?;
            Some(EditWhen {
                all_day: true,
                start_ms: s,
                end_ms: e,
            })
        }
    }
}

pub fn edit_change_in(
    req: EditRequest,
    result: &EventFormResult,
    calendars: &[CalendarRow],
    tz: &TimeZone,
) -> PendingChange {
    let f = &result.fields;
    let repeat_changed =
        f.repeat.is_some() || f.weekly_days.is_some() || f.repeat_end.is_some();
    let all_day = matches!(f.when, WhenInput::AllDay { .. });
    let series_switch =
        req.is_recurring && result.scope != Scope::This && all_day != req.was_all_day;
    let when = if repeat_changed || series_switch {
        None
    } else {
        drawn_when_in(&f.when, tz)
    };

    let mut patch = EditPatch {
        title: Some(f.summary.clone().unwrap_or_else(|| "(no title)".into())),
        location: Some(f.location.clone()),
        ..Default::default()
    };
    if Some(result.calendar_id) != req.calendar_id {
        patch.calendar_id = Some(result.calendar_id);
        if let Some(color) = calendars
            .iter()
            .find(|c| c.id == result.calendar_id)
            .and_then(|c| c.color_hex.clone())
        {
            patch.color = Some(color);
        }
    }
    if let Some(ref guests) = f.guests {
        patch.attendees = Some(guests.len() as u32);
    }
    if f.conference == Some(ConferenceActionInput::None) {
        patch.clear_conference = true;
    }
    if let Some(t) = f.transparency {
        patch.transparency = Some(match t {
            FormShowAs::Busy => "opaque".into(),
            FormShowAs::Free => "transparent".into(),
        });
    }
    if let Some(v) = f.visibility {
        patch.visibility = Some(match v {
            FormVisibility::Default => "default".into(),
            FormVisibility::Public => "public".into(),
            FormVisibility::Private => "private".into(),
            FormVisibility::Confidential => "confidential".into(),
        });
    }

    PendingChange::Edit {
        id: req.id,
        occurrence_start_ms: req.occurrence_start_ms,
        scope: result.scope,
        when,
        patch,
        description: Some(f.description.clone()),
        guests: f.guests.clone(),
    }
}

const DEFAULT_EVENT_COLOR: &str = "#5b8def";

pub fn create_change_in(
    result: &EventFormResult,
    calendars: &[CalendarRow],
    id: i64,
    tz: &TimeZone,
) -> PendingChange {
    let f = &result.fields;
    let calendar = calendars.iter().find(|c| c.id == result.calendar_id);
    if calendar.is_some_and(|c| !c.selected) {
        return PendingChange::Create { id, event: None };
    }
    let Some(w) = drawn_when_in(&f.when, tz) else {
        return PendingChange::Create { id, event: None };
    };
    PendingChange::Create {
        id,
        event: Some(UiEvent {
            calendar_id: result.calendar_id,
            all_day_dates: None,
            copies: Vec::new(),
            id,
            title: f.summary.clone().unwrap_or_else(|| "(no title)".into()),
            location: f.location.clone(),
            start_ms: w.start_ms,
            end_ms: w.end_ms,
            color: calendar
                .and_then(|c| c.color_hex.clone())
                .unwrap_or_else(|| DEFAULT_EVENT_COLOR.into()),
            response: "accepted".into(),
            is_all_day: w.all_day,
            attendees: f.guests.as_ref().map_or(0, |g| g.len() as u32),
            recurring: f.repeat.is_some(),
            conference: None,
            all_guests_declined: false,
            transparency: match f.transparency {
                Some(FormShowAs::Free) => "transparent".into(),
                _ => "opaque".into(),
            },
            visibility: match f.visibility {
                Some(FormVisibility::Public) => "public".into(),
                Some(FormVisibility::Private) => "private".into(),
                Some(FormVisibility::Confidential) => "confidential".into(),
                _ => "default".into(),
            },
        }),
    }
}

pub fn store_holds_shift(
    before_start_ms: i64,
    before_end_ms: i64,
    after_start_ms: i64,
    after_end_ms: i64,
) -> bool {
    after_start_ms != before_start_ms || after_end_ms != before_end_ms
}

pub fn landed_but_not_stored(error: &str) -> bool {
    error.contains("The event was created on Google, but OmaCal could not record it locally")
        || error.contains("The change was saved, but OmaCal could not record it locally")
}

#[derive(Debug, Clone)]
pub struct PendingEntry {
    pub token: u64,
    pub change: PendingChange,
    pub seq: Option<u64>,
    pub saved: bool,
    pub synced: bool,
    pub sync_failed: bool,
}

#[derive(Debug, Default)]
pub struct PendingQueueState {
    entries: Vec<PendingEntry>,
    next_token: u64,
    next_seq: u64,
    next_unsaved_id: i64,
}

impl PendingQueueState {
    pub fn next_unsaved_id(&mut self) -> i64 {
        self.next_unsaved_id -= 1;
        self.next_unsaved_id
    }

    pub fn changes(&self) -> Vec<PendingChange> {
        self.entries.iter().map(|e| e.change.clone()).collect()
    }

    pub fn count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| e.seq.is_some() && !e.saved)
            .count()
    }

    pub fn is_pending(&self, id: i64, start_ms: i64) -> bool {
        self.entries.iter().any(|e| locks(&e.change, id, start_ms))
    }

    pub fn hold(&mut self, change: PendingChange) -> u64 {
        self.next_token += 1;
        let token = self.next_token;
        self.entries.push(PendingEntry {
            token,
            change,
            seq: None,
            saved: false,
            synced: false,
            sync_failed: false,
        });
        token
    }

    pub fn release(&mut self, token: u64) -> bool {
        let before = self.entries.len();
        self.entries
            .retain(|e| e.token != token || e.seq.is_some());
        self.entries.len() != before
    }

    pub fn commit(&mut self, token: u64, change: PendingChange) -> u64 {
        self.next_seq += 1;
        let seq = self.next_seq;
        if let Some(entry) = self.entries.iter_mut().find(|e| e.token == token) {
            entry.change = change;
            entry.seq = Some(seq);
        } else {
            self.entries.push(PendingEntry {
                token,
                change,
                seq: Some(seq),
                saved: false,
                synced: false,
                sync_failed: false,
            });
        }
        seq
    }

    pub fn mark_saved(&mut self, token: u64, stored: bool) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.token == token) {
            entry.saved = true;
            if stored {
                entry.synced = true;
            }
        }
    }

    pub fn mark_synced(&mut self, token: u64) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.token == token) {
            entry.synced = true;
            entry.sync_failed = false;
        }
    }

    pub fn mark_sync_failed(&mut self, token: u64) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.token == token) {
            entry.sync_failed = true;
        }
    }

    pub fn remove(&mut self, token: u64) {
        self.entries.retain(|e| e.token != token);
    }

    pub fn checkpoint(&self) -> u64 {
        self.entries
            .iter()
            .filter(|e| e.synced)
            .filter_map(|e| e.seq)
            .max()
            .unwrap_or(0)
    }

    pub fn reconcile(&mut self, checkpoint: u64) -> bool {
        let before = self.entries.len();
        self.entries
            .retain(|e| !(e.synced && e.seq.unwrap_or(0) <= checkpoint));
        self.entries.len() != before
    }

    pub fn failed_sync_tokens(&self) -> Vec<u64> {
        self.entries
            .iter()
            .filter(|e| e.sync_failed)
            .map(|e| e.token)
            .collect()
    }
}

fn add_civil_days_in(ms: i64, days: i64, tz: &TimeZone) -> i64 {
    Timestamp::from_millisecond(ms)
        .ok()
        .map(|ts| ts.to_zoned(tz.clone()))
        .and_then(|z| z.checked_add(days.days()).ok())
        .map_or(ms + days * DAY_MS, |z| z.timestamp().as_millisecond())
}

fn nearest_midnight_in(ms: i64, tz: &TimeZone) -> i64 {
    let z = zoned_at(ms, tz);
    let pm = z.hour() >= 12;
    let mid = z
        .date()
        .at(0, 0, 0, 0)
        .to_zoned(tz.clone())
        .map_or(ms, |m| m.timestamp().as_millisecond());
    if pm {
        add_civil_days_in(mid, 1, tz)
    } else {
        mid
    }
}

fn apply_patch(ev: &mut UiEvent, patch: &EditPatch) {
    if let Some(ref title) = patch.title {
        ev.title = title.clone();
    }
    if let Some(ref loc) = patch.location {
        ev.location = loc.clone();
    }
    if let Some(ref color) = patch.color {
        ev.color = color.clone();
    }
    if let Some(cal_id) = patch.calendar_id {
        ev.calendar_id = cal_id;
    }
    if let Some(att) = patch.attendees {
        ev.attendees = att;
    }
    if patch.clear_conference {
        ev.conference = None;
    }
    if let Some(ref tr) = patch.transparency {
        ev.transparency = tr.clone();
    }
    if let Some(ref vis) = patch.visibility {
        ev.visibility = vis.clone();
    }
}

struct Fate {
    hidden: bool,
    moved: Option<UiEvent>,
    held: bool,
}

fn fate_in(ev: &UiEvent, changes: &[PendingChange], tz: &TimeZone) -> Fate {
    let mut hidden = false;
    let mut held = false;
    let mut moved: Option<UiEvent> = None;

    for c in changes {
        if !covers(c, ev) {
            continue;
        }
        match c {
            PendingChange::Create { .. } => {}
            PendingChange::Delete { .. } => {
                hidden = true;
                moved = None;
            }
            PendingChange::Move {
                occurrence_start_ms,
                start_ms,
                end_ms,
                ..
            } => {
                hidden = true;
                let start = ev.start_ms + (*start_ms - *occurrence_start_ms);
                let mut next = ev.clone();
                next.start_ms = start;
                next.end_ms = start + (*end_ms - *start_ms);
                moved = Some(next);
            }
            PendingChange::Edit {
                occurrence_start_ms,
                when,
                patch,
                ..
            } => {
                let Some(w) = when else {
                    held = true;
                    continue;
                };
                hidden = true;
                let (start, end) = if ev.is_all_day && w.all_day {
                    let day_shift =
                        ((w.start_ms - *occurrence_start_ms) as f64 / DAY_MS as f64).round() as i64;
                    let span_days =
                        ((w.end_ms - w.start_ms) as f64 / DAY_MS as f64).round() as i64;
                    let s = add_civil_days_in(nearest_midnight_in(ev.start_ms, tz), day_shift, tz);
                    let e = add_civil_days_in(s, span_days, tz);
                    (s, e)
                } else if ev.is_all_day == w.all_day {
                    let s = ev.start_ms + (w.start_ms - *occurrence_start_ms);
                    let e = s + (w.end_ms - w.start_ms);
                    (s, e)
                } else {
                    (w.start_ms, w.end_ms)
                };
                let mut next = ev.clone();
                apply_patch(&mut next, patch);
                next.start_ms = start;
                next.end_ms = end;
                next.is_all_day = w.all_day;
                moved = Some(next);
            }
        }
    }

    Fate {
        hidden,
        moved,
        held: held && !hidden,
    }
}

fn sift_in(
    events: &[UiEvent],
    changes: &[PendingChange],
    moved_map: &mut HashMap<(i64, i64), UiEvent>,
    tz: &TimeZone,
) -> (Vec<UiEvent>, Vec<bool>, bool) {
    let mut changed = false;
    let mut out = Vec::new();
    let mut keep = Vec::with_capacity(events.len());
    for e in events {
        let f = fate_in(e, changes, tz);
        if let Some(m) = f.moved {
            moved_map.insert((e.id, e.start_ms), m);
        }
        if f.hidden {
            changed = true;
            keep.push(false);
        } else {
            if f.held {
                changed = true;
            }
            out.push(e.clone());
            keep.push(true);
        }
    }
    (out, keep, changed)
}

fn relane_in(
    lanes: &[Lane],
    events: &[UiEvent],
    overflow: &[usize],
    changes: &[PendingChange],
    moved_map: &mut HashMap<(i64, i64), UiEvent>,
    tz: &TimeZone,
) -> (Vec<Lane>, Vec<UiEvent>, Vec<usize>) {
    let (out, keep, changed) = sift_in(events, changes, moved_map, tz);
    if !changed {
        return (lanes.to_vec(), events.to_vec(), overflow.to_vec());
    }
    let mut new_idx = vec![0usize; keep.len()];
    let mut n = 0usize;
    for (i, &k) in keep.iter().enumerate() {
        if k {
            new_idx[i] = n;
            n += 1;
        }
    }
    let new_lanes = lanes
        .iter()
        .filter(|l| keep.get(l.idx).copied().unwrap_or(false))
        .map(|l| Lane {
            idx: new_idx[l.idx],
            lane: l.lane,
            start_col: l.start_col,
            end_col: l.end_col,
            cont_left: l.cont_left,
            cont_right: l.cont_right,
        })
        .collect();
    let new_overflow = overflow
        .iter()
        .filter(|&&i| keep.get(i).copied().unwrap_or(false))
        .map(|&i| new_idx[i])
        .collect();
    (new_lanes, out, new_overflow)
}

fn extent(ev: &UiEvent, cols: &[(i64, i64)]) -> Option<(usize, usize, bool, bool)> {
    let hit: Vec<usize> = cols
        .iter()
        .enumerate()
        .filter_map(|(i, &(s, e))| (ev.start_ms < e && ev.end_ms > s).then_some(i))
        .collect();
    if hit.is_empty() {
        return None;
    }
    Some((
        hit[0],
        hit[hit.len() - 1],
        ev.start_ms < cols[0].0,
        ev.end_ms > cols[cols.len() - 1].1,
    ))
}

fn first_free_lane(lanes: &[Lane], start: usize, end: usize, cap: usize) -> Option<usize> {
    (0..cap).find(|&row| {
        lanes.iter().all(|l| {
            usize::from(l.lane) != row
                || usize::from(l.end_col) < start
                || usize::from(l.start_col) > end
        })
    })
}

fn place_lanes(
    mut lanes: Vec<Lane>,
    mut events: Vec<UiEvent>,
    mut overflow: Vec<usize>,
    arrivals: &[UiEvent],
    cols: &[(i64, i64)],
    cap: usize,
) -> (Vec<Lane>, Vec<UiEvent>, Vec<usize>) {
    for e in arrivals {
        let Some((start_col, end_col, cont_left, cont_right)) = extent(e, cols) else {
            continue;
        };
        let idx = events.len();
        events.push(e.clone());
        match first_free_lane(&lanes, start_col, end_col, cap) {
            Some(row) => lanes.push(Lane {
                idx,
                lane: row as u8,
                start_col: start_col as u16,
                end_col: end_col as u16,
                cont_left,
                cont_right,
            }),
            None => overflow.push(idx),
        }
    }
    (lanes, events, overflow)
}

const WEEK_BAND_CAP: usize = 1000;

pub fn overlay_week_in(
    week: &WeekPayload,
    changes: &[PendingChange],
    tz: &TimeZone,
) -> WeekPayload {
    if changes.is_empty() {
        return week.clone();
    }
    let mut moved: HashMap<(i64, i64), UiEvent> = HashMap::new();
    let kept: Vec<_> = week
        .days
        .iter()
        .map(|d| sift_in(&d.events, changes, &mut moved, tz))
        .collect();
    let (band_lanes, band_events, band_overflow) = relane_in(
        &week.all_day,
        &week.all_day_events,
        &week.overflow,
        changes,
        &mut moved,
        tz,
    );
    let mut arrivals: Vec<UiEvent> = moved.into_values().collect();
    for c in changes {
        if let PendingChange::Create {
            event: Some(ev), ..
        } = c
        {
            arrivals.push(ev.clone());
        }
    }

    let days: Vec<DayColumn> = week
        .days
        .iter()
        .zip(kept)
        .map(|(day, (out, keep, changed))| {
            let here: Vec<UiEvent> = arrivals
                .iter()
                .filter(|e| !e.is_all_day && e.start_ms < day.end_ms && e.end_ms > day.start_ms)
                .cloned()
                .collect();
            if !changed && here.is_empty() {
                return day.clone();
            }
            if here.is_empty() && keep.iter().all(|&k| k) {
                return DayColumn {
                    events: out,
                    ..day.clone()
                };
            }
            let mut events = out;
            events.extend(here);
            events.sort_by(|a, b| a.start_ms.cmp(&b.start_ms).then_with(|| b.end_ms.cmp(&a.end_ms)));
            let spans: Vec<Interval> = events
                .iter()
                .map(|e| Interval {
                    start_ms: e.start_ms,
                    end_ms: e.end_ms,
                })
                .collect();
            let placed = lay_out_day(&spans, day.start_ms, day.end_ms);
            DayColumn {
                start_ms: day.start_ms,
                end_ms: day.end_ms,
                events,
                placed,
            }
        })
        .collect();

    let day_cols: Vec<(i64, i64)> = week.days.iter().map(|d| (d.start_ms, d.end_ms)).collect();
    let all_day_arrivals: Vec<UiEvent> = arrivals.into_iter().filter(|e| e.is_all_day).collect();
    let (all_day, all_day_events, overflow) = place_lanes(
        band_lanes,
        band_events,
        band_overflow,
        &all_day_arrivals,
        &day_cols,
        WEEK_BAND_CAP,
    );
    WeekPayload {
        days,
        all_day,
        all_day_events,
        overflow,
    }
}

pub fn overlay_month_in(
    month: &MonthPayload,
    changes: &[PendingChange],
    tz: &TimeZone,
) -> MonthPayload {
    if changes.is_empty() {
        return month.clone();
    }
    let mut moved: HashMap<(i64, i64), UiEvent> = HashMap::new();
    let mut kept_rows = Vec::with_capacity(month.rows.len());
    let mut bar_rows = Vec::with_capacity(month.rows.len());
    for row in &month.rows {
        let cells: Vec<_> = row
            .cells
            .iter()
            .map(|c| sift_in(&c.timed, changes, &mut moved, tz))
            .collect();
        kept_rows.push(cells);
        bar_rows.push(relane_in(
            &row.bars,
            &row.bar_events,
            &row.bar_overflow,
            changes,
            &mut moved,
            tz,
        ));
    }

    let mut arrivals: Vec<UiEvent> = moved.into_values().collect();
    for c in changes {
        if let PendingChange::Create {
            event: Some(ev), ..
        } = c
        {
            arrivals.push(ev.clone());
        }
    }
    let lines: Vec<UiEvent> = arrivals.iter().filter(|e| !e.is_all_day).cloned().collect();
    let spans: Vec<UiEvent> = arrivals.into_iter().filter(|e| e.is_all_day).collect();

    let rows = month
        .rows
        .iter()
        .zip(kept_rows.into_iter().zip(bar_rows))
        .map(|(row, (kept_cells, (bl, be, bo)))| {
            let first = row.cells[0].start_ms;
            let cells = row
                .cells
                .iter()
                .zip(kept_cells)
                .enumerate()
                .map(|(c_idx, (cell, (out, _keep, changed)))| {
                    let here: Vec<UiEvent> = lines
                        .iter()
                        .filter(|e| {
                            (e.start_ms >= cell.start_ms && e.start_ms < cell.end_ms)
                                || (c_idx == 0 && e.start_ms < first && e.end_ms > first)
                        })
                        .cloned()
                        .collect();
                    if !changed && here.is_empty() {
                        return cell.clone();
                    }
                    let mut timed = out;
                    timed.extend(here);
                    timed.sort_by(|a, b| {
                        a.start_ms.cmp(&b.start_ms).then_with(|| b.end_ms.cmp(&a.end_ms))
                    });
                    crate::backend::commands::MonthCell {
                        timed,
                        ..cell.clone()
                    }
                })
                .collect();
            let cols: Vec<(i64, i64)> = row.cells.iter().map(|c| (c.start_ms, c.end_ms)).collect();
            let (bars, bar_events, bar_overflow) =
                place_lanes(bl, be, bo, &spans, &cols, month.lane_cap as usize);
            crate::backend::commands::MonthRow {
                cells,
                bars,
                bar_events,
                bar_overflow,
            }
        })
        .collect();

    MonthPayload {
        rows,
        ..month.clone()
    }
}

pub fn overlay_big_year_in(
    big: &BigYearPayload,
    changes: &[PendingChange],
    tz: &TimeZone,
) -> BigYearPayload {
    if changes.is_empty() {
        return big.clone();
    }
    let mut moved: HashMap<(i64, i64), UiEvent> = HashMap::new();
    let kept: Vec<_> = big
        .rows
        .iter()
        .map(|r| {
            relane_in(
                &r.pills,
                &r.pill_events,
                &r.overflow,
                changes,
                &mut moved,
                tz,
            )
        })
        .collect();
    let mut spans: Vec<UiEvent> = moved
        .into_values()
        .filter(|e| e.is_all_day)
        .collect();
    for c in changes {
        if let PendingChange::Create {
            event: Some(ev), ..
        } = c
        {
            if ev.is_all_day {
                spans.push(ev.clone());
            }
        }
    }

    let rows = big
        .rows
        .iter()
        .zip(kept)
        .map(|(row, (pl, pe, po))| {
            let cols: Vec<(i64, i64)> = row
                .days
                .iter()
                .map(|d| (d.start_ms, add_civil_days_in(d.start_ms, 1, tz)))
                .collect();
            let (pills, pill_events, overflow) =
                place_lanes(pl, pe, po, &spans, &cols, big.lane_cap as usize);
            crate::backend::commands::RibbonRow {
                days: row.days.clone(),
                pills,
                pill_events,
                overflow,
            }
        })
        .collect();

    BigYearPayload {
        rows,
        ..big.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guest_rules_and_mailable_count() {
        let utc = TimeZone::UTC;
        assert!(is_address("ana@example.com"));
        assert!(!is_address("ana@localhost"));
        assert!(is_calendar_address("urn:uuid:12345678"));
        assert!(!is_calendar_address("justwords"));

        let g1 = add_guest(&[], "Ana@Example.com", None).unwrap();
        assert!(add_guest(&g1, "ana@example.com", None).is_none());
        let g2 = add_guest(&g1, "bob@example.com", Some("Bob")).unwrap();
        assert_eq!(g2.len(), 2);
        assert!(!removable_guest("ANA@example.com", Some("ana@example.com")));
        assert!(removable_guest("bob@example.com", Some("ana@example.com")));

        let mut init = blank_value_in(0, Some(1), None, Some(60), &utc);
        init.is_edit = true;
        init.self_email = Some("me@example.com".into());
        init.guests = vec![
            Guest { email: "me@example.com".into(), optional: false, display_name: None },
            Guest { email: "removed@example.com".into(), optional: false, display_name: None },
        ];
        let mut cur = init.clone();
        cur.guests = vec![Guest { email: "me@example.com".into(), optional: false, display_name: None }];
        // Union still counts removed guest, excludes self
        assert_eq!(mailable_guests(&cur, &init), 1);
    }

    #[test]
    fn dst_skipped_and_ambiguous_times_and_rule_in_words() {
        let ny = TimeZone::get("America/New_York").unwrap();
        // 2026-03-08 02:30 is skipped in America/New_York
        assert!(skipped_local_time_in("2026-03-08", "02:30", &ny));
        assert!(!skipped_local_time_in("2026-03-08", "03:30", &ny));
        // 2026-11-01 01:30 happens twice in America/New_York
        assert!(ambiguous_local_time_in("2026-11-01", "01:30", &ny));

        assert_eq!(
            rule_in_words(Some("RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,FR;COUNT=4"), DateFormat::Iso),
            "Every 2 weeks on Monday and Friday, 4 times"
        );
        assert_eq!(
            rule_in_words(
                Some("RRULE:FREQ=MONTHLY;BYDAY=3WE\nEXDATE;TZID=UTC:20260916T090000,20261021T090000"),
                DateFormat::Iso
            ),
            "Monthly on the third Wednesday, except 2 dates"
        );
        // Unknown part falls back verbatim
        assert_eq!(
            rule_in_words(Some("RRULE:FREQ=MONTHLY;BYMONTHDAY=15;BYSETPOS=1"), DateFormat::Iso),
            "RRULE:FREQ=MONTHLY;BYMONTHDAY=15;BYSETPOS=1"
        );
    }

    #[test]
    fn organizer_owndecline_and_pending_queue() {
        assert!(is_machine_address("c_abc123@group.calendar.google.com"));
        assert!(!is_machine_address("notgroup.calendar.google.com.evil.com"));
        assert_eq!(human_organizer_email(Some("c_1@group.calendar.google.com")), None);
        assert_eq!(guest_role_suffix(true, true), " (you, organizer)");

        let mut q = PendingQueueState::default();
        let tok = q.hold(PendingChange::Delete {
            id: 5,
            occurrence_start_ms: 1000,
            scope: Scope::This,
        });
        assert_eq!(q.count(), 0);
        assert!(q.is_pending(5, 1000));
        let seq = q.commit(
            tok,
            PendingChange::Delete {
                id: 5,
                occurrence_start_ms: 1000,
                scope: Scope::This,
            },
        );
        assert_eq!(seq, 1);
        assert_eq!(q.count(), 1);
        q.mark_saved(tok, true);
        assert_eq!(q.count(), 0);
        let cp = q.checkpoint();
        assert_eq!(cp, 1);
        assert!(q.reconcile(cp));
        assert!(!q.is_pending(5, 1000));
    }
}
