use std::collections::HashSet;

use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};

use omacal_store::CalendarRow;
use crate::backend::settings::{DateFormat, TimeFormat};

use super::eventform::{
    blank_value_at_in, blank_value_in, normalized_weekly_days, repeat_end_problem,
    same_weekly_days, video_call_problem, EventFormValue, Guest, RepeatEnd, VideoCall,
    VideoProvider, VideoSource, WeekdayCode,
};
use super::format::{format_clock_in, long_month, short_month, short_weekday, zoned_at};
use super::location::{meeting_provider, meeting_url};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateOrder {
    Mdy,
    Dmy,
}

#[derive(Debug, Clone)]
pub struct QuickEventContext {
    pub now_ms: i64,
    pub anchor_day_ms: i64,
    pub calendar_id: Option<i64>,
    pub default_duration_minutes: i64,
    pub calendars: Vec<CalendarRow>,
    pub date_order: DateOrder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickIslandKind {
    Date,
    Time,
    Duration,
    Guest,
    Calendar,
    Repeat,
    RepeatEnd,
    Location,
    Description,
    Video,
    AllDay,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickIsland {
    pub kind: QuickIslandKind,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuickEventResult {
    pub value: EventFormValue,
    pub baseline: EventFormValue,
    pub islands: Vec<QuickIsland>,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
    pub ready: bool,
    pub explicit_time: bool,
    pub explicit_date: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DateParts {
    year: i16,
    month: i8,
    day: i8,
}

impl DateParts {
    fn to_date(self) -> Option<jiff::civil::Date> {
        jiff::civil::Date::new(self.year, self.month, self.day).ok()
    }

    fn ymd(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    fn add_days(self, n: i64) -> Option<Self> {
        let d = self.to_date()?.checked_add(n.days()).ok()?;
        Some(Self {
            year: d.year(),
            month: d.month(),
            day: d.day(),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Clock {
    hour: i8,
    minute: i8,
    inferred: bool,
}

impl Clock {
    fn text(self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }

    fn minutes(self) -> i32 {
        i32::from(self.hour) * 60 + i32::from(self.minute)
    }
}

fn forward_minutes(start: Clock, end: Clock) -> i32 {
    let delta = (end.minutes() - start.minutes()).rem_euclid(24 * 60);
    if delta == 0 { 24 * 60 } else { delta }
}

struct Claims<'a> {
    source: &'a str,
    used: Vec<bool>, // byte-indexed on UTF-8 boundaries
    islands: Vec<QuickIsland>,
}

impl<'a> Claims<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            used: vec![false; source.len()],
            islands: Vec::new(),
        }
    }

    fn available(&self, start: usize, end: usize) -> bool {
        start <= end
            && end <= self.used.len()
            && self.source.is_char_boundary(start)
            && self.source.is_char_boundary(end)
            && !self.used[start..end].iter().any(|&u| u)
    }

    fn claim(&mut self, start: usize, end: usize, kind: QuickIslandKind) -> bool {
        if !self.available(start, end) {
            return false;
        }
        for u in &mut self.used[start..end] {
            *u = true;
        }
        self.islands.push(QuickIsland {
            kind,
            text: self.source[start..end].trim().to_string(),
        });
        true
    }

    fn masked(&self, mark: char) -> String {
        let mut out = String::with_capacity(self.source.len());
        for (idx, ch) in self.source.char_indices() {
            if self.used[idx] {
                out.push(mark);
            } else {
                out.push(ch);
            }
        }
        out
    }

    fn title_with(&self, extra: Option<(usize, usize)>) -> String {
        let mut raw = String::with_capacity(self.source.len());
        for (idx, ch) in self.source.char_indices() {
            let claimed = self.used[idx]
                || extra.is_some_and(|(s, e)| idx >= s && idx < e);
            if claimed {
                raw.push(' ');
            } else {
                raw.push(ch);
            }
        }
        clean_title(&raw)
    }

    fn title(&self) -> String {
        self.title_with(None)
    }
}

fn clean_title(raw: &str) -> String {
    let mut s = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    for p in [",", ";", "|"] {
        let pat = format!(" {p}");
        while s.contains(&pat) {
            s = s.replace(&pat, p);
        }
    }
    let trim_punct = |c: char| {
        c.is_whitespace() || matches!(c, ',' | ';' | '|' | '·' | '–' | '—' | '-')
    };
    s = s.trim_matches(trim_punct).to_string();

    loop {
        let trimmed = s.trim_end_matches(trim_punct);
        let lower = trimmed.to_ascii_lowercase();
        let connectors = [
            "and",
            "with",
            "invite",
            "invites",
            "guest",
            "guests",
            "attendee",
            "attendees",
            "to",
        ];
        let mut cut: Option<usize> = None;
        for conn in connectors {
            if lower == conn {
                cut = Some(0);
                break;
            }
            if lower.ends_with(conn) {
                let start = trimmed.len() - conn.len();
                let before = trimmed[..start].chars().next_back();
                if before.is_some_and(|c| !c.is_alphanumeric()) {
                    cut = Some(start);
                    break;
                }
            }
        }
        if let Some(pos) = cut {
            s = trimmed[..pos].trim_matches(trim_punct).to_string();
        } else {
            s = trimmed.to_string();
            break;
        }
    }
    s
}

fn month_num(word: &str) -> Option<i8> {
    match word.to_ascii_lowercase().as_str() {
        "jan" | "january" => Some(1),
        "feb" | "february" => Some(2),
        "mar" | "march" => Some(3),
        "apr" | "april" => Some(4),
        "may" => Some(5),
        "jun" | "june" => Some(6),
        "jul" | "july" => Some(7),
        "aug" | "august" => Some(8),
        "sep" | "sept" | "september" => Some(9),
        "oct" | "october" => Some(10),
        "nov" | "november" => Some(11),
        "dec" | "december" => Some(12),
        _ => None,
    }
}

fn weekday_sun0_num(word: &str) -> Option<i64> {
    match word.to_ascii_lowercase().as_str() {
        "sun" | "sunday" => Some(0),
        "mon" | "monday" => Some(1),
        "tue" | "tues" | "tuesday" => Some(2),
        "wed" | "weds" | "wednesday" => Some(3),
        "thu" | "thur" | "thurs" | "thursday" => Some(4),
        "fri" | "friday" => Some(5),
        "sat" | "saturday" => Some(6),
        _ => None,
    }
}

fn named_day_code(word: &str) -> Option<WeekdayCode> {
    match word.to_ascii_lowercase().as_str() {
        "sunday" | "sundays" | "sun" | "su" => Some(WeekdayCode::Su),
        "monday" | "mondays" | "mon" | "mo" | "m" => Some(WeekdayCode::Mo),
        "tuesday" | "tuesdays" | "tues" | "tue" | "tu" | "t" => Some(WeekdayCode::Tu),
        "wednesday" | "wednesdays" | "weds" | "wed" | "we" | "w" => Some(WeekdayCode::We),
        "thursday" | "thursdays" | "thurs" | "thur" | "thu" | "th" | "r" => Some(WeekdayCode::Th),
        "friday" | "fridays" | "fri" | "fr" | "f" => Some(WeekdayCode::Fr),
        "saturday" | "saturdays" | "sat" | "sa" => Some(WeekdayCode::Sa),
        _ => None,
    }
}

fn weekday_index(code: WeekdayCode) -> usize {
    WeekdayCode::ALL
        .iter()
        .position(|&c| c == code)
        .unwrap_or(0)
}

fn compact_weekdays(raw: &str) -> Option<Vec<WeekdayCode>> {
    let text: String = raw
        .chars()
        .filter(|c| !matches!(c, ' ' | '\t' | ',' | '/' | '&' | '+' | '.' | '-'))
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if text.is_empty() {
        return None;
    }
    let mut aliases: Vec<(&str, WeekdayCode)> = vec![
        ("wednesdays", WeekdayCode::We),
        ("thursdays", WeekdayCode::Th),
        ("saturdays", WeekdayCode::Sa),
        ("wednesday", WeekdayCode::We),
        ("thursday", WeekdayCode::Th),
        ("saturday", WeekdayCode::Sa),
        ("tuesdays", WeekdayCode::Tu),
        ("sundays", WeekdayCode::Su),
        ("mondays", WeekdayCode::Mo),
        ("fridays", WeekdayCode::Fr),
        ("tuesday", WeekdayCode::Tu),
        ("sunday", WeekdayCode::Su),
        ("monday", WeekdayCode::Mo),
        ("friday", WeekdayCode::Fr),
        ("thurs", WeekdayCode::Th),
        ("thur", WeekdayCode::Th),
        ("tues", WeekdayCode::Tu),
        ("weds", WeekdayCode::We),
        ("sun", WeekdayCode::Su),
        ("mon", WeekdayCode::Mo),
        ("tue", WeekdayCode::Tu),
        ("wed", WeekdayCode::We),
        ("thu", WeekdayCode::Th),
        ("fri", WeekdayCode::Fr),
        ("sat", WeekdayCode::Sa),
        ("su", WeekdayCode::Su),
        ("mo", WeekdayCode::Mo),
        ("tu", WeekdayCode::Tu),
        ("we", WeekdayCode::We),
        ("th", WeekdayCode::Th),
        ("fr", WeekdayCode::Fr),
        ("sa", WeekdayCode::Sa),
        ("m", WeekdayCode::Mo),
        ("t", WeekdayCode::Tu),
        ("w", WeekdayCode::We),
        ("r", WeekdayCode::Th),
        ("f", WeekdayCode::Fr),
        ("s", WeekdayCode::Su),
        ("s", WeekdayCode::Sa),
    ];
    aliases.sort_by_key(|a| std::cmp::Reverse(a.0.len()));

    let mut answers: Vec<Vec<WeekdayCode>> = Vec::new();
    let mut seen_keys: HashSet<Vec<WeekdayCode>> = HashSet::new();
    fn walk(
        text: &str,
        offset: usize,
        last: isize,
        days: &mut Vec<WeekdayCode>,
        aliases: &[(&str, WeekdayCode)],
        seen_keys: &mut HashSet<Vec<WeekdayCode>>,
        answers: &mut Vec<Vec<WeekdayCode>>,
    ) {
        if offset == text.len() {
            if !days.is_empty() && seen_keys.insert(days.clone()) {
                answers.push(days.clone());
            }
            return;
        }
        if days.len() == 7 {
            return;
        }
        for &(alias, code) in aliases {
            let idx = weekday_index(code) as isize;
            if idx <= last || !text[offset..].starts_with(alias) {
                continue;
            }
            days.push(code);
            walk(
                text,
                offset + alias.len(),
                idx,
                days,
                aliases,
                seen_keys,
                answers,
            );
            days.pop();
        }
    }

    let mut scratch = Vec::new();
    walk(
        &text,
        0,
        -1,
        &mut scratch,
        &aliases,
        &mut seen_keys,
        &mut answers,
    );
    if answers.len() == 1 {
        Some(answers.remove(0))
    } else {
        None
    }
}

fn weekday_expression(raw: &str) -> Option<Vec<WeekdayCode>> {
    let mut tokens: Vec<String> = Vec::new();
    for piece in raw.split(|c: char| c.is_whitespace() || matches!(c, ',' | '/' | '&' | '+')) {
        let trimmed = piece.trim_end_matches('.');
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("and") {
            continue;
        }
        tokens.push(trimmed.to_string());
    }
    if tokens.is_empty() {
        return None;
    }
    if tokens
        .iter()
        .all(|t| t.len() == 1 && matches!(t.to_ascii_uppercase().as_str(), "S" | "M" | "T" | "W" | "R" | "F"))
    {
        return compact_weekdays(&tokens.join(""));
    }
    if tokens.len() == 1 {
        return compact_weekdays(&tokens[0]);
    }
    let mut days = Vec::new();
    for tok in &tokens {
        days.push(named_day_code(tok)?);
    }
    let norm = normalized_weekly_days(&days);
    (!norm.is_empty()).then_some(norm)
}

fn is_street_word(word: &str) -> bool {
    let w = word.trim_end_matches('.').to_ascii_lowercase();
    matches!(
        w.as_str(),
        "st" | "street"
            | "ave"
            | "avenue"
            | "rd"
            | "road"
            | "blvd"
            | "boulevard"
            | "ln"
            | "hwy"
            | "highway"
            | "pkwy"
            | "parkway"
    )
}

fn is_maybe_street_word(word: &str) -> bool {
    let w = word.trim_end_matches('.').to_ascii_lowercase();
    matches!(
        w.as_str(),
        "drive"
            | "dr"
            | "lane"
            | "court"
            | "ct"
            | "place"
            | "pl"
            | "circle"
            | "terrace"
            | "trail"
            | "way"
            | "loop"
            | "plaza"
            | "square"
            | "sq"
            | "alley"
            | "row"
            | "crescent"
            | "close"
    )
}

fn is_joining_word(word: &str) -> bool {
    matches!(
        word.to_ascii_lowercase().as_str(),
        "with"
            | "w"
            | "in"
            | "on"
            | "from"
            | "about"
            | "then"
            | "to"
            | "for"
            | "and"
            | "or"
            | "of"
            | "by"
            | "re"
            | "until"
            | "till"
            | "via"
            | "before"
            | "after"
            | "the"
            | "a"
            | "an"
            | "at"
            | "if"
            | "but"
            | "is"
            | "over"
            | "near"
            | "around"
            | "my"
            | "our"
            | "your"
            | "his"
            | "her"
            | "their"
    )
}

fn is_compass_point(word: &str) -> bool {
    let w = word.trim_end_matches('.').to_ascii_lowercase();
    matches!(w.as_str(), "n" | "e" | "s" | "w" | "ne" | "nw" | "se" | "sw")
}

fn suffix_of(raw: &str) -> Option<char> {
    let compact: String = raw
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '.')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if let Some(rest) = compact.strip_suffix('m') {
        rest.chars().last().filter(|c| matches!(c, 'a' | 'p'))
    } else {
        compact.chars().last().filter(|c| matches!(c, 'a' | 'p'))
    }
}

fn parse_clock_token(raw: &str, inherited: Option<char>, allow_bare: bool) -> Option<Clock> {
    let compact: String = raw
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '.')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if compact == "noon" {
        return Some(Clock {
            hour: 12,
            minute: 0,
            inferred: false,
        });
    }
    if compact == "midnight" {
        return Some(Clock {
            hour: 0,
            minute: 0,
            inferred: false,
        });
    }
    let own_suffix = suffix_of(raw);
    let suffix = own_suffix.or(inherited);
    let body = if let Some(b) = compact.strip_suffix('m') {
        b.trim_end_matches(['a', 'p'])
    } else {
        compact.trim_end_matches(['a', 'p'])
    };
    let (hour_raw, minute_raw): (i32, i32) = if let Some((h_s, m_s)) = body.split_once(':') {
        (h_s.parse().ok()?, m_s.parse().ok()?)
    } else if body.len() >= 3 && body.bytes().all(|b| b.is_ascii_digit()) {
        let split = body.len() - 2;
        (body[..split].parse().ok()?, body[split..].parse().ok()?)
    } else if !body.is_empty() && body.bytes().all(|b| b.is_ascii_digit()) {
        (body.parse().ok()?, 0)
    } else {
        return None;
    };
    if !(0..=59).contains(&minute_raw) {
        return None;
    }
    if let Some(suf) = suffix {
        if !(1..=12).contains(&hour_raw) {
            return None;
        }
        let hour = match (suf, hour_raw) {
            ('a', 12) => 0,
            ('a', h) => h as i8,
            ('p', 12) => 12,
            ('p', h) => (h + 12) as i8,
            _ => return None,
        };
        return Some(Clock {
            hour,
            minute: minute_raw as i8,
            inferred: own_suffix.is_none() && inherited.is_none(),
        });
    }
    if body.contains(':') || body.len() >= 3 {
        return (0..=23).contains(&hour_raw).then_some(Clock {
            hour: hour_raw as i8,
            minute: minute_raw as i8,
            inferred: false,
        });
    }
    if !allow_bare || !(1..=12).contains(&hour_raw) {
        return None;
    }
    let hour = if hour_raw <= 6 { hour_raw + 12 } else { hour_raw } as i8;
    Some(Clock {
        hour,
        minute: minute_raw as i8,
        inferred: true,
    })
}

fn parse_clock_range(first: &str, second: &str) -> Option<(Clock, Clock)> {
    let first_suffix = suffix_of(first);
    let second_suffix = suffix_of(second);
    let is_bare = |s: &str| {
        let t = s.trim();
        (1..=2).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_digit())
    };
    let choices = |s: &str, suf: Option<char>| -> Vec<Option<char>> {
        if let Some(c) = suf {
            vec![Some(c)]
        } else if is_bare(s) {
            vec![Some('a'), Some('p')]
        } else {
            vec![None]
        }
    };
    let pref_start = parse_clock_token(first, None, true);
    let pref_end = parse_clock_token(second, None, true);
    let mut best: Option<(i32, i32, Clock, Clock)> = None;

    for fc in choices(first, first_suffix) {
        for sc in choices(second, second_suffix) {
            let (Some(start), Some(end)) = (
                parse_clock_token(first, fc, true),
                parse_clock_token(second, sc, true),
            ) else {
                continue;
            };
            let tie = (if Some(start.hour) == pref_start.map(|c| c.hour) { 0 } else { 2 })
                + (if Some(end.hour) == pref_end.map(|c| c.hour) { 0 } else { 1 });
            let span = forward_minutes(start, end);
            let cand = (span, tie, start, end);
            if best.is_none_or(|b| (cand.0, cand.1) < (b.0, b.1)) {
                best = Some(cand);
            }
        }
    }

    let (_, _, mut start, mut end) = best?;
    if first_suffix.is_none() && second_suffix.is_none() {
        if is_bare(first) {
            start.inferred = true;
        }
        if is_bare(second) {
            end.inferred = true;
        }
    } else {
        start.inferred = false;
        end.inferred = false;
    }
    Some((start, end))
}

fn clockness(number: &str) -> u8 {
    if parse_clock_token(number, None, true).is_none() {
        return 0;
    }
    if number.len() < 3 || number.starts_with('0') {
        return 2;
    }
    let minutes: u32 = number[number.len() - 2..].parse().unwrap_or(99);
    if !minutes.is_multiple_of(5) {
        return 0;
    }
    if !minutes.is_multiple_of(15) || (number.len() == 3 && minutes == 0) {
        1
    } else {
        2
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HouseKind {
    Yes,
    No,
    Maybe,
}

fn has_state_and_zip(run: &str) -> bool {
    let lower = run.to_ascii_lowercase();
    let mut pos = 0;
    while let Some(rel) = lower[pos..].find(',') {
        let mut idx = pos + rel + 1;
        let bytes = lower.as_bytes();
        while idx < bytes.len() && bytes[idx].is_ascii_whitespace() {
            idx += 1;
        }
        if idx + 2 <= bytes.len()
            && bytes[idx].is_ascii_alphabetic()
            && bytes[idx + 1].is_ascii_alphabetic()
        {
            let mut j = idx + 2;
            if j < bytes.len() && bytes[j].is_ascii_whitespace() {
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                let zip_start = j;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if j - zip_start == 5 {
                    return true;
                }
            }
        }
        pos += rel + 1;
    }
    false
}

fn house_number(number: &str, after: &str) -> HouseKind {
    if !after.starts_with(char::is_whitespace) {
        return HouseKind::No;
    }
    let lower_after = after.to_ascii_lowercase();
    let stop = after
        .find([';', '|'])
        .into_iter()
        .chain(lower_after.find(" at "))
        .min()
        .unwrap_or(after.len());
    let run = after[..stop].trim();
    if run.is_empty() {
        return HouseKind::No;
    }
    if has_state_and_zip(run) {
        return HouseKind::Yes;
    }
    let clock = clockness(number);
    let spaced = run.replace(',', " , ");
    let words: Vec<&str> = spaced.split_whitespace().collect();
    if words.is_empty() {
        return HouseKind::No;
    }
    let west = words[0].eq_ignore_ascii_case("w");
    if is_compass_point(words[0])
        && words.len() > 1
        && words[1] != ","
        && number.len() >= 3
        && (clock < 2 || !west)
    {
        return HouseKind::Yes;
    }
    if is_joining_word(words[0]) && !west {
        return HouseKind::No;
    }
    if clock == 0 {
        return HouseKind::Yes;
    }
    let mut k = 1usize;
    while k <= 4 && k < words.len() {
        if words[k] == "," || (k > 1 && is_joining_word(words[k - 1])) {
            return HouseKind::No;
        }
        let street = is_street_word(words[k]);
        if !street && !is_maybe_street_word(words[k]) {
            k += 1;
            continue;
        }
        let next = words.get(k + 1).copied();
        if next.is_some_and(|n| is_street_word(n) || is_maybe_street_word(n)) {
            k += 1;
            continue;
        }
        if next == Some(",")
            && words.get(k + 2).is_some_and(|&w| !is_joining_word(w))
        {
            return HouseKind::Yes;
        }
        if let Some(n) = next {
            let nl = n.to_ascii_lowercase();
            if matches!(nl.as_str(), "apt" | "suite" | "ste" | "unit" | "floor")
                || nl.starts_with('#')
            {
                return HouseKind::Yes;
            }
        }
        let ends = next.is_none() || next == Some(",") || next.is_some_and(is_joining_word);
        if street {
            return if ends || clock == 1 {
                HouseKind::Yes
            } else {
                HouseKind::Maybe
            };
        }
        if !ends {
            return HouseKind::No;
        }
        return if clock == 1 {
            HouseKind::Yes
        } else {
            HouseKind::Maybe
        };
    }
    HouseKind::No
}

fn parts_of_in(ms: i64, tz: &TimeZone) -> DateParts {
    let d = zoned_at(ms, tz).date();
    DateParts {
        year: d.year(),
        month: d.month(),
        day: d.day(),
    }
}

fn valid_date(year: i16, month: i8, day: i8) -> Option<DateParts> {
    if !(1..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    jiff::civil::Date::new(year, month, day)
        .ok()
        .map(|d| DateParts {
            year: d.year(),
            month: d.month(),
            day: d.day(),
        })
}

fn future_date_in(
    month: i8,
    day: i8,
    year: Option<i16>,
    now_ms: i64,
    tz: &TimeZone,
) -> Option<DateParts> {
    if let Some(y) = year {
        return valid_date(y, month, day);
    }
    let today = parts_of_in(now_ms, tz);
    let cand = valid_date(today.year, month, day)?;
    if (cand.month, cand.day) < (today.month, today.day) {
        valid_date(today.year + 1, month, day)
    } else {
        Some(cand)
    }
}

fn weekday_date_in(now_ms: i64, weekday_sun0: i64, force_next: bool, tz: &TimeZone) -> DateParts {
    let today = zoned_at(now_ms, tz).date();
    let cur_sun0 = match today.weekday() {
        jiff::civil::Weekday::Sunday => 0,
        jiff::civil::Weekday::Monday => 1,
        jiff::civil::Weekday::Tuesday => 2,
        jiff::civil::Weekday::Wednesday => 3,
        jiff::civil::Weekday::Thursday => 4,
        jiff::civil::Weekday::Friday => 5,
        jiff::civil::Weekday::Saturday => 6,
    };
    let mut delta = (weekday_sun0 - cur_sun0 + 7) % 7;
    if force_next && delta == 0 {
        delta = 7;
    }
    let d = today.checked_add(delta.days()).unwrap_or(today);
    DateParts {
        year: d.year(),
        month: d.month(),
        day: d.day(),
    }
}

fn weekday_pattern_date_in(now_ms: i64, days: &[WeekdayCode], tz: &TimeZone) -> DateParts {
    let today = zoned_at(now_ms, tz).date();
    let cur_sun0 = match today.weekday() {
        jiff::civil::Weekday::Sunday => 0,
        jiff::civil::Weekday::Monday => 1,
        jiff::civil::Weekday::Tuesday => 2,
        jiff::civil::Weekday::Wednesday => 3,
        jiff::civil::Weekday::Thursday => 4,
        jiff::civil::Weekday::Friday => 5,
        jiff::civil::Weekday::Saturday => 6,
    };
    let first = days
        .iter()
        .map(|&code| (weekday_index(code) as i64 - cur_sun0 + 7) % 7)
        .min()
        .unwrap_or(0);
    let d = today.checked_add(first.days()).unwrap_or(today);
    DateParts {
        year: d.year(),
        month: d.month(),
        day: d.day(),
    }
}

fn year_of(raw: &str) -> Option<i16> {
    let n: i16 = raw.parse().ok()?;
    Some(if raw.len() == 2 { 2000 + n } else { n })
}

fn local_instant_in(date: DateParts, clock: Clock, tz: &TimeZone) -> Option<i64> {
    let d = date.to_date()?;
    let dt = d.at(clock.hour, clock.minute, 0, 0);
    let z = dt.to_zoned(tz.clone()).ok()?;
    if z.year() != date.year
        || z.month() != date.month
        || z.day() != date.day
        || z.hour() != clock.hour
        || z.minute() != clock.minute
    {
        return None;
    }
    Some(z.timestamp().as_millisecond())
}

fn is_word_boundary_before(s: &str, idx: usize) -> bool {
    s[..idx]
        .chars()
        .next_back()
        .is_none_or(|c| !c.is_alphanumeric() && c != '_')
}

fn is_word_boundary_after(s: &str, idx: usize) -> bool {
    s[idx..]
        .chars()
        .next()
        .is_none_or(|c| !c.is_alphanumeric() && c != '_')
}

fn claim_directive(claims: &mut Claims<'_>, keys: &[&str], kind: QuickIslandKind) -> Option<String> {
    let src = claims.source;
    let mut i = 0;
    while i < src.len() {
        if is_word_boundary_before(src, i) {
            for &key in keys {
                if src[i..]
                    .get(..key.len())
                    .is_some_and(|s| s.eq_ignore_ascii_case(key))
                {
                    let mut j = i + key.len();
                    while j < src.len() && src.as_bytes()[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if src.as_bytes().get(j) == Some(&b':') {
                        j += 1;
                        while j < src.len() && src.as_bytes()[j].is_ascii_whitespace() {
                            j += 1;
                        }
                        if j < src.len() {
                            let val_end_and_span = match src.as_bytes()[j] {
                                b'"' | b'\'' => {
                                    let q = src.as_bytes()[j] as char;
                                    src[j + 1..].find(q).and_then(|rel| {
                                        (!src[j + 1..j + 1 + rel].is_empty()).then_some((
                                            src[j + 1..j + 1 + rel].trim().to_string(),
                                            j + 1 + rel + 1,
                                        ))
                                    })
                                }
                                _ => {
                                    let mut end = j;
                                    while end < src.len() {
                                        let ch = src[end..].chars().next().unwrap();
                                        if ch.is_whitespace() || matches!(ch, ',' | ';' | '|') {
                                            break;
                                        }
                                        end += ch.len_utf8();
                                    }
                                    (end > j).then_some((src[j..end].trim().to_string(), end))
                                }
                            };
                            if let Some((val, end)) = val_end_and_span {
                                if claims.claim(i, end, kind) {
                                    return Some(val);
                                }
                            }
                        }
                    }
                }
            }
        }
        let step = src[i..].chars().next().map_or(1, char::len_utf8);
        i += step;
    }
    None
}

fn resolve_calendar(raw: &str, calendars: &[CalendarRow]) -> (Option<i64>, Option<String>) {
    let wanted = raw.trim().to_ascii_lowercase();
    let events: Vec<&CalendarRow> = calendars.iter().filter(|c| c.supports_events).collect();
    let exact: Vec<&CalendarRow> = events
        .iter()
        .copied()
        .filter(|c| c.summary.trim().to_ascii_lowercase() == wanted)
        .collect();
    if exact.len() == 1 {
        return (Some(exact[0].id), None);
    }
    let qualified: Vec<&CalendarRow> = events
        .iter()
        .copied()
        .filter(|c| {
            [
                format!("{}@{}", c.summary, c.account_email),
                format!("{} {}", c.summary, c.account_email),
                format!("{} · {}", c.summary, c.account_email),
            ]
            .iter()
            .any(|s| s.to_ascii_lowercase() == wanted)
        })
        .collect();
    if qualified.len() == 1 {
        return (Some(qualified[0].id), None);
    }
    if exact.len() > 1 {
        return (
            None,
            Some(format!(
                "More than one calendar is named “{raw}”; add the account email."
            )),
        );
    }
    (None, Some(format!("No calendar matches “{raw}”.")))
}

fn video_from_provider(provider: &str, uri: Option<String>) -> VideoCall {
    VideoCall {
        provider: match provider {
            "Google Meet" => VideoProvider::GoogleMeet,
            "Zoom" => VideoProvider::Zoom,
            _ => VideoProvider::Other,
        },
        uri,
        source: VideoSource::New,
    }
}

fn is_email_char(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'.' | b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'*' | b'+' | b'-' | b'/' | b'='
                | b'?' | b'^' | b'_' | b'`' | b'{' | b'|' | b'}' | b'~'
        )
}

fn scan_emails(source: &str) -> Vec<(usize, usize)> {
    let bytes = source.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'@' && i > 0 && is_email_char(bytes[i - 1]) {
            let mut local_start = i;
            while local_start > 0 && is_email_char(bytes[local_start - 1]) {
                local_start -= 1;
            }
            let mut dom_end = i + 1;
            while dom_end < bytes.len()
                && (bytes[dom_end].is_ascii_alphanumeric() || matches!(bytes[dom_end], b'.' | b'-'))
            {
                dom_end += 1;
            }
            let domain = &source[i + 1..dom_end];
            let valid_domain = domain.contains('.')
                && domain
                    .split('.')
                    .all(|lbl| !lbl.is_empty() && !lbl.starts_with('-') && !lbl.ends_with('-'));
            if local_start < i && valid_domain {
                out.push((local_start, dom_end));
                i = dom_end;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn tokenize_words_with_spans(source: &str) -> Vec<(usize, usize, &str)> {
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < source.len() {
        let ch = source[i..].chars().next().unwrap();
        if ch.is_whitespace() || matches!(ch, ',' | ';' | '|') {
            i += ch.len_utf8();
            continue;
        }
        let start = i;
        while i < source.len() {
            let c = source[i..].chars().next().unwrap();
            if c.is_whitespace() || matches!(c, ',' | ';' | '|') {
                break;
            }
            i += c.len_utf8();
        }
        tokens.push((start, i, &source[start..i]));
    }
    tokens
}

fn try_parse_clock_word_slice(s: &str) -> Option<(Clock, usize)> {
    let trimmed = s.trim_end_matches([',', ';', '|']);
    let mut len = trimmed.len();
    let lower = trimmed.to_ascii_lowercase();
    if lower.ends_with("-ish") {
        len -= 4;
    } else if lower.ends_with("ish") {
        len -= 3;
    }
    let body = &trimmed[..len];
    parse_clock_token(body, None, false).map(|c| (c, len))
}

fn matches_object_of_at(prefix: &str) -> Option<usize> {
    let trimmed = prefix.trim_end_matches(char::is_whitespace);
    if trimmed.len() == prefix.len() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let suffixes = [
        "take a quick look",
        "take a close look",
        "take a closer look",
        "take a hard look",
        "take a final look",
        "take a good look",
        "take a brief look",
        "have a look",
        "get a look",
        "take a look",
        "a quick look",
        "a close look",
        "a look",
        "chip away",
        "chips away",
        "chipped away",
        "chipping away",
        "take a shot",
        "take a stab",
        "take a crack",
        "take a go",
        "take a try",
        "take an attempt",
        "have a shot",
        "have a stab",
        "have a crack",
        "have a try",
        "a shot",
        "a stab",
        "a crack",
        "a go",
        "a try",
        "an attempt",
        "look",
        "looks",
        "looked",
        "looking",
        "peek",
        "peeks",
        "peeked",
        "peeking",
        "glance",
        "glances",
        "glanced",
        "glancing",
        "stare",
        "stares",
        "stared",
        "staring",
        "gaze",
        "gazes",
        "gazed",
        "gazing",
        "poke",
        "pokes",
        "poked",
        "poking",
        "point",
        "pointed",
        "pointing",
        "laugh",
        "laughs",
        "laughed",
        "laughing",
        "yell",
        "yells",
        "yelled",
        "yelling",
        "shout",
        "shouts",
        "shouted",
        "shouting",
        "scream",
        "screams",
        "screamed",
        "screaming",
        "aim",
        "aims",
        "aimed",
        "aiming",
        "hint",
        "hints",
        "hinted",
        "hinting",
        "marvel",
        "marvels",
        "marveled",
        "marveling",
        "good",
        "great",
        "better",
        "best",
        "bad",
        "terrible",
        "excellent",
        "skilled",
        "mad",
        "angry",
        "annoyed",
        "amazed",
        "surprised",
    ];
    for suf in suffixes {
        if lower.ends_with(suf) {
            let pos = trimmed.len() - suf.len();
            if is_word_boundary_before(trimmed, pos) {
                return Some(pos);
            }
        }
    }
    None
}

fn is_not_a_place(text: &str) -> bool {
    let lower = text.trim().to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "all"
            | "once"
            | "last"
            | "risk"
            | "scale"
            | "stake"
            | "large"
            | "best"
            | "worst"
            | "length"
            | "random"
            | "odds"
            | "ease"
            | "hand"
            | "fault"
            | "night"
            | "dawn"
            | "dusk"
            | "sunrise"
            | "sunset"
            | "breakfast"
            | "lunch"
            | "lunchtime"
            | "dinner"
            | "dinnertime"
            | "bedtime"
            | "the end"
            | "the start"
            | "the beginning"
            | "the moment"
            | "the latest"
            | "the earliest"
            | "the same time"
    ) {
        return true;
    }
    if lower.starts_with("least ") || lower.starts_with("most ") || lower == "least" || lower == "most" {
        return true;
    }
    for prefix in [
        "the end of ",
        "the start of ",
        "the beginning of ",
    ] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let rest = rest
                .strip_prefix("the ")
                .or_else(|| rest.strip_prefix("this "))
                .or_else(|| rest.strip_prefix("next "))
                .unwrap_or(rest);
            if matches!(
                rest,
                "day" | "week" | "month" | "quarter" | "year" | "sprint" | "call" | "meeting"
            ) {
                return true;
            }
        }
    }
    false
}

/// Parses one quick-add line in `tz`.
pub fn parse_quick_event_in(
    source: &str,
    context: &QuickEventContext,
    tz: &TimeZone,
) -> QuickEventResult {
    let mut claims = Claims::new(source);
    let mut warnings: Vec<String> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    let baseline = blank_value_in(
        context.now_ms,
        context.calendar_id,
        Some(context.anchor_day_ms),
        Some(context.default_duration_minutes),
        tz,
    );

    let mut calendar_id = context.calendar_id;
    if let Some(cal_val) = claim_directive(&mut claims, &["cal", "calendar"], QuickIslandKind::Calendar) {
        let (id, err) = resolve_calendar(&cal_val, &context.calendars);
        calendar_id = id;
        if let Some(e) = err {
            errors.push(e);
        }
    }
    let mut location = claim_directive(
        &mut claims,
        &["loc", "location", "place"],
        QuickIslandKind::Location,
    )
    .unwrap_or_default();
    let description = claim_directive(
        &mut claims,
        &["note", "notes", "description", "desc"],
        QuickIslandKind::Description,
    )
    .unwrap_or_default();

    // 1. Video URLs
    let mut video_call: Option<VideoCall> = None;
    {
        let lower = source.to_ascii_lowercase();
        let mut pos = 0;
        while pos < source.len() {
            let https = lower[pos..].find("https://").map(|r| pos + r);
            let http = lower[pos..].find("http://").map(|r| pos + r);
            let Some(start) = https.into_iter().chain(http).min() else {
                break;
            };
            let rest = &source[start..];
            let end_rel = rest
                .char_indices()
                .find(|&(_, c)| c.is_whitespace() || matches!(c, ',' | ';' | '|'))
                .map_or(rest.len(), |(idx, _)| idx);
            let end = start + end_rel;
            pos = end.max(start + 1);
            if !claims.available(start, end) {
                continue;
            }
            if let Some(uri) = meeting_url(Some(&source[start..end])) {
                if let Some(prov) = meeting_provider(Some(&uri)) {
                    if claims.claim(start, end, QuickIslandKind::Video) {
                        let cand = video_from_provider(prov, Some(uri));
                        if video_call.as_ref().is_some_and(|v| v.provider != cand.provider) {
                            errors.push("The line asks for more than one video-call provider.".into());
                        } else {
                            video_call = Some(cand);
                        }
                    }
                }
            }
        }
    }

    // 2. Video commands (+meet, +zoom, video:google meet, make it a zoom, add google meet, google meet)
    {
        let lower = source.to_ascii_lowercase();
        let mut pos = 0;
        while pos < source.len() {
            let mut matched: Option<(usize, usize, &str)> = None;
            let rest = &source[pos..];
            let rest_lower = &lower[pos..];
            if rest.starts_with('+') {
                let after = rest_lower[1..].trim_start();
                let ws_len = rest_lower[1..].len() - after.len();
                for (kw, prov) in [
                    ("google meet", "Google Meet"),
                    ("gmeet", "Google Meet"),
                    ("meet", "Google Meet"),
                    ("zoom", "Zoom"),
                ] {
                    if after.starts_with(kw)
                        && is_word_boundary_after(source, pos + 1 + ws_len + kw.len())
                    {
                        matched = Some((pos, pos + 1 + ws_len + kw.len(), prov));
                        break;
                    }
                }
            } else if is_word_boundary_before(source, pos) {
                for (prefix, allow_meet_only) in [
                    ("video:", false),
                    ("video :", false),
                    ("make it a ", false),
                    ("make it ", false),
                    ("add a ", false),
                    ("add ", false),
                    ("", false),
                ] {
                    if rest_lower.starts_with(prefix) {
                        let mut j = pos + prefix.len();
                        while j < source.len() && source.as_bytes()[j].is_ascii_whitespace() {
                            j += 1;
                        }
                        let after = &lower[j..];
                        let kws: &[(&str, &str)] = if prefix.is_empty() && !allow_meet_only {
                            &[("google meet", "Google Meet"), ("gmeet", "Google Meet")]
                        } else {
                            &[
                                ("google meet", "Google Meet"),
                                ("gmeet", "Google Meet"),
                                ("zoom", "Zoom"),
                                ("meet", "Google Meet"),
                            ]
                        };
                        for &(kw, prov) in kws {
                            if prefix.is_empty() && kw == "zoom" {
                                continue;
                            }
                            if after.starts_with(kw)
                                && is_word_boundary_after(source, j + kw.len())
                            {
                                let mut end = j + kw.len();
                                if prefix.starts_with("add ") {
                                    for tail in [" call", " link"] {
                                        if lower[end..].starts_with(tail)
                                            && is_word_boundary_after(source, end + tail.len())
                                        {
                                            end += tail.len();
                                            break;
                                        }
                                    }
                                }
                                matched = Some((pos, end, prov));
                                break;
                            }
                        }
                    }
                    if matched.is_some() {
                        break;
                    }
                }
            }

            if let Some((s, e, prov)) = matched {
                if claims.claim(s, e, QuickIslandKind::Video) {
                    let cand = video_from_provider(prov, None);
                    if video_call
                        .as_ref()
                        .is_some_and(|v| v.uri.is_some() && v.provider == cand.provider)
                    {
                        // keep existing URI
                    } else if video_call.as_ref().is_some_and(|v| v.provider != cand.provider) {
                        errors.push("The line asks for both Zoom and Google Meet.".into());
                    } else {
                        video_call = Some(cand);
                    }
                }
                pos = e;
            } else {
                pos += source[pos..].chars().next().map_or(1, char::len_utf8);
            }
        }
    }

    // 3. Guests (emails with optional invite:/optional: prefix)
    let mut guests: Vec<Guest> = Vec::new();
    let mut seen_guests: HashSet<String> = HashSet::new();
    for (em_start, em_end) in scan_emails(source) {
        if !claims.available(em_start, em_end) {
            continue;
        }
        let before_start = {
            let mut b = em_start.saturating_sub(24);
            while !source.is_char_boundary(b) {
                b += 1;
            }
            b
        };
        let before = &source[before_start..em_start];
        let before_trim = before.trim_end();
        let before_lower = before_trim.to_ascii_lowercase();
        let mut is_optional = false;
        let mut prefix_start = em_start;

        for opt_kw in ["optional:", "opt:", "cc:"] {
            if before_lower.ends_with(opt_kw)
                && is_word_boundary_before(before_trim, before_trim.len() - opt_kw.len())
            {
                is_optional = true;
                prefix_start = before_start + before_trim.len() - opt_kw.len();
                break;
            }
        }
        if !is_optional {
            for opt_kw in ["optional", "opt", "cc"] {
                if let Some(stripped) = before_trim.strip_suffix(':') {
                    let pre = stripped.trim_end();
                    if pre.to_ascii_lowercase().ends_with(opt_kw)
                        && is_word_boundary_before(pre, pre.len() - opt_kw.len())
                    {
                        is_optional = true;
                        prefix_start = before_start + pre.len() - opt_kw.len();
                        break;
                    }
                }
            }
        }
        if prefix_start == em_start {
            for inv_kw in [
                "invite",
                "invites",
                "guest",
                "guests",
                "attendee",
                "attendees",
            ] {
                let stripped = before_trim.trim_end_matches([':', '=']).trim_end();
                if stripped.to_ascii_lowercase().ends_with(inv_kw)
                    && is_word_boundary_before(stripped, stripped.len() - inv_kw.len())
                {
                    prefix_start = before_start + stripped.len() - inv_kw.len();
                    break;
                }
            }
        }
        if claims.claim(prefix_start, em_end, QuickIslandKind::Guest) {
            let email = &source[em_start..em_end];
            let key = email.to_ascii_lowercase();
            if seen_guests.insert(key) {
                guests.push(Guest {
                    email: email.to_string(),
                    optional: is_optional,
                    display_name: None,
                });
            }
        }
    }

    // 4. Repeat patterns
    let mut repeat = "never".to_string();
    let mut weekly_days: Option<Vec<WeekdayCode>> = None;
    let mut choose_weekly_pattern = |days: Option<Vec<WeekdayCode>>, start: usize, end: usize, claims: &mut Claims<'_>, errors: &mut Vec<String>| {
        if !claims.claim(start, end, QuickIslandKind::Repeat) {
            return;
        }
        let Some(days) = days.filter(|d| !d.is_empty()) else {
            errors.push("Use Su or Sa when a single S could mean Sunday or Saturday.".into());
            return;
        };
        let norm = normalized_weekly_days(&days);
        if repeat != "never"
            && (repeat != "weekly"
                || weekly_days.as_ref().is_none_or(|w| !same_weekly_days(w, &norm)))
        {
            errors.push("The line names more than one repeat pattern.".into());
            return;
        }
        repeat = "weekly".into();
        weekly_days = Some(norm);
    };

    // Explicit weekday list: (every|weekly|repeat:) <day tokens...>
    let tokens = tokenize_words_with_spans(source);
    let is_day_token = |tok: &str| {
        let t = tok.trim_end_matches('.');
        named_day_code(t).is_some() || t.eq_ignore_ascii_case("s")
    };
    {
        let mut ti = 0;
        while ti < tokens.len() {
            let (s, e, w) = tokens[ti];
            let wl = w.to_ascii_lowercase();
            let prefix_len = if wl == "every" || wl == "weekly" || wl == "repeat:" {
                Some((s, ti + 1))
            } else if wl == "repeat"
                && tokens.get(ti + 1).is_some_and(|t| t.2 == ":")
            {
                Some((s, ti + 2))
            } else {
                None
            };
            if let Some((pstart, mut idx)) = prefix_len {
                if idx < tokens.len() {
                    if is_day_token(tokens[idx].2) {
                        let first_day_idx = idx;
                        let mut last_end = tokens[idx].1;
                        idx += 1;
                        while idx < tokens.len() {
                            let cur = tokens[idx].2;
                            if cur.eq_ignore_ascii_case("and")
                                && tokens.get(idx + 1).is_some_and(|t| is_day_token(t.2))
                            {
                                last_end = tokens[idx + 1].1;
                                idx += 2;
                            } else if is_day_token(cur) {
                                last_end = tokens[idx].1;
                                idx += 1;
                            } else {
                                break;
                            }
                        }
                        let expr_slice = &source[tokens[first_day_idx].0..last_end];
                        let days = weekday_expression(expr_slice);
                        if claims.available(pstart, last_end) {
                            choose_weekly_pattern(days, pstart, last_end, &mut claims, &mut errors);
                            ti = idx;
                            continue;
                        }
                    } else if let Some(days) = compact_weekdays(tokens[idx].2) {
                        if claims.available(pstart, tokens[idx].1) {
                            choose_weekly_pattern(
                                Some(days),
                                pstart,
                                tokens[idx].1,
                                &mut claims,
                                &mut errors,
                            );
                            ti = idx + 1;
                            continue;
                        }
                    }
                }
            }
            let _ = e;
            ti += 1;
        }
    }

    // Bare weekday list (2+ day tokens separated by space/and/comma/slash)
    {
        let mut ti = 0;
        while ti < tokens.len() {
            if is_day_token(tokens[ti].2) && claims.available(tokens[ti].0, tokens[ti].1) {
                let first_s = tokens[ti].0;
                let mut count = 1usize;
                let mut last_e = tokens[ti].1;
                let mut idx = ti + 1;
                while idx < tokens.len() {
                    let cur = tokens[idx].2;
                    if cur.eq_ignore_ascii_case("and")
                        && tokens.get(idx + 1).is_some_and(|t| is_day_token(t.2))
                    {
                        last_e = tokens[idx + 1].1;
                        count += 1;
                        idx += 2;
                    } else if is_day_token(cur) {
                        last_e = tokens[idx].1;
                        count += 1;
                        idx += 1;
                    } else {
                        break;
                    }
                }
                if count >= 2 && claims.available(first_s, last_e) {
                    if let Some(days) = weekday_expression(&source[first_s..last_e]) {
                        choose_weekly_pattern(Some(days), first_s, last_e, &mut claims, &mut errors);
                        ti = idx;
                        continue;
                    }
                }
            }
            ti += 1;
        }
    }

    // Slash-joined or compact standalone tokens (M/W/F, MWF, TTh, TuTh, SMTWRFS)
    for &(s, e, tok) in &tokens {
        if !claims.available(s, e) {
            continue;
        }
        if tok.contains('/') || tok.contains('&') || tok.contains('+') {
            if let Some(days) = weekday_expression(tok) {
                if days.len() >= 2 {
                    choose_weekly_pattern(Some(days), s, e, &mut claims, &mut errors);
                    continue;
                }
            }
        }
        let is_conventional = tok.len() >= 2
            && tok.len() <= 24
            && tok.bytes().all(|b| b.is_ascii_alphabetic())
            && (tok.bytes().all(|b| matches!(b, b'S' | b'M' | b'T' | b'W' | b'R' | b'F'))
                || is_camel_weekday_code(tok));
        if is_conventional {
            if tok == "ST" && is_street_st_context(source, s) {
                continue;
            }
            if let Some(days) = compact_weekdays(tok) {
                if days.len() >= 2 {
                    choose_weekly_pattern(Some(days), s, e, &mut claims, &mut errors);
                }
            }
        }
    }

    // General recurrence keywords
    {
        let mut ti = 0;
        while ti < tokens.len() {
            let (s, e, w) = tokens[ti];
            let wl = w.to_ascii_lowercase();
            let mut matched: Option<(usize, usize, &str)> = None;
            if (wl == "every" || wl == "repeat:every") && ti + 1 < tokens.len() {
                let next_l = tokens[ti + 1].2.to_ascii_lowercase();
                let r = match next_l.as_str() {
                    "weekday" => Some("weekdays"),
                    "day" => Some("daily"),
                    "week" => Some("weekly"),
                    "month" => Some("monthly"),
                    "year" => Some("yearly"),
                    _ => None,
                };
                if let Some(kind) = r {
                    matched = Some((s, tokens[ti + 1].1, kind));
                }
            } else {
                let body = wl.strip_prefix("repeat:").unwrap_or(&wl);
                let r = match body {
                    "weekday" | "weekdays" => Some("weekdays"),
                    "daily" | "dly" => Some("daily"),
                    "weekly" | "wkly" => Some("weekly"),
                    "monthly" | "mthly" => Some("monthly"),
                    "yearly" | "yrly" | "annually" => Some("yearly"),
                    _ => None,
                };
                if let Some(kind) = r {
                    matched = Some((s, e, kind));
                }
            }
            if let Some((rs, re_end, kind)) = matched {
                if claims.claim(rs, re_end, QuickIslandKind::Repeat) {
                    if repeat != "never" && repeat != kind {
                        errors.push("The line names more than one repeat pattern.".into());
                    } else {
                        repeat = kind.to_string();
                    }
                    ti += if rs == s && re_end > e { 2 } else { 1 };
                    continue;
                }
            }
            ti += 1;
        }
    }

    // 5. Repeat endings (claimed BEFORE ordinary dates)
    let mut repeat_end = RepeatEnd::Never;
    let mut choose_repeat_end = |cand: Option<RepeatEnd>, start: usize, end: usize, claims: &mut Claims<'_>, errors: &mut Vec<String>| {
        if !claims.claim(start, end, QuickIslandKind::RepeatEnd) {
            return;
        }
        let Some(cand) = cand else {
            errors.push(format!("“{}” is not a valid repeat ending.", source[start..end].trim()));
            return;
        };
        if repeat_end != RepeatEnd::Never {
            errors.push("The line names more than one repeat ending.".into());
            return;
        }
        repeat_end = cand;
    };

    // "for N times|occurrences|events" / "ends after N times|..."
    {
        let tokens = tokenize_words_with_spans(source);
        let mut ti = 0;
        while ti + 2 < tokens.len() {
            let w0 = tokens[ti].2.to_ascii_lowercase();
            let (prefix_end_ti, start_byte) = if w0 == "for" {
                (ti + 1, tokens[ti].0)
            } else if matches!(w0.as_str(), "end" | "ends" | "ending")
                && tokens[ti + 1].2.eq_ignore_ascii_case("after")
            {
                (ti + 2, tokens[ti].0)
            } else {
                ti += 1;
                continue;
            };
            if prefix_end_ti + 1 < tokens.len() {
                if let Ok(count) = tokens[prefix_end_ti].2.parse::<u32>() {
                    let unit = tokens[prefix_end_ti + 1].2.to_ascii_lowercase();
                    if matches!(
                        unit.as_str(),
                        "time" | "times" | "occurrence" | "occurrences" | "event" | "events"
                    ) {
                        let end_byte = tokens[prefix_end_ti + 1].1;
                        let cand = (count > 0).then_some(RepeatEnd::After { count });
                        choose_repeat_end(cand, start_byte, end_byte, &mut claims, &mut errors);
                        ti = prefix_end_ti + 2;
                        continue;
                    }
                }
            }
            ti += 1;
        }
    }

    // "until ..." / "ends [on] ..." / "ending on ..."
    {
        let tokens = tokenize_words_with_spans(source);
        let mut ti = 0;
        while ti < tokens.len() {
            let w0 = tokens[ti].2.to_ascii_lowercase();
            let (date_ti, start_byte) = if w0 == "until" {
                (ti + 1, tokens[ti].0)
            } else if matches!(w0.as_str(), "end" | "ends" | "ending") {
                if tokens.get(ti + 1).is_some_and(|t| t.2.eq_ignore_ascii_case("on")) {
                    (ti + 2, tokens[ti].0)
                } else if w0 != "ending" {
                    (ti + 1, tokens[ti].0)
                } else {
                    ti += 1;
                    continue;
                }
            } else {
                ti += 1;
                continue;
            };
            if date_ti < tokens.len() {
                if let Some((parts, end_byte, used_tokens)) =
                    parse_date_tokens(&tokens[date_ti..], context.now_ms, context.date_order, tz, false)
                {
                    let cand = parts.map(|p| RepeatEnd::On { date: p.ymd() });
                    choose_repeat_end(cand, start_byte, end_byte, &mut claims, &mut errors);
                    ti = date_ti + used_tokens;
                    continue;
                }
            }
            ti += 1;
        }
    }

    // 6. All day
    let mut is_all_day = false;
    {
        let tokens = tokenize_words_with_spans(source);
        let mut ti = 0;
        while ti < tokens.len() {
            let (s, e, w) = tokens[ti];
            let wl = w.to_ascii_lowercase();
            if wl == "all-day" || wl == "allday" {
                if !is_all_day && claims.claim(s, e, QuickIslandKind::AllDay) {
                    is_all_day = true;
                }
            } else if wl == "all"
                && tokens.get(ti + 1).is_some_and(|t| t.2.eq_ignore_ascii_case("day"))
            {
                let end = tokens[ti + 1].1;
                if !is_all_day && claims.claim(s, end, QuickIslandKind::AllDay) {
                    is_all_day = true;
                }
                ti += 2;
                continue;
            }
            ti += 1;
        }
    }

    // 7. Dates
    let mut chosen_date = weekly_days
        .as_deref()
        .map(|d| weekday_pattern_date_in(context.now_ms, d, tz));
    let mut chosen_date_is_cadence_seed = weekly_days.is_some();
    let mut explicit_date = weekly_days.is_some();
    let mut tonight = false;

    let mut choose_date = |cand: Option<DateParts>, start: usize, end: usize, is_tonight: bool, claims: &mut Claims<'_>, errors: &mut Vec<String>| {
        if !claims.claim(start, end, QuickIslandKind::Date) {
            return;
        }
        explicit_date = true;
        if is_tonight {
            tonight = true;
        }
        let Some(cand) = cand else {
            errors.push(format!("“{}” is not a real date.", source[start..end].trim()));
            return;
        };
        if chosen_date_is_cadence_seed {
            chosen_date = Some(cand);
            chosen_date_is_cadence_seed = false;
            return;
        }
        if let Some(prev) = chosen_date {
            if prev.ymd() != cand.ymd() {
                errors.push("The line names more than one date.".into());
                return;
            }
        }
        chosen_date = Some(cand);
        chosen_date_is_cadence_seed = false;
    };

    {
        let tokens = tokenize_words_with_spans(source);
        let mut ti = 0;
        while ti < tokens.len() {
            if !claims.available(tokens[ti].0, tokens[ti].1) {
                ti += 1;
                continue;
            }
            let (start_byte, date_ti) = if tokens[ti].2.eq_ignore_ascii_case("on") {
                (tokens[ti].0, ti + 1)
            } else {
                (tokens[ti].0, ti)
            };
            if date_ti < tokens.len() && claims.available(tokens[date_ti].0, tokens[date_ti].1) {
                if let Some((parts, end_byte, used_tokens)) = parse_date_tokens(
                    &tokens[date_ti..],
                    context.now_ms,
                    context.date_order,
                    tz,
                    true,
                ) {
                    if claims.available(start_byte, end_byte) {
                        let is_tonight = used_tokens == 1
                            && tokens[date_ti].2.eq_ignore_ascii_case("tonight");
                        choose_date(parts, start_byte, end_byte, is_tonight, &mut claims, &mut errors);
                        ti = date_ti + used_tokens;
                        continue;
                    }
                }
            }
            ti += 1;
        }
    }

    // 8. Durations
    let mut duration_minutes: Option<i64> = None;
    let mut choose_duration = |mins: i64, start: usize, end: usize, claims: &mut Claims<'_>, errors: &mut Vec<String>| {
        if !claims.claim(start, end, QuickIslandKind::Duration) {
            return;
        }
        if mins <= 0 {
            errors.push("Duration must be greater than zero.".into());
            return;
        }
        if let Some(prev) = duration_minutes {
            if prev != mins {
                errors.push("The line names more than one duration.".into());
            }
        } else {
            duration_minutes = Some(mins);
        }
    };

    {
        let tokens = tokenize_words_with_spans(source);
        let mut ti = 0;
        while ti < tokens.len() {
            if !claims.available(tokens[ti].0, tokens[ti].1) {
                ti += 1;
                continue;
            }
            let (start_byte, d_ti) = if tokens[ti].2.eq_ignore_ascii_case("for") {
                (tokens[ti].0, ti + 1)
            } else {
                (tokens[ti].0, ti)
            };
            if d_ti < tokens.len() {
                if let Some((mins, end_byte, used_tokens)) = parse_duration_tokens(&tokens[d_ti..]) {
                    if claims.available(start_byte, end_byte) {
                        choose_duration(mins, start_byte, end_byte, &mut claims, &mut errors);
                        ti = d_ti + used_tokens;
                        continue;
                    }
                }
            }
            ti += 1;
        }
    }

    // 9. Clocks & ranges
    let mut start_clock: Option<Clock> = None;
    let mut end_clock: Option<Clock> = None;
    let mut explicit_time = false;
    struct ClockOut<'a> {
        start_clock: &'a mut Option<Clock>,
        end_clock: &'a mut Option<Clock>,
        explicit_time: &'a mut bool,
    }
    let choose_time = |start: Option<Clock>,
                       end: Option<Clock>,
                       span_start: usize,
                       span_end: usize,
                       requires_end: bool,
                       out: &mut ClockOut<'_>,
                       claims: &mut Claims<'_>,
                       warnings: &mut Vec<String>,
                       errors: &mut Vec<String>| {
        if !claims.claim(span_start, span_end, QuickIslandKind::Time) {
            return;
        }
        *out.explicit_time = true;
        let Some(s) = start else {
            errors.push(format!("“{}” is not a valid time.", source[span_start..span_end].trim()));
            return;
        };
        if requires_end && end.is_none() {
            errors.push(format!("“{}” is not a valid time.", source[span_start..span_end].trim()));
            return;
        }
        if out.start_clock.is_some() {
            errors.push("The line names more than one start time.".into());
            return;
        }
        *out.start_clock = Some(s);
        *out.end_clock = end;
        if s.inferred || end.is_some_and(|e| e.inferred) {
            let end_str = end.map_or_else(String::new, |e| format!("–{}", e.text()));
            warnings.push(format!(
                "Interpreted the time as {}{end_str}. Add am/pm to be explicit.",
                s.text()
            ));
        }
    };

    // Compact or spaced time ranges: e.g. 11-1pm, 14:00–15:30, from 14:00 to 15:30
    {
        let tokens = tokenize_words_with_spans(source);
        let mut ti = 0;
        while ti < tokens.len() {
            let (s, e, tok) = tokens[ti];
            if !claims.available(s, e) {
                ti += 1;
                continue;
            }
            let (range_start, r_ti) = if tok.eq_ignore_ascii_case("from") {
                (s, ti + 1)
            } else {
                (s, ti)
            };
            if r_ti < tokens.len() {
                // Single token containing '-', '–', '—'
                let rt = tokens[r_ti].2;
                let sep_split = rt
                    .find(['-', '–', '—'])
                    .map(|idx| {
                        let sep_len = rt[idx..].chars().next().unwrap().len_utf8();
                        (&rt[..idx], &rt[idx + sep_len..])
                    });
                if let Some((a, b)) = sep_split {
                    if !a.is_empty() && !b.is_empty() {
                        if let Some((ca, cb)) = parse_clock_range(a, b) {
                            let r_end = tokens[r_ti].1;
                            if claims.available(range_start, r_end) {
                                choose_time(
                                    Some(ca),
                                    Some(cb),
                                    range_start,
                                    r_end,
                                    true,
                                    &mut ClockOut {
                                        start_clock: &mut start_clock,
                                        end_clock: &mut end_clock,
                                        explicit_time: &mut explicit_time,
                                    },
                                    &mut claims,
                                    &mut warnings,
                                    &mut errors,
                                );
                                ti = r_ti + 1;
                                continue;
                            }
                        }
                    }
                }
                // Multi-token range: <clock> (to|until|till|-|–|—) <clock>
                if r_ti + 2 < tokens.len() {
                    let sep = tokens[r_ti + 1].2.to_ascii_lowercase();
                    if matches!(sep.as_str(), "to" | "until" | "till" | "-" | "–" | "—") {
                        if let Some((ca, cb)) = parse_clock_range(tokens[r_ti].2, tokens[r_ti + 2].2) {
                            let r_end = tokens[r_ti + 2].1;
                            if claims.available(range_start, r_end) {
                                choose_time(
                                    Some(ca),
                                    Some(cb),
                                    range_start,
                                    r_end,
                                    true,
                                    &mut ClockOut {
                                        start_clock: &mut start_clock,
                                        end_clock: &mut end_clock,
                                        explicit_time: &mut explicit_time,
                                    },
                                    &mut claims,
                                    &mut warnings,
                                    &mut errors,
                                );
                                ti = r_ti + 3;
                                continue;
                            }
                        }
                    }
                }
            }
            ti += 1;
        }
    }

    // Explicit `at` / `@` non-bare clocks + clear standalone clocks
    {
        let tokens = tokenize_words_with_spans(source);
        let mut ti = 0;
        while ti < tokens.len() {
            let (s, e, tok) = tokens[ti];
            if !claims.available(s, e) {
                ti += 1;
                continue;
            }
            // Check "located at" — never a time!
            let preceded_by_located = ti > 0
                && tokens[ti - 1].2.eq_ignore_ascii_case("located")
                && tok.eq_ignore_ascii_case("at");
            if preceded_by_located {
                ti += 2;
                continue;
            }
            if (tok.eq_ignore_ascii_case("at") || tok == "@") && ti + 1 < tokens.len() {
                // Gather up to 2 tokens if meridiem is spaced ("at 2 p.m.")
                let next_s = tokens[ti + 1].0;
                let (clock_opt, end_byte, consumed) = combine_clock_tokens(&tokens[ti + 1..]);
                let raw_num = &source[next_s..end_byte];
                let is_bare = raw_num.bytes().all(|b| b.is_ascii_digit());
                if !is_bare {
                    if let Some(c) = clock_opt {
                        if claims.available(s, end_byte) {
                            choose_time(
                                Some(c),
                                None,
                                s,
                                end_byte,
                                false,
                                &mut ClockOut {
                                    start_clock: &mut start_clock,
                                    end_clock: &mut end_clock,
                                    explicit_time: &mut explicit_time,
                                },
                                &mut claims,
                                &mut warnings,
                                &mut errors,
                            );
                            ti += 1 + consumed;
                            continue;
                        }
                    }
                }
            } else if tok.to_ascii_lowercase().starts_with("at") && tok.len() > 2 && tok.as_bytes()[2].is_ascii_digit() {
                // "at2pm"
                let after = &tok[2..];
                if !after.bytes().all(|b| b.is_ascii_digit()) {
                    if let Some((c, _)) = try_parse_clock_word_slice(after) {
                        choose_time(
                            Some(c),
                            None,
                            s,
                            e,
                            false,
                            &mut ClockOut {
                                start_clock: &mut start_clock,
                                end_clock: &mut end_clock,
                                explicit_time: &mut explicit_time,
                            },
                            &mut claims,
                            &mut warnings,
                            &mut errors,
                        );
                        ti += 1;
                        continue;
                    }
                }
            } else if let Some(after) = tok.strip_prefix('@') {
                if !after.is_empty() && !after.bytes().all(|b| b.is_ascii_digit()) {
                    if let Some((c, _)) = try_parse_clock_word_slice(after) {
                        choose_time(
                            Some(c),
                            None,
                            s,
                            e,
                            false,
                            &mut ClockOut {
                                start_clock: &mut start_clock,
                                end_clock: &mut end_clock,
                                explicit_time: &mut explicit_time,
                            },
                            &mut claims,
                            &mut warnings,
                            &mut errors,
                        );
                        ti += 1;
                        continue;
                    }
                }
            }
            ti += 1;
        }

        // Standalone clear clocks ("2p", "14:00", "2 p.m.", "noon", "midnight")
        let mut ti = 0;
        while ti < tokens.len() {
            let (s, _e, _tok) = tokens[ti];
            if !claims.available(s, tokens[ti].1) {
                ti += 1;
                continue;
            }
            let (clock_opt, end_byte, consumed) = combine_clock_tokens(&tokens[ti..]);
            let is_bare_digits = consumed == 1
                && tokens[ti]
                    .2
                    .trim_end_matches([',', ';', '|'])
                    .bytes()
                    .all(|b| b.is_ascii_digit());
            if !is_bare_digits {
                if let Some(c) = clock_opt {
                    if claims.available(s, end_byte) {
                        choose_time(
                            Some(c),
                            None,
                            s,
                            end_byte,
                            false,
                            &mut ClockOut {
                                start_clock: &mut start_clock,
                                end_clock: &mut end_clock,
                                explicit_time: &mut explicit_time,
                            },
                            &mut claims,
                            &mut warnings,
                            &mut errors,
                        );
                        ti += consumed;
                        continue;
                    }
                }
            }
            ti += 1;
        }
    }

    // Bare number after "at" / "@" when no start clock yet
    if start_clock.is_none() {
        let untaken = claims.masked(';');
        let tokens = tokenize_words_with_spans(source);
        let mut candidates: Vec<(u8, usize, usize, String, bool)> = Vec::new();
        for ti in 0..tokens.len() {
            let (s, _e, tok) = tokens[ti];
            let preceded_by_located =
                ti > 0 && tokens[ti - 1].2.eq_ignore_ascii_case("located");
            if preceded_by_located {
                continue;
            }
            let bare_span: Option<(usize, usize, &str)> = if (tok.eq_ignore_ascii_case("at")
                || tok == "@")
                && ti + 1 < tokens.len()
            {
                let (_ns, ne, ntok) = tokens[ti + 1];
                Some((s, ne, ntok))
            } else if let Some(rest) = tok.strip_prefix('@') {
                Some((s, tokens[ti].1, rest))
            } else {
                None
            };
            if let Some((span_s, span_e, raw_num)) = bare_span {
                let lower = raw_num.to_ascii_lowercase();
                let is_ish = lower.ends_with("-ish") || lower.ends_with("ish");
                let num_only = lower.trim_end_matches("-ish").trim_end_matches("ish");
                if (1..=4).contains(&num_only.len())
                    && num_only.bytes().all(|b| b.is_ascii_digit())
                    && claims.available(span_s, span_e)
                {
                    let hk = if is_ish {
                        HouseKind::No
                    } else {
                        house_number(num_only, &untaken[span_e..])
                    };
                    if hk != HouseKind::Yes {
                        let score = clockness(num_only);
                        if score > 0 {
                            candidates.push((
                                score,
                                span_s,
                                span_e,
                                num_only.to_string(),
                                hk == HouseKind::Maybe,
                            ));
                        }
                    }
                }
            }
        }
        candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        if let Some((_, span_s, span_e, num_only, maybe_house)) = candidates.into_iter().next() {
            if let Some(mut clock) = parse_clock_token(&num_only, None, true) {
                if maybe_house {
                    warnings.push(format!(
                        "Read “{}” as {}. If it is an address, say the time as well.",
                        source[span_s..span_e].trim(),
                        clock.text()
                    ));
                    clock.inferred = false;
                }
                choose_time(
                    Some(clock),
                    None,
                    span_s,
                    span_e,
                    false,
                    &mut ClockOut {
                        start_clock: &mut start_clock,
                        end_clock: &mut end_clock,
                        explicit_time: &mut explicit_time,
                    },
                    &mut claims,
                    &mut warnings,
                    &mut errors,
                );
            }
        }
    }

    // 10. Location after `at` / `located at`
    let mut house_maybe_clock = String::new();
    if location.is_empty() {
        let mut ats: Vec<(usize, usize, bool)> = Vec::new();
        let tokens = tokenize_words_with_spans(source);
        for ti in 0..tokens.len() {
            if tokens[ti].2.eq_ignore_ascii_case("at") {
                let (start, located) = if ti > 0 && tokens[ti - 1].2.eq_ignore_ascii_case("located") {
                    (tokens[ti - 1].0, true)
                } else {
                    (tokens[ti].0, false)
                };
                // Find start of place text after `at `
                let mut from = tokens[ti].1;
                while from < source.len() && source.as_bytes()[from].is_ascii_whitespace() {
                    from += 1;
                }
                if claims.available(start, from) {
                    ats.push((start, from, located));
                }
            }
        }
        let mut words_limit = source.len();
        for &(at_start, from, located) in ats.iter().rev() {
            let mut end = from;
            while end < words_limit {
                let ch = source[end..].chars().next().unwrap();
                let next = end + ch.len_utf8();
                if !claims.available(end, next) {
                    break;
                }
                end = next;
            }
            let raw = &source[from..end];
            // Stop at `with <person>` or `w/ <person>`
            let with_cut = find_with_split(raw).unwrap_or(raw.len());
            let mut text = raw[..with_cut].trim();
            text = strip_trailing_place_connectors(text);
            if text.is_empty() {
                continue;
            }
            let num_digits: String = text.chars().take_while(|c| c.is_ascii_digit()).collect();
            let is_house = !num_digits.is_empty()
                && house_number(&num_digits, &text[num_digits.len()..]) == HouseKind::Yes;
            if !located && !is_house {
                if let Some(obj_pos) = matches_object_of_at(&source[..at_start]) {
                    words_limit = obj_pos;
                    continue;
                }
                if is_not_a_place(text) {
                    words_limit = at_start;
                    continue;
                }
            }
            let claim_end = if end == words_limit && words_limit < source.len() || with_cut < raw.len() {
                from + raw.find(text).map_or(text.len(), |r| r + text.len())
            } else {
                end
            };
            if !claims.title_with(Some((at_start, claim_end))).is_empty()
                && claims.claim(at_start, claim_end, QuickIslandKind::Location)
            {
                location = text.to_string();
                if is_house && !located && clockness(&num_digits) > 0 {
                    house_maybe_clock = text.to_string();
                }
                break;
            }
        }
    }

    if is_all_day && explicit_time {
        errors.push("An all-day event cannot also have a start time.".into());
    }
    if is_all_day && duration_minutes.is_some() {
        errors.push("Use dates, not minutes or hours, to span an all-day event.".into());
    }
    if end_clock.is_some() && duration_minutes.is_some() {
        warnings.push("The explicit end time takes precedence over the duration.".into());
    }

    let seed_date = baseline
        .date
        .parse::<jiff::civil::Date>()
        .map(|d| DateParts {
            year: d.year(),
            month: d.month(),
            day: d.day(),
        })
        .unwrap_or_else(|_| parts_of_in(context.now_ms, tz));
    let event_date = chosen_date.unwrap_or(seed_date);
    if let Some(ref wdays) = weekly_days {
        let code = super::eventform::weekday_code_for_date(&event_date.ymd());
        if !wdays.contains(&code) {
            errors.push("The event date must be one of the selected repeat days.".into());
        }
    }
    if tonight && start_clock.is_none() {
        start_clock = Some(Clock {
            hour: 19,
            minute: 0,
            inferred: false,
        });
        explicit_time = true;
    }
    if !house_maybe_clock.is_empty() && !explicit_time && !is_all_day {
        warnings.push(format!(
            "Read “{house_maybe_clock}” as the place, so no start time is set."
        ));
    }

    let default_start = parse_clock_token(&baseline.start, None, false).unwrap_or(Clock {
        hour: 9,
        minute: 0,
        inferred: false,
    });
    let chosen_clock = if is_all_day {
        Clock {
            hour: 12,
            minute: 0,
            inferred: false,
        }
    } else {
        start_clock.unwrap_or(default_start)
    };
    let start_ms_opt = local_instant_in(event_date, chosen_clock, tz);
    let mut value = baseline.clone();
    value.calendar_id = calendar_id;

    match start_ms_opt {
        None => {
            errors.push(format!(
                "{} does not contain the requested local time in this time zone.",
                event_date.ymd()
            ));
        }
        Some(start_ms) if is_all_day => {
            let mut v = blank_value_at_in(start_ms, calendar_id, None, context.default_duration_minutes, tz);
            v.is_all_day = true;
            v.date = event_date.ymd();
            v.end_date = event_date.ymd();
            v.source_start_ms = None;
            v.source_end_ms = None;
            value = v;
        }
        Some(start_ms) => {
            let dur_ms = duration_minutes.unwrap_or(context.default_duration_minutes) * 60_000;
            let end_ms = if let Some(ec) = end_clock {
                match local_instant_in(event_date, ec, tz) {
                    None => {
                        errors.push(format!(
                            "{} does not contain the requested end time in this time zone.",
                            event_date.ymd()
                        ));
                        start_ms + dur_ms
                    }
                    Some(same_day_end) if same_day_end <= start_ms => event_date
                        .add_days(1)
                        .and_then(|nd| local_instant_in(nd, ec, tz))
                        .unwrap_or(start_ms + dur_ms),
                    Some(same_day_end) => same_day_end,
                }
            } else {
                start_ms + dur_ms
            };
            value = blank_value_at_in(start_ms, calendar_id, Some(end_ms), context.default_duration_minutes, tz);
        }
    }

    value.title = claims.title();
    value.location = location;
    value.description = description;
    value.video_call = video_call;
    value.guests = guests;
    value.repeat = repeat.clone();
    if let Some(wd) = weekly_days {
        value.weekly_days = wd;
    }
    value.repeat_end = repeat_end.clone();

    if repeat_end != RepeatEnd::Never && repeat == "never" {
        errors.push("Add a repeat pattern before saying when the series ends.".into());
    }
    if let Some(err) = repeat_end_problem(&value) {
        errors.push(err);
    }

    let selected_cal = calendar_id.and_then(|id| context.calendars.iter().find(|c| c.id == id));
    if calendar_id.is_none() || selected_cal.is_none() {
        errors.push("Choose a writable calendar before creating the event.".into());
    }
    if !value.guests.is_empty() && selected_cal.is_some_and(|c| c.provider != "google") {
        errors.push("Email invitations require a Google calendar.".into());
    }
    if let Some(verr) = video_call_problem(&value, selected_cal.map_or("", |c| c.provider.as_str()))
    {
        errors.push(verr);
    }

    let dedup = |items: Vec<String>| -> Vec<String> {
        let mut seen = HashSet::new();
        items
            .into_iter()
            .filter(|s| seen.insert(s.clone()))
            .collect()
    };
    let warnings = dedup(warnings);
    let errors = dedup(errors);
    let ready = !source.trim().is_empty() && errors.is_empty();

    QuickEventResult {
        value,
        baseline,
        islands: claims.islands,
        warnings,
        errors,
        ready,
        explicit_time,
        explicit_date,
    }
}

fn is_camel_weekday_code(tok: &str) -> bool {
    let mut rest = tok;
    let mut count = 0;
    while !rest.is_empty() {
        let matched = [
            "Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Su", "Mo", "Tu", "We", "Th", "Fr",
            "Sa", "S", "M", "T", "W", "R", "F",
        ]
        .iter()
        .find(|&&p| rest.starts_with(p));
        let Some(m) = matched else {
            return false;
        };
        rest = &rest[m.len()..];
        count += 1;
    }
    count >= 2
}

fn is_street_st_context(source: &str, st_start: usize) -> bool {
    let before = source[..st_start].trim_end();
    let tokens: Vec<&str> = before.split_whitespace().collect();
    for back in 2..=5 {
        if tokens.len() >= back {
            let idx = tokens.len() - back;
            let cur = tokens[idx];
            let prev = tokens.get(idx.wrapping_sub(1)).copied().unwrap_or("");
            if cur.bytes().all(|b| b.is_ascii_digit())
                && !cur.is_empty()
                && (prev.eq_ignore_ascii_case("at") || prev == "@")
            {
                return true;
            }
            if let Some(after_at) = cur.strip_prefix('@') {
                if !after_at.is_empty() && after_at.bytes().all(|b| b.is_ascii_digit()) {
                    return true;
                }
            }
        }
    }
    false
}

fn parse_date_tokens(
    tokens: &[(usize, usize, &str)],
    now_ms: i64,
    date_order: DateOrder,
    tz: &TimeZone,
    allow_tonight_and_ordinal: bool,
) -> Option<(Option<DateParts>, usize, usize)> {
    let (s0, e0, w0) = tokens[0];
    let w0l = w0.to_ascii_lowercase();
    let _ = s0;

    // today / tomorrow / tmr / tmrw / tonight
    if matches!(w0l.as_str(), "today" | "tomorrow" | "tmr" | "tmrw")
        || (allow_tonight_and_ordinal && w0l == "tonight")
    {
        let base = parts_of_in(now_ms, tz);
        let p = if w0l == "today" || w0l == "tonight" {
            Some(base)
        } else {
            base.add_days(1)
        };
        return Some((p, e0, 1));
    }

    // (next|this) <weekday>
    if matches!(w0l.as_str(), "next" | "this") && tokens.len() >= 2 {
        if let Some(wd) = weekday_sun0_num(tokens[1].2) {
            return Some((
                Some(weekday_date_in(now_ms, wd, w0l == "next", tz)),
                tokens[1].1,
                2,
            ));
        }
    }
    if let Some(wd) = weekday_sun0_num(&w0l) {
        return Some((Some(weekday_date_in(now_ms, wd, false, tz)), e0, 1));
    }

    // YYYY-MM-DD
    if let Some((y_s, rest)) = w0.split_once('-') {
        if y_s.len() == 4 && y_s.bytes().all(|b| b.is_ascii_digit()) {
            if let Some((m_s, d_s)) = rest.split_once('-') {
                if let (Ok(y), Ok(m), Ok(d)) =
                    (y_s.parse::<i16>(), m_s.parse::<i8>(), d_s.parse::<i8>())
                {
                    return Some((valid_date(y, m, d), e0, 1));
                }
            }
        }
    }

    // M/D or M/D/YYYY
    if w0.contains('/') {
        let parts: Vec<&str> = w0.split('/').collect();
        if (parts.len() == 2 || parts.len() == 3)
            && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        {
            if let (Ok(a), Ok(b)) = (parts[0].parse::<i8>(), parts[1].parse::<i8>()) {
                let yr = parts.get(2).and_then(|s| year_of(s));
                let order = if a > 12 {
                    DateOrder::Dmy
                } else if b > 12 {
                    DateOrder::Mdy
                } else {
                    date_order
                };
                let (m, d) = match order {
                    DateOrder::Mdy => (a, b),
                    DateOrder::Dmy => (b, a),
                };
                return Some((future_date_in(m, d, yr, now_ms, tz), e0, 1));
            }
        }
    }

    // D.M.YYYY or M-D-YYYY
    for sep in ['.', '-'] {
        let parts: Vec<&str> = w0.split(sep).collect();
        if parts.len() == 3 && parts[2].len() == 4 && parts.iter().all(|p| p.bytes().all(|b| b.is_ascii_digit())) {
            if let (Ok(a), Ok(b), Ok(y)) = (parts[0].parse::<i8>(), parts[1].parse::<i8>(), parts[2].parse::<i16>()) {
                let order = if a > 12 { DateOrder::Dmy } else if b > 12 { DateOrder::Mdy } else { date_order };
                let (m, d) = match order {
                    DateOrder::Mdy => (a, b),
                    DateOrder::Dmy => (b, a),
                };
                return Some((valid_date(y, m, d), e0, 1));
            }
        }
    }

    // Named month first: "Sep 4", "Sep 4th, 2026"
    if let Some(m) = month_num(w0.trim_end_matches('.')) {
        if tokens.len() >= 2 {
            let day_tok = tokens[1].2.trim_end_matches(',');
            if let Some(d) = strip_ordinal_day(day_tok) {
                let mut used = 2;
                let mut end = tokens[1].1;
                let mut yr = None;
                if tokens.get(2).is_some_and(|t| t.2.len() == 4 && t.2.bytes().all(|b| b.is_ascii_digit())) {
                    yr = year_of(tokens[2].2);
                    used = 3;
                    end = tokens[2].1;
                }
                return Some((future_date_in(m, d, yr, now_ms, tz), end, used));
            }
        }
    }

    // Day first + named month: "4 Sept 2026", "4th Sep"
    if let Some(d) = strip_ordinal_day(w0) {
        if let Some(m) = tokens.get(1).and_then(|t| month_num(t.2.trim_end_matches('.'))) {
            let mut used = 2;
            let mut end = tokens[1].1;
            let mut yr = None;
            if tokens.get(2).is_some_and(|t| t.2.len() == 4 && t.2.bytes().all(|b| b.is_ascii_digit())) {
                yr = year_of(tokens[2].2);
                used = 3;
                end = tokens[2].1;
            }
            return Some((future_date_in(m, d, yr, now_ms, tz), end, used));
        }
    }

    // Ordinal day ("on the 4th" / "4th") excluding street names ("5th Ave")
    if allow_tonight_and_ordinal {
        let (ord_ti, extra) = if w0l == "the" && tokens.len() >= 2 {
            (1, 1)
        } else {
            (0, 0)
        };
        let ord_tok = tokens[ord_ti].2;
        if has_ordinal_suffix(ord_tok) {
            if let Some(day) = strip_ordinal_day(ord_tok) {
                let next_is_street = tokens
                    .get(ord_ti + 1)
                    .is_some_and(|t| is_street_word(t.2));
                if !next_is_street {
                    let now_p = parts_of_in(now_ms, tz);
                    let mut month = now_p.month;
                    let mut year = now_p.year;
                    let mut cand = valid_date(year, month, day);
                    let past = cand.is_none_or(|c| {
                        local_instant_in(
                            c,
                            Clock {
                                hour: 23,
                                minute: 59,
                                inferred: false,
                            },
                            tz,
                        )
                        .is_some_and(|ms| ms < now_ms)
                    });
                    if past {
                        month += 1;
                        if month == 13 {
                            month = 1;
                            year += 1;
                        }
                        cand = valid_date(year, month, day);
                    }
                    return Some((cand, tokens[ord_ti].1, 1 + extra));
                }
            }
        }
    }

    None
}

fn has_ordinal_suffix(tok: &str) -> bool {
    let l = tok.to_ascii_lowercase();
    (l.ends_with("st") || l.ends_with("nd") || l.ends_with("rd") || l.ends_with("th"))
        && l.len() >= 3
        && l[..l.len() - 2].bytes().all(|b| b.is_ascii_digit())
}

fn strip_ordinal_day(tok: &str) -> Option<i8> {
    let l = tok.to_ascii_lowercase();
    let num_s = l
        .strip_suffix("st")
        .or_else(|| l.strip_suffix("nd"))
        .or_else(|| l.strip_suffix("rd"))
        .or_else(|| l.strip_suffix("th"))
        .unwrap_or(&l);
    if num_s.is_empty() || !num_s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    num_s.parse::<i8>().ok()
}

fn parse_duration_tokens(tokens: &[(usize, usize, &str)]) -> Option<(i64, usize, usize)> {
    let (_, e0, w0) = tokens[0];
    let w0l = w0.to_ascii_lowercase();

    // "half hour", "half an hour", "half a hour"
    if w0l == "half" {
        if tokens.get(1).is_some_and(|t| matches!(t.2.to_ascii_lowercase().as_str(), "a" | "an"))
            && tokens.get(2).is_some_and(|t| t.2.eq_ignore_ascii_case("hour"))
        {
            return Some((30, tokens[2].1, 3));
        }
        if tokens.get(1).is_some_and(|t| t.2.eq_ignore_ascii_case("hour")) {
            return Some((30, tokens[1].1, 2));
        }
    }
    // "½h", "½ hour"
    if let Some(rest) = w0l.strip_prefix('½') {
        if matches!(rest, "h" | "hr" | "hour") {
            return Some((30, e0, 1));
        }
        if rest.is_empty()
            && tokens
                .get(1)
                .is_some_and(|t| matches!(t.2.to_ascii_lowercase().as_str(), "h" | "hr" | "hour"))
        {
            return Some((30, tokens[1].1, 2));
        }
    }
    // "a hour" / "an hour" / "one hour"
    if matches!(w0l.as_str(), "a" | "an" | "one")
        && tokens.get(1).is_some_and(|t| t.2.eq_ignore_ascii_case("hour"))
    {
        return Some((60, tokens[1].1, 2));
    }
    // "quarter of an hour" / "a quarter of an hour"
    let q_idx = if matches!(w0l.as_str(), "a" | "an") { 1 } else { 0 };
    if tokens.get(q_idx).is_some_and(|t| t.2.eq_ignore_ascii_case("quarter")) {
        if tokens.get(q_idx + 1).is_some_and(|t| t.2.eq_ignore_ascii_case("of"))
            && tokens
                .get(q_idx + 2)
                .is_some_and(|t| matches!(t.2.to_ascii_lowercase().as_str(), "a" | "an"))
            && tokens.get(q_idx + 3).is_some_and(|t| t.2.eq_ignore_ascii_case("hour"))
        {
            return Some((15, tokens[q_idx + 3].1, q_idx + 4));
        }
        if tokens.get(q_idx + 1).is_some_and(|t| t.2.eq_ignore_ascii_case("hour")) {
            return Some((15, tokens[q_idx + 1].1, q_idx + 2));
        }
    }

    // Compact or spaced hours/minutes: "30m", "30 min", ".5h", "1.5 hours", "1h 30m"
    let is_h_unit = |s: &str| matches!(s, "h" | "hr" | "hrs" | "hour" | "hours");
    let is_m_unit = |s: &str| matches!(s, "m" | "min" | "mins" | "minute" | "minutes");

    if let Some((num, unit)) = split_num_unit(&w0l) {
        if is_h_unit(unit) {
            let mins = (num * 60.0).round() as i64;
            return Some((mins, e0, 1));
        }
        if is_m_unit(unit) {
            return Some((num.round() as i64, e0, 1));
        }
    }

    if let Ok(num) = w0l.parse::<f64>() {
        if let Some((_, e1, u1)) = tokens.get(1) {
            let u1l = u1.to_ascii_lowercase();
            if is_h_unit(&u1l) {
                let mut mins = (num * 60.0).round() as i64;
                let mut end = *e1;
                let mut used = 2;
                if let Some((_, e2, w2)) = tokens.get(2) {
                    let w2l = w2.to_ascii_lowercase();
                    if let Some((m2, mu2)) = split_num_unit(&w2l) {
                        if is_m_unit(mu2) {
                            mins += m2.round() as i64;
                            end = *e2;
                            used = 3;
                        }
                    } else if let Ok(m2) = w2l.parse::<i64>() {
                        if tokens
                            .get(3)
                            .is_some_and(|t| is_m_unit(&t.2.to_ascii_lowercase()))
                        {
                            mins += m2;
                            end = tokens[3].1;
                            used = 4;
                        }
                    }
                }
                return Some((mins, end, used));
            }
            if is_m_unit(&u1l) {
                return Some((num.round() as i64, *e1, 2));
            }
        }
    }

    None
}

fn split_num_unit(s: &str) -> Option<(f64, &str)> {
    let mut split = 0;
    let mut seen_dot = false;
    for (i, ch) in s.char_indices() {
        if ch.is_ascii_digit() {
            split = i + 1;
        } else if ch == '.' && !seen_dot {
            seen_dot = true;
            split = i + 1;
        } else {
            break;
        }
    }
    if split == 0 || split == s.len() {
        return None;
    }
    let num_str = &s[..split];
    if num_str == "." {
        return None;
    }
    let num: f64 = num_str.parse().ok()?;
    Some((num, &s[split..]))
}

fn combine_clock_tokens(tokens: &[(usize, usize, &str)]) -> (Option<Clock>, usize, usize) {
    let w0 = tokens[0].2;
    let end0 = tokens[0].1;
    // Two-token clock like "2 p.m." or "2 pm"
    if tokens.len() >= 2 && w0.bytes().all(|b| b.is_ascii_digit() || b == b':' || b == b'.') {
        let w1l = tokens[1].2.to_ascii_lowercase().replace('.', "");
        if matches!(w1l.as_str(), "a" | "am" | "p" | "pm") {
            let combined = format!("{w0}{w1l}");
            if let Some(c) = parse_clock_token(&combined, None, false) {
                return (Some(c), tokens[1].1, 2);
            }
        }
    }
    let (c_opt, slice_len) = match try_parse_clock_word_slice(w0) {
        Some((c, len)) => (Some(c), len),
        None => (None, w0.len()),
    };
    let end = if c_opt.is_some() {
        tokens[0].0 + slice_len
    } else {
        end0
    };
    (c_opt, end, 1)
}

fn find_with_split(raw: &str) -> Option<usize> {
    let lower = raw.to_ascii_lowercase();
    for pat in [" with ", " w/ "] {
        if let Some(idx) = lower.find(pat) {
            if !raw[idx + pat.len()..].trim().is_empty() {
                return Some(idx);
            }
        }
    }
    None
}

fn strip_trailing_place_connectors(mut s: &str) -> &str {
    loop {
        let trimmed = s.trim_end_matches(|c: char| {
            c.is_whitespace() || matches!(c, ',' | ';' | '|' | '·' | '–' | '—' | '-')
        });
        let lower = trimmed.to_ascii_lowercase();
        let mut matched_conn = false;
        for conn in [
            "and", "with", "on", "for", "from", "to", "by", "invite", "invites",
        ] {
            if lower == conn {
                s = "";
                matched_conn = true;
                break;
            }
            if lower.ends_with(conn) {
                let idx = trimmed.len() - conn.len();
                if trimmed[..idx].chars().next_back().is_some_and(char::is_whitespace) {
                    s = &trimmed[..idx];
                    matched_conn = true;
                    break;
                }
            }
        }
        if !matched_conn {
            return trimmed;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewRow {
    pub label: &'static str,
    pub value: String,
}

pub fn quick_preview_rows_in(
    result: &QuickEventResult,
    calendars: &[CalendarRow],
    date_format: DateFormat,
    time_format: TimeFormat,
    tz: &TimeZone,
) -> Vec<PreviewRow> {
    let v = &result.value;
    let start_ms = super::eventform::to_ms_in(&v.date, &v.start, tz).unwrap_or(0);
    let end_ms = super::eventform::to_ms_in(&v.end_date, &v.end, tz).unwrap_or(start_ms);
    let sd = zoned_at(start_ms, tz).date();
    let date_str = match date_format {
        DateFormat::Locale => format!(
            "{}, {} {}, {}",
            short_weekday(sd.weekday()),
            short_month(sd.month()),
            sd.day(),
            sd.year()
        ),
        _ => date_format.display(sd),
    };
    let time_str = if v.is_all_day {
        "All day".into()
    } else {
        format!(
            "{}–{}",
            format_clock_in(start_ms, time_format, tz),
            format_clock_in(end_ms, time_format, tz)
        )
    };
    let mut rows = vec![
        PreviewRow {
            label: "Title",
            value: if v.title.is_empty() {
                "(no title)".into()
            } else {
                v.title.clone()
            },
        },
        PreviewRow {
            label: "When",
            value: format!("{date_str} · {time_str}"),
        },
    ];

    if v.repeat != "never" {
        let rep = if v.repeat == "weekdays" {
            "Every weekday".to_string()
        } else if v.repeat == "weekly" {
            let names: Vec<String> = v
                .weekly_days
                .iter()
                .map(|d| d.name()[..3].to_string())
                .collect();
            format!("Weekly · {}", names.join(", "))
        } else {
            let mut chars = v.repeat.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => v.repeat.clone(),
            }
        };
        rows.push(PreviewRow {
            label: "Repeats",
            value: rep,
        });
        match &v.repeat_end {
            RepeatEnd::On { date } => {
                let shown = if let Ok(d) = date.parse::<jiff::civil::Date>() {
                    match date_format {
                        DateFormat::Locale => {
                            format!("{} {}, {}", short_month(d.month()), d.day(), d.year())
                        }
                        _ => date_format.display(d),
                    }
                } else {
                    date.clone()
                };
                rows.push(PreviewRow {
                    label: "Ends",
                    value: format!("On {shown}"),
                });
            }
            RepeatEnd::After { count } => {
                rows.push(PreviewRow {
                    label: "Ends",
                    value: format!(
                        "After {count} occurrence{}",
                        if *count == 1 { "" } else { "s" }
                    ),
                });
            }
            RepeatEnd::Never => {}
        }
    }

    if !v.location.is_empty() {
        rows.push(PreviewRow {
            label: "Location",
            value: v.location.clone(),
        });
    }
    if let Some(ref vc) = v.video_call {
        let prov = match vc.provider {
            VideoProvider::GoogleMeet => "Google Meet",
            VideoProvider::Zoom => "Zoom",
            VideoProvider::Other => meeting_provider(vc.uri.as_deref()).unwrap_or("Video call"),
        };
        rows.push(PreviewRow {
            label: "Video",
            value: match &vc.uri {
                Some(uri) => format!("{prov} · {uri}"),
                None => prov.to_string(),
            },
        });
    }
    if !v.guests.is_empty() {
        let list: Vec<String> = v
            .guests
            .iter()
            .map(|g| {
                if g.optional {
                    format!("{} (optional)", g.email)
                } else {
                    g.email.clone()
                }
            })
            .collect();
        rows.push(PreviewRow {
            label: "Guests",
            value: format!("{} · invitations will be emailed", list.join(", ")),
        });
    }
    if let Some(cal) = v
        .calendar_id
        .and_then(|id| calendars.iter().find(|c| c.id == id))
    {
        rows.push(PreviewRow {
            label: "Calendar",
            value: cal.summary.clone(),
        });
    }
    if !v.description.is_empty() {
        rows.push(PreviewRow {
            label: "Notes",
            value: v.description.clone(),
        });
    }
    let _ = (Timestamp::UNIX_EPOCH, long_month(1));
    rows
}

pub const QUICK_EVENT_EXAMPLES: &[&str] = &[
    "30m at 2p Meet with Tim",
    "tomorrow 14:00–15:30 Design review invite ana@example.com",
    "MWF 9am Team sync +meet",
    "TTh 10am Office hours for 8 occurrences",
    "Lunch Fri noon at Cafe Central",
    "Demo 8/30 3pm 45m cal:Work optional:sam@example.com",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_cal(id: i64, summary: &str, provider: &str, email: &str) -> CalendarRow {
        CalendarRow {
            id,
            account_id: id,
            account_email: email.into(),
            summary: summary.into(),
            provider_summary: summary.into(),
            label_override: None,
            color_hex: None,
            color_override: None,
            selected: true,
            sync_enabled: true,
            is_primary: id == 1,
            access_role: "owner".into(),
            supports_events: true,
            provider: provider.into(),
        }
    }

    fn ctx() -> QuickEventContext {
        let utc = TimeZone::UTC;
        let now_ms = jiff::civil::date(2026, 8, 25)
            .at(10, 10, 0, 0)
            .to_zoned(utc.clone())
            .unwrap()
            .timestamp()
            .as_millisecond();
        let anchor_day_ms = jiff::civil::date(2026, 8, 25)
            .at(0, 0, 0, 0)
            .to_zoned(utc)
            .unwrap()
            .timestamp()
            .as_millisecond();
        QuickEventContext {
            now_ms,
            anchor_day_ms,
            calendar_id: Some(1),
            default_duration_minutes: 60,
            calendars: vec![
                mk_cal(1, "Personal", "google", "me@example.com"),
                mk_cal(2, "Work", "google", "work@example.com"),
                mk_cal(3, "Home", "caldav", "home@example.com"),
            ],
            date_order: DateOrder::Mdy,
        }
    }

    #[test]
    fn nlp_compact_ranges_emoji_and_dates() {
        let utc = TimeZone::UTC;
        let c = ctx();

        let p = parse_quick_event_in("🗓️ Meet Tim 30m at 2p invite tim@example.com", &c, &utc);
        assert!(p.errors.is_empty());
        assert_eq!(p.value.title, "🗓️ Meet Tim");
        assert_eq!(p.value.start, "14:00");
        assert_eq!(p.value.end, "14:30");
        assert_eq!(p.value.guests.len(), 1);

        let r1 = parse_quick_event_in("Review 11-1pm", &c, &utc);
        assert_eq!((r1.value.start.as_str(), r1.value.end.as_str()), ("11:00", "13:00"));
        let r2 = parse_quick_event_in("Deploy 11pm-1", &c, &utc);
        assert_eq!((r2.value.start.as_str(), r2.value.end.as_str(), r2.value.end_date.as_str()), ("23:00", "01:00", "2026-08-26"));
        let r3 = parse_quick_event_in("Workout 6-7", &c, &utc);
        assert_eq!((r3.value.start.as_str(), r3.value.end.as_str()), ("18:00", "19:00"));

        for (line, wanted) in [
            ("tomorrow 2p Call", "2026-08-26"),
            ("Fri 2p Call", "2026-08-28"),
            ("next Tue 2p Call", "2026-09-01"),
            ("2026-09-04 2p Call", "2026-09-04"),
            ("Sep 4 2p Call", "2026-09-04"),
            ("4 Sept 2026 2p Call", "2026-09-04"),
            ("9/4 2p Call", "2026-09-04"),
            ("on the 4th 2p Call", "2026-09-04"),
        ] {
            let parsed = parse_quick_event_in(line, &c, &utc);
            assert!(parsed.errors.is_empty(), "{line}: {:?}", parsed.errors);
            assert_eq!(parsed.value.date, wanted, "{line}");
            assert_eq!(parsed.value.title, "Call", "{line}");
        }
    }

    #[test]
    fn nlp_recurrence_endings_directives_and_house_numbers() {
        let utc = TimeZone::UTC;
        let c = ctx();

        let mwf = parse_quick_event_in("MWF at 9am Team sync until Sep 30", &c, &utc);
        assert!(mwf.errors.is_empty());
        assert_eq!(mwf.value.date, "2026-08-26");
        assert_eq!(mwf.value.weekly_days, vec![WeekdayCode::Mo, WeekdayCode::We, WeekdayCode::Fr]);
        assert_eq!(mwf.value.repeat_end, RepeatEnd::On { date: "2026-09-30".into() });

        let tth = parse_quick_event_in("TTh 10am Office hours for 8 occurrences", &c, &utc);
        assert!(tth.errors.is_empty());
        assert_eq!(tth.value.repeat_end, RepeatEnd::After { count: 8 });

        let addr = parse_quick_event_in(
            "hockey tomorrow 9am for 90 min at 2029 E Example Ridge Anytown, WI 53000",
            &c,
            &utc,
        );
        assert!(addr.errors.is_empty());
        assert_eq!(addr.value.title, "hockey");
        assert_eq!(addr.value.start, "09:00");
        assert_eq!(addr.value.end, "10:30");
        assert_eq!(addr.value.location, "2029 E Example Ridge Anytown, WI 53000");

        let obj_at = parse_quick_event_in("Look at the budget at HQ 3pm", &c, &utc);
        assert!(obj_at.errors.is_empty());
        assert_eq!(obj_at.value.title, "Look at the budget");
        assert_eq!(obj_at.value.location, "HQ");

        let directives = parse_quick_event_in(
            r#"2p 45m Project kickoff loc:"Room 4 West" note:"Bring the draft" cal:Work"#,
            &c,
            &utc,
        );
        assert!(directives.errors.is_empty());
        assert_eq!(directives.value.location, "Room 4 West");
        assert_eq!(directives.value.description, "Bring the draft");
        assert_eq!(directives.value.calendar_id, Some(2));
    }

    #[test]
    fn nlp_errors_warnings_and_video_calls() {
        let utc = TimeZone::UTC;
        let c = ctx();

        let meet = parse_quick_event_in("30m 2p Meet Tim +meet", &c, &utc);
        assert!(meet.errors.is_empty());
        assert_eq!(meet.value.video_call.as_ref().unwrap().provider, VideoProvider::GoogleMeet);

        let both = parse_quick_event_in("2p Call +meet +zoom", &c, &utc);
        assert!(!both.ready);
        assert!(both.errors.join(" ").contains("both Zoom and Google Meet"));

        let caldav_invite = parse_quick_event_in("2p Call invite a@example.com cal:Home", &c, &utc);
        assert!(!caldav_invite.ready);
        assert!(caldav_invite.errors.join(" ").contains("Google calendar"));

        let ambig_s = parse_quick_event_in("every S at 9am Sync", &c, &utc);
        assert!(!ambig_s.ready);
        assert!(ambig_s.errors.join(" ").contains("Su or Sa"));

        let preview = quick_preview_rows_in(&mwf_sample(&c, &utc), &c.calendars, DateFormat::Iso, TimeFormat::H24, &utc);
        assert!(preview.iter().any(|r| r.label == "Repeats" && r.value.contains("Mon, Wed, Fri")));
    }

    fn mwf_sample(c: &QuickEventContext, utc: &TimeZone) -> QuickEventResult {
        parse_quick_event_in("MWF 9am Team sync for 8 occurrences", c, utc)
    }
}
