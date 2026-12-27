//! A guest's proposed new time, read from the `.ics` on the email about it.
//!
//! **Why a file.** Google Calendar shows an organizer the proposals their
//! guests make, and its API says nothing about them: the attendee comes back
//! `accepted` or `declined` and no field anywhere holds the other time
//! (checked against the API's own description, 2026-12-16). The email does:
//! it carries an iTIP `COUNTER` (RFC 5546 §3.2.7), the meeting as the guest
//! would have it. Reading the user's mail for it would take a permission this
//! app does not want, so the user hands over the file: dropped on the window,
//! opened with OmaCal, or picked under "Import .ics…".
//!
//! **Nothing is written here.** This finds the meeting on the user's own
//! calendar and answers with both times. The move is the one a drag makes
//! (`update_event`), after the user has seen both and pressed the button.
//!
//! **The file is not trusted for more than it proposes.** Anybody can write
//! one, so the title and the present time shown are the calendar's own, and
//! somebody proposing who is not on the guest list is said to be.

use crate::AppState;
use omacal_caldav::ics::{self, Component};
use omacal_store::StoredEvent;
use sqlx::Row;

/// `METHOD`, uppercased: what kind of message a calendar file is. Empty when
/// it does not say, as an exported event's does not.
pub(crate) fn method(root: &Component) -> String {
    root.prop_value("METHOD").unwrap_or("").trim().to_ascii_uppercase()
}

/// One proposed time beside the meeting it is for.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub(crate) struct Proposal {
    /// The row to move, and the calendar it is on. A series' own row when the
    /// date has none of its own, as a click on that date would name it.
    pub event_id: i64,
    pub calendar_id: i64,
    /// The meeting's title on the user's calendar, not the file's.
    pub title: Option<String>,
    /// When it is now, which is not the file's word either: the meeting may
    /// have moved since the proposal was sent.
    pub start_ms: i64,
    pub end_ms: i64,
    pub proposed_start_ms: i64,
    pub proposed_end_ms: i64,
    /// One date of a series: only that date moves.
    pub repeats: bool,
    pub from_name: Option<String>,
    pub from_email: Option<String>,
    /// Whether whoever proposes is on the meeting's guest list.
    pub from_is_guest: bool,
    /// Whether the move can email the guests (`EventDetail::mails_guests`).
    pub mails_guests: bool,
}

pub(crate) const UNREADABLE: &str = "This proposed time could not be read.";
pub(crate) const NOT_HERE: &str = "This is a proposed new time for a meeting that is not on your calendars in OmaCal.";
pub(crate) const NOT_YOURS: &str = "This is a proposed new time for somebody else's meeting. Only its organizer can move it.";
pub(crate) const DATE_GONE: &str = "This is a proposed new time for a date that is no longer on your calendar.";
pub(crate) const WHOLE_SERIES: &str = "This proposes a new time for every date of a repeating meeting. Move the meeting on the calendar instead.";
pub(crate) const ALL_DAY: &str = "This proposed time is for an all-day event, which OmaCal cannot move from a file.";

/// The proposal in the file at `path`, or `None` when the file is anything
/// else, including unreadable: that is the import panel's to say.
#[tauri::command]
pub(crate) async fn read_ics_proposal(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<Option<Proposal>, String> {
    let Ok(src) = crate::import::read_ics(std::path::Path::new(&path)) else { return Ok(None) };
    read(&state, &src).await.map_err(|e| crate::errors::user_facing(&e))
}

pub(crate) async fn read(state: &AppState, src: &str) -> anyhow::Result<Option<Proposal>> {
    let Some(root) = ics::parse(src).filter(|root| method(root) == "COUNTER") else { return Ok(None) };
    let events = ics::events_in(&root);
    // One guest proposes one time for one meeting. A file with more is not one
    // this can show side by side, and picking the first would be a guess.
    let [counter] = &events[..] else { anyhow::bail!(UNREADABLE) };

    let meeting = own_meeting(state, &counter.uid).await?;
    let tz = meeting.calendar_timezone.clone();
    let date = match &counter.recurrence_id {
        Some(slot) => {
            let (slot_ms, _, _) = ics::resolve(slot, &tz).ok_or_else(|| anyhow::anyhow!(UNREADABLE))?;
            one_date(state, &meeting, slot_ms).await?.ok_or_else(|| anyhow::anyhow!(DATE_GONE))?
        }
        None if meeting.recurrence.is_some() => anyhow::bail!(WHOLE_SERIES),
        None => OneDate { event_id: meeting.id, start_ms: meeting.start_utc, end_ms: meeting.end_utc },
    };

    let (start_ms, _, all_day) =
        ics::resolve(&counter.start, &tz).ok_or_else(|| anyhow::anyhow!(UNREADABLE))?;
    if all_day || meeting.is_all_day {
        anyhow::bail!(ALL_DAY);
    }
    // DTEND, else DURATION, else the meeting keeps the length it has.
    let end_ms = counter
        .end
        .as_ref()
        .and_then(|e| ics::resolve(e, &tz))
        .map(|(ms, _, _)| ms)
        .or_else(|| counter.duration_ms.map(|d| start_ms + d))
        .unwrap_or(start_ms + (date.end_ms - date.start_ms));
    if end_ms < start_ms {
        anyhow::bail!(UNREADABLE);
    }

    // The one ATTENDEE a counter-proposal carries is the guest making it.
    let from = counter.attendees.first();
    Ok(Some(Proposal {
        event_id: date.event_id,
        calendar_id: meeting.calendar_id,
        start_ms: date.start_ms,
        end_ms: date.end_ms,
        proposed_start_ms: start_ms,
        proposed_end_ms: end_ms,
        repeats: counter.recurrence_id.is_some(),
        from_name: from.and_then(|a| a.display_name.clone()),
        from_email: from.map(|a| a.email.clone()),
        from_is_guest: from.is_some_and(|a| {
            meeting.attendees.iter().any(|g| g.email.eq_ignore_ascii_case(&a.email))
        }),
        mails_guests: crate::caldav_write::calendar_mails_guests(&state.pool, meeting.calendar_id).await?,
        title: meeting.summary,
    }))
}

/// The user's own copy of the meeting `uid` names: the series when it repeats.
///
/// Google writes an event's id into the file as `<id>@google.com`, and the
/// store holds the bare id; a CalDAV row is stored under its UID as it is
/// ([`omacal_sync`]'s `caldav`). A meeting on two of the user's calendars, a
/// colleague's shared one say, is the copy they organize: moving a guest's
/// copy would change nobody else's.
async fn own_meeting(state: &AppState, uid: &str) -> anyhow::Result<StoredEvent> {
    let ids: Vec<i64> = sqlx::query(
        "SELECT e.id FROM events e
           JOIN calendars c ON c.id = e.calendar_id
           JOIN accounts a ON a.id = c.account_id
          WHERE c.sync_enabled = 1 AND e.status <> 'cancelled'
            AND e.google_id = CASE a.provider WHEN 'google' THEN ?1 ELSE ?2 END
          ORDER BY e.id",
    )
    .bind(uid.strip_suffix("@google.com"))
    .bind(uid)
    .fetch_all(&state.pool)
    .await?
    .iter()
    .map(|r| r.get("id"))
    .collect();

    let mut refusal = NOT_HERE;
    for id in ids {
        let Some((event, role, calendar_google_id, account_email, _)) =
            omacal_store::event_for_detail(&state.pool, id).await?
        else {
            continue;
        };
        if !crate::events::owns_event(event.organizer_email.as_deref(), &account_email, &calendar_google_id) {
            refusal = NOT_YOURS;
            continue;
        }
        if !crate::events::can_edit(state.demo, &role) {
            anyhow::bail!("this calendar is not writable from OmaCal");
        }
        return Ok(event);
    }
    anyhow::bail!(refusal)
}

/// One date of a meeting as it is now.
struct OneDate {
    event_id: i64,
    start_ms: i64,
    end_ms: i64,
}

/// The date of `series` its rule put at `slot_ms`: its own row where that date
/// was changed before, else the series' row at that time. `None` when it was
/// cancelled, or the rule has no such date (any more).
async fn one_date(state: &AppState, series: &StoredEvent, slot_ms: i64) -> anyhow::Result<Option<OneDate>> {
    let changed: Option<(i64, String, i64, i64)> = sqlx::query_as(
        "SELECT id, status, start_utc, end_utc FROM events
          WHERE calendar_id = ?1 AND recurring_event_id = ?2 AND original_start_utc = ?3",
    )
    .bind(series.calendar_id)
    .bind(&series.google_id)
    .bind(slot_ms)
    .fetch_optional(&state.pool)
    .await?;
    if let Some((event_id, status, start_ms, end_ms)) = changed {
        return Ok((status != "cancelled").then_some(OneDate { event_id, start_ms, end_ms }));
    }
    let Some(rule) = &series.recurrence else { return Ok(None) };
    let lines: Vec<String> =
        rule.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect();
    let duration_ms = series.end_utc - series.start_utc;
    let dates = omacal_core::recur::expand(
        &omacal_core::recur::Series {
            dtstart_ms: series.start_utc,
            dtstart_tz: &series.start_tz,
            duration_ms,
            is_all_day: series.is_all_day,
            recurrence: &lines,
        },
        slot_ms,
        slot_ms + 1,
        50,
    )?;
    Ok(dates.intervals.iter().find(|i| i.start_ms == slot_ms).map(|i| OneDate {
        event_id: series.id,
        start_ms: i.start_ms,
        end_ms: i.end_ms,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tuesdays at 13:30 in Kolkata, from 8 September 2026: 08:00 UTC.
    const FIRST: &str = "2026-09-08T08:00:00Z";
    /// The Tuesday the file is about, and the Monday it proposes.
    const SLOT: &str = "2026-12-29T08:00:00Z";
    const PROPOSED: &str = "2026-12-28T12:00:00Z";
    const HOUR: i64 = 3_600_000;

    fn ms(at: &str) -> i64 {
        at.parse::<jiff::Timestamp>().unwrap().as_millisecond()
    }

    /// The file Google attached to a real proposal (2026-12-27), names, ids
    /// and addresses changed. The folded ATTENDEE line is Google's.
    const FILE: &str = "BEGIN:VCALENDAR\r\nPRODID:-//Google Inc//Google Calendar 70.9054//EN\r\n\
        VERSION:2.0\r\nCALSCALE:GREGORIAN\r\nMETHOD:COUNTER\r\n\
        BEGIN:VTIMEZONE\r\nTZID:Asia/Kolkata\r\nX-LIC-LOCATION:Asia/Kolkata\r\n\
        BEGIN:STANDARD\r\nTZOFFSETFROM:+0530\r\nTZOFFSETTO:+0530\r\nTZNAME:GMT+5:30\r\n\
        DTSTART:19700101T000000\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\n\
        BEGIN:VEVENT\r\nDTSTART:20261228T120000Z\r\nDTEND:20261228T130000Z\r\n\
        DTSTAMP:20261227T072552Z\r\nORGANIZER;CN=Ana Ivanova:mailto:ana@example.com\r\n\
        UID:weekly1@google.com\r\n\
        ATTENDEE;CUTYPE=INDIVIDUAL;ROLE=REQ-PARTICIPANT;PARTSTAT=ACCEPTED;CN=Dev \r\n Rao;\
        X-NUM-GUESTS=0:mailto:dev@example.com\r\n\
        RECURRENCE-ID;TZID=Asia/Kolkata:20261229T133000\r\nSEQUENCE:0\r\nSTATUS:CONFIRMED\r\n\
        SUMMARY:A title only the file has\r\nTRANSP:OPAQUE\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    /// [`FILE`] about a meeting that does not repeat.
    fn one_off_file() -> String {
        FILE.replace("RECURRENCE-ID;TZID=Asia/Kolkata:20261229T133000\r\n", "")
    }

    fn meeting(calendar_id: i64, google_id: &str) -> StoredEvent {
        StoredEvent {
            id: 0, calendar_id, google_id: google_id.into(),
            summary: Some("Weekly sync".into()), location: None,
            start_utc: ms(FIRST), end_utc: ms(FIRST) + HOUR,
            start_tz: "Asia/Kolkata".into(), end_tz: "Asia/Kolkata".into(), is_all_day: false,
            recurrence: Some("RRULE:FREQ=WEEKLY;BYDAY=TU".into()),
            recurring_event_id: None, original_start_utc: None,
            status: "confirmed".into(), self_response: None,
            conference_uri: None, color_hex: None, calendar_timezone: "Europe/Sofia".into(),
            description: None, etag: None, sequence: 0,
            organizer_email: Some("ana@example.com".into()),
            guests_can_modify: false, transparency: "opaque".into(), visibility: "default".into(),
            attendees: vec![omacal_store::Attendee {
                email: "Dev@Example.com".into(), display_name: None, response_status: "accepted".into(),
                optional: false, is_self: false, comment: None, additional_guests: 0,
            }],
            reminders: Default::default(), calendar_default_reminders: Vec::new(),
        }
    }

    fn state(pool: sqlx::SqlitePool) -> AppState {
        AppState { pool, demo: false, tokens: Default::default(), reauth: Default::default(), update: Default::default(), update_checked_at: Default::default(), system_tz_change: Default::default(), quit_on_close: Default::default(), open_date: Default::default(), history_months: tokio::sync::Mutex::new(crate::settings::DEFAULT_HISTORY_MONTHS) }
    }

    /// Ana's account at `provider`, with her calendar (1) and a colleague's
    /// shared one (2).
    async fn ana(provider: &str) -> AppState {
        let pool = omacal_store::connect_memory().await.unwrap();
        sqlx::query("INSERT INTO accounts (google_sub, email, created_at, provider) VALUES ('s', 'ana@example.com', 0, ?1)")
            .bind(provider).execute(&pool).await.unwrap();
        for (google_id, role) in [("ana@example.com", "owner"), ("bo@example.com", "writer")] {
            sqlx::query("INSERT INTO calendars (account_id, google_id, summary, timezone, access_role) VALUES (1, ?1, ?1, 'Europe/Sofia', ?2)")
                .bind(google_id).bind(role).execute(&pool).await.unwrap();
        }
        state(pool)
    }

    async fn add(state: &AppState, event: StoredEvent) -> i64 {
        omacal_store::upsert_event(&state.pool, &event).await.unwrap()
    }

    async fn refused(state: &AppState, file: &str) -> String {
        crate::errors::user_facing(&read(state, file).await.unwrap_err())
    }

    /// The whole of it, from the file Google sent: the date it is about found
    /// through the rule, both times, and who is asking. The title is the
    /// calendar's, whatever the file calls it.
    #[tokio::test]
    async fn googles_file_finds_its_date_of_the_series() {
        let state = ana("google").await;
        let id = add(&state, meeting(1, "weekly1")).await;
        assert_eq!(read(&state, FILE).await.unwrap().unwrap(), Proposal {
            event_id: id, calendar_id: 1, title: Some("Weekly sync".into()),
            start_ms: ms(SLOT), end_ms: ms(SLOT) + HOUR,
            proposed_start_ms: ms(PROPOSED), proposed_end_ms: ms(PROPOSED) + HOUR,
            repeats: true, from_name: Some("Dev Rao".into()), from_email: Some("dev@example.com".into()),
            from_is_guest: true, mails_guests: true,
        });
    }

    #[tokio::test]
    async fn a_meeting_that_does_not_repeat_is_moved_itself() {
        let state = ana("google").await;
        let id = add(&state, StoredEvent { recurrence: None, ..meeting(1, "weekly1") }).await;
        let p = read(&state, &one_off_file()).await.unwrap().unwrap();
        assert_eq!((p.event_id, p.start_ms, p.repeats), (id, ms(FIRST), false));
    }

    /// Moved once already: the row that date has is the one to move, from
    /// where it is now and not from where the file last saw it.
    #[tokio::test]
    async fn a_date_that_moved_since_is_read_where_it_is_now() {
        let state = ana("google").await;
        add(&state, meeting(1, "weekly1")).await;
        let now = ms(SLOT) + 3 * HOUR;
        let row = StoredEvent {
            recurrence: None, recurring_event_id: Some("weekly1".into()), original_start_utc: Some(ms(SLOT)),
            start_utc: now, end_utc: now + 2 * HOUR, ..meeting(1, "weekly1_20261229T080000Z")
        };
        let id = add(&state, row.clone()).await;
        let p = read(&state, FILE).await.unwrap().unwrap();
        assert_eq!((p.event_id, p.start_ms, p.end_ms), (id, now, now + 2 * HOUR));

        add(&state, StoredEvent { status: "cancelled".into(), ..row }).await;
        assert_eq!(refused(&state, FILE).await, DATE_GONE);
    }

    #[tokio::test]
    async fn a_date_the_series_no_longer_has_is_refused() {
        let state = ana("google").await;
        for rule in ["RRULE:FREQ=WEEKLY;BYDAY=TU;UNTIL=20261201T000000Z", "RRULE:FREQ=WEEKLY;BYDAY=TU\nEXDATE:20261229T080000Z"] {
            add(&state, StoredEvent { recurrence: Some(rule.into()), ..meeting(1, "weekly1") }).await;
            assert_eq!(refused(&state, FILE).await, DATE_GONE, "{rule}");
        }
        add(&state, StoredEvent { recurrence: None, ..meeting(1, "weekly1") }).await;
        assert_eq!(refused(&state, FILE).await, DATE_GONE, "it repeats no more");
    }

    /// Moving a guest's copy moves nobody else's, so a meeting that is
    /// somebody else's is refused, and the copy on a colleague's shared
    /// calendar never stands in for the user's own.
    #[tokio::test]
    async fn only_the_users_own_meeting_is_moved() {
        let state = ana("google").await;
        assert_eq!(refused(&state, FILE).await, NOT_HERE);
        let theirs = StoredEvent { organizer_email: Some("cy@example.com".into()), ..meeting(2, "weekly1") };
        add(&state, theirs).await;
        assert_eq!(refused(&state, FILE).await, NOT_YOURS);
        let own = add(&state, meeting(1, "weekly1")).await;
        assert_eq!(read(&state, FILE).await.unwrap().unwrap().event_id, own);

        sqlx::query("UPDATE calendars SET access_role = 'reader' WHERE id = 1").execute(&state.pool).await.unwrap();
        assert_eq!(refused(&state, FILE).await, "this calendar is not writable from OmaCal");
        sqlx::query("UPDATE calendars SET sync_enabled = 0 WHERE id = 1").execute(&state.pool).await.unwrap();
        assert_eq!(refused(&state, FILE).await, NOT_YOURS, "a removed calendar's rows are not on show");
    }

    /// A CalDAV row is stored under the whole UID, and nobody is emailed.
    #[tokio::test]
    async fn a_caldav_meeting_is_found_by_its_whole_uid() {
        let state = ana("caldav").await;
        let id = add(&state, meeting(1, "weekly1@google.com")).await;
        add(&state, meeting(2, "weekly1")).await;
        let p = read(&state, FILE).await.unwrap().unwrap();
        assert_eq!((p.event_id, p.mails_guests), (id, false));
    }

    #[tokio::test]
    async fn somebody_off_the_guest_list_is_said_to_be() {
        let state = ana("google").await;
        add(&state, meeting(1, "weekly1")).await;
        let p = read(&state, &FILE.replace("mailto:dev@", "mailto:mallory@")).await.unwrap().unwrap();
        assert_eq!((p.from_email.as_deref(), p.from_is_guest), (Some("mallory@example.com"), false));
    }

    /// The end the file gives, as a time or a length; without either the
    /// meeting stays as long as it is.
    #[tokio::test]
    async fn the_proposed_end_is_the_files_or_the_meetings_own_length() {
        let state = ana("google").await;
        add(&state, meeting(1, "weekly1")).await;
        for (line, hours) in [("DTEND:20261228T140000Z\r\n", 2), ("DURATION:PT3H\r\n", 3), ("", 1)] {
            let p = read(&state, &FILE.replace("DTEND:20261228T130000Z\r\n", line)).await.unwrap().unwrap();
            assert_eq!(p.proposed_end_ms, ms(PROPOSED) + hours * HOUR, "{line:?}");
        }
        let backwards = FILE.replace("DTEND:20261228T130000Z", "DTEND:20261228T110000Z");
        assert_eq!(refused(&state, &backwards).await, UNREADABLE);
    }

    #[tokio::test]
    async fn what_cannot_be_shown_side_by_side_is_refused() {
        let state = ana("google").await;
        add(&state, meeting(1, "weekly1")).await;
        assert_eq!(refused(&state, &one_off_file()).await, WHOLE_SERIES);
        let all_day = FILE.replace("DTSTART:20261228T120000Z", "DTSTART;VALUE=DATE:20261228");
        assert_eq!(refused(&state, &all_day).await, ALL_DAY);
        let event = &FILE[FILE.find("BEGIN:VEVENT").unwrap()..FILE.find("END:VCALENDAR").unwrap()];
        assert_eq!(refused(&state, &FILE.replace(event, &event.repeat(2))).await, UNREADABLE);
    }

    /// Everything else a calendar file can be is the import panel's.
    #[tokio::test]
    async fn any_other_file_is_not_a_proposal() {
        let state = ana("google").await;
        add(&state, meeting(1, "weekly1")).await;
        for file in [
            FILE.replace("METHOD:COUNTER\r\n", ""),
            FILE.replace("METHOD:COUNTER", "METHOD:REQUEST"),
            FILE.replace("METHOD:COUNTER", "METHOD:REPLY"),
            "not a calendar".into(),
        ] {
            assert_eq!(read(&state, &file).await.unwrap(), None, "{}", &file[..14]);
        }
        assert!(read(&state, &FILE.replace("METHOD:COUNTER", "METHOD:counter ")).await.unwrap().is_some());
    }
}
