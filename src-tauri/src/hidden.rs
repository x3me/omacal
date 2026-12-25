//! Hiding an event without answering it (2026-12-22, from a spam
//! invitation): the commands behind the popover's Hide and Settings' list of
//! hidden events. The record is OmaCal's alone (see `omacal_store::hidden`):
//! nothing is sent to Google, a CalDAV server or the organizer, which is the
//! point — on Google, removing an invitation tells its sender you declined.

use sqlx::SqlitePool;

/// One hidden event as Settings lists it. Named by its calendar and Google id
/// rather than a row id, the key it is hidden under: the series' id for a
/// repeating one.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub(crate) struct HiddenEvent {
    pub calendar_id: i64,
    pub gid: String,
    pub title: Option<String>,
    pub start_ms: i64,
    pub is_all_day: bool,
    /// The day an all-day event falls on (`yyyy-mm-dd`, calendar zone), for
    /// the same reason the tray's invitations carry one: read in the
    /// browser's zone, an all-day instant can land on the day before.
    pub start_date: Option<String>,
    pub repeats: bool,
    pub organizer_email: Option<String>,
    pub calendar: String,
}

impl From<omacal_store::HiddenEvent> for HiddenEvent {
    fn from(h: omacal_store::HiddenEvent) -> Self {
        let start_date = h.is_all_day.then(|| {
            crate::write::all_day_span_dates(h.start_utc, h.end_utc, &h.calendar_timezone).0
        });
        Self {
            calendar_id: h.calendar_id,
            gid: h.gid,
            title: h.summary,
            start_ms: h.start_utc,
            is_all_day: h.is_all_day,
            start_date,
            repeats: h.repeats,
            organizer_email: h.organizer_email,
            calendar: h.calendar_summary,
        }
    }
}

/// What a hidden event is hidden under, handed back so the hide can be undone
/// (`unhide_event` takes the same two).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub(crate) struct HiddenKey {
    pub calendar_id: i64,
    pub gid: String,
}

pub(crate) async fn hide_event_impl(
    pool: &SqlitePool,
    demo: bool,
    event_id: i64,
) -> anyhow::Result<Option<HiddenKey>> {
    let key = omacal_store::hide_event(pool, event_id, crate::now_ms()).await?;
    // The menu bar and the Omarchy bar read their own copy of what is next.
    crate::upcoming::refresh_soon(pool.clone(), demo);
    Ok(key.map(|(calendar_id, gid)| HiddenKey { calendar_id, gid }))
}

pub(crate) async fn unhide_event_impl(
    pool: &SqlitePool,
    demo: bool,
    calendar_id: i64,
    gid: &str,
) -> anyhow::Result<()> {
    omacal_store::unhide_event(pool, calendar_id, gid).await?;
    crate::upcoming::refresh_soon(pool.clone(), demo);
    Ok(())
}

/// Takes the event `event_id` belongs to — its whole series, if it repeats —
/// out of every view, reminder, search and the invitation tray, and sends
/// nothing. Settings → Appearance lists it to be shown again, and the answer
/// is what undoes it at once; `null` when the event was already gone.
#[tauri::command]
pub(crate) async fn hide_event(
    state: tauri::State<'_, crate::AppState>,
    event_id: i64,
) -> Result<Option<HiddenKey>, String> {
    hide_event_impl(&state.pool, state.demo, event_id)
        .await
        .map_err(|e| crate::errors::user_facing(&e))
}

#[tauri::command]
pub(crate) async fn unhide_event(
    state: tauri::State<'_, crate::AppState>,
    calendar_id: i64,
    gid: String,
) -> Result<(), String> {
    unhide_event_impl(&state.pool, state.demo, calendar_id, &gid)
        .await
        .map_err(|e| crate::errors::user_facing(&e))
}

#[tauri::command]
pub(crate) async fn hidden_events(
    state: tauri::State<'_, crate::AppState>,
) -> Result<Vec<HiddenEvent>, String> {
    omacal_store::hidden_events(&state.pool)
        .await
        .map(|v| v.into_iter().map(HiddenEvent::from).collect())
        .map_err(|e| crate::errors::user_facing(&e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored(is_all_day: bool, start_utc: i64, end_utc: i64, tz: &str) -> omacal_store::HiddenEvent {
        omacal_store::HiddenEvent {
            calendar_id: 3,
            gid: "spam".into(),
            summary: Some("Masterclass".into()),
            start_utc,
            end_utc,
            is_all_day,
            repeats: false,
            organizer_email: Some("alex@spam.example".into()),
            calendar_summary: "Work".into(),
            calendar_timezone: tz.into(),
            hidden_at_ms: 0,
        }
    }

    /// An all-day event's day is the calendar's, carried as a date: midnight
    /// in Auckland on 1 January is still 31 December in UTC, and a browser
    /// west of Auckland would print the wrong day from the instant. A timed
    /// event carries none, and the browser formats its instant.
    #[test]
    fn an_all_day_hidden_event_is_named_by_its_calendars_day() {
        // 2027-01-01T00:00+13:00 to 2027-01-02T00:00+13:00.
        let (start, end) = (1_798_714_800_000, 1_798_801_200_000);
        let row = HiddenEvent::from(stored(true, start, end, "Pacific/Auckland"));
        assert_eq!(row.start_date.as_deref(), Some("2027-01-01"));
        assert_eq!(
            (row.calendar_id, row.gid.as_str(), row.title.as_deref(), row.start_ms, row.calendar.as_str()),
            (3, "spam", Some("Masterclass"), start, "Work"),
        );
        assert_eq!(HiddenEvent::from(stored(false, start, end, "Pacific/Auckland")).start_date, None);
    }

    /// Hiding through the command and showing again through it: the event
    /// leaves the list Settings reads and comes back off it.
    #[tokio::test]
    async fn the_commands_hide_and_show_again() {
        let pool = omacal_store::connect_memory().await.unwrap();
        sqlx::query("INSERT INTO accounts (google_sub, email, created_at) VALUES ('s','me@x',0)")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO calendars (account_id, google_id, summary, timezone, access_role) VALUES (1, 'primary', 'Work', 'UTC', 'owner')")
            .execute(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO events (calendar_id, google_id, summary, start_utc, end_utc, start_tz, end_tz,
                                 is_all_day, status, updated_at)
             VALUES (1, 'spam', 'Masterclass', 0, 3600000, 'UTC', 'UTC', 0, 'confirmed', 0)",
        )
        .execute(&pool).await.unwrap();

        let key = hide_event_impl(&pool, false, 1).await.unwrap().unwrap();
        assert_eq!(
            serde_json::to_value(&key).unwrap(),
            serde_json::json!({ "calendar_id": 1, "gid": "spam" })
        );
        let listed = omacal_store::hidden_events(&pool).await.unwrap();
        assert_eq!(listed.iter().map(|h| h.gid.as_str()).collect::<Vec<_>>(), ["spam"]);

        unhide_event_impl(&pool, false, key.calendar_id, &key.gid).await.unwrap();
        assert!(omacal_store::hidden_events(&pool).await.unwrap().is_empty());
    }
}
