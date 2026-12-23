//! Events the user hid without answering them (migration 0023).
//!
//! The reason this exists: on Google a guest cannot take an invitation off
//! their calendar without declining it — the organizer is told — and the
//! Calendar API offers nothing that hides one quietly (Google's own "Report
//! as spam" is not in it). For an invitation nobody asked for, a decline
//! tells the sender the address is read. So the hide is OmaCal's own, kept
//! here and nowhere else, and every read that shows the user an event leaves
//! a hidden one out through [`NOT_HIDDEN`].

use sqlx::{Row, SqlitePool};

/// The condition every user-facing read of `events e` adds: the event is not
/// hidden, and neither is the series it belongs to. One clause covers a
/// one-off, a series master and each of its exceptions, because a series is
/// hidden under the master's id and an exception carries that id in
/// `recurring_event_id`.
///
/// `NOT EXISTS` and not `NOT IN`: an event outside any series has a NULL
/// `recurring_event_id`, and a NULL on the left of `NOT IN` makes the whole
/// test NULL, which would drop every one-off.
pub const NOT_HIDDEN: &str = "NOT EXISTS (SELECT 1 FROM hidden_events h
     WHERE h.calendar_id = e.calendar_id
       AND (h.gid = e.google_id OR h.gid = e.recurring_event_id))";

/// Hides the event `event_id` belongs to — the whole series when it repeats,
/// whichever occurrence was clicked. Idempotent, and a no-op for an id that
/// is no longer there.
///
/// Answers the calendar and id it is hidden under, which is what
/// [`unhide_event`] takes to undo it: for an occurrence that is its series'
/// id and not its own. `None` when there was no such event to hide.
pub async fn hide_event(
    pool: &SqlitePool,
    event_id: i64,
    now_ms: i64,
) -> anyhow::Result<Option<(i64, String)>> {
    let key: Option<(i64, String)> = sqlx::query_as(
        "SELECT calendar_id, COALESCE(recurring_event_id, google_id) FROM events WHERE id = ?1",
    )
    .bind(event_id)
    .fetch_optional(pool)
    .await?;
    let Some((calendar_id, gid)) = key else { return Ok(None) };
    sqlx::query(
        "INSERT INTO hidden_events (calendar_id, gid, hidden_at_ms)
         VALUES (?1, ?2, ?3)
         ON CONFLICT (calendar_id, gid) DO NOTHING",
    )
    .bind(calendar_id)
    .bind(&gid)
    .bind(now_ms)
    .execute(pool)
    .await?;
    Ok(Some((calendar_id, gid)))
}

/// Shows a hidden event again. A no-op when it was not hidden.
pub async fn unhide_event(pool: &SqlitePool, calendar_id: i64, gid: &str) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM hidden_events WHERE calendar_id = ?1 AND gid = ?2")
        .bind(calendar_id)
        .bind(gid)
        .execute(pool)
        .await?;
    Ok(())
}

/// One hidden event, as Settings lists it to be shown again.
#[derive(Debug, Clone, PartialEq)]
pub struct HiddenEvent {
    pub calendar_id: i64,
    pub gid: String,
    pub summary: Option<String>,
    pub start_utc: i64,
    pub end_utc: i64,
    pub is_all_day: bool,
    pub repeats: bool,
    pub organizer_email: Option<String>,
    pub calendar_summary: String,
    /// The calendar's zone, which an all-day event's date is read in.
    pub calendar_timezone: String,
    pub hidden_at_ms: i64,
}

/// Every hidden event that still has a row, most recently hidden first.
///
/// The row read is the series master when there is one (the only row of the
/// two shapes the `WHERE` admits with no `recurring_event_id`), else the
/// earliest exception: a series can be hidden from an occurrence whose master this
/// store does not hold, and it must still be listed or it could never be
/// shown again. A hidden event with no row left at all is not listed: there
/// is nothing to show again, and its record only keeps a cancellation of it
/// out of the tray.
pub async fn hidden_events(pool: &SqlitePool) -> anyhow::Result<Vec<HiddenEvent>> {
    let rows = sqlx::query(
        "SELECT h.calendar_id, h.gid, h.hidden_at_ms, e.summary, e.start_utc, e.end_utc,
                e.is_all_day, c.timezone,
                (e.recurrence IS NOT NULL OR e.recurring_event_id IS NOT NULL) AS repeats,
                e.organizer_email, COALESCE(c.label_override, c.summary) AS calendar_summary
           FROM (SELECT calendar_id, gid, hidden_at_ms,
                        (SELECT x.id FROM events x
                          WHERE x.calendar_id = hidden_events.calendar_id
                            AND (x.google_id = hidden_events.gid
                                 OR x.recurring_event_id = hidden_events.gid)
                          ORDER BY x.recurring_event_id IS NOT NULL, x.start_utc, x.id
                          LIMIT 1) AS event_id
                   FROM hidden_events) h
           JOIN calendars c ON c.id = h.calendar_id
           JOIN events e ON e.id = h.event_id
          ORDER BY h.hidden_at_ms DESC, h.gid",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .iter()
        .map(|r| HiddenEvent {
            calendar_id: r.get("calendar_id"),
            gid: r.get("gid"),
            summary: r.get("summary"),
            start_utc: r.get("start_utc"),
            end_utc: r.get("end_utc"),
            is_all_day: r.get::<i64, _>("is_all_day") != 0,
            repeats: r.get::<i64, _>("repeats") != 0,
            organizer_email: r.get("organizer_email"),
            calendar_summary: r.get("calendar_summary"),
            calendar_timezone: r.get("timezone"),
            hidden_at_ms: r.get("hidden_at_ms"),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        connect_memory, events_in_window, known_guests, known_locations, pending_invites,
        search_events, unanswered_invites, upsert_event, Attendee, StoredEvent,
    };
    use omacal_core::search::Field;

    const NOW: i64 = 1_786_352_400_000;
    const HOUR: i64 = 3_600_000;
    const DAY: i64 = 24 * HOUR;

    /// One account with two calendars, so a hide can be shown to stay in the
    /// calendar it was made in.
    async fn pool() -> SqlitePool {
        let pool = connect_memory().await.unwrap();
        sqlx::query(
            "INSERT INTO accounts (google_sub, email, created_at, provider)
             VALUES ('s', 'me@x.com', 0, 'google')",
        )
        .execute(&pool).await.unwrap();
        for (gid, name) in [("me@x.com", "Personal"), ("team@x.com", "Team")] {
            sqlx::query(
                "INSERT INTO calendars (account_id, google_id, summary, timezone, access_role)
                 VALUES (1, ?1, ?2, 'UTC', 'owner')",
            )
            .bind(gid).bind(name)
            .execute(&pool).await.unwrap();
        }
        pool
    }

    /// An unanswered invitation from somebody else, with a place and a guest,
    /// so every read this module filters has something to find.
    fn invite(gid: &str, start: i64) -> StoredEvent {
        let me = Attendee {
            email: "me@x.com".into(),
            display_name: None,
            response_status: "needsAction".into(),
            optional: false,
            is_self: true,
            comment: None,
            additional_guests: 0,
        };
        let sender = Attendee {
            email: format!("{gid}@spam.example"),
            is_self: false,
            response_status: "accepted".into(),
            ..me.clone()
        };
        StoredEvent {
            id: 0,
            calendar_id: 1,
            google_id: gid.into(),
            summary: Some(format!("Masterclass {gid}")),
            location: Some(format!("Room {gid}")),
            start_utc: start,
            end_utc: start + HOUR,
            start_tz: "UTC".into(),
            end_tz: "UTC".into(),
            is_all_day: false,
            recurrence: None,
            recurring_event_id: None,
            original_start_utc: None,
            status: "confirmed".into(),
            self_response: Some("needsAction".into()),
            conference_uri: None,
            color_hex: None,
            calendar_timezone: "UTC".into(),
            description: None,
            etag: None,
            sequence: 0,
            organizer_email: Some(format!("{gid}@spam.example")),
            guests_can_modify: false,
            transparency: "opaque".into(),
            visibility: "default".into(),
            attendees: vec![me, sender],
            reminders: Default::default(),
            calendar_default_reminders: Vec::new(),
        }
    }

    async fn window(pool: &SqlitePool) -> Vec<String> {
        events_in_window(pool, NOW - DAY, NOW + 30 * DAY).await.unwrap()
            .into_iter().map(|e| e.google_id).collect()
    }

    /// Hiding takes an invitation out of every read that shows it — the
    /// views, search by title and by place, the invitation tray and its
    /// announcements, and the guest and place suggestions — and leaves the
    /// one beside it alone. Showing it again brings all of them back.
    #[tokio::test]
    async fn a_hidden_invitation_leaves_every_read_and_comes_back_when_shown() {
        let pool = pool().await;
        let spam = upsert_event(&pool, &invite("spam", NOW + HOUR)).await.unwrap();
        let real = upsert_event(&pool, &invite("real", NOW + 2 * HOUR)).await.unwrap();

        hide_event(&pool, spam, NOW).await.unwrap();

        assert_eq!(window(&pool).await, ["real"]);
        let titles = search_events(&pool, Field::Title, "masterclass").await.unwrap();
        assert_eq!(titles.iter().map(|e| e.google_id.as_str()).collect::<Vec<_>>(), ["real"]);
        assert!(search_events(&pool, Field::Location, "room spam").await.unwrap().is_empty());
        let tray = pending_invites(&pool, NOW).await.unwrap();
        assert_eq!(tray.iter().map(|i| i.event_id).collect::<Vec<_>>(), [real]);
        let told = unanswered_invites(&pool, NOW).await.unwrap();
        assert_eq!(told.iter().map(|i| i.event_id).collect::<Vec<_>>(), [real]);
        let guests: Vec<String> = known_guests(&pool).await.unwrap().into_iter().map(|g| g.email).collect();
        assert_eq!(guests, ["real@spam.example"]);
        let places: Vec<String> = known_locations(&pool).await.unwrap().into_iter().map(|l| l.label).collect();
        assert_eq!(places, ["Room real"]);

        unhide_event(&pool, 1, "spam").await.unwrap();

        assert_eq!(window(&pool).await, ["spam", "real"]);
        assert_eq!(search_events(&pool, Field::Location, "room spam").await.unwrap().len(), 1);
        assert_eq!(pending_invites(&pool, NOW).await.unwrap().len(), 2);
        assert_eq!(unanswered_invites(&pool, NOW).await.unwrap().len(), 2);
        assert_eq!(known_guests(&pool).await.unwrap().len(), 2);
        assert_eq!(known_locations(&pool).await.unwrap().len(), 2);
    }

    /// A repeating invitation goes whole, whichever occurrence was clicked:
    /// hidden from an exception row, the master stops expanding too, and the
    /// exception does not render on its own. The same id in another calendar
    /// is somebody else's copy and stays.
    #[tokio::test]
    async fn hiding_one_occurrence_hides_the_series_in_that_calendar_only() {
        let pool = pool().await;
        let mut master = invite("ser", NOW + HOUR);
        master.recurrence = Some("RRULE:FREQ=WEEKLY".into());
        upsert_event(&pool, &master).await.unwrap();
        let mut moved = invite("ser_1", NOW + 7 * DAY + HOUR);
        moved.recurring_event_id = Some("ser".into());
        moved.original_start_utc = Some(NOW + 7 * DAY);
        let moved_id = upsert_event(&pool, &moved).await.unwrap();
        let mut copy = master.clone();
        copy.calendar_id = 2;
        upsert_event(&pool, &copy).await.unwrap();

        let key = hide_event(&pool, moved_id, NOW).await.unwrap();
        assert_eq!(key, Some((1, "ser".to_string())), "what undoes it is the series' id");

        let left = events_in_window(&pool, NOW - DAY, NOW + 30 * DAY).await.unwrap();
        assert_eq!(left.iter().map(|e| (e.calendar_id, e.google_id.as_str())).collect::<Vec<_>>(), [(2, "ser")]);
        let rows: Vec<(i64, String)> = sqlx::query_as("SELECT calendar_id, gid FROM hidden_events")
            .fetch_all(&pool).await.unwrap();
        assert_eq!(rows, [(1, "ser".to_string())], "kept under the series' id");
    }

    /// Hiding twice keeps the first time; an id that is gone hides nothing;
    /// and removing the calendar takes its hidden rows with it.
    #[tokio::test]
    async fn hiding_is_idempotent_and_dies_with_its_calendar() {
        let pool = pool().await;
        let id = upsert_event(&pool, &invite("spam", NOW + HOUR)).await.unwrap();
        hide_event(&pool, id, NOW).await.unwrap();
        hide_event(&pool, id, NOW + 5).await.unwrap();
        assert_eq!(hide_event(&pool, 999_999, NOW).await.unwrap(), None);
        let rows: Vec<(String, i64)> = sqlx::query_as("SELECT gid, hidden_at_ms FROM hidden_events")
            .fetch_all(&pool).await.unwrap();
        assert_eq!(rows, [("spam".to_string(), NOW)]);

        sqlx::query("DELETE FROM calendars WHERE id = 1").execute(&pool).await.unwrap();
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM hidden_events")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(left, 0);
    }

    /// The same invitation in two calendars is two hides, and showing one
    /// again leaves the other where it was.
    #[tokio::test]
    async fn showing_one_calendars_copy_again_leaves_the_other_hidden() {
        let pool = pool().await;
        let mine = upsert_event(&pool, &invite("spam", NOW + HOUR)).await.unwrap();
        let mut copy = invite("spam", NOW + HOUR);
        copy.calendar_id = 2;
        let theirs = upsert_event(&pool, &copy).await.unwrap();
        hide_event(&pool, mine, NOW).await.unwrap();
        hide_event(&pool, theirs, NOW).await.unwrap();

        unhide_event(&pool, 1, "spam").await.unwrap();

        let left = events_in_window(&pool, NOW - DAY, NOW + 30 * DAY).await.unwrap();
        assert_eq!(left.iter().map(|e| e.calendar_id).collect::<Vec<_>>(), [1]);
    }

    /// Settings lists what can be shown again, newest first, by the
    /// calendar's own name for it. A series hidden from an exception whose
    /// master this store never had is still listed, from that exception, or
    /// it could never come back. A hidden event with no row left is not.
    #[tokio::test]
    async fn the_list_names_each_hidden_event_that_is_still_there() {
        let pool = pool().await;
        sqlx::query("UPDATE calendars SET label_override = 'Mine' WHERE id = 1")
            .execute(&pool).await.unwrap();
        let older = upsert_event(&pool, &invite("older", NOW + HOUR)).await.unwrap();
        let mut orphan = invite("orph_1", NOW + 3 * HOUR);
        orphan.recurring_event_id = Some("orph".into());
        orphan.original_start_utc = Some(NOW + 3 * HOUR);
        let orphan_id = upsert_event(&pool, &orphan).await.unwrap();
        let gone = upsert_event(&pool, &invite("gone", NOW + 4 * HOUR)).await.unwrap();

        hide_event(&pool, older, NOW).await.unwrap();
        hide_event(&pool, orphan_id, NOW + 1).await.unwrap();
        hide_event(&pool, gone, NOW + 2).await.unwrap();
        crate::delete_event(&pool, 1, "gone").await.unwrap();

        let listed = hidden_events(&pool).await.unwrap();
        assert_eq!(listed, [
            HiddenEvent {
                calendar_id: 1, gid: "orph".into(), summary: Some("Masterclass orph_1".into()),
                start_utc: NOW + 3 * HOUR, end_utc: NOW + 4 * HOUR, is_all_day: false, repeats: true,
                organizer_email: Some("orph_1@spam.example".into()),
                calendar_summary: "Mine".into(), calendar_timezone: "UTC".into(), hidden_at_ms: NOW + 1,
            },
            HiddenEvent {
                calendar_id: 1, gid: "older".into(), summary: Some("Masterclass older".into()),
                start_utc: NOW + HOUR, end_utc: NOW + 2 * HOUR, is_all_day: false, repeats: false,
                organizer_email: Some("older@spam.example".into()),
                calendar_summary: "Mine".into(), calendar_timezone: "UTC".into(), hidden_at_ms: NOW,
            },
        ]);
    }

    /// The list reads the master of a hidden series, not one of its
    /// exceptions, when it has both.
    #[tokio::test]
    async fn the_list_reads_a_series_from_its_master() {
        let pool = pool().await;
        let mut master = invite("ser", NOW + 5 * HOUR);
        master.recurrence = Some("RRULE:FREQ=DAILY".into());
        upsert_event(&pool, &master).await.unwrap();
        let mut early = invite("ser_0", NOW + HOUR);
        early.summary = Some("Moved earlier".into());
        early.recurring_event_id = Some("ser".into());
        early.original_start_utc = Some(NOW + 5 * HOUR);
        let early_id = upsert_event(&pool, &early).await.unwrap();

        hide_event(&pool, early_id, NOW).await.unwrap();

        let listed = hidden_events(&pool).await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].summary.as_deref(), Some("Masterclass ser"));
        assert_eq!(listed[0].start_utc, NOW + 5 * HOUR);
        assert!(listed[0].repeats);
    }
}
