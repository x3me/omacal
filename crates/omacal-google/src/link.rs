//! Google Calendar's own web link for one event, the one its "Copy link"
//! hands out and the API returns as `htmlLink`.
//!
//! Built here rather than stored from `htmlLink` because sync reads series
//! masters, not occurrences: the API only names the link of a row it
//! returned, and the occurrence the user clicked is usually not one.
//!
//! The link is `https://www.google.com/calendar/event?eid=` followed by
//! unpadded URL-safe base64 of `"{event id} {calendar id}"`, where the
//! calendar id is shortened for Google's own domains (see
//! [`calendar_part`]). Checked against `htmlLink` values the API returned
//! for a user's primary calendar, a group calendar, a subscribed iCal
//! calendar and Google's holiday calendar, and the occurrence ids
//! against every stored exception of a real account (2,445 rows, none
//! different). The `ctz` parameter Google appends is left off on purpose:
//! without it the page opens in the reader's own time zone, which is the
//! one they want when the link was sent to them.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;

const EVENT_URL: &str = "https://www.google.com/calendar/event?eid=";

/// Google's own domains and the letter its links shorten each to. A calendar
/// outside them (a person's address on a Workspace domain) is written out in
/// full, as Google writes it.
///
/// `@gmail.com` is read off links people published: of the 18 found on GitHub
/// for a Gmail calendar (2026-12-27), every one ends in `@m` and none spells
/// the address out.
const SHORT_DOMAINS: &[(&str, &str)] = &[
    ("@gmail.com", "@m"),
    ("@group.calendar.google.com", "@g"),
    ("@group.v.calendar.google.com", "@v"),
    ("@import.calendar.google.com", "@i"),
];

/// The calendar half of the `eid`, as Google writes it.
pub fn calendar_part(calendar_id: &str) -> String {
    for (domain, short) in SHORT_DOMAINS {
        if let Some(stem) = calendar_id.strip_suffix(domain) {
            return format!("{stem}{short}");
        }
    }
    calendar_id.to_string()
}

/// The id Google gives one occurrence of a series: the series id, less any
/// `_R…` suffix a split series carries, then `_` and the occurrence's
/// original start — `20270106T203000Z` for a timed series, `20270106` for
/// an all-day one.
///
/// The `_R` suffix is Google's mark for the second half of a series that was
/// split ("this and following"): `abc_R20260826T123000` is the master, and
/// its occurrences are `abc_20270106T133000Z`, not
/// `abc_R20260826T123000_20270106T133000Z`.
pub fn occurrence_id(series_id: &str, original_start: &str) -> String {
    format!("{}_{original_start}", series_stem(series_id))
}

/// `series_id` without a trailing `_R` and a basic-format date or date-time.
/// Anything else that happens to contain `_R` is an id of its own and is
/// left alone.
fn series_stem(series_id: &str) -> &str {
    let Some((stem, stamp)) = series_id.rsplit_once("_R") else {
        return series_id;
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let is_stamp = match stamp.split_once('T') {
        None => stamp.len() == 8 && digits(stamp),
        Some((date, time)) => date.len() == 8 && digits(date) && time.len() == 6 && digits(time),
    };
    if is_stamp { stem } else { series_id }
}

/// The link to `event_id` as it sits on `calendar_id`.
pub fn event_link(event_id: &str, calendar_id: &str) -> String {
    let eid = URL_SAFE_NO_PAD.encode(format!("{event_id} {}", calendar_part(calendar_id)));
    format!("{EVENT_URL}{eid}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Christmas Day on Google's public US holiday calendar, with the
    /// `htmlLink` the API returned for it (less `&ctz=…`): the one example
    /// here that is Google's own output rather than worked out by hand, and
    /// public, so it can sit in a test.
    #[test]
    fn a_holiday_matches_the_link_google_returned() {
        assert_eq!(
            event_link("20261225_q1cjdk9utc6u8gie59mrlsh778", "en.usa#holiday@group.v.calendar.google.com"),
            "https://www.google.com/calendar/event?eid=MjAyNjEyMjVfcTFjamRrOXV0YzZ1OGdpZTU5bXJsc2g3NzggZW4udXNhI2hvbGlkYXlAdg",
        );
    }

    #[test]
    fn googles_calendar_domains_are_shortened_and_others_are_not() {
        assert_eq!(calendar_part("team.example_abc123@group.calendar.google.com"), "team.example_abc123@g");
        assert_eq!(calendar_part("en.usa#holiday@group.v.calendar.google.com"), "en.usa#holiday@v");
        assert_eq!(calendar_part("abc123@import.calendar.google.com"), "abc123@i");
        assert_eq!(calendar_part("ana@gmail.com"), "ana@m");
        assert_eq!(calendar_part("ana@example.com"), "ana@example.com");
        // Only a whole trailing domain: one that merely contains it is
        // somebody's address.
        assert_eq!(
            calendar_part("x@group.calendar.google.com.example.org"),
            "x@group.calendar.google.com.example.org",
        );
    }

    /// Decoded, the `eid` is the event id, one space, the calendar part.
    /// Unpadded, as Google writes it: 28 bytes, which padded base64 would
    /// end with `=`.
    #[test]
    fn the_eid_is_the_event_and_its_calendar() {
        let link = event_link("abc_20270106T203000Z", "teams@group.calendar.google.com");
        let eid = link.strip_prefix(EVENT_URL).unwrap();
        assert!(!eid.contains('='), "padded: {eid}");
        let decoded = URL_SAFE_NO_PAD.decode(eid).unwrap();
        assert_eq!(String::from_utf8(decoded).unwrap(), "abc_20270106T203000Z teams@g");
    }

    /// URL-safe, so the link survives being pasted into a chat: `?` and `>`
    /// in a calendar id encode to `/` and `+` in standard base64.
    #[test]
    fn the_eid_is_url_safe() {
        let link = event_link("a", "??>>@example.com");
        let eid = link.strip_prefix(EVENT_URL).unwrap();
        assert!(!eid.contains('/') && !eid.contains('+'), "{eid}");
    }

    #[test]
    fn an_occurrence_is_named_by_its_series_and_original_start() {
        assert_eq!(occurrence_id("abc", "20270106T203000Z"), "abc_20270106T203000Z");
        assert_eq!(occurrence_id("abc", "20270106"), "abc_20270106");
    }

    #[test]
    fn a_split_series_drops_its_r_suffix() {
        assert_eq!(occurrence_id("abc_R20260826T123000", "20270106T133000Z"), "abc_20270106T133000Z");
        assert_eq!(occurrence_id("abc_R20260826", "20270106"), "abc_20270106");
    }

    #[test]
    fn an_id_that_only_contains_r_keeps_it() {
        assert_eq!(occurrence_id("abc_Rx", "20270106"), "abc_Rx_20270106");
        assert_eq!(occurrence_id("abc_R2026", "20270106"), "abc_R2026_20270106");
        assert_eq!(occurrence_id("abc_R20260826T12", "20270106"), "abc_R20260826T12_20270106");
        assert_eq!(occurrence_id("abc_R", "20270106"), "abc_R_20270106");
    }
}
