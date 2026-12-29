use jiff::tz::TimeZone;
use jiff::Timestamp;

use omacal_store::CalendarRow;
use crate::backend::hidden::HiddenEvent;
use crate::backend::import::Planned;
use crate::backend::settings::{CalendarGroup, DateFormat, TemperatureUnit, TimeFormat};
use crate::backend::weather::{LocationSource, WeatherReport};

// ---------------------------------------------------------------------------
// ink.rs — WCAG contrast & foreground ink selection
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForegroundInk {
    OnLight,
    OnDark,
    OnTheme,
}

const LUMINANCE_PIVOT: f64 = 0.179;

pub fn srgb_to_linear(byte: u8) -> f64 {
    let s = f64::from(byte) / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

pub fn linear_to_srgb_byte(linear: f64) -> u8 {
    let clamped = linear.clamp(0.0, 1.0);
    let encoded = if clamped <= 0.003_130_8 {
        12.92 * clamped
    } else {
        1.055 * clamped.powf(1.0 / 2.4) - 0.055
    };
    (encoded * 255.0).round().clamp(0.0, 255.0) as u8
}

pub fn parse_hex_rgb(color: &str) -> Option<[u8; 3]> {
    let trimmed = color.trim();
    let h = trimmed.strip_prefix('#')?;
    if h.len() == 3 && h.bytes().all(|b| b.is_ascii_hexdigit()) {
        let mut out = [0u8; 3];
        for (i, slot) in out.iter_mut().enumerate() {
            let d = u8::from_str_radix(&h[i..i + 1], 16).ok()?;
            *slot = d * 17;
        }
        Some(out)
    } else if h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some([
            u8::from_str_radix(&h[0..2], 16).ok()?,
            u8::from_str_radix(&h[2..4], 16).ok()?,
            u8::from_str_radix(&h[4..6], 16).ok()?,
        ])
    } else {
        None
    }
}

pub fn relative_luminance(rgb: [u8; 3]) -> f64 {
    0.2126 * srgb_to_linear(rgb[0])
        + 0.7152 * srgb_to_linear(rgb[1])
        + 0.0722 * srgb_to_linear(rgb[2])
}

pub fn contrast_ratio(a: [u8; 3], b: [u8; 3]) -> f64 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

pub fn foreground_for(color: &str) -> ForegroundInk {
    let Some(rgb) = parse_hex_rgb(color) else {
        return ForegroundInk::OnTheme;
    };
    if relative_luminance(rgb) > LUMINANCE_PIVOT {
        ForegroundInk::OnLight
    } else {
        ForegroundInk::OnDark
    }
}

// ---------------------------------------------------------------------------
// timefmt.rs — Clock, gutter, second-zone & input clock parsing
// ---------------------------------------------------------------------------

fn dial_hour(hour24: i8) -> i8 {
    let rem = hour24.rem_euclid(12);
    if rem == 0 {
        12
    } else {
        rem
    }
}

pub fn zoned_at(ms: i64, tz: &TimeZone) -> jiff::Zoned {
    Timestamp::from_millisecond(ms)
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_zoned(tz.clone())
}

pub fn format_clock_in(ms: i64, format: TimeFormat, tz: &TimeZone) -> String {
    let z = zoned_at(ms, tz);
    let h = z.hour();
    let m = z.minute();
    match format {
        TimeFormat::H12 => {
            let suffix = if h < 12 { "AM" } else { "PM" };
            format!("{}:{:02} {}", dial_hour(h), m, suffix)
        }
        TimeFormat::H24 => format!("{h:02}:{m:02}"),
    }
}

pub fn gutter_label(hour24: u8, format: TimeFormat) -> String {
    let h = (hour24 % 24) as i8;
    match format {
        TimeFormat::H12 => format!("{}{}", dial_hour(h), if h < 12 { "a" } else { "p" }),
        TimeFormat::H24 => format!("{h:02}"),
    }
}

pub fn zone_parts(ms: i64, tz_name: &str) -> Option<(u8, u8)> {
    let tz = TimeZone::get(tz_name).ok()?;
    let z = Timestamp::from_millisecond(ms).ok()?.to_zoned(tz);
    Some((z.hour() as u8, z.minute() as u8))
}

pub fn zone_clock(ms: i64, tz_name: &str, format: TimeFormat) -> String {
    let Some((h, m)) = zone_parts(ms, tz_name) else {
        return String::new();
    };
    match format {
        TimeFormat::H12 => {
            let suffix = if h < 12 { "AM" } else { "PM" };
            format!("{}:{:02} {suffix}", dial_hour(h as i8), m)
        }
        TimeFormat::H24 => format!("{h:02}:{m:02}"),
    }
}

pub fn zone_gutter_label(ms: i64, tz_name: &str, format: TimeFormat) -> String {
    let Some((h, m)) = zone_parts(ms, tz_name) else {
        return String::new();
    };
    let min = if m == 0 {
        String::new()
    } else {
        format!(":{m:02}")
    };
    match format {
        TimeFormat::H12 => {
            let suffix = if h < 12 { "a" } else { "p" };
            format!("{}{min}{suffix}", dial_hour(h as i8))
        }
        TimeFormat::H24 => format!("{h:02}{min}"),
    }
}

pub fn zone_abbrev(tz_name: &str, at_ms: i64) -> String {
    let city = || {
        tz_name
            .rsplit('/')
            .next()
            .unwrap_or(tz_name)
            .replace('_', " ")
    };
    let Ok(tz) = TimeZone::get(tz_name) else {
        return city();
    };
    let Ok(ts) = Timestamp::from_millisecond(at_ms) else {
        return city();
    };
    let z = ts.to_zoned(tz);
    if let Ok(abbrev) = jiff::fmt::strtime::format("%Z", &z) {
        if abbrev.len() >= 2 && abbrev.len() <= 5 && abbrev.bytes().all(|b| b.is_ascii_uppercase())
        {
            return abbrev;
        }
    }
    city()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecondClock {
    pub start: String,
    pub end: String,
    pub label: String,
}

pub fn second_clock_in(
    start_ms: i64,
    end_ms: i64,
    second_tz: Option<&str>,
    format: TimeFormat,
    primary_tz: &TimeZone,
) -> Option<SecondClock> {
    let tz_name = second_tz?;
    let tz = TimeZone::get(tz_name).ok()?;
    let there = Timestamp::from_millisecond(start_ms).ok()?.to_zoned(tz);
    let here = zoned_at(start_ms, primary_tz);
    let same_day = there.date() == here.date();
    if same_day && there.hour() == here.hour() && there.minute() == here.minute() {
        return None;
    }
    let prefix = if same_day {
        String::new()
    } else {
        format!("{} ", short_weekday(there.weekday()))
    };
    Some(SecondClock {
        start: format!("{prefix}{}", zone_clock(start_ms, tz_name, format)),
        end: zone_clock(end_ms, tz_name, format),
        label: zone_abbrev(tz_name, start_ms),
    })
}

pub fn display_clock(hhmm: &str, format: TimeFormat) -> String {
    let Some((hh, mm)) = hhmm.split_once(':') else {
        return hhmm.to_string();
    };
    if hh.len() != 2 || mm.len() != 2 || format == TimeFormat::H24 {
        return hhmm.to_string();
    }
    let Ok(h) = hh.parse::<i8>() else {
        return hhmm.to_string();
    };
    if !(0..=23).contains(&h) || mm.parse::<u8>().is_err() {
        return hhmm.to_string();
    }
    format!("{}:{} {}", dial_hour(h), mm, if h < 12 { "AM" } else { "PM" })
}

pub fn parse_clock(text: &str) -> Option<String> {
    let s = text.trim();
    if s.is_empty() {
        return None;
    }
    let mut suffix: Option<char> = None;
    let body = if let Some(b) = s.strip_suffix(|c: char| matches!(c, 'm' | 'M')) {
        let b = b.trim_end_matches(['.', ' ']);
        let last = b.chars().last()?;
        if matches!(last, 'a' | 'A' | 'p' | 'P') {
            suffix = Some(last.to_ascii_lowercase());
            b[..b.len() - 1].trim_end()
        } else {
            return None;
        }
    } else {
        let b = s.trim_end_matches('.');
        if let Some(last) = b.chars().last() {
            if matches!(last, 'a' | 'A' | 'p' | 'P') {
                suffix = Some(last.to_ascii_lowercase());
                b[..b.len() - 1].trim_end()
            } else {
                s
            }
        } else {
            s
        }
    };

    let (h_str, m_str) = if let Some((l, r)) = body.split_once(':').or_else(|| body.split_once('.')) {
        if r.len() != 2 || !r.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        (l, Some(r))
    } else {
        (body, None)
    };
    if h_str.is_empty() || h_str.len() > 2 || !h_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut h = h_str.parse::<u8>().ok()?;
    let min = match m_str {
        Some(m) => m.parse::<u8>().ok()?,
        None => 0,
    };
    if min > 59 {
        return None;
    }
    if let Some(suf) = suffix {
        if !(1..=12).contains(&h) {
            return None;
        }
        h = match (suf, h) {
            ('a', 12) => 0,
            ('a', x) => x,
            ('p', 12) => 12,
            ('p', x) => x + 12,
            _ => unreachable!(),
        };
    } else if h > 23 {
        return None;
    }
    Some(format!("{h:02}:{min:02}"))
}

// ---------------------------------------------------------------------------
// datefmt.rs
// ---------------------------------------------------------------------------

pub const DATE_FORMATS: [(DateFormat, &str); 6] = [
    (DateFormat::Locale, "System default"),
    (DateFormat::LongMdy, "Sep 7, 2026"),
    (DateFormat::LongDmy, "7 Sep 2026"),
    (DateFormat::Mdy, "09/07/2026"),
    (DateFormat::Dmy, "07/09/2026"),
    (DateFormat::Iso, "2026-09-07"),
];

pub fn short_weekday(w: jiff::civil::Weekday) -> &'static str {
    match w {
        jiff::civil::Weekday::Sunday => "Sun",
        jiff::civil::Weekday::Monday => "Mon",
        jiff::civil::Weekday::Tuesday => "Tue",
        jiff::civil::Weekday::Wednesday => "Wed",
        jiff::civil::Weekday::Thursday => "Thu",
        jiff::civil::Weekday::Friday => "Fri",
        jiff::civil::Weekday::Saturday => "Sat",
    }
}

pub fn long_weekday(w: jiff::civil::Weekday) -> &'static str {
    match w {
        jiff::civil::Weekday::Sunday => "Sunday",
        jiff::civil::Weekday::Monday => "Monday",
        jiff::civil::Weekday::Tuesday => "Tuesday",
        jiff::civil::Weekday::Wednesday => "Wednesday",
        jiff::civil::Weekday::Thursday => "Thursday",
        jiff::civil::Weekday::Friday => "Friday",
        jiff::civil::Weekday::Saturday => "Saturday",
    }
}

pub fn short_month(month: i8) -> &'static str {
    match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        12 => "Dec",
        _ => "",
    }
}

pub fn long_month(month: i8) -> &'static str {
    match month {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        12 => "December",
        _ => "",
    }
}

pub fn format_date_in(ms: i64, format: DateFormat, tz: &TimeZone) -> String {
    let date = zoned_at(ms, tz).date();
    match format {
        DateFormat::Locale => format!(
            "{} {}, {}",
            short_month(date.month()),
            date.day(),
            date.year()
        ),
        _ => format.display(date),
    }
}

pub fn format_date_with_weekday(ms: i64, format: DateFormat, tz: &TimeZone) -> String {
    let date = zoned_at(ms, tz).date();
    match format {
        DateFormat::Locale => format!(
            "{}, {} {}, {}",
            short_weekday(date.weekday()),
            short_month(date.month()),
            date.day(),
            date.year()
        ),
        _ => format.display(date),
    }
}

// ---------------------------------------------------------------------------
// reminders.rs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReminderUnit {
    Minutes,
    Hours,
    Days,
    Weeks,
}

impl ReminderUnit {
    pub const fn minutes(self) -> i64 {
        match self {
            Self::Minutes => 1,
            Self::Hours => 60,
            Self::Days => 1440,
            Self::Weeks => 10_080,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Minutes => "minutes",
            Self::Hours => "hours",
            Self::Days => "days",
            Self::Weeks => "weeks",
        }
    }
}

pub fn reminder_unit_of(minutes: i64) -> ReminderUnit {
    for unit in [
        ReminderUnit::Weeks,
        ReminderUnit::Days,
        ReminderUnit::Hours,
    ] {
        if minutes > 0 && minutes % unit.minutes() == 0 {
            return unit;
        }
    }
    ReminderUnit::Minutes
}

pub fn reminder_amount_of(minutes: i64) -> i64 {
    minutes / reminder_unit_of(minutes).minutes()
}

pub const fn reminder_max(unit: ReminderUnit) -> i64 {
    40_320 / unit.minutes()
}

// ---------------------------------------------------------------------------
// temperature.rs & weather.ts
// ---------------------------------------------------------------------------

pub fn format_temp(celsius: f64, unit: TemperatureUnit) -> String {
    let value = match unit {
        TemperatureUnit::Fahrenheit => celsius * (9.0 / 5.0) + 32.0,
        TemperatureUnit::Celsius => celsius,
    };
    format!("{}", value.round() as i64)
}

pub fn format_wind(kmh: f64, unit: TemperatureUnit) -> String {
    match unit {
        TemperatureUnit::Fahrenheit => format!("{} mph", (kmh / 1.609_344).round() as i64),
        TemperatureUnit::Celsius => format!("{} km/h", kmh.round() as i64),
    }
}

pub const WEATHER_STALE_AFTER_MS: i64 = 6 * 3_600_000;

pub fn weather_freshness(fetched_at: Option<i64>, now_ms: i64) -> (String, bool) {
    let Some(fetched) = fetched_at.filter(|&t| t <= now_ms) else {
        return ("Updated at an unknown time".into(), true);
    };
    let age = now_ms - fetched;
    let stale = age >= WEATHER_STALE_AFTER_MS;
    let minutes = age / 60_000;
    let label = if minutes < 2 {
        "Updated just now".into()
    } else if minutes < 60 {
        format!("Updated {minutes} minutes ago")
    } else if minutes < 24 * 60 {
        let h = minutes / 60;
        format!("Updated {h} hour{} ago", if h == 1 { "" } else { "s" })
    } else {
        let d = minutes / (24 * 60);
        format!("Updated {d} day{} ago", if d == 1 { "" } else { "s" })
    };
    (label, stale)
}

pub fn weather_source_line(source: Option<LocationSource>) -> &'static str {
    match source {
        Some(LocationSource::Configured) => "set in the bar's weather panel",
        Some(LocationSource::Settings) => "set in OmaCal's settings",
        Some(LocationSource::Country) => {
            "only the country is known from your connection — set your city in Settings"
        }
        Some(LocationSource::Demo) => "demo data",
        Some(LocationSource::Detected) | None => {
            "from your connection's location, which may be a city off"
        }
    }
}

pub fn weather_date_key_in(ms: i64, tz: &TimeZone) -> String {
    zoned_at(ms, tz).date().to_string()
}

pub fn weather_by_date(
    report: Option<&WeatherReport>,
) -> std::collections::HashMap<String, crate::backend::weather::DayWeather> {
    report
        .map(|r| {
            r.days
                .iter()
                .map(|d| (d.date.clone(), d.clone()))
                .collect()
        })
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// timezone-search.ts
// ---------------------------------------------------------------------------

fn normalize_tz_query(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

pub fn matching_timezones(zones: &[String], query: &str) -> Vec<String> {
    let q_full = normalize_tz_query(query);
    let q = q_full.chars().take(100).collect::<String>();
    if q.is_empty() {
        return zones.to_vec();
    }
    let q_bytes = q.as_bytes();

    let score = |zone: &str| -> Option<f64> {
        let city = normalize_tz_query(zone.rsplit('/').next().unwrap_or(zone));
        let full = normalize_tz_query(zone);
        if city == q || full == q {
            return Some(0.0);
        }
        if city.starts_with(&q) {
            return Some(1.0);
        }
        if city.contains(&q) {
            return Some(2.0);
        }
        if full.contains(&q) {
            return Some(3.0);
        }
        let mut qi = 0;
        for b in full.bytes() {
            if qi < q_bytes.len() && b == q_bytes[qi] {
                qi += 1;
            }
        }
        if qi == q_bytes.len() {
            return Some(4.0 + (full.len() - q.len()) as f64 / 100.0);
        }
        if q_bytes.len() < 4 {
            return None;
        }
        let city_bytes = city.as_bytes();
        let mut prev: Vec<usize> = (0..=q_bytes.len()).collect();
        for (j, &cb) in city_bytes.iter().enumerate() {
            let mut next = Vec::with_capacity(q_bytes.len() + 1);
            next.push(j + 1);
            for (k, &qb) in q_bytes.iter().enumerate() {
                let cost = usize::from(cb != qb);
                let val = (next[k] + 1).min(prev[k + 1] + 1).min(prev[k] + cost);
                next.push(val);
            }
            prev = next;
        }
        let dist = prev[q_bytes.len()];
        (dist <= 2).then_some(6.0 + dist as f64)
    };

    let mut ranked: Vec<(f64, &String)> = zones
        .iter()
        .filter_map(|z| score(z).map(|r| (r, z)))
        .collect();
    ranked.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.cmp(b.1))
    });
    ranked.into_iter().map(|(_, z)| z.clone()).collect()
}

// ---------------------------------------------------------------------------
// calendargroups.ts & calendars.ts
// ---------------------------------------------------------------------------

pub const GROUP_SHORTCUTS: usize = 9;

pub fn shown_ids(cals: &[CalendarRow]) -> Vec<i64> {
    let mut ids: Vec<i64> = cals
        .iter()
        .filter(|c| c.sync_enabled && c.selected)
        .map(|c| c.id)
        .collect();
    ids.sort_unstable();
    ids
}

pub fn live_ids(group: &CalendarGroup, cals: &[CalendarRow]) -> Vec<i64> {
    let known: std::collections::HashSet<i64> = cals
        .iter()
        .filter(|c| c.sync_enabled)
        .map(|c| c.id)
        .collect();
    let mut ids: Vec<i64> = group
        .calendar_ids
        .iter()
        .copied()
        .filter(|id| known.contains(id))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

pub fn active_group_index(groups: &[CalendarGroup], cals: &[CalendarRow]) -> Option<usize> {
    let shown = shown_ids(cals);
    groups.iter().position(|g| {
        let ids = live_ids(g, cals);
        !ids.is_empty() && ids == shown
    })
}

pub fn group_index_for_digit_char(digit_key: &str) -> Option<usize> {
    let d = digit_key.strip_prefix("Digit").unwrap_or(digit_key);
    let n = d.parse::<usize>().ok()?;
    (1..=GROUP_SHORTCUTS).contains(&n).then_some(n - 1)
}

pub fn group_chord_label(i: usize) -> Option<String> {
    (i < GROUP_SHORTCUTS).then(|| {
        let prefix = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" };
        format!("{prefix}{}", i + 1)
    })
}

pub fn apply_group_refusal(group: &CalendarGroup, cals: &[CalendarRow]) -> Option<&'static str> {
    if !group.calendar_ids.is_empty() && live_ids(group, cals).is_empty() {
        Some("This group\u{2019}s calendars are gone. Update or delete it.")
    } else {
        None
    }
}

pub fn writable_calendars(cals: &[CalendarRow]) -> Vec<&CalendarRow> {
    cals.iter()
        .filter(|c| {
            c.supports_events && (c.access_role == "owner" || c.access_role == "writer")
        })
        .collect()
}

pub fn offerable_calendar_id(wanted: Option<i64>, cals: &[CalendarRow]) -> Option<i64> {
    let offers = writable_calendars(cals);
    if let Some(w) = wanted {
        if offers.iter().any(|c| c.id == w) {
            return Some(w);
        }
    }
    offers.first().map(|c| c.id)
}

pub fn calendar_color(id: Option<i64>, cals: &[CalendarRow]) -> Option<&str> {
    let target = id?;
    cals.iter()
        .find(|c| c.id == target)
        .and_then(|c| c.color_hex.as_deref())
}

#[derive(Debug, Clone)]
pub struct AccountCalendarGroup {
    pub id: i64,
    pub label: String,
    pub calendars: Vec<CalendarRow>,
}

pub fn calendars_by_account(cals: &[CalendarRow]) -> Vec<AccountCalendarGroup> {
    let mut groups: Vec<AccountCalendarGroup> = Vec::new();
    for c in cals {
        if let Some(existing) = groups.iter_mut().find(|g| g.id == c.account_id) {
            existing.calendars.push(c.clone());
        } else {
            let label = if c.provider == "local" {
                "On this device".to_string()
            } else {
                let provider = match c.provider.as_str() {
                    "google" => "Google",
                    "caldav" => "CalDAV",
                    "webcal" => "WebCal",
                    other => other,
                };
                format!("{provider} · {}", c.account_email)
            };
            groups.push(AccountCalendarGroup {
                id: c.account_id,
                label,
                calendars: vec![c.clone()],
            });
        }
    }
    groups
}

// ---------------------------------------------------------------------------
// hidden.ts, importics.ts, status.ts, accounts.ts
// ---------------------------------------------------------------------------

pub fn can_hide_event(is_organizer: bool, has_self_attendee: bool) -> bool {
    !is_organizer && has_self_attendee
}

#[allow(dead_code)]
pub(crate) fn hidden_when_in(h: &HiddenEvent, clock: TimeFormat, tz: &TimeZone) -> String {
    let when = if let Some(ref start_date) = h.start_date {
        if let Ok(d) = start_date.parse::<jiff::civil::Date>() {
            format!(
                "{}, {} {}, {}",
                short_weekday(d.weekday()),
                short_month(d.month()),
                d.day(),
                d.year()
            )
        } else {
            start_date.clone()
        }
    } else {
        let d = zoned_at(h.start_ms, tz).date();
        format!(
            "{}, {} {}, {}, {}",
            short_weekday(d.weekday()),
            short_month(d.month()),
            d.day(),
            d.year(),
            format_clock_in(h.start_ms, clock, tz)
        )
    };
    if h.repeats {
        format!("Repeats, from {when}")
    } else {
        when
    }
}

pub fn plan_summary(plan: &[Planned]) -> String {
    let mut importing = 0usize;
    let mut skipped = 0usize;
    let mut guests = 0usize;
    for p in plan {
        match p {
            Planned::Import { dropped_guests, .. } => {
                importing += 1;
                guests += *dropped_guests;
            }
            Planned::Skip { .. } => {
                skipped += 1;
            }
        }
    }
    let mut s = format!(
        "{importing} event{} to import, {skipped} skipped",
        if importing == 1 { "" } else { "s" }
    );
    if guests > 0 {
        s.push_str(&format!(
            ", {guests} guest {} left behind",
            if guests == 1 { "entry" } else { "entries" }
        ));
    }
    s
}

pub fn file_name(path: &str) -> &str {
    path.split(['/', '\\'])
        .rfind(|s| !s.is_empty())
        .unwrap_or(path)
}

pub fn is_ics(path: &str) -> bool {
    let t = path.trim();
    t.len() >= 4 && t[t.len() - 4..].eq_ignore_ascii_case(".ics")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncState {
    Syncing,
    Failed,
    Never,
    Synced,
}

pub fn sync_light(
    connected: bool,
    busy: bool,
    error: Option<&str>,
    reauth: bool,
    last_sync_ms: Option<i64>,
    now_ms: i64,
) -> (SyncState, String) {
    if busy {
        return (SyncState::Syncing, "Syncing now".into());
    }
    if let Some(err) = error {
        return (SyncState::Failed, format!("Something went wrong: {err}"));
    }
    if reauth {
        return (
            SyncState::Failed,
            "An account needs to be reconnected".into(),
        );
    }
    if !connected {
        return (SyncState::Never, "Not signed in".into());
    }
    match last_sync_ms {
        None => (SyncState::Never, "Not synced yet".into()),
        Some(ts) => (SyncState::Synced, format!("Synced {}", relative_time(Some(ts), now_ms))),
    }
}

pub fn relative_time(ms: Option<i64>, now_ms: i64) -> String {
    let Some(ms) = ms else {
        return "never".into();
    };
    let s = ((now_ms - ms) / 1000).max(0);
    if s < 60 {
        "just now".into()
    } else if s < 3600 {
        format!("{} min ago", s / 60)
    } else if s < 86400 {
        format!("{} h ago", s / 3600)
    } else {
        format!("{} d ago", s / 86400)
    }
}

pub fn reauth_message(emails: &[String]) -> String {
    format!(
        "Google sign-in for {} is no longer valid. Reconnect to resume syncing.",
        emails.join(", ")
    )
}

pub fn caldav_reauth_message(emails: &[String]) -> String {
    format!(
        "The calendar server rejected the password for {}. Enter it again in Settings → Accounts to resume syncing.",
        emails.join(", ")
    )
}

pub fn tz_change_message(new_zone: &str, shown_zone: &str) -> String {
    format!(
        "This machine moved to {new_zone}, but times are still shown in {shown_zone}. Restart OmaCal to catch up."
    )
}

pub fn replaced_server(
    accounts: &[crate::backend::accounts::AccountVm],
    email: &str,
    server_url: &str,
) -> Option<String> {
    let host_of = |url: &str| -> Option<String> {
        let trimmed = url.trim();
        let after_scheme = trimmed
            .strip_prefix("https://")
            .or_else(|| trimmed.strip_prefix("http://"))?;
        let authority = after_scheme.split(['/', '?', '#']).next()?;
        let host = authority
            .rsplit_once('@')
            .map_or(authority, |(_, h)| h)
            .split(':')
            .next()?;
        (!host.is_empty()).then(|| host.to_ascii_lowercase())
    };
    let site_of = |host: &str| -> String {
        let parts: Vec<&str> = host.split('.').collect();
        if parts.len() >= 2 {
            format!("{}.{}", parts[parts.len() - 2], parts[parts.len() - 1])
        } else {
            host.to_string()
        }
    };
    let row = accounts
        .iter()
        .find(|a| a.provider == "caldav" && a.email == email.trim())?;
    let was = host_of(row.server_url.as_deref()?)?;
    let now = host_of(server_url)?;
    (site_of(&was) != site_of(&now)).then_some(was)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ink_wcag_pivot_and_green_vs_blue() {
        assert_eq!(foreground_for("#ffffff"), ForegroundInk::OnLight);
        assert_eq!(foreground_for("#000000"), ForegroundInk::OnDark);
        assert_eq!(foreground_for("#767676"), ForegroundInk::OnLight);
        assert_eq!(foreground_for("#757575"), ForegroundInk::OnDark);
        assert_eq!(foreground_for("#f6bf26"), ForegroundInk::OnLight);
        assert_eq!(foreground_for("#33b679"), ForegroundInk::OnLight);
        assert_eq!(foreground_for("#3f51b5"), ForegroundInk::OnDark);
        assert_eq!(foreground_for("#0b8043"), ForegroundInk::OnDark);
        assert_eq!(foreground_for("#fff"), ForegroundInk::OnLight);
        assert_eq!(foreground_for("#00ff00"), ForegroundInk::OnLight);
        assert_eq!(foreground_for("#0000ff"), ForegroundInk::OnDark);
        assert_eq!(foreground_for("rgb(1,2,3)"), ForegroundInk::OnTheme);
        assert_eq!(foreground_for("#12345"), ForegroundInk::OnTheme);
        assert_eq!(foreground_for(""), ForegroundInk::OnTheme);
    }

    #[test]
    fn time_formatting_and_parsing() {
        let utc = TimeZone::UTC;
        let ms = jiff::civil::date(2026, 9, 7)
            .at(13, 30, 0, 0)
            .to_zoned(utc.clone())
            .unwrap()
            .timestamp()
            .as_millisecond();
        assert_eq!(format_clock_in(ms, TimeFormat::H24, &utc), "13:30");
        assert_eq!(format_clock_in(ms, TimeFormat::H12, &utc), "1:30 PM");
        assert_eq!(gutter_label(0, TimeFormat::H12), "12a");
        assert_eq!(gutter_label(12, TimeFormat::H12), "12p");
        assert_eq!(gutter_label(9, TimeFormat::H24), "09");
        assert_eq!(display_clock("00:05", TimeFormat::H12), "12:05 AM");
        assert_eq!(display_clock("13:45", TimeFormat::H12), "1:45 PM");
        assert_eq!(display_clock("13:45", TimeFormat::H24), "13:45");

        assert_eq!(parse_clock("9").as_deref(), Some("09:00"));
        assert_eq!(parse_clock("9:30 pm").as_deref(), Some("21:30"));
        assert_eq!(parse_clock("12am").as_deref(), Some("00:00"));
        assert_eq!(parse_clock("12pm").as_deref(), Some("12:00"));
        assert_eq!(parse_clock("9:5"), None);
        assert_eq!(parse_clock("25:00"), None);
        assert_eq!(zone_gutter_label(ms, "Asia/Kolkata", TimeFormat::H24), "19");
        assert_eq!(
            zone_gutter_label(ms + 30 * 60_000, "Asia/Kolkata", TimeFormat::H24),
            "19:30"
        );
    }

    #[test]
    fn temperature_and_reminders_and_tz_search() {
        assert_eq!(format_temp(31.6, TemperatureUnit::Celsius), "32");
        assert_eq!(format_temp(31.6, TemperatureUnit::Fahrenheit), "89");
        assert_eq!(format_wind(100.0, TemperatureUnit::Celsius), "100 km/h");
        assert_eq!(format_wind(160.9344, TemperatureUnit::Fahrenheit), "100 mph");

        assert_eq!(reminder_unit_of(0), ReminderUnit::Minutes);
        assert_eq!(reminder_unit_of(90), ReminderUnit::Minutes);
        assert_eq!(reminder_unit_of(120), ReminderUnit::Hours);
        assert_eq!(reminder_amount_of(120), 2);
        assert_eq!(reminder_unit_of(1440), ReminderUnit::Days);
        assert_eq!(reminder_unit_of(10_080), ReminderUnit::Weeks);
        assert_eq!(reminder_max(ReminderUnit::Weeks), 4);

        let zones = vec![
            "Europe/Sofia".into(),
            "America/New_York".into(),
            "Asia/Tokyo".into(),
        ];
        assert_eq!(matching_timezones(&zones, "sofia"), vec!["Europe/Sofia"]);
        assert_eq!(matching_timezones(&zones, "nyrk"), vec!["America/New_York"]);
        assert_eq!(matching_timezones(&zones, "toko"), vec!["Asia/Tokyo"]);
    }

    #[test]
    fn sync_light_and_status_helpers() {
        assert_eq!(sync_light(true, true, Some("x"), true, Some(100), 200).0, SyncState::Syncing);
        assert_eq!(sync_light(true, false, Some("bad"), false, Some(100), 200).0, SyncState::Failed);
        assert_eq!(sync_light(true, false, None, true, Some(100), 200).0, SyncState::Failed);
        assert_eq!(sync_light(false, false, None, false, None, 200).0, SyncState::Never);
        let (st, lbl) = sync_light(true, false, None, false, Some(100_000), 400_000);
        assert_eq!(st, SyncState::Synced);
        assert_eq!(lbl, "Synced 5 min ago");
        assert!(is_ics("/tmp/invite.ICS"));
        assert!(!is_ics("/tmp/note.txt"));
        assert_eq!(file_name("C:\\Users\\a\\cal.ics"), "cal.ics");
    }
}
