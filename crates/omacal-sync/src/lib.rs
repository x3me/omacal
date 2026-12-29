pub mod caldav;
pub mod convert;
mod reap;
pub mod webcal_feed;
pub use convert::{
    from_google_attendee, from_google_reminder, from_google_reminders, is_tombstone,
    to_cancelled_exception, to_stored, transparency_of, visibility_of,
};

use omacal_google::{ApiError, CalendarClient, EventsRequest};
use sqlx::SqlitePool;
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Default, Clone, PartialEq)]
pub struct SyncOutcome {
    pub upserted: usize,
    pub deleted: usize,
    pub did_full_resync: bool,
    /// What the server sent that could not be stored: a resource that would
    /// not parse, or a component with nothing to address it by. Each is also
    /// logged as a warning where it is skipped.
    pub skipped: usize,
}

/// Formats an epoch-millisecond instant as RFC 3339, for Google's `timeMin`/
/// `timeMax` query parameters. `pub` so the RSVP command (in `src-tauri`) can
/// build the window it asks `events.instances` about without a second,
/// drifting copy of the same three lines.
pub fn to_rfc3339(ms: i64) -> String {
    jiff::Timestamp::from_millisecond(ms)
        .map(|t| t.to_string())
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_string())
}

/// One pending write, held in memory until the whole calendar has been fetched.
///
/// Nothing reaches the database until [`apply`] has re-checked `sync_enabled`
/// in the transaction that performs the writes.
enum Change {
    Upsert(Box<omacal_store::StoredEvent>),
    Delete(String),
}

/// Syncs one calendar, following pagination and recovering from a stale token.
///
/// Whether the sliding window has moved past the one this calendar last
/// fetched, measured in whole days.
///
/// **A cursor answers "what changed?", never "what has come into range?"** An
/// event beyond the horizon is not a *change* when the horizon later reaches
/// it, so a calendar that is otherwise quiet would never fetch it: Google's
/// syncToken, CalDAV's ctag and a feed's ETag all share that blind spot. Add
/// next year's conference from a phone, 400 days out; five weeks later it is
/// inside the window, but nothing on that calendar has changed, so nothing
/// fetches it. It appears only when something unrelated does.
///
/// **Quantised to the day on purpose.** `synced_window` is `now ± N days` and
/// slides with every tick, so an exact comparison is true on every sync and
/// would turn each one into a full fetch — precisely what the cursor exists to
/// avoid. A day makes it true once per calendar per day, staggered by when
/// each last synced rather than all at once at midnight.
///
/// A calendar with no recorded window fetches one: either it has never synced,
/// or it is a feed, which has no window and is handled by fetching the file
/// whole (see `webcal_feed`).
///
/// A read failure answers `false`. Forcing a full fetch on every tick because
/// the database is unreadable would be a worse failure than the gap this
/// closes, and a sync whose store cannot be read is about to fail anyway.
pub async fn window_advanced_a_day(
    pool: &SqlitePool,
    calendar_id: i64,
    window_end_ms: i64,
) -> bool {
    const DAY: i64 = 24 * 3_600_000;
    let stored: Option<i64> =
        match sqlx::query_scalar("SELECT window_end FROM sync_state WHERE calendar_id = ?1")
            .bind(calendar_id)
            .fetch_optional(pool)
            .await
        {
            Ok(row) => row.flatten(),
            Err(e) => {
                tracing::warn!(calendar_id, %e, "could not read the fetched window");
                return false;
            }
        };
    match stored {
        None => true,
        // `!=`, not `<`: an end that moves either way is a different window.
        // Coming back still has to fetch what is in range now.
        Some(end) => end.div_euclid(DAY) != window_end_ms.div_euclid(DAY),
    }
}

/// Whether this calendar must take the full-window fetch rather than trust
/// its cursor.
///
/// The end moving is [`window_advanced_a_day`]. The start moving *earlier*
/// is the other half: a longer history reaches events the cursor will never
/// mention, and the end — a year ahead, for every span — did not move. A
/// start that moved later is not a reason to fetch. Those rows are already
/// local, and shortening the span drops them itself.
pub async fn window_needs_refetch(
    pool: &SqlitePool,
    calendar_id: i64,
    window_start_ms: i64,
    window_end_ms: i64,
) -> bool {
    if window_advanced_a_day(pool, calendar_id, window_end_ms).await {
        return true;
    }
    const DAY: i64 = 24 * 3_600_000;
    let stored: Option<i64> =
        match sqlx::query_scalar("SELECT window_start FROM sync_state WHERE calendar_id = ?1")
            .bind(calendar_id)
            .fetch_optional(pool)
            .await
        {
            Ok(row) => row.flatten(),
            Err(e) => {
                tracing::warn!(calendar_id, %e, "could not read the fetched window");
                return false;
            }
        };
    match stored {
        None => true,
        Some(start) => window_start_ms.div_euclid(DAY) < start.div_euclid(DAY),
    }
}

/// Sync tokens the server rejected and then handed straight back, each with
/// the Google id of its calendar.
///
/// Google does this for its holiday calendars (found live, 2026-12-28): the
/// token is answered `410 GONE`, the full fetch that follows returns the same
/// token, and the next sync repeats the pair. Two such calendars logged 160
/// warnings in two hours, for a request whose answer was already known.
///
/// Held in memory rather than stored, so a restart asks once more: a token the
/// server starts honouring again must not be refused for good.
fn reissued_tokens() -> &'static Mutex<HashSet<(String, String)>> {
    static TOKENS: OnceLock<Mutex<HashSet<(String, String)>>> = OnceLock::new();
    TOKENS.get_or_init(Default::default)
}

fn was_reissued(google_id: &str, token: &str) -> bool {
    let tokens = reissued_tokens().lock().unwrap_or_else(|e| e.into_inner());
    tokens.contains(&(google_id.to_string(), token.to_string()))
}

fn remember_reissued(google_id: &str, token: String) {
    let mut tokens = reissued_tokens().lock().unwrap_or_else(|e| e.into_inner());
    tokens.insert((google_id.to_string(), token));
}

/// Uses the stored `sync_token` when present. On `410 GONE` the token is
/// discarded and a full windowed sync runs instead — expected behaviour, not an
/// error (spec §5). A token the server then hands back is not tried again: see
/// [`reissued_tokens`].
///
/// Fetching and writing are separate phases on purpose: see [`apply`] for why
/// the write must re-read `sync_enabled` rather than trust the value that
/// selected this calendar for syncing in the first place.
pub async fn sync_calendar(
    pool: &SqlitePool,
    client: &CalendarClient,
    calendar_id: i64,
    google_id: &str,
    window_start_ms: i64,
    window_end_ms: i64,
) -> anyhow::Result<SyncOutcome> {
    let cal_tz: String =
        sqlx::query_scalar("SELECT timezone FROM calendars WHERE id = ?1")
            .bind(calendar_id)
            .fetch_one(pool)
            .await?;

    let stored_token: Option<String> =
        sqlx::query_scalar("SELECT sync_token FROM sync_state WHERE calendar_id = ?1")
            .bind(calendar_id)
            .fetch_optional(pool)
            .await?
            .flatten();

    // The window has reached events the cursor will never mention: drop the
    // token and take the full-fetch path this already has for a rejected one.
    //
    // **And say that a full resync happened**, because it has. The flag gates
    // the sweep of rows the refetch no longer returned; a full fetch that did
    // not set it would pull everything and still leave a row deleted upstream
    // sitting in the store. Only when a token was actually discarded: a first
    // sync has no token and no local rows for the sweep to find.
    let dropped_for_window = stored_token.is_some()
        && window_needs_refetch(pool, calendar_id, window_start_ms, window_end_ms).await;
    if dropped_for_window {
        tracing::info!(calendar_id, "synced window changed; full fetch rather than incremental");
    }
    // A discarded token like the one above, so it is a full resync too, sweep
    // included: these calendars never get any other kind.
    let known_dead = stored_token.as_deref().is_some_and(|t| was_reissued(google_id, t));
    let discarded = dropped_for_window || known_dead;
    let mut token = if discarded { None } else { stored_token };
    let mut did_full_resync = discarded;
    let mut rejected: Option<String> = None;

    loop {
        match drain(client, calendar_id, google_id, &cal_tz,
                    token.clone(), window_start_ms, window_end_ms).await
        {
            Ok((next, changes)) => {
                // No token at all counts as the same one: `apply` keeps the
                // stored token then, and that is the one just rejected.
                if let Some(dead) = rejected.filter(|t| next.as_ref().is_none_or(|n| n == t)) {
                    tracing::info!(calendar_id, "the server reissued the sync token it rejected; full fetches until it changes");
                    remember_reissued(google_id, dead);
                }
                return apply(pool, calendar_id, changes, next.as_deref(),
                             window_start_ms, window_end_ms, token.is_some(), did_full_resync).await;
            }
            Err(ApiError::SyncTokenInvalid) if token.is_some() => {
                tracing::warn!(calendar_id, "sync token rejected, falling back to full resync");
                did_full_resync = true;
                rejected = token.take();
                continue;
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// Writes one calendar's fetched changes — but only if it is *still* enabled
/// for sync when the write happens.
///
/// `sync_all` reads the enabled set once and then spends the length of a
/// network round trip per calendar, so "Remove" can commit at any point during
/// a sync it did not start. That removal deletes the calendar's events and
/// drops its cursor deliberately; a sync still in flight would put both back,
/// leaving the worst possible state — `sync_enabled = 0` so it never refreshes
/// again, `selected = 1` so it is still drawn.
///
/// The re-check and the writes therefore share one transaction, opened with
/// `BEGIN IMMEDIATE` so the write lock is taken *before* the read. A plain
/// `SELECT` followed by an unrelated write would only narrow the window, and a
/// deferred transaction would let a removal commit between the two.
///
/// `sync_enabled`, not `selected`: hiding a calendar must never stop it
/// syncing, so a hidden calendar's events are written here exactly as a shown
/// one's are.
#[allow(clippy::too_many_arguments)]
async fn apply(
    pool: &SqlitePool,
    calendar_id: i64,
    changes: Vec<Change>,
    next_token: Option<&str>,
    window_start_ms: i64,
    window_end_ms: i64,
    incremental: bool,
    did_full_resync: bool,
) -> anyhow::Result<SyncOutcome> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;

    let enabled: Option<i64> =
        sqlx::query_scalar("SELECT sync_enabled FROM calendars WHERE id = ?1")
            .bind(calendar_id)
            .fetch_optional(&mut *tx)
            .await?;

    if enabled != Some(1) {
        // Removed (or deleted outright) while this sync was in flight. Abandon
        // every write, cursor included: the removal's state is the one the user
        // asked for, and re-creating the cursor here would make the next
        // re-enable fetch an incremental diff against events that are gone.
        tx.rollback().await?;
        tracing::info!(
            calendar_id,
            "calendar left sync while it was being fetched; discarding this sync's writes"
        );
        return Ok(SyncOutcome::default());
    }

    let mut outcome = SyncOutcome { did_full_resync, ..Default::default() };
    // Read before this sync writes its own cursor below.
    let first_sync = omacal_store::is_first_sync(&mut tx, calendar_id).await?;

    // On a full resync the fetched set is the whole truth for the window, and
    // it has to be *applied* as the whole truth: an event deleted upstream
    // while the token was stale is in nobody's diff — a time-bounded full
    // fetch cannot return its tombstone (a cancelled one-off carries no times
    // to bound by), and the fresh token starts counting *after* the deletion.
    // Upsert-only application therefore left such a row behind as a permanent
    // ghost the user could see but never remove (found live, 2026-08-23: a
    // meeting deleted during a gap survived every sync since). So: any stored
    // row this full fetch did not return, and which the fetch *would* have
    // returned were it still alive — a master with a rule, or anything ending
    // inside the window — no longer exists.
    //
    // Rows ending before the window are left alone even though absent from
    // the response: the fetch never asked about them, so their absence says
    // nothing. A rule-carrying master is fair game regardless of its own
    // (possibly ancient) end: an alive series with any occurrence in the
    // window is always in the response, so a missing one is dead either way —
    // ended before the window, invisible; or deleted, the ghost this exists
    // to remove.
    if did_full_resync {
        let fetched: Vec<&str> = changes
            .iter()
            .map(|c| match c {
                Change::Upsert(row) => row.google_id.as_str(),
                Change::Delete(google_id) => google_id.as_str(),
            })
            .collect();
        // Through `reap`, whose temp table has no variable ceiling — the
        // `maxResults` pages bound a single fetch, not the window's total.
        let swept = crate::reap::delete_unnamed(
            &mut tx,
            calendar_id,
            &fetched,
            crate::reap::Reach::Overlapping { start_ms: window_start_ms, end_ms: window_end_ms },
        )
        .await? as usize;
        outcome.deleted += swept;
        if swept > 0 {
            tracing::info!(calendar_id, swept, "full resync removed rows the refetch no longer returned");
        }
    }

    for change in changes {
        match change {
            Change::Upsert(row) => {
                omacal_store::upsert_event(&mut *tx, &row).await?;
                outcome.upserted += 1;
            }
            Change::Delete(google_id) => {
                omacal_store::delete_event(&mut *tx, calendar_id, &google_id).await?;
                outcome.deleted += 1;
            }
        }
    }

    let window_start_ms = omacal_store::history::retain_current_history(
        &mut tx, calendar_id, window_start_ms, outcome.upserted > 0 || outcome.deleted > 0,
    ).await?;

    // COALESCE, not a plain assignment: a page can legitimately end without a
    // `nextSyncToken`, and overwriting a good token with NULL would silently
    // downgrade every later sync to a full window fetch.
    sqlx::query(
        "INSERT INTO sync_state (calendar_id, sync_token, window_start, window_end)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (calendar_id) DO UPDATE SET
             sync_token = COALESCE(excluded.sync_token, sync_state.sync_token),
             window_start = CASE WHEN ?5 THEN max(COALESCE(sync_state.window_start, excluded.window_start),
                                                  excluded.window_start) ELSE excluded.window_start END,
             window_end = excluded.window_end",
    )
    .bind(calendar_id)
    .bind(next_token)
    .bind(window_start_ms)
    .bind(window_end_ms)
    .bind(incremental)
    .execute(&mut *tx)
    .await?;
    if first_sync {
        omacal_store::forget_baseline_changes(&mut tx, calendar_id).await?;
    }

    // The cursor write above must stay *before* this line, inside this
    // transaction, alongside the gate and the event writes. Move it after the
    // commit and a removal landing in the gap writes a cursor onto a calendar
    // whose events have just been deleted — an orphan that survives, because
    // the gate that would have caught it has already passed. The next re-enable
    // then asks Google for an incremental diff against events that are no
    // longer there, and the calendar comes back empty until the token goes
    // stale on its own.
    //
    // Not covered by a test: the harm needs two connections contending inside a
    // sub-millisecond window, and every sync test here runs on
    // `connect_memory`, whose `max_connections(1)` pool serialises everything
    // so that two connections can never contend at all.
    tx.commit().await?;
    Ok(outcome)
}

/// Walks every page for one attempt, returning the final `nextSyncToken` and
/// the writes the pages imply. Touches the database not at all — the decision
/// about whether those writes may land belongs to [`apply`].
#[allow(clippy::too_many_arguments)]
async fn drain(
    client: &CalendarClient,
    calendar_id: i64,
    google_id: &str,
    cal_tz: &str,
    sync_token: Option<String>,
    window_start_ms: i64,
    window_end_ms: i64,
) -> Result<(Option<String>, Vec<Change>), ApiError> {
    let mut page_token: Option<String> = None;
    let mut changes: Vec<Change> = Vec::new();

    loop {
        let req = EventsRequest {
            sync_token: sync_token.clone(),
            time_min: sync_token.is_none().then(|| to_rfc3339(window_start_ms)),
            time_max: sync_token.is_none().then(|| to_rfc3339(window_end_ms)),
            page_token: page_token.clone(),
        };
        let page = client.list_events(google_id, &req).await?;

        for ev in &page.events {
            if is_tombstone(ev) {
                // A tombstone for one occurrence of a series is not a deletion
                // of any stored row — the occurrence exists only as an
                // expansion of its master. Store it, so the renderer knows to
                // leave that slot empty. Everything else really is a deletion.
                if let Some(row) = to_cancelled_exception(ev, calendar_id, cal_tz) {
                    changes.push(Change::Upsert(Box::new(row)));
                } else {
                    changes.push(Change::Delete(ev.id.clone()));
                }
            } else if let Some(stored) = to_stored(ev, calendar_id, cal_tz) {
                changes.push(Change::Upsert(Box::new(stored)));
            } else {
                tracing::warn!(event_id = %ev.id, "skipping unparseable event");
            }
        }

        match page.next_page_token {
            Some(t) => page_token = Some(t),
            None => return Ok((page.next_sync_token, changes)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omacal_google::CalendarClient;
    use wiremock::matchers::{method, path, query_param, query_param_is_missing};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    pub(super) async fn seeded_pool() -> sqlx::SqlitePool {
        let pool = omacal_store::connect_memory().await.unwrap();
        sqlx::query("INSERT INTO accounts (google_sub, email, created_at) VALUES ('s','e@x',0)")
            .execute(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO calendars (account_id, google_id, summary, timezone, access_role)
             VALUES (1, 'primary', 'Work', 'Europe/Sofia', 'owner')",
        ).execute(&pool).await.unwrap();
        pool
    }

    fn stored(gid: &str, start: i64, end: i64) -> omacal_store::StoredEvent {
        omacal_store::StoredEvent {
            id: 0, calendar_id: 1, google_id: gid.into(), summary: Some("Standup".into()),
            location: None, start_utc: start, end_utc: end,
            start_tz: "Europe/Sofia".into(), end_tz: "Europe/Sofia".into(),
            is_all_day: false, recurrence: None,
            recurring_event_id: None, original_start_utc: None,
            status: "confirmed".into(), self_response: None, conference_uri: None,
            color_hex: None, calendar_timezone: "Europe/Sofia".into(),
            description: None, etag: None, sequence: 0, organizer_email: None,
            guests_can_modify: false,
            transparency: "opaque".into(), visibility: "default".into(),
            attendees: Vec::new(),
            reminders: Default::default(), calendar_default_reminders: Vec::new(),
        }
    }

    fn one_event_body(token: &str) -> serde_json::Value {
        serde_json::json!({
            "items": [{
                "id": "e1", "status": "confirmed", "summary": "Standup",
                "start": {"dateTime": "2026-08-03T09:00:00+03:00", "timeZone": "Europe/Sofia"},
                "end":   {"dateTime": "2026-08-03T09:30:00+03:00", "timeZone": "Europe/Sofia"}
            }],
            "nextSyncToken": token
        })
    }

    #[tokio::test]
    async fn a_first_sync_stores_events_and_records_the_token() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .respond_with(ResponseTemplate::new(200).set_body_json(one_event_body("tok-1")))
            .mount(&server).await;

        let pool = seeded_pool().await;
        let client = CalendarClient::new(server.uri(), "at-1");
        let out = sync_calendar(&pool, &client, 1, "primary", 0, 9_999_999_999_999).await.unwrap();

        assert_eq!(out.upserted, 1);
        assert!(!out.did_full_resync);
        let tok: Option<String> = sqlx::query_scalar(
            "SELECT sync_token FROM sync_state WHERE calendar_id = 1")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(tok.as_deref(), Some("tok-1"));
    }

    /// A calendar's first sync is the baseline, not news. It brings in every
    /// occurrence of other people's series that was ever moved or cancelled,
    /// and each insert fires the change ledger's triggers, so connecting an
    /// account used to fill the invitation tray with "moved" and "cancelled"
    /// for things that happened before the user ever looked. A move after
    /// that first sync is still news.
    #[tokio::test]
    async fn a_calendars_first_sync_is_a_baseline_and_later_moves_are_news() {
        let moved = |start: &str, token: &str| serde_json::json!({
            "items": [{
                "id": "s1_20260803", "status": "confirmed", "summary": "Standup",
                "recurringEventId": "s1",
                "organizer": { "email": "ana@x.com" },
                "attendees": [{ "email": "e@x", "self": true, "responseStatus": "accepted" }],
                "originalStartTime": { "dateTime": "2026-08-03T09:00:00+03:00", "timeZone": "Europe/Sofia" },
                "start": { "dateTime": start, "timeZone": "Europe/Sofia" },
                "end":   { "dateTime": start.replace("T10:", "T11:").replace("T12:", "T13:"), "timeZone": "Europe/Sofia" }
            }],
            "nextSyncToken": token
        });
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .and(query_param_is_missing("syncToken"))
            .respond_with(ResponseTemplate::new(200).set_body_json(moved("2026-08-03T10:00:00+03:00", "tok-1")))
            .mount(&server).await;
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .and(query_param("syncToken", "tok-1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(moved("2026-08-03T12:00:00+03:00", "tok-2")))
            .mount(&server).await;
        let pool = seeded_pool().await;
        let client = CalendarClient::new(server.uri(), "at-1");
        let ledger = |pool: sqlx::SqlitePool| async move {
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM event_changes WHERE calendar_id = 1")
                .fetch_one(&pool).await.unwrap()
        };

        sync_calendar(&pool, &client, 1, "primary", 0, 9_999_999_999_999).await.unwrap();
        let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM events").fetch_one(&pool).await.unwrap();
        assert_eq!(rows, 1, "the fixture's premise: the moved occurrence was stored");
        assert_eq!(ledger(pool.clone()).await, 0, "the first sync reports nothing");

        sync_calendar(&pool, &client, 1, "primary", 0, 9_999_999_999_999).await.unwrap();
        assert_eq!(ledger(pool.clone()).await, 1, "a move after it is news");
    }

    #[tokio::test]
    async fn a_tombstone_deletes_the_local_row() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "items": [{"id": "e1", "status": "cancelled"}],
                "nextSyncToken": "tok-2"
            })))
            .mount(&server).await;

        let pool = seeded_pool().await;
        omacal_store::upsert_event(&pool, &stored("e1", 1000, 2000)).await.unwrap();

        let client = CalendarClient::new(server.uri(), "at-1");
        let out = sync_calendar(&pool, &client, 1, "primary", 0, 9_999_999_999_999).await.unwrap();
        assert_eq!(out.deleted, 1);
        assert!(omacal_store::events_in_window(&pool, 0, 5000).await.unwrap().is_empty());
    }

    /// The recovery path from spec §5. A stale token must not be fatal.
    /// The rule itself, without HTTP. A cursor answers "what changed?", so a
    /// calendar that is quiet while the horizon advances over an event would
    /// never fetch it — the quantisation is what keeps that from costing a
    /// full fetch on every one of the day's ~288 ticks.
    #[tokio::test]
    async fn the_window_forces_a_fetch_once_a_day_and_not_once_a_tick() {
        const DAY: i64 = 24 * 3_600_000;
        let pool = seeded_pool().await;

        // Never synced: there is no fetched window, so fetch one.
        assert!(window_advanced_a_day(&pool, 1, 10 * DAY).await);

        sqlx::query(
            "INSERT INTO sync_state (calendar_id, sync_token, window_start, window_end)
             VALUES (1, 'tok', 0, ?1)",
        )
        .bind(10 * DAY + 3_600_000)
        .execute(&pool)
        .await
        .unwrap();

        // Later the same day — the window slides with every tick, and answering
        // yes here would turn each sync into a full one.
        assert!(!window_advanced_a_day(&pool, 1, 10 * DAY + 7_200_000).await);
        assert!(!window_advanced_a_day(&pool, 1, 10 * DAY + 23 * 3_600_000).await);

        // The next day, once.
        assert!(window_advanced_a_day(&pool, 1, 11 * DAY).await);
        // And a window that comes back is moved too.
        assert!(window_advanced_a_day(&pool, 1, 9 * DAY).await);

        // A longer history moves the *start* earlier without touching the
        // end. The cursor will not mention those older events.
        assert!(window_needs_refetch(&pool, 1, -DAY, 10 * DAY + 3_600_000).await);
        // A shorter one does not. The rows that fell out are dropped locally.
        assert!(!window_needs_refetch(&pool, 1, DAY, 10 * DAY + 3_600_000).await);
        assert!(!window_needs_refetch(&pool, 1, 0, 10 * DAY + 3_600_000).await);

        // A feed records no window at all (migration 0017 made the columns
        // nullable); it fetches its file whole, so the answer is moot but must
        // not be "no".
        sqlx::query("UPDATE sync_state SET window_end = NULL WHERE calendar_id = 1")
            .execute(&pool)
            .await
            .unwrap();
        assert!(window_advanced_a_day(&pool, 1, 10 * DAY).await);
    }

    #[tokio::test]
    async fn a_410_triggers_a_full_resync() {
        let server = MockServer::start().await;
        // With a syncToken: 410.
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .and(query_param("syncToken", "stale"))
            .respond_with(ResponseTemplate::new(410))
            .mount(&server).await;
        // Without one: succeed.
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .and(query_param("singleEvents", "false"))
            .respond_with(ResponseTemplate::new(200).set_body_json(one_event_body("tok-fresh")))
            .mount(&server).await;

        let pool = seeded_pool().await;
        sqlx::query(
            "INSERT INTO sync_state (calendar_id, sync_token, window_start, window_end)
             VALUES (1, 'stale', 0, 0)")
            .execute(&pool).await.unwrap();

        let client = CalendarClient::new(server.uri(), "at-1");
        let out = sync_calendar(&pool, &client, 1, "primary", 0, 9_999_999_999_999).await.unwrap();

        assert!(out.did_full_resync);
        assert_eq!(out.upserted, 1);
        let tok: Option<String> = sqlx::query_scalar(
            "SELECT sync_token FROM sync_state WHERE calendar_id = 1")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(tok.as_deref(), Some("tok-fresh"));
    }

    /// A calendar whose window is already the one being synced, so its stored
    /// token really is sent: an older window drops the token unasked.
    async fn pool_with_token(token: &str) -> sqlx::SqlitePool {
        let pool = seeded_pool().await;
        sqlx::query(
            "INSERT INTO sync_state (calendar_id, sync_token, window_start, window_end)
             VALUES (1, ?1, 0, 9999999999999)")
            .bind(token)
            .execute(&pool).await.unwrap();
        pool
    }

    /// Google's holiday calendars answer a token with 410 and then hand the
    /// same one back (found live, 2026-12-28), so every sync spent a request
    /// and a warning on learning it again. The `expect` counts are the test:
    /// the dead token goes out once, and a new token is used as soon as there
    /// is one.
    #[tokio::test]
    async fn a_reissued_token_is_sent_once_and_a_new_one_is_used_again() {
        let server = MockServer::start().await;
        let events = || Mock::given(method("GET")).and(path("/calendars/primary/events"));
        events().and(query_param("syncToken", "tok-reissued"))
            .respond_with(ResponseTemplate::new(410))
            .expect(1).mount(&server).await;
        events().and(query_param_is_missing("syncToken"))
            .respond_with(ResponseTemplate::new(200).set_body_json(one_event_body("tok-reissued")))
            .up_to_n_times(2).expect(2).mount(&server).await;
        events().and(query_param_is_missing("syncToken"))
            .respond_with(ResponseTemplate::new(200).set_body_json(one_event_body("tok-live")))
            .expect(1).mount(&server).await;
        events().and(query_param("syncToken", "tok-live"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                serde_json::json!({ "items": [], "nextSyncToken": "tok-live" })))
            .expect(1).mount(&server).await;

        let pool = pool_with_token("tok-reissued").await;
        let client = CalendarClient::new(server.uri(), "at-1");
        let sync = || sync_calendar(&pool, &client, 1, "primary", 0, 9_999_999_999_999);

        assert!(sync().await.unwrap().did_full_resync, "rejected, then fetched whole");

        // Deleted upstream since. Only the sweep can notice, on a calendar
        // that never gets an incremental answer.
        omacal_store::upsert_event(&pool, &stored("ghost", 3_000_000, 3_100_000)).await.unwrap();
        let second = sync().await.unwrap();
        assert!(second.did_full_resync, "fetched whole without asking");
        assert_eq!(second.deleted, 1, "the ghost was not swept");

        assert!(sync().await.unwrap().did_full_resync, "this one brings the new token");
        assert!(!sync().await.unwrap().did_full_resync, "the new token was not used");
    }

    /// The same dead end by another road: a full fetch that names no token
    /// leaves the rejected one stored, because `apply` never writes NULL over
    /// a token.
    #[tokio::test]
    async fn a_rejected_token_nothing_replaces_is_sent_once() {
        let server = MockServer::start().await;
        let events = || Mock::given(method("GET")).and(path("/calendars/primary/events"));
        events().and(query_param("syncToken", "tok-unreplaced"))
            .respond_with(ResponseTemplate::new(410))
            .expect(1).mount(&server).await;
        events().and(query_param_is_missing("syncToken"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({ "items": [] })))
            .expect(2).mount(&server).await;

        let pool = pool_with_token("tok-unreplaced").await;
        let client = CalendarClient::new(server.uri(), "at-1");
        for _ in 0..2 {
            let out = sync_calendar(&pool, &client, 1, "primary", 0, 9_999_999_999_999).await.unwrap();
            assert!(out.did_full_resync);
        }
    }

    /// The other half of a full resync, and the half that was missing
    /// (found live, 2026-08-23): the fetched set is the whole truth for the
    /// window, so a stored row the refetch no longer returned — an event
    /// deleted upstream while the token was stale, whose tombstone no
    /// time-bounded fetch can carry and no fresh token will ever mention —
    /// must go. A row *ending before the window* stays: the fetch never
    /// asked about it, so its absence says nothing.
    #[tokio::test]
    async fn a_full_resync_sweeps_rows_the_refetch_no_longer_returned() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .and(query_param("syncToken", "stale"))
            .respond_with(ResponseTemplate::new(410))
            .mount(&server).await;
        // The full fetch returns only e1.
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .and(query_param("singleEvents", "false"))
            .respond_with(ResponseTemplate::new(200).set_body_json(one_event_body("tok-fresh")))
            .mount(&server).await;

        let pool = seeded_pool().await;
        sqlx::query(
            "INSERT INTO sync_state (calendar_id, sync_token, window_start, window_end)
             VALUES (1, 'stale', 0, 0)")
            .execute(&pool).await.unwrap();
        let window_start = 1_000_000_i64;
        // e1: refetched, survives. ghost: in-window, absent from the refetch
        // — the deleted-during-the-gap shape — must be swept. relic: ended
        // before the window, absent because the fetch never covered it —
        // must survive. dead-series: a rule-carrying master the refetch did
        // not return; a live series with any occurrence in the window is
        // always returned, so an absent one is gone either way.
        omacal_store::upsert_event(&pool, &stored("e1", 2_000_000, 2_100_000)).await.unwrap();
        omacal_store::upsert_event(&pool, &stored("ghost", 3_000_000, 3_100_000)).await.unwrap();
        omacal_store::upsert_event(&pool, &stored("relic", 100, 200)).await.unwrap();
        let mut dead = stored("dead-series", 100, 200);
        dead.recurrence = Some("RRULE:FREQ=WEEKLY;UNTIL=19700101T000000Z".into());
        omacal_store::upsert_event(&pool, &dead).await.unwrap();

        let client = CalendarClient::new(server.uri(), "at-1");
        let out = sync_calendar(&pool, &client, 1, "primary", window_start, 9_999_999_999_999)
            .await.unwrap();
        assert!(out.did_full_resync);
        assert_eq!(out.deleted, 2, "the ghost and the dead series");

        let left: Vec<String> = sqlx::query_scalar(
            "SELECT google_id FROM events WHERE calendar_id = 1 ORDER BY google_id")
            .fetch_all(&pool).await.unwrap();
        assert_eq!(left, vec!["e1".to_string(), "relic".to_string()]);
    }

    /// The sweep stops at the window's end as well as its start. The fetch
    /// asked Google for events starting before `window_end` (`timeMax`), so a
    /// row starting at or after it was never asked about, and its absence
    /// from the response says nothing about it. Such rows exist: a create
    /// stores whatever Google returns, however far out, and an incremental
    /// pass carries changes with no time bounds at all. Sweeping them meant
    /// a meeting a year and a half away vanished at the daily rollover, with
    /// a "Cancelled" notice when someone else organised it, and came back
    /// only when the window reached it.
    #[tokio::test]
    async fn a_full_resync_never_sweeps_past_the_end_of_the_window() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .and(query_param("syncToken", "stale"))
            .respond_with(ResponseTemplate::new(410))
            .mount(&server).await;
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .and(query_param("singleEvents", "false"))
            .respond_with(ResponseTemplate::new(200).set_body_json(one_event_body("tok-fresh")))
            .mount(&server).await;

        let pool = seeded_pool().await;
        sqlx::query(
            "INSERT INTO sync_state (calendar_id, sync_token, window_start, window_end)
             VALUES (1, 'stale', 0, 0)")
            .execute(&pool).await.unwrap();
        let (window_start, window_end) = (1_000_000_i64, 5_000_000_i64);
        // ghost: inside the window and absent, so swept, which shows the
        // sweep ran. far: a one-off starting exactly at the window's end, the
        // first instant the fetch did not cover. far-series: a series whose
        // first occurrence is past the end, which no fetch of this window
        // could have returned.
        omacal_store::upsert_event(&pool, &stored("ghost", 3_000_000, 3_100_000)).await.unwrap();
        omacal_store::upsert_event(&pool, &stored("far", window_end, window_end + 100_000)).await.unwrap();
        let mut far_series = stored("far-series", 6_000_000, 6_100_000);
        far_series.recurrence = Some("RRULE:FREQ=WEEKLY".into());
        omacal_store::upsert_event(&pool, &far_series).await.unwrap();

        let client = CalendarClient::new(server.uri(), "at-1");
        let out = sync_calendar(&pool, &client, 1, "primary", window_start, window_end)
            .await.unwrap();
        assert!(out.did_full_resync);
        assert_eq!(out.deleted, 1, "the ghost alone");

        let left: Vec<String> = sqlx::query_scalar(
            "SELECT google_id FROM events WHERE calendar_id = 1 ORDER BY google_id")
            .fetch_all(&pool).await.unwrap();
        assert_eq!(left, vec!["e1".to_string(), "far".to_string(), "far-series".to_string()]);
    }

    /// And an *incremental* pass sweeps nothing: absence from a diff is the
    /// normal case for every unchanged event, not evidence of deletion.
    #[tokio::test]
    async fn an_incremental_sync_never_sweeps_absent_rows() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .respond_with(ResponseTemplate::new(200).set_body_json(one_event_body("tok-2")))
            .mount(&server).await;

        let pool = seeded_pool().await;
        sqlx::query(
            // The stored window must match the one synced below, or
            // `window_advanced_a_day` reads this as decades of drift, drops the
            // token and takes the full path — which is a different test. The
            // column was a placeholder when it was written; it means something
            // now.
            "INSERT INTO sync_state (calendar_id, sync_token, window_start, window_end)
             VALUES (1, 'tok-1', 0, 9_999_999_999_999)")
            .execute(&pool).await.unwrap();
        omacal_store::upsert_event(&pool, &stored("untouched", 3_000_000, 3_100_000))
            .await.unwrap();

        let client = CalendarClient::new(server.uri(), "at-1");
        let out = sync_calendar(&pool, &client, 1, "primary", 0, 9_999_999_999_999)
            .await.unwrap();
        assert_eq!(out.deleted, 0);
        let n: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM events WHERE google_id = 'untouched'")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(n, 1, "an event missing from a diff is merely unchanged");
    }

    /// Page 1: an event plus `nextPageToken`, no `nextSyncToken` (Google never
    /// sends a sync token until the last page). Page 2, matched on that
    /// `pageToken`: a different event, no `nextPageToken`, and the real
    /// `nextSyncToken`.
    fn page_one_body(next_page_token: &str, decoy_sync_token: Option<&str>) -> serde_json::Value {
        let mut body = serde_json::json!({
            "items": [{
                "id": "e1", "status": "confirmed", "summary": "Standup",
                "start": {"dateTime": "2026-08-03T09:00:00+03:00", "timeZone": "Europe/Sofia"},
                "end":   {"dateTime": "2026-08-03T09:30:00+03:00", "timeZone": "Europe/Sofia"}
            }],
            "nextPageToken": next_page_token
        });
        if let Some(t) = decoy_sync_token {
            body["nextSyncToken"] = serde_json::json!(t);
        }
        body
    }

    fn page_two_body(sync_token: &str) -> serde_json::Value {
        serde_json::json!({
            "items": [{
                "id": "e2", "status": "confirmed", "summary": "Retro",
                "start": {"dateTime": "2026-08-04T09:00:00+03:00", "timeZone": "Europe/Sofia"},
                "end":   {"dateTime": "2026-08-04T09:30:00+03:00", "timeZone": "Europe/Sofia"}
            }],
            "nextSyncToken": sync_token
        })
    }

    #[tokio::test]
    async fn a_multi_page_sync_consumes_every_page() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .and(query_param_is_missing("pageToken"))
            .respond_with(ResponseTemplate::new(200).set_body_json(page_one_body("page-2-token", None)))
            .mount(&server).await;
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .and(query_param("pageToken", "page-2-token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(page_two_body("tok-final")))
            .mount(&server).await;

        let pool = seeded_pool().await;
        let client = CalendarClient::new(server.uri(), "at-1");
        let out = sync_calendar(&pool, &client, 1, "primary", 0, 9_999_999_999_999).await.unwrap();

        assert_eq!(out.upserted, 2);
        let stored = omacal_store::events_in_window(&pool, 0, 9_999_999_999_999).await.unwrap();
        assert_eq!(stored.len(), 2);
        let ids: Vec<&str> = stored.iter().map(|e| e.google_id.as_str()).collect();
        assert!(ids.contains(&"e1"));
        assert!(ids.contains(&"e2"));

        let tok: Option<String> = sqlx::query_scalar(
            "SELECT sync_token FROM sync_state WHERE calendar_id = 1")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(tok.as_deref(), Some("tok-final"));
    }

    /// A sharper regression guard than the test above: page 1 also carries a
    /// `nextSyncToken`, as it would if a caller ever changed `drain` to return
    /// on the first token it sees rather than looping until pagination ends.
    /// Only the token from the *last* page may ever be stored.
    #[tokio::test]
    async fn the_sync_token_comes_from_the_final_page_only() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .and(query_param_is_missing("pageToken"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                page_one_body("page-2-token", Some("WRONG-do-not-store"))))
            .mount(&server).await;
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .and(query_param("pageToken", "page-2-token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(page_two_body("tok-final")))
            .mount(&server).await;

        let pool = seeded_pool().await;
        let client = CalendarClient::new(server.uri(), "at-1");
        sync_calendar(&pool, &client, 1, "primary", 0, 9_999_999_999_999).await.unwrap();

        let tok: Option<String> = sqlx::query_scalar(
            "SELECT sync_token FROM sync_state WHERE calendar_id = 1")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(tok.as_deref(), Some("tok-final"));
        assert_ne!(tok.as_deref(), Some("WRONG-do-not-store"));
    }

    /// Deleting one occurrence of a series arrives as a cancelled row carrying
    /// `recurringEventId`. Deleting by that id is a no-op — no such row was ever
    /// stored — and the master would go on expanding into the slot. It has to be
    /// stored instead.
    #[tokio::test]
    async fn a_cancelled_exception_is_stored_rather_than_deleted() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "items": [{
                    "id": "master_20260804T060000Z",
                    "status": "cancelled",
                    "recurringEventId": "master",
                    "originalStartTime": {
                        "dateTime": "2026-08-04T09:00:00+03:00",
                        "timeZone": "Europe/Sofia"
                    }
                }],
                "nextSyncToken": "tok-x"
            })))
            .mount(&server).await;

        let pool = seeded_pool().await;
        let client = CalendarClient::new(server.uri(), "at-1");
        let out = sync_calendar(&pool, &client, 1, "primary", 0, 9_999_999_999_999).await.unwrap();

        assert_eq!(out.deleted, 0, "an exception tombstone is not a deletion");
        assert_eq!(out.upserted, 1);

        let rows = omacal_store::events_in_window(&pool, 0, 9_999_999_999_999).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].status, "cancelled");
        assert_eq!(rows[0].recurring_event_id.as_deref(), Some("master"));
        assert_eq!(rows[0].original_start_utc, Some(1_785_823_200_000));
    }

    /// The other half of the pair: a tombstone with no `recurringEventId` is an
    /// ordinary deletion and must still delete.
    #[tokio::test]
    async fn a_tombstone_without_a_master_still_deletes() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "items": [{"id": "e1", "status": "cancelled"}],
                "nextSyncToken": "tok-y"
            })))
            .mount(&server).await;

        let pool = seeded_pool().await;
        omacal_store::upsert_event(&pool, &stored("e1", 1000, 2000)).await.unwrap();

        let client = CalendarClient::new(server.uri(), "at-1");
        let out = sync_calendar(&pool, &client, 1, "primary", 0, 9_999_999_999_999).await.unwrap();

        assert_eq!(out.deleted, 1);
        assert_eq!(out.upserted, 0);
        assert!(omacal_store::events_in_window(&pool, 0, 9_999_999_999_999)
            .await.unwrap().is_empty());
    }

    /// A page may legitimately end without a `nextSyncToken`. Writing that
    /// `None` over a good token would silently downgrade every later sync to a
    /// full window fetch.
    #[tokio::test]
    async fn a_missing_sync_token_does_not_erase_the_stored_one() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "items": [{
                    "id": "e1", "status": "confirmed", "summary": "Standup",
                    "start": {"dateTime": "2026-08-03T09:00:00+03:00"},
                    "end":   {"dateTime": "2026-08-03T09:30:00+03:00"}
                }]
                // No nextSyncToken, and no nextPageToken: this is the last page.
            })))
            .mount(&server).await;

        let pool = seeded_pool().await;
        sqlx::query(
            "INSERT INTO sync_state (calendar_id, sync_token, window_start, window_end)
             VALUES (1, 'tok-good', 0, 0)")
            .execute(&pool).await.unwrap();

        let client = CalendarClient::new(server.uri(), "at-1");
        sync_calendar(&pool, &client, 1, "primary", 0, 9_999_999_999_999).await.unwrap();

        let tok: Option<String> = sqlx::query_scalar(
            "SELECT sync_token FROM sync_state WHERE calendar_id = 1")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(tok.as_deref(), Some("tok-good"), "a good token was overwritten with NULL");
    }

    /// The interleaving that used to resurrect a removed calendar.
    ///
    /// `sync_all` picks its calendars once and then spends a network round trip
    /// per calendar, so the whole fetch is a window in which "Remove" can
    /// commit. It deletes the events and drops the cursor; the sync then landed
    /// on top and put both back — leaving `sync_enabled = 0` (so it never
    /// refreshed again) with `selected = 1` (so it was still drawn), which only
    /// a manual Add-then-Remove could clear.
    ///
    /// Driven for real rather than asserted about: the response is delayed, the
    /// removal commits partway through it, and the sync is allowed to finish.
    #[tokio::test]
    async fn a_calendar_removed_while_it_is_being_fetched_is_not_resurrected() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(one_event_body("tok-after-removal"))
                    .set_delay(std::time::Duration::from_millis(400)),
            )
            .mount(&server).await;

        let pool = seeded_pool().await;
        // Pre-existing state, so the assertions below distinguish "the sync
        // wrote nothing" from "there was never anything to write".
        omacal_store::upsert_event(&pool, &stored("e0", 1000, 2000)).await.unwrap();
        sqlx::query(
            "INSERT INTO sync_state (calendar_id, sync_token, window_start, window_end)
             VALUES (1, 'tok-before', 0, 0)")
            .execute(&pool).await.unwrap();

        let client = CalendarClient::new(server.uri(), "at-1");
        let syncing = sync_calendar(&pool, &client, 1, "primary", 0, 9_999_999_999_999);
        let removing = async {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            omacal_store::set_sync_enabled(&pool, 1, false).await.unwrap()
        };
        let (out, removed) = tokio::join!(syncing, removing);

        assert_eq!(removed, 1, "the removal itself must delete the event it found");

        // The two halves of the resurrection, asserted before anything else:
        // events back, and the cursor back.
        let events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM events WHERE calendar_id = 1")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(events, 0, "the in-flight sync re-inserted events the removal deleted");

        let cursor: Option<Option<String>> = sqlx::query_scalar(
            "SELECT sync_token FROM sync_state WHERE calendar_id = 1")
            .fetch_optional(&pool).await.unwrap();
        assert!(cursor.is_none(),
                "the in-flight sync re-created the cursor the removal dropped: {cursor:?}");

        let enabled: i64 = sqlx::query_scalar("SELECT sync_enabled FROM calendars WHERE id = 1")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(enabled, 0, "the removal must stand");

        assert_eq!(out.unwrap(), SyncOutcome::default(),
                   "a sync overtaken by a removal must report having done nothing");
    }

    /// The other side of the gate, and the reason it reads `sync_enabled` and
    /// not `selected`: a hidden calendar is still fetched, and its events must
    /// still be written, or re-showing it would reveal a gap.
    #[tokio::test]
    async fn a_hidden_calendar_still_has_its_events_written() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .respond_with(ResponseTemplate::new(200).set_body_json(one_event_body("tok-1")))
            .mount(&server).await;

        let pool = seeded_pool().await;
        sqlx::query("UPDATE calendars SET selected = 0 WHERE id = 1")
            .execute(&pool).await.unwrap();

        let client = CalendarClient::new(server.uri(), "at-1");
        let out = sync_calendar(&pool, &client, 1, "primary", 0, 9_999_999_999_999).await.unwrap();

        assert_eq!(out.upserted, 1, "hiding a calendar must not stop its events being stored");
        let events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM events WHERE calendar_id = 1")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(events, 1);
    }

    /// The fields arrive on every sync already; this pins that they are stored
    /// rather than parsed and dropped.
    #[tokio::test]
    async fn a_synced_event_carries_its_guest_list_and_description() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "items": [{
                    "id": "ev1",
                    "status": "confirmed",
                    "etag": "\"etag-1\"",
                    "summary": "Weekly Standup",
                    "description": "Sprint sync.",
                    "sequence": 3,
                    "organizer": { "email": "ana@x.com", "displayName": "Ana" },
                    "start": { "dateTime": "2026-08-10T09:00:00+03:00", "timeZone": "Europe/Sofia" },
                    "end":   { "dateTime": "2026-08-10T09:30:00+03:00", "timeZone": "Europe/Sofia" },
                    "attendees": [
                        { "email": "ana@x.com", "displayName": "Ana", "responseStatus": "accepted" },
                        { "email": "me@x.com", "responseStatus": "needsAction", "self": true, "optional": true }
                    ]
                }],
                "nextSyncToken": "tok-1"
            })))
            .mount(&server).await;

        let pool = seeded_pool().await;
        let client = CalendarClient::new(server.uri(), "at-1");
        sync_calendar(&pool, &client, 1, "primary", 1786300000000, 1786400000000)
            .await.unwrap();

        let stored = omacal_store::events_in_window(&pool, 1786300000000, 1786400000000)
            .await.unwrap();
        let ev = stored.iter().find(|e| e.google_id == "ev1").unwrap();

        assert_eq!(ev.description.as_deref(), Some("Sprint sync."));
        assert_eq!(ev.etag.as_deref(), Some("\"etag-1\""));
        assert_eq!(ev.sequence, 3);
        assert_eq!(ev.organizer_email.as_deref(), Some("ana@x.com"));
        assert_eq!(ev.attendees.len(), 2, "guest list dropped during sync");
        assert!(ev.attendees.iter().any(|a| a.is_self && a.optional));
    }

    /// Reminders arrive on every sync already — `list_events` sends no
    /// `fields=` mask, so Google has been returning them all along and they
    /// were parsed into nothing. This pins that they are stored.
    ///
    /// Two events, because the two shapes are answered in different places:
    /// `ev-own` carries its own overrides, `ev-defers` says `useDefault` and
    /// resolves against the calendar's list. Their values are deliberately
    /// disjoint from the calendar's, so a path that returned one where the
    /// other belongs fails here.
    #[tokio::test]
    async fn a_synced_event_carries_its_reminders() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "items": [
                    {
                        "id": "ev-own", "status": "confirmed", "summary": "Standup",
                        "start": { "dateTime": "2026-08-10T09:00:00+03:00" },
                        "end":   { "dateTime": "2026-08-10T09:30:00+03:00" },
                        "reminders": {
                            "useDefault": false,
                            "overrides": [
                                { "method": "popup", "minutes": 10 },
                                { "method": "email", "minutes": 1440 }
                            ]
                        }
                    },
                    {
                        "id": "ev-defers", "status": "confirmed", "summary": "Retro",
                        "start": { "dateTime": "2026-08-10T11:00:00+03:00" },
                        "end":   { "dateTime": "2026-08-10T11:30:00+03:00" },
                        "reminders": { "useDefault": true }
                    }
                ],
                "nextSyncToken": "tok-1"
            })))
            .mount(&server).await;

        let pool = seeded_pool().await;
        sqlx::query(
            "UPDATE calendars
                SET default_reminders_json = '[{\"method\":\"popup\",\"minutes\":30}]'
              WHERE id = 1",
        )
        .execute(&pool).await.unwrap();

        let client = CalendarClient::new(server.uri(), "at-1");
        sync_calendar(&pool, &client, 1, "primary", 1786300000000, 1786400000000).await.unwrap();

        let stored = omacal_store::events_in_window(&pool, 1786300000000, 1786400000000)
            .await.unwrap();
        let got = |gid: &str| {
            stored.iter().find(|e| e.google_id == gid).unwrap_or_else(|| panic!("no event {gid}"))
        };

        let own = got("ev-own");
        assert!(!own.reminders.use_default);
        assert_eq!(
            own.reminders.overrides,
            vec![
                omacal_store::Reminder { method: "popup".into(), minutes: 10 },
                omacal_store::Reminder { method: "email".into(), minutes: 1440 },
            ],
            "the event's own overrides were dropped during sync"
        );

        let defers = got("ev-defers");
        assert!(defers.reminders.use_default, "useDefault was dropped during sync");
        assert!(defers.reminders.overrides.is_empty());
        assert_eq!(
            defers.calendar_default_reminders,
            vec![omacal_store::Reminder { method: "popup".into(), minutes: 30 }],
            "the calendar's defaults are what useDefault resolves against"
        );
    }

    /// `list_events`'s query string, pinned byte for byte on both the full and
    /// the incremental call.
    ///
    /// Not a `query_param` matcher: those assert a parameter is *present* and
    /// say nothing at all about ones that are not. This compares the whole
    /// string, which is the only assertion that can catch a parameter being
    /// **added**.
    ///
    /// The parameter somebody will reach for is `fields=`, to "ask for" the
    /// reminders this branch stores. They were already arriving — there is no
    /// mask on this call, so Google returns them on every event — and adding
    /// one would change the request Google's sync token is keyed to, invalidate
    /// every stored token, and force a full resync of every calendar to fetch
    /// data that was already in the response. See `client.rs`: *every parameter
    /// here must stay byte-identical across incremental calls*.
    #[tokio::test]
    async fn list_events_sends_exactly_these_query_parameters_and_no_others() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .respond_with(ResponseTemplate::new(200).set_body_json(one_event_body("tok-1")))
            .mount(&server).await;

        let pool = seeded_pool().await;
        let client = CalendarClient::new(server.uri(), "at-1");

        // The first call has no stored token, so it is the windowed full sync;
        // it stores `tok-1`, which the second call then sends.
        sync_calendar(&pool, &client, 1, "primary", 0, 1_000_000_000_000).await.unwrap();
        sync_calendar(&pool, &client, 1, "primary", 0, 1_000_000_000_000).await.unwrap();

        let requests = server.received_requests().await.expect("recording is on by default");
        let queries: Vec<&str> =
            requests.iter().map(|r| r.url.query().unwrap_or("")).collect();
        assert_eq!(queries.len(), 2, "expected one full and one incremental call");

        assert_eq!(
            queries[0],
            "singleEvents=false&showDeleted=true&maxResults=2500\
             &timeMin=1970-01-01T00%3A00%3A00Z&timeMax=2001-09-09T01%3A46%3A40Z",
            "the full-sync query string changed"
        );
        assert_eq!(
            queries[1],
            "singleEvents=false&showDeleted=true&maxResults=2500&syncToken=tok-1",
            "the incremental query string changed — every stored sync token is now stale"
        );
    }

    #[tokio::test]
    async fn an_ordinary_google_sync_keeps_cached_history_on_a_migrated_install() {
        let pool = seeded_pool().await;
        let now = 1_700_000_000_000;
        let (start, end) = omacal_store::history::history_window(now, 6);
        sqlx::query("INSERT INTO settings (key, value) VALUES ('history_span_months','6')")
            .execute(&pool).await.unwrap();
        omacal_store::upsert_event(&pool, &stored("cached", start - 2, start - 1)).await.unwrap();
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/calendars/primary/events"))
            .respond_with(ResponseTemplate::new(200).set_body_json(one_event_body("token")))
            .mount(&server).await;
        let client = CalendarClient::new(server.uri(), "access");
        sync_calendar(&pool, &client, 1, "primary", start, end).await.unwrap();
        let cached: i64 = sqlx::query_scalar("SELECT count(*) FROM events WHERE google_id = 'cached'")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(cached, 1);
        let recorded: i64 = sqlx::query_scalar("SELECT window_start FROM sync_state WHERE calendar_id = 1")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(recorded, start);
    }

    #[tokio::test]
    async fn an_incremental_fetch_cannot_claim_to_have_refilled_pruned_history() {
        let pool = seeded_pool().await;
        let now = 1_786_341_600_000;
        let (wide, end) = omacal_store::history::history_window(now, 24);
        sqlx::query("INSERT INTO sync_state (calendar_id,sync_token,window_start,window_end)
                     VALUES (1,'old',?1,?2)").bind(wide).bind(end).execute(&pool).await.unwrap();
        let later = now + 120_000;
        let (short, _) = omacal_store::history::history_window(later, 6);
        omacal_store::history::set_span(&pool, 6, later).await.unwrap();
        omacal_store::history::set_span(&pool, 24, later).await.unwrap();
        // A token-based fetch started before either setting change. Only a
        // full response can fill the gap the shrink deleted.
        apply(&pool, 1, vec![], Some("new"), wide, end, true, false).await.unwrap();
        let start: i64 = sqlx::query_scalar("SELECT window_start FROM sync_state WHERE calendar_id=1")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(start, short);
        assert!(window_needs_refetch(&pool, 1, wide, end).await);
    }

    /// A history change can commit after the HTTP fetch and before apply.
    /// Feed that exact interleaving to the real transaction, including rows
    /// that must survive the shorter span (a master and a moved exception).
    #[tokio::test]
    async fn a_google_fetch_cannot_undo_a_history_shrink() {
        let pool = seeded_pool().await;
        const DAY: i64 = 86_400_000;
        // The event ends one minute into the gap between fetch and shrink.
        let event_end = "2000-01-01T10:00:00Z".parse::<jiff::Timestamp>().unwrap().as_millisecond();
        let now = event_end + 180 * DAY - 60_000;
        let later = now + 120_000;
        let floor = later - 180 * DAY;
        let old = stored("old", event_end - 3_600_000, event_end);
        let recent = stored("recent", now, now + 3_600_000);
        let mut master = old.clone();
        master.google_id = "master".into();
        master.recurrence = Some("RRULE:FREQ=DAILY".into());
        let mut exception = old.clone();
        exception.google_id = "exception".into();
        exception.recurring_event_id = Some("master".into());
        exception.original_start_utc = Some(now);
        omacal_store::history::set_span(&pool, 6, later).await.unwrap();
        apply(&pool, 1, vec![old, recent, master, exception].into_iter()
            .map(|r| Change::Upsert(Box::new(r))).collect(), Some("after"),
            -2_208_988_800_000, now + 365 * DAY, false, true).await.unwrap();
        let ids: Vec<String> = sqlx::query_scalar("SELECT google_id FROM events ORDER BY google_id")
            .fetch_all(&pool).await.unwrap();
        assert_eq!(ids, ["exception", "master", "recent"]);
        let recorded: i64 = sqlx::query_scalar("SELECT window_start FROM sync_state WHERE calendar_id = 1")
            .fetch_one(&pool).await.unwrap();
        assert!(recorded >= floor, "the recorded start cannot move behind the shrink");
    }
    #[tokio::test]
    async fn a_changed_old_google_event_stays_out_of_search_after_shrinking() {
        use omacal_core::search::Field;
        let server = MockServer::start().await;
        Mock::given(method("GET")).respond_with(ResponseTemplate::new(200)
            .set_body_json(one_event_body("token"))).mount(&server).await;
        let client = CalendarClient::new(server.uri(), "access");
        let pool = seeded_pool().await;
        let now = "2027-08-10T00:00:00Z".parse::<jiff::Timestamp>().unwrap().as_millisecond();
        let (wide, end) = omacal_store::history::history_window(now, 24);
        let (short, _) = omacal_store::history::history_window(now, 6);
        sync_calendar(&pool, &client, 1, "primary", wide, end).await.unwrap();
        assert_eq!(omacal_store::search_events(&pool, Field::Title, "Standup").await.unwrap().len(), 1);
        omacal_store::history::set_span(&pool, 6, now).await.unwrap();
        sync_calendar(&pool, &client, 1, "primary", short + 1000, end + 1000).await.unwrap();
        assert!(omacal_store::search_events(&pool, Field::Title, "Standup").await.unwrap().is_empty());
        assert!(server.received_requests().await.unwrap()[1].url.query().unwrap().contains("syncToken=token"));

        omacal_store::history::set_span(&pool, 24, now).await.unwrap();
        let fetch = || sync_calendar(&pool, &client, 1, "primary", wide, end);
        assert!(fetch().await.unwrap().did_full_resync);
        assert_eq!(omacal_store::search_events(&pool, Field::Title, "Standup").await.unwrap().len(), 1);
        assert_eq!(omacal_store::history::displayed_window(&pool, (wide, end)).await.unwrap(), (wide, end));
        assert!(!fetch().await.unwrap().did_full_resync, "the restored range is now incremental");
    }

}
