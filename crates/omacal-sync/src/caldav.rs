//! Syncing one CalDAV collection into the same store the Google path fills.
//!
//! The shape differs from Google's in exactly two ways, and everything else
//! deliberately matches:
//!
//! - **Change detection is a ctag, not a sync token.** One cheap PROPFIND
//!   answers "did anything change?"; only a changed (or unknown) ctag pays
//!   for a windowed refetch. The ctag rides in `sync_state.sync_token` —
//!   same row, same cursor semantics, no second table.
//! - **Deletions are inferred, not delivered.** CalDAV has no tombstones, so
//!   after a refetch the rows this collection previously held and the server
//!   no longer returned are deleted — bounded to rows the window's query
//!   would have returned, so an old finished series outside the window is
//!   left alone rather than wrongly reaped (the same staleness the Google
//!   window has).
//!
//! Tasks (VTODO) sync in the same pass under the same ctag: one collection,
//! one answer to "anything changed?".

use omacal_caldav::{CalDavClient, CalDavError, CalEvent, DiscoveredCalendar, IcsTime};
use omacal_store::StoredEvent;
use sqlx::SqlitePool;
use std::collections::HashMap;

use crate::SyncOutcome;

const DAY_MS: i64 = 86_400_000;

/// Resolves an event's end: `DTEND`, else `DURATION`, else the RFC defaults
/// (one day for all-day, zero-length for timed).
fn resolve_end(
    ev: &CalEvent,
    start_ms: i64,
    all_day: bool,
    cal_tz: &str,
) -> (i64, String) {
    if let Some(end) = &ev.end {
        if let Some((ms, tz, _)) = omacal_caldav::resolve(end, cal_tz) {
            return (ms, tz);
        }
    }
    if let Some(d) = ev.duration_ms {
        return (start_ms + d.max(0), cal_tz.to_string());
    }
    if all_day {
        (start_ms + DAY_MS, cal_tz.to_string())
    } else {
        (start_ms, cal_tz.to_string())
    }
}

/// Converts one parsed VEVENT into a storable row.
///
/// The synthetic id for an exception is `uid#<original-start-ms>` — CalDAV
/// keeps a whole series in one resource under one UID, and the store needs
/// each occurrence-override to be its own row with its own identity, exactly
/// as Google's instance ids provide.
///
/// **No VALARM means "follow the defaults"** (`use_default: true` over an
/// empty calendar list): CalDAV calendars have no default-reminder list, so
/// this lands on the app's own fallback-reminders setting — which exists
/// precisely for calendars that arrive silent. A VALARM present is the
/// author's word and maps to overrides.
///
/// `self_email` is the account's own address, and it is what stands in for
/// Google's `self` flag: CalDAV has no such marker, so the ATTENDEE whose
/// mailbox matches it (case-insensitively — mailboxes are compared, not
/// spelled) is the user's row, `is_self` and `self_response` both. An
/// invitation delivered to an alias the account was not connected under
/// finds no match and stays unanswerable — the same guard the write side
/// applies, made visible at read time.
pub fn caldav_to_stored(
    ev: &CalEvent,
    calendar_id: i64,
    cal_tz: &str,
    resource_etag: Option<&str>,
    self_email: &str,
) -> Option<StoredEvent> {
    let (start_utc, start_tz, is_all_day) = omacal_caldav::resolve(&ev.start, cal_tz)?;
    let (end_utc, end_tz) = resolve_end(ev, start_utc, is_all_day, cal_tz);

    let (google_id, recurring_event_id, original_start_utc) = match &ev.recurrence_id {
        Some(rid) => {
            let (orig_ms, _, _) = omacal_caldav::resolve(rid, cal_tz)?;
            (format!("{}#{}", ev.uid, orig_ms), Some(ev.uid.clone()), Some(orig_ms))
        }
        None => (ev.uid.clone(), None, None),
    };

    let reminders = if ev.alarms.is_empty() {
        omacal_store::Reminders { use_default: true, overrides: Vec::new() }
    } else {
        omacal_store::Reminders {
            use_default: false,
            overrides: ev
                .alarms
                .iter()
                .map(|(method, minutes)| omacal_store::Reminder {
                    method: method.clone(),
                    minutes: *minutes,
                })
                .collect(),
        }
    };

    Some(StoredEvent {
        id: 0,
        calendar_id,
        google_id,
        summary: ev.summary.clone(),
        location: ev.location.clone(),
        start_utc,
        end_utc: end_utc.max(start_utc),
        start_tz,
        end_tz,
        is_all_day,
        recurrence: if ev.recurrence.is_empty() { None } else { Some(ev.recurrence.join("\n")) },
        recurring_event_id,
        original_start_utc,
        status: ev.status.clone(),
        // Derived from the self attendee the same way `merge_patched` does
        // for Google — one derivation rule, whoever the provider is.
        self_response: ev
            .attendees
            .iter()
            .find(|a| a.email.eq_ignore_ascii_case(self_email))
            .map(|a| a.response_status.clone()),
        conference_uri: ev.conference_uri.clone(),
        color_hex: None,
        calendar_timezone: cal_tz.to_string(),
        description: ev.description.clone(),
        etag: resource_etag.map(str::to_string),
        sequence: ev.sequence,
        organizer_email: ev.organizer_email.clone(),
        guests_can_modify: false,
        // CalDAV's words mapped onto Google's, the store's one vocabulary. An
        // absent `TRANSP` is `OPAQUE` by the RFC; an absent `CLASS` is
        // Google's `default` (the RFC would say `PUBLIC`, but the user never
        // chose that, and writing it back on the next save would be a change
        // nobody made). An extension `CLASS` value nobody here understands
        // reads as `default` too.
        transparency: match ev.transp.as_deref() {
            Some("TRANSPARENT") => "transparent",
            _ => "opaque",
        }
        .to_string(),
        visibility: match ev.class.as_deref() {
            Some("PUBLIC") => "public",
            Some("PRIVATE") => "private",
            Some("CONFIDENTIAL") => "confidential",
            _ => "default",
        }
        .to_string(),
        attendees: ev
            .attendees
            .iter()
            .map(|a| omacal_store::Attendee {
                email: a.email.clone(),
                display_name: a.display_name.clone(),
                response_status: a.response_status.clone(),
                optional: a.optional,
                is_self: a.email.eq_ignore_ascii_case(self_email),
                comment: None,
                additional_guests: 0,
            })
            .collect(),
        reminders,
        calendar_default_reminders: Vec::new(),
    })
}

/// Converts one parsed VTODO into a storable task row.
pub fn caldav_todo_to_stored(
    todo: &omacal_caldav::CalTodo,
    calendar_id: i64,
    cal_tz: &str,
    href: &str,
    etag: Option<&str>,
    raw_ics: &str,
    now_ms: i64,
) -> omacal_store::StoredTask {
    let due = todo.due.as_ref().and_then(|d| omacal_caldav::resolve(d, cal_tz));
    let completed_utc = todo
        .completed
        .as_ref()
        .and_then(|c| omacal_caldav::resolve(c, cal_tz))
        .map(|(ms, _, _)| ms);
    let due_all_day = matches!(todo.due, Some(IcsTime::Date(_)));
    omacal_store::StoredTask {
        id: 0,
        calendar_id,
        uid: todo.uid.clone(),
        etag: etag.map(str::to_string),
        caldav_href: Some(href.to_string()),
        summary: todo.summary.clone(),
        description: todo.description.clone(),
        due_utc: due.as_ref().map(|(ms, _, _)| *ms),
        due_tz: due.as_ref().map(|(_, tz, _)| tz.clone()),
        due_all_day,
        status: todo.status.clone(),
        completed_utc,
        priority: todo.priority,
        updated_at: now_ms,
        raw_ics: Some(raw_ics.to_string()),
    }
}

/// One row per UID, which is what the store keys a task by (#145).
///
/// A repeating task can come with occurrences another app completed, under
/// the series' own UID with a `RECURRENCE-ID`, in the series' resource or in
/// one of their own. The row is the series wherever it is, so the task stays
/// on the open list with the series' own date, and it is the series'
/// resource that an edit is written to. An occurrence whose series is not on
/// the list is the only record of that task, and the first one stands for
/// it. Otherwise the order the server sent is kept.
fn one_row_per_task(found: Vec<(bool, omacal_store::StoredTask)>) -> Vec<omacal_store::StoredTask> {
    let mut rows: Vec<omacal_store::StoredTask> = Vec::new();
    let mut is_series: Vec<bool> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for (occurrence, row) in found {
        match at.get(&row.uid) {
            Some(&i) => {
                if !is_series[i] && !occurrence {
                    rows[i] = row;
                    is_series[i] = true;
                }
            }
            None => {
                at.insert(row.uid.clone(), rows.len());
                is_series.push(!occurrence);
                rows.push(row);
            }
        }
    }
    rows
}

/// Cap expansion when checking whether a stored master still draws one slot.
/// Normal rules produce a handful of occurrences over a two-day window; a
/// dense rule truncates quickly and leaves the notice for the user to dismiss
/// rather than stalling the sync transaction.
const REINSTATE_EXPAND_LIMIT: u16 = 64;

fn master_includes_slot(master: &StoredEvent, slot_ms: i64) -> bool {
    if master.status == "cancelled" {
        return false;
    }
    let lines: Vec<String> = master
        .recurrence
        .as_deref()
        .map(|rule| rule.lines().map(str::to_string).collect())
        .unwrap_or_default();
    let series = omacal_core::Series {
        dtstart_ms: master.start_utc,
        dtstart_tz: &master.start_tz,
        duration_ms: (master.end_utc - master.start_utc).max(0),
        is_all_day: master.is_all_day,
        recurrence: &lines,
    };
    let from_ms = slot_ms.saturating_sub(DAY_MS);
    let to_ms = slot_ms.saturating_add(DAY_MS);
    match omacal_core::recur::expand(&series, from_ms, to_ms, REINSTATE_EXPAND_LIMIT) {
        Ok(expanded) => expanded.intervals.iter().any(|i| i.start_ms == slot_ms),
        Err(_) => false,
    }
}

/// A delete trigger records a cancellation even if removing an override
/// merely reinstated the original slot. Recheck active future orphan notices
/// on subsequent reports too: the organizer may later remove an EXDATE without
/// sending another detached event. Expanding the stored master with the grid's
/// own `expand` keeps the tray and calendar grid in agreement.
async fn clear_reinstated_notices(
    conn: &mut sqlx::SqliteConnection,
    calendar_id: i64,
    masters: &HashMap<&str, &StoredEvent>,
    now_ms: i64,
) -> sqlx::Result<()> {
    if masters.is_empty() {
        return Ok(());
    }
    let notices: Vec<(String, String)> = sqlx::query_as(
        "SELECT ec.gid, ec.series_gid FROM event_changes ec
          WHERE ec.calendar_id = ?1
            AND ec.series_gid IS NOT NULL
            AND ec.dismissed = 0
            AND COALESCE(ec.old_end_utc, ec.old_start_utc) > ?2
            AND NOT EXISTS (SELECT 1 FROM events e
                            WHERE e.calendar_id = ec.calendar_id AND e.google_id = ec.gid)",
    )
    .bind(calendar_id)
    .bind(now_ms)
    .fetch_all(&mut *conn)
    .await?;
    for (gid, series) in notices {
        let Some(master) = masters.get(series.as_str()) else { continue };
        // CalDAV keys are uid#<original-start-ms>. The notice's old_start_utc
        // can be the moved time, so it cannot identify the original slot.
        let Some((uid, timestamp)) = gid.rsplit_once('#') else { continue };
        let Ok(slot) = timestamp.parse::<i64>() else { continue };
        if uid != series { continue; }
        if master_includes_slot(master, slot) {
            sqlx::query("DELETE FROM event_changes WHERE calendar_id = ?1 AND gid = ?2")
                .bind(calendar_id).bind(gid).execute(&mut *conn).await?;
        }
    }
    Ok(())
}

/// Syncs one collection: events when it holds them, tasks when it holds
/// them, both behind one ctag probe. `collection_url` is the calendar row's
/// `google_id` — the column holds "the provider's identifier", and for
/// CalDAV that is the collection URL.
#[allow(clippy::too_many_arguments)]
pub async fn sync_caldav_calendar(
    pool: &SqlitePool,
    client: &CalDavClient,
    calendar_id: i64,
    collection_url: &str,
    supports_events: bool,
    supports_tasks: bool,
    window_start_ms: i64,
    window_end_ms: i64,
    now_ms: i64,
) -> Result<SyncOutcome, CalDavError> {
    let cal_tz: String = sqlx::query_scalar("SELECT timezone FROM calendars WHERE id = ?1")
        .bind(calendar_id)
        .fetch_one(pool)
        .await
        .map_err(anyhow::Error::from)?;

    // The account's own address, which is what identifies the user's row on
    // an ATTENDEE list — see `caldav_to_stored`'s own comment.
    let self_email: String = sqlx::query_scalar(
        "SELECT a.email FROM accounts a JOIN calendars c ON c.account_id = a.id WHERE c.id = ?1",
    )
    .bind(calendar_id)
    .fetch_one(pool)
    .await
    .map_err(anyhow::Error::from)?;

    let stored_ctag: Option<String> =
        sqlx::query_scalar("SELECT sync_token FROM sync_state WHERE calendar_id = ?1")
            .bind(calendar_id)
            .fetch_optional(pool)
            .await
            .map_err(anyhow::Error::from)?
            .flatten();

    // An unchanged ctag means nothing was edited — but it says nothing about
    // what the window has newly reached, so the day-advance check gets a say
    // before the short-circuit. See `crate::window_needs_refetch`.
    let ctag = client.ctag(collection_url).await?;
    // `supports_events` gates the check, because the window write below is
    // inside that branch: a tasks-only collection never records one, so an
    // ungated check would read "no window" for ever and refetch its tasks on
    // every tick. Tasks have no window to advance past in any case.
    if ctag.is_some()
        && ctag == stored_ctag
        && !(supports_events
            && crate::window_needs_refetch(pool, calendar_id, window_start_ms, window_end_ms).await)
    {
        return Ok(SyncOutcome::default());
    }

    let mut outcome = SyncOutcome::default();

    if supports_events {
        let resources = client
            .events_in_window(collection_url, window_start_ms, window_end_ms)
            .await?;
        let mut seen: Vec<String> = Vec::new();
        let mut complete_masters: Vec<usize> = Vec::new();
        let mut rows: Vec<(StoredEvent, Option<(String, String)>)> = Vec::new();
        for res in &resources {
            let Some(root) = omacal_caldav::parse(&res.ics) else {
                tracing::warn!(url = %res.url, "unparseable ICS resource; skipping");
                continue;
            };
            let first = rows.len();
            let events = omacal_caldav::events_in(&root);
            for (i, ev) in events.iter().enumerate() {
                let Some(stored) =
                    caldav_to_stored(ev, calendar_id, &cal_tz, res.etag.as_deref(), &self_email)
                else {
                    tracing::warn!(url = %res.url, "VEVENT with unusable times; skipping");
                    continue;
                };
                seen.push(stored.google_id.clone());
                // The master (first, by events_in's ordering) carries the
                // resource pointer and raw bytes for the write path.
                let src = (i == 0).then(|| (res.url.clone(), res.ics.clone()));
                rows.push((stored, src));
            }
            // A REPORT returns the whole resource. Trust its exception list
            // only if we read every component and they belong to one master.
            let resource = &rows[first..];
            if let Some(((master, _), exceptions)) = resource.split_first() {
                let uid = master.google_id.as_str();
                if master.recurring_event_id.is_none()
                    && exceptions.iter().all(|(e, _)| e.recurring_event_id.as_deref() == Some(uid))
                    && root.components("VEVENT").count() == resource.len()
                    && root.components("VEVENT").any(|c| c.prop("RECURRENCE-ID").is_none())
                {
                    complete_masters.push(first);
                }
            }
        }
        let masters: HashMap<&str, &StoredEvent> = complete_masters
            .iter()
            .map(|&idx| (rows[idx].0.google_id.as_str(), &rows[idx].0))
            .collect();

        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.map_err(anyhow::Error::from)?;
        let enabled: Option<i64> =
            sqlx::query_scalar("SELECT sync_enabled FROM calendars WHERE id = ?1")
                .bind(calendar_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(anyhow::Error::from)?;
        if enabled != Some(1) {
            tx.rollback().await.map_err(anyhow::Error::from)?;
            return Ok(SyncOutcome::default());
        }
        // Read before this sync writes its own cursor below: a first sync
        // is the baseline, not news (`forget_baseline_changes`).
        let first_sync = omacal_store::is_first_sync(&mut tx, calendar_id).await.map_err(anyhow::Error::from)?;

        for (row, src) in &rows {
            let id = omacal_store::upsert_event(&mut *tx, row).await?;
            if let Some((href, ics)) = src {
                sqlx::query("UPDATE events SET caldav_href = ?2, raw_ics = ?3 WHERE id = ?1")
                    .bind(id)
                    .bind(href)
                    .bind(ics)
                    .execute(&mut *tx)
                    .await
                    .map_err(anyhow::Error::from)?;
            }
            outcome.upserted += 1;
        }

        // Reconcile the requested window and every complete resource it returned.
        let complete_resources: Vec<&str> = masters.keys().copied().collect();
        let deleted = crate::reap::delete_unnamed(
            &mut tx,
            calendar_id,
            &seen,
            crate::reap::Reach::CalDav {
                start_ms: window_start_ms,
                end_ms: window_end_ms,
                complete_resources: &complete_resources,
            },
        )
        .await
        .map_err(anyhow::Error::from)?;
        outcome.deleted += deleted as usize;

        clear_reinstated_notices(&mut tx, calendar_id, &masters, now_ms)
            .await.map_err(anyhow::Error::from)?;

        let window_start_ms = omacal_store::history::retain_current_history(
            &mut tx, calendar_id, window_start_ms, outcome.upserted > 0 || outcome.deleted > 0,
        ).await.map_err(anyhow::Error::from)?;

        sqlx::query(
            "INSERT INTO sync_state (calendar_id, sync_token, window_start, window_end)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (calendar_id) DO UPDATE SET
                 sync_token = excluded.sync_token,
                 window_start = excluded.window_start,
                 window_end = excluded.window_end",
        )
        .bind(calendar_id)
        .bind(&ctag)
        .bind(window_start_ms)
        .bind(window_end_ms)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
        if first_sync {
            omacal_store::forget_baseline_changes(&mut tx, calendar_id).await.map_err(anyhow::Error::from)?;
        }
        tx.commit().await.map_err(anyhow::Error::from)?;
    }

    if supports_tasks {
        let resources = client.todos(collection_url).await?;
        let mut found: Vec<(bool, omacal_store::StoredTask)> = Vec::new();
        let mut skipped = 0usize;
        for res in &resources {
            // Skipped, and said so — the event branch's rule. Silently, a task
            // missing from the pane could not be told apart from one the
            // server never sent (#145).
            let Some(root) = omacal_caldav::parse(&res.ics) else {
                tracing::warn!(url = %res.url, "unparseable task resource; skipping");
                skipped += 1;
                continue;
            };
            let todos = omacal_caldav::todos_in(&root);
            // `todos_in` drops a VTODO without a UID, since nothing could
            // address it again. Counted for the same reason.
            let without_uid = root.components("VTODO").count() - todos.len();
            if without_uid > 0 {
                tracing::warn!(url = %res.url, count = without_uid, "task without a UID; skipping");
                skipped += without_uid;
            }
            for todo in todos {
                let row = caldav_todo_to_stored(
                    &todo,
                    calendar_id,
                    &cal_tz,
                    &res.url,
                    res.etag.as_deref(),
                    &res.ics,
                    now_ms,
                );
                found.push((todo.occurrence, row));
            }
        }
        let rows = one_row_per_task(found);
        let keep: Vec<String> = rows.iter().map(|r| r.uid.clone()).collect();
        // One transaction for the list: one commit instead of one per task,
        // and a list replaced whole or not at all. The same guard as the
        // events above: a list whose sync was switched off while this fetch
        // ran writes nothing.
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.map_err(anyhow::Error::from)?;
        let enabled: Option<i64> =
            sqlx::query_scalar("SELECT sync_enabled FROM calendars WHERE id = ?1")
                .bind(calendar_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(anyhow::Error::from)?;
        if enabled != Some(1) {
            tx.rollback().await.map_err(anyhow::Error::from)?;
            return Ok(outcome);
        }
        for row in &rows {
            omacal_store::upsert_task(&mut *tx, row).await?;
            outcome.upserted += 1;
        }
        let deleted = omacal_store::delete_tasks_not_in(&mut *tx, calendar_id, &keep).await? as usize;
        // A tasks-only collection records its ctag here, in the same commit
        // as its tasks, so neither can land without the other. The event
        // branch above did it for mixed collections.
        if !supports_events {
            sqlx::query(
                "INSERT INTO sync_state (calendar_id, sync_token, window_start, window_end)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (calendar_id) DO UPDATE SET sync_token = excluded.sync_token,
                     window_start = excluded.window_start, window_end = excluded.window_end",
            )
            .bind(calendar_id)
            .bind(&ctag)
            .bind(window_start_ms)
            .bind(window_end_ms)
            .execute(&mut *tx)
            .await
            .map_err(anyhow::Error::from)?;
        }
        tx.commit().await.map_err(anyhow::Error::from)?;
        outcome.deleted += deleted;
        outcome.skipped += skipped;
        // One line per list actually fetched, which the ctag check above
        // limits to when the server says something changed. It is what tells
        // "the server sent nothing" from "OmaCal dropped it" when a task is
        // missing. Ids and counts only: the log is what a user pastes into an
        // issue, and a list's name or address is theirs.
        tracing::info!(
            calendar_id,
            resources = resources.len(),
            tasks = keep.len(),
            skipped,
            deleted,
            "task list fetched"
        );
    }

    Ok(outcome)
}

/// One row per collection, on the address it was listed under. Only
/// [`record_collections`] calls it: a listing whose account moved host has to
/// have its rows moved first, or each calendar gets a second one (#260).
///
/// Like the Google upsert: the provider's fields update, the user's
/// (`selected`, `sync_enabled`, the label and colour overrides) are never in
/// the statement, so neither a reconnect nor a sync can undo a hide, a
/// removal or a rename. A collection new to the account gets the schema's
/// defaults: shown, synced.
///
/// `fallback_tz` is for a new collection that publishes no zone — an all-day
/// date has to resolve against something, and the zone the user is sitting
/// in is the only defensible guess. A known row that publishes none keeps the
/// zone it has: this runs on every sync now, and re-guessing would move a
/// traveller's all-day dates to wherever the laptop was last opened.
async fn upsert_collections(
    pool: &SqlitePool,
    account_id: i64,
    calendars: &[DiscoveredCalendar],
    fallback_tz: &str,
) -> anyhow::Result<()> {
    // One commit for the account's collections, not one per list.
    let mut tx = pool.begin().await?;
    for cal in calendars {
        sqlx::query(
            "INSERT INTO calendars
                (account_id, google_id, summary, color_hex, timezone, access_role,
                 is_primary, supports_events, supports_tasks)
             VALUES (?1, ?2, ?3, ?4, COALESCE(?5, ?9), ?6, 0, ?7, ?8)
             ON CONFLICT (account_id, google_id) DO UPDATE SET
                summary = excluded.summary,
                color_hex = excluded.color_hex,
                timezone = COALESCE(?5, calendars.timezone),
                access_role = excluded.access_role,
                supports_events = excluded.supports_events,
                supports_tasks = excluded.supports_tasks",
        )
        .bind(account_id)
        .bind(&cal.url)
        .bind(&cal.display_name)
        .bind(&cal.color)
        .bind(cal.timezone.as_deref())
        .bind(if cal.read_only { "reader" } else { "owner" })
        .bind(cal.supports_events as i64)
        .bind(cal.supports_tasks as i64)
        .bind(fallback_tz)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// An error as the log may carry it: the status or the kind, never the
/// message, which for a failed request is reqwest's and names the URL — and a
/// Fastmail collection URL holds the account's address.
fn log_kind(e: &CalDavError) -> String {
    match e {
        CalDavError::Http(status) => status.as_u16().to_string(),
        CalDavError::Unauthorized => "unauthorized".into(),
        CalDavError::Forbidden => "forbidden".into(),
        CalDavError::PreconditionFailed => "precondition failed".into(),
        CalDavError::Other(_) => "request failed".into(),
    }
}

/// What one [`refresh_collections`] changed, for the log.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CollectionsRefresh {
    /// Collections the listing named that the account had no row for.
    pub added: usize,
    /// Rows deleted because their collection is gone from the server, because
    /// they were a second row for a collection that has one, or because the
    /// account left the server they were on.
    pub removed: usize,
    /// Rows moved in place to the host the listing now names them under.
    pub moved: usize,
}

/// The path of a collection URL, which is what identifies the collection once
/// the host can change under it — and the scheme, for a home server that got
/// a name and https in one go. `None` for a URL that does not parse, which
/// then matches nothing.
fn collection_path(url: &str) -> Option<String> {
    Some(url::Url::parse(url).ok()?.path().to_string())
}

/// Makes calendar `keep` the one row for the collection now listed at `new`:
/// its `twins` fold into it, and it and the absolute resource hrefs of its
/// events and tasks move from `old` to `new`. One commit, and the twins go
/// first, since one of them may hold the address the row is moving to.
///
/// With `keep_contents` false the row moves alone, with what the user set on
/// it. That is for an `old` on another site: likely the same server under a
/// new name, but nothing says so, and another server's events, tasks and sync
/// cursor are not this one's.
///
/// Only the prefix that is the old collection URL is replaced: an href that
/// somehow does not start with it is left for the next fetch to rewrite.
async fn rehome_collection(
    pool: &SqlitePool,
    keep: i64,
    twins: &[i64],
    old: &str,
    new: &str,
    keep_contents: bool,
) -> anyhow::Result<()> {
    let mut tx = pool.begin().await?;
    for twin in twins {
        omacal_store::fold_calendar(&mut tx, *twin, keep).await?;
    }
    if !keep_contents {
        omacal_store::empty_calendar(&mut tx, keep).await?;
    }
    if old != new {
        sqlx::query("UPDATE calendars SET google_id = ?2 WHERE id = ?1")
            .bind(keep)
            .bind(new)
            .execute(&mut *tx)
            .await?;
        for table in ["events", "tasks"] {
            sqlx::query(&format!(
                "UPDATE {table} SET caldav_href = ?2 || substr(caldav_href, length(?3) + 1)
                 WHERE calendar_id = ?1 AND substr(caldav_href, 1, length(?3)) = ?3"
            ))
            .bind(keep)
            .bind(new)
            .bind(old)
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

/// Records what a discovery listed for one account: what connecting (and
/// reconnecting) does, and the first half of every [`refresh_collections`].
///
/// **A collection listed under another host of the same site is the same
/// collection, not a new one.** iCloud moves an account between partition
/// hosts (`p122-caldav.icloud.com` → `p23-caldav.icloud.com`) and keeps every
/// path. Matched on the whole URL, each calendar got a second row, both
/// synced, and every event showed twice; and the old row was never removed,
/// because the old host still answers its probe (#260). So before anything is
/// added, the row a listed path already has moves to the listed address,
/// keeping its id, the user's choices, its sync token and its events.
///
/// An account that was already split has several rows for one path. The
/// oldest is kept, being the one the user's name, colour, default calendar
/// and groups are on, and the others fold into it
/// ([`omacal_store::fold_calendar`]). Except that a synced row is kept over
/// one the user removed, whatever their age: whoever removed one of two
/// copies wanted one copy, not none.
///
/// A path listed on two hosts at once is two collections, and stays so.
///
/// **An account is on one server.** Accounts are keyed by email, so connecting
/// the same email to another server replaces the first, and what is left on
/// that one's addresses can never sync again ([`CalDavClient`] will not send
/// it the password): an old copy that looks current. So after the listing is
/// recorded those rows go. Only those on another *site*, which discovery never
/// returns; an address that cannot be read is not evidence of one. A
/// collection whose path the new server lists too is not left behind but
/// moved, keeping what the user set on it and fetching the rest again. That is
/// a home server that went from an IP address to a name.
pub async fn record_collections(
    pool: &SqlitePool,
    account_id: i64,
    client: &CalDavClient,
    listed: &[DiscoveredCalendar],
    fallback_tz: &str,
) -> anyhow::Result<CollectionsRefresh> {
    let mut stored: Vec<(i64, String, bool)> = sqlx::query_as(
        "SELECT id, google_id, sync_enabled FROM calendars WHERE account_id = ?1 ORDER BY id",
    )
    .bind(account_id)
    .fetch_all(pool)
    .await?;
    let mut out = CollectionsRefresh::default();

    for cal in listed {
        let Some(path) = collection_path(&cal.url) else { continue };
        if listed.iter().any(|c| c.url != cal.url && collection_path(&c.url).as_ref() == Some(&path)) {
            continue;
        }
        let same: Vec<(i64, String, bool)> = stored
            .iter()
            .filter(|(_, url, _)| collection_path(url).as_ref() == Some(&path))
            .cloned()
            .collect();
        let Some((keep, old, _)) = same.iter().min_by_key(|(id, _, synced)| (!synced, *id)) else { continue };
        let twins: Vec<i64> = same.iter().map(|(id, ..)| *id).filter(|id| id != keep).collect();
        if twins.is_empty() && *old == cal.url {
            continue;
        }

        rehome_collection(pool, *keep, &twins, old, &cal.url, client.is_own_site(old)).await?;
        tracing::info!(calendar_id = *keep, folded = twins.len(), "collection listed under another host; one row kept");
        out.removed += twins.len();
        out.moved += (*old != cal.url) as usize;
        stored.retain(|(id, ..)| !twins.contains(id));
        if let Some(row) = stored.iter_mut().find(|(id, ..)| id == keep) {
            row.1 = cal.url.clone();
        }
    }

    out.added = listed.iter().filter(|c| !stored.iter().any(|(_, url, _)| *url == c.url)).count();
    upsert_collections(pool, account_id, listed, fallback_tz).await?;

    for (calendar_id, url, _) in stored {
        if collection_path(&url).is_some() && !client.is_own_site(&url) {
            omacal_store::delete_calendar(pool, calendar_id).await?;
            tracing::info!(calendar_id, "collection is on a server this account no longer uses; removed");
            out.removed += 1;
        }
    }
    Ok(out)
}

/// Brings one account's calendar list up to date with the server: a
/// collection made on another device since the account was connected gets a
/// row, and one deleted there loses its row.
///
/// Discovery used to run once, when the account was connected, so a task
/// list made later on the phone never reached OmaCal at all, and a deleted
/// one stayed listed, its ctag probe answering 404 on every sync.
///
/// **Nothing is deleted on the listing's word alone.** A failed discovery
/// changes nothing. An empty listing changes nothing either: connecting
/// refuses an account with no calendars, so "none" is a broken answer rather
/// than a user who deleted everything. And a row the listing left out is
/// deleted only once its own collection answers 404 or 410 — a listing cut
/// short by a proxy, or a collection that still answers but no longer sits
/// in the home set, keeps its row and its events. (A row on a server the
/// account has left is another matter: see [`record_collections`].)
///
/// Errors only with `Unauthorized`, so the caller can mark the account for
/// reconnecting. Anything else is logged and the sync goes on with the rows
/// it has: a calendar list a few minutes stale is not worth failing the
/// sync of the calendars that are fine.
pub async fn refresh_collections(
    pool: &SqlitePool,
    account_id: i64,
    client: &CalDavClient,
    fallback_tz: &str,
) -> Result<CollectionsRefresh, CalDavError> {
    let listed = match client.discover().await {
        Ok(l) => l,
        Err(e) if e.needs_reauth() => return Err(e),
        // The account's own principal or calendar home refused: that is the
        // account refused, which only a reconnect can change. Per collection
        // a 403 is no such thing (`sync_account` skips that one collection).
        Err(CalDavError::Forbidden) => return Err(CalDavError::Unauthorized),
        Err(e) => {
            tracing::warn!(account_id, error = %log_kind(&e), "collection discovery failed; calendar list unchanged");
            return Ok(CollectionsRefresh::default());
        }
    };
    if listed.is_empty() {
        tracing::warn!(account_id, "discovery listed no collections; calendar list unchanged");
        return Ok(CollectionsRefresh::default());
    }

    let mut out = record_collections(pool, account_id, client, &listed, fallback_tz).await?;

    let stored: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, google_id FROM calendars WHERE account_id = ?1 ORDER BY id")
            .bind(account_id)
            .fetch_all(pool)
            .await
            .map_err(anyhow::Error::from)?;
    for (calendar_id, url) in stored {
        if listed.iter().any(|c| c.url == url) {
            continue;
        }
        match client.ctag(&url).await {
            Err(CalDavError::Http(status))
                if status == reqwest::StatusCode::NOT_FOUND || status == reqwest::StatusCode::GONE =>
            {
                omacal_store::delete_calendar(pool, calendar_id).await?;
                out.removed += 1;
            }
            // Kept, and on purpose not raised: the listing just succeeded
            // with these credentials, so a refusal on one collection is not
            // a dead password.
            Ok(_) => {
                tracing::debug!(calendar_id, "collection not listed but still answers; kept");
            }
            Err(e) => {
                tracing::warn!(calendar_id, error = %log_kind(&e), "collection not listed and its probe failed; kept");
            }
        }
    }

    if out != CollectionsRefresh::default() {
        // Ids and counts only, like the task-list line above.
        tracing::info!(account_id, added = out.added, removed = out.removed, moved = out.moved,
                       "calendar list refreshed");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(uid: &str) -> CalEvent {
        CalEvent {
            uid: uid.into(),
            summary: Some("Board sync".into()),
            description: None,
            location: Some("HQ".into()),
            status: "confirmed".into(),
            start: IcsTime::Zoned {
                dt: jiff::civil::date(2026, 8, 17).at(9, 30, 0, 0),
                tzid: "Europe/Sofia".into(),
            },
            end: None,
            duration_ms: Some(45 * 60_000),
            recurrence: vec!["RRULE:FREQ=WEEKLY".into()],
            recurrence_id: None,
            sequence: 2,
            alarms: vec![("popup".into(), 10)],
            organizer_email: Some("boss@x".into()),
            conference_uri: None,
            last_modified_ms: None,
            attendees: Vec::new(),
            transp: None,
            class: None,
        }
    }

    /// `TRANSP` and `CLASS` land in the store's vocabulary, and their absence
    /// reads as busy and default, the same answer a Google event omitting both
    /// keys gives.
    #[test]
    fn transp_and_class_map_onto_show_as_and_visibility() {
        let mut ev = sample("u1");
        let s = caldav_to_stored(&ev, 7, "Europe/Sofia", None, "").unwrap();
        assert_eq!((s.transparency.as_str(), s.visibility.as_str()), ("opaque", "default"));

        for (transp, class, want_t, want_v) in [
            ("TRANSPARENT", "PRIVATE", "transparent", "private"),
            ("OPAQUE", "PUBLIC", "opaque", "public"),
            ("OPAQUE", "CONFIDENTIAL", "opaque", "confidential"),
            ("X-WHATEVER", "X-TEAM-ONLY", "opaque", "default"),
        ] {
            ev.transp = Some(transp.into());
            ev.class = Some(class.into());
            let s = caldav_to_stored(&ev, 7, "Europe/Sofia", None, "").unwrap();
            assert_eq!((s.transparency.as_str(), s.visibility.as_str()), (want_t, want_v),
                       "TRANSP:{transp} CLASS:{class}");
        }
    }

    /// The self mark, which is what `can_respond` gates the RSVP strip on:
    /// the account's own mailbox — however either side spells its case — is
    /// `is_self`, and it names `self_response` too. The empty address every
    /// other test passes marks nobody, so a fixture cannot conjure an
    /// answerable invitation by accident.
    #[test]
    fn the_accounts_own_attendee_is_marked_self_and_names_the_response() {
        let mut ev = sample("u1");
        ev.attendees = vec![
            omacal_caldav::CalAttendee {
                email: "P@X.COM".into(),
                display_name: None,
                response_status: "tentative".into(),
                optional: false,
            },
            omacal_caldav::CalAttendee {
                email: "ana@x.com".into(),
                display_name: None,
                response_status: "accepted".into(),
                optional: false,
            },
        ];

        let s = caldav_to_stored(&ev, 7, "Europe/Sofia", None, "p@x.com").unwrap();
        let mine = s.attendees.iter().find(|a| a.email == "P@X.COM").unwrap();
        assert!(mine.is_self, "mailboxes compare case-insensitively");
        assert!(!s.attendees.iter().find(|a| a.email == "ana@x.com").unwrap().is_self);
        assert_eq!(s.self_response.as_deref(), Some("tentative"));

        let nobody = caldav_to_stored(&ev, 7, "Europe/Sofia", None, "").unwrap();
        assert!(nobody.attendees.iter().all(|a| !a.is_self));
        assert!(nobody.self_response.is_none());
    }

    #[test]
    fn a_master_maps_with_duration_and_verbatim_recurrence() {
        let s = caldav_to_stored(&sample("u1"), 7, "Europe/Sofia", Some("\"e\""), "").unwrap();
        assert_eq!(s.google_id, "u1");
        assert_eq!(s.calendar_id, 7);
        assert_eq!(s.end_utc - s.start_utc, 45 * 60_000, "DURATION resolved");
        assert_eq!(s.recurrence.as_deref(), Some("RRULE:FREQ=WEEKLY"));
        assert_eq!(s.etag.as_deref(), Some("\"e\""));
        assert!(!s.reminders.use_default, "a VALARM is the author's word");
        assert_eq!(s.reminders.overrides[0].minutes, 10);
    }

    #[test]
    fn an_exception_gets_a_synthetic_identity() {
        let mut ev = sample("u1");
        ev.recurrence = Vec::new();
        ev.recurrence_id = Some(IcsTime::Zoned {
            dt: jiff::civil::date(2026, 8, 24).at(9, 30, 0, 0),
            tzid: "Europe/Sofia".into(),
        });
        let s = caldav_to_stored(&ev, 7, "Europe/Sofia", None, "").unwrap();
        let orig = s.original_start_utc.unwrap();
        assert_eq!(s.google_id, format!("u1#{orig}"));
        assert_eq!(s.recurring_event_id.as_deref(), Some("u1"));
    }

    #[test]
    fn no_alarms_means_follow_the_fallback() {
        let mut ev = sample("u2");
        ev.alarms = Vec::new();
        let s = caldav_to_stored(&ev, 1, "UTC", None, "").unwrap();
        assert!(s.reminders.use_default);
        assert!(s.reminders.overrides.is_empty());
    }

    #[test]
    fn an_all_day_event_defaults_to_one_day() {
        let mut ev = sample("u3");
        ev.start = IcsTime::Date(jiff::civil::date(2026, 8, 20));
        ev.end = None;
        ev.duration_ms = None;
        let s = caldav_to_stored(&ev, 1, "Europe/Sofia", None, "").unwrap();
        assert!(s.is_all_day);
        assert_eq!(s.end_utc - s.start_utc, DAY_MS);
    }

    /// #145: what a task list's server sends and OmaCal cannot store is
    /// counted, not dropped without a word. One good VTODO, one resource that
    /// is not iCalendar, one VTODO with no UID: one stored, two skipped.
    /// A collection's first sync is the baseline, as a Google calendar's
    /// is: the moved occurrences it brings in were never news to the user.
    /// A move after it is.
    #[tokio::test]
    async fn a_collections_first_sync_is_a_baseline_and_later_moves_are_news() {
        use wiremock::matchers::method;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        fn ics(original: &str, moved_to: &str) -> String {
            // Exercise the wire order used by servers that send exceptions first.
            format!(
                "BEGIN:VCALENDAR&#13;\nBEGIN:VEVENT&#13;\nUID:s1&#13;\nRECURRENCE-ID:{original}&#13;\n\
                 DTSTART:{moved_to}&#13;\nDURATION:PT1H&#13;\nSUMMARY:Standup&#13;\nORGANIZER:mailto:ana@x.com&#13;\n\
                 ATTENDEE;PARTSTAT=ACCEPTED:mailto:e@x&#13;\nEND:VEVENT&#13;\n\
                 BEGIN:VEVENT&#13;\nUID:s1&#13;\nDTSTART:20260803T060000Z&#13;\nDTEND:20260803T070000Z&#13;\n\
                 RRULE:FREQ=WEEKLY&#13;\nSUMMARY:Standup&#13;\nORGANIZER:mailto:ana@x.com&#13;\n\
                 ATTENDEE;PARTSTAT=ACCEPTED:mailto:e@x&#13;\nEND:VEVENT&#13;\nEND:VCALENDAR&#13;\n")
        }
        fn multistatus(body: String) -> String {
            format!(r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:cs="http://calendarserver.org/ns/">{body}</d:multistatus>"#)
        }
        async fn serve(server: &MockServer, ctag: &str, original: &str, moved_to: &str) {
            server.reset().await;
            Mock::given(method("PROPFIND"))
                .respond_with(ResponseTemplate::new(207).set_body_string(multistatus(format!(
                    "<d:response><d:href>/cal/</d:href><d:propstat><d:prop><cs:getctag>{ctag}</cs:getctag></d:prop>\
                     <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"))))
                .mount(server).await;
            Mock::given(method("REPORT"))
                .respond_with(ResponseTemplate::new(207).set_body_string(multistatus(format!(
                    "<d:response><d:href>/cal/s1.ics</d:href><d:propstat><d:prop><d:getetag>\"{ctag}\"</d:getetag>\
                     <c:calendar-data>{}</c:calendar-data></d:prop>\
                     <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>", ics(original, moved_to)))))
                .mount(server).await;
        }
        let server = MockServer::start().await;
        let pool = omacal_store::connect_memory().await.unwrap();
        sqlx::query("INSERT INTO accounts (google_sub, email, created_at, provider) VALUES ('caldav:e@x','e@x',0,'caldav')")
            .execute(&pool).await.unwrap();
        let url = format!("{}/cal/", server.uri());
        sqlx::query("INSERT INTO calendars (account_id, google_id, summary, timezone, access_role) VALUES (1, ?1, 'Work', 'UTC', 'owner')")
            .bind(&url).execute(&pool).await.unwrap();
        let client = omacal_caldav::CalDavClient::new(&server.uri(), "e@x", "p").unwrap();
        let ledger = |pool: SqlitePool| async move {
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM event_changes").fetch_one(&pool).await.unwrap()
        };
        let far = 4_102_444_800_000; // 2100

        serve(&server, "c1", "20260810T060000Z", "20260811T080000Z").await;
        sync_caldav_calendar(&pool, &client, 1, &url, true, false, 0, far, 0).await.unwrap();
        let exceptions: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM events WHERE recurring_event_id IS NOT NULL")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(exceptions, 1, "the fixture's premise: the moved occurrence was stored");
        assert_eq!(ledger(pool.clone()).await, 0, "the first sync reports nothing");

        serve(&server, "c2", "20260810T060000Z", "20260811T083000Z").await;
        sync_caldav_calendar(&pool, &client, 1, &url, true, false, 0, far, 0).await.unwrap();
        assert_eq!(ledger(pool.clone()).await, 1, "a move after it is news");

        // The organizer restores August 10. A different override still comes
        // first, and the omitted override lies entirely before the REPORT window.
        let old_gid: String = sqlx::query_scalar("SELECT gid FROM event_changes").fetch_one(&pool).await.unwrap();
        let start = "2026-08-15T00:00:00Z".parse::<jiff::Timestamp>().unwrap().as_millisecond();
        serve(&server, "c3", "20260817T060000Z", "20260818T080000Z").await;
        let outcome = sync_caldav_calendar(&pool, &client, 1, &url, true, false, start, far, 0).await.unwrap();
        assert_eq!((outcome.upserted, outcome.deleted), (2, 1));
        let old_row: i64 = sqlx::query_scalar("SELECT count(*) FROM events WHERE google_id = ?1")
            .bind(&old_gid).fetch_one(&pool).await.unwrap();
        let old_notice: i64 = sqlx::query_scalar("SELECT count(*) FROM event_changes WHERE gid = ?1")
            .bind(&old_gid).fetch_one(&pool).await.unwrap();
        assert_eq!((old_row, old_notice), (0, 0), "the original slot is reinstated and its notice clears");
    }

    #[tokio::test]
    async fn a_task_resource_that_cannot_be_read_is_counted_not_silently_dropped() {
        use wiremock::matchers::method;
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        let ok = "BEGIN:VCALENDAR\r\nBEGIN:VTODO\r\nUID:t-1\r\nSUMMARY:Call the bank\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";
        let no_uid = "BEGIN:VCALENDAR\r\nBEGIN:VTODO\r\nSUMMARY:Nobody can address me\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";
        let response = |href: &str, data: &str| {
            format!(
                "<d:response><d:href>{href}</d:href><d:propstat><d:prop><d:getetag>\"1\"</d:getetag>\
                 <c:calendar-data>{data}</c:calendar-data></d:prop>\
                 <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
            )
        };
        let multistatus = |body: String| {
            format!(r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:cs="http://calendarserver.org/ns/">{body}</d:multistatus>"#)
        };
        Mock::given(method("PROPFIND"))
            .respond_with(ResponseTemplate::new(207).set_body_string(multistatus(
                "<d:response><d:href>/tasks/</d:href><d:propstat><d:prop><cs:getctag>c1</cs:getctag></d:prop>\
                 <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>".into(),
            )))
            .mount(&server)
            .await;
        Mock::given(method("REPORT"))
            .respond_with(ResponseTemplate::new(207).set_body_string(multistatus(
                response("/tasks/a.ics", ok)
                    + &response("/tasks/b.ics", "this is not a calendar")
                    + &response("/tasks/c.ics", no_uid),
            )))
            .mount(&server)
            .await;

        let pool = omacal_store::connect_memory().await.unwrap();
        sqlx::query("INSERT INTO accounts (google_sub, email, created_at) VALUES ('s','e@x',0)")
            .execute(&pool).await.unwrap();
        let list = format!("{}/tasks/", server.uri());
        sqlx::query(
            "INSERT INTO calendars (account_id, google_id, summary, timezone, access_role,
                                    supports_events, supports_tasks)
             VALUES (1, ?1, 'Chores', 'UTC', 'owner', 0, 1)",
        )
        .bind(&list)
        .execute(&pool).await.unwrap();

        let client = omacal_caldav::CalDavClient::new(&server.uri(), "u", "p").unwrap();
        let out = sync_caldav_calendar(&pool, &client, 1, &list, false, true, 0, 0, 0).await.unwrap();

        assert_eq!(out.upserted, 1, "the readable task is stored");
        assert_eq!(out.skipped, 2, "the unreadable resource and the UID-less task are counted");
        let rows = omacal_store::tasks_for_ui(&pool, 0).await.unwrap();
        assert_eq!(rows.iter().map(|r| r.task.uid.as_str()).collect::<Vec<_>>(), vec!["t-1"]);
    }

    /// #145: one row per task, and for a repeating one it is the series.
    /// Another app keeps an occurrence it completed under the series' own UID
    /// (`RECURRENCE-ID`), in the series' resource or in one of its own. The
    /// row used to be whichever came last, so a completed occurrence after
    /// the series took the series off the open list. An occurrence whose
    /// series is not on the list is still a task.
    #[tokio::test]
    async fn a_repeating_task_is_its_series_whatever_occurrences_come_with_it() {
        use wiremock::matchers::method;
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let series = |uid: &str| format!(
            "BEGIN:VTODO\r\nUID:{uid}\r\nDUE;VALUE=DATE:20261005\r\nSUMMARY:Water the plants\r\n\
             RRULE:FREQ=WEEKLY\r\nSTATUS:NEEDS-ACTION\r\nEND:VTODO\r\n");
        let done = |uid: &str| format!(
            "BEGIN:VTODO\r\nUID:{uid}\r\nRECURRENCE-ID;VALUE=DATE:20260928\r\nDUE;VALUE=DATE:20260928\r\n\
             SUMMARY:Water the plants\r\nSTATUS:COMPLETED\r\nCOMPLETED:20260928T090000Z\r\nEND:VTODO\r\n");
        let cal = |body: String| format!("BEGIN:VCALENDAR\r\n{body}END:VCALENDAR\r\n");
        let response = |href: &str, data: String| format!(
            "<d:response><d:href>{href}</d:href><d:propstat><d:prop><d:getetag>\"1\"</d:getetag>\
             <c:calendar-data>{data}</c:calendar-data></d:prop>\
             <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>");
        let multistatus = |body: String| format!(
            r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:cs="http://calendarserver.org/ns/">{body}</d:multistatus>"#);

        let server = MockServer::start().await;
        Mock::given(method("PROPFIND"))
            .respond_with(ResponseTemplate::new(207).set_body_string(multistatus(
                "<d:response><d:href>/tasks/</d:href><d:propstat><d:prop><cs:getctag>c1</cs:getctag></d:prop>\
                 <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>".into(),
            )))
            .mount(&server)
            .await;
        Mock::given(method("REPORT"))
            .respond_with(ResponseTemplate::new(207).set_body_string(multistatus(
                // In one resource, the occurrence after the series.
                response("/tasks/same.ics", cal(series("same") + &done("same")))
                    // In two, the occurrence's first.
                    + &response("/tasks/apart-done.ics", cal(done("apart")))
                    + &response("/tasks/apart.ics", cal(series("apart")))
                    // No series anywhere.
                    + &response("/tasks/alone.ics", cal(done("alone"))),
            )))
            .mount(&server)
            .await;

        let pool = omacal_store::connect_memory().await.unwrap();
        sqlx::query("INSERT INTO accounts (google_sub, email, created_at) VALUES ('s','e@x',0)")
            .execute(&pool).await.unwrap();
        let list = format!("{}/tasks/", server.uri());
        sqlx::query(
            "INSERT INTO calendars (account_id, google_id, summary, timezone, access_role,
                                    supports_events, supports_tasks)
             VALUES (1, ?1, 'Chores', 'UTC', 'owner', 0, 1)",
        )
        .bind(&list)
        .execute(&pool).await.unwrap();

        let client = omacal_caldav::CalDavClient::new(&server.uri(), "u", "p").unwrap();
        let out = sync_caldav_calendar(&pool, &client, 1, &list, false, true, 0, 0, 0).await.unwrap();
        assert_eq!(out.upserted, 3, "one row per task");

        let rows = omacal_store::tasks_for_ui(&pool, 0).await.unwrap();
        let row = |uid: &str| rows.iter().find(|r| r.task.uid == uid).unwrap_or_else(|| panic!("{uid} has a row")).task.clone();
        for uid in ["same", "apart"] {
            let t = row(uid);
            assert_eq!(t.status, "needs-action", "{uid}: the series, still open");
            assert!(t.caldav_href.as_deref().unwrap().ends_with(&format!("/{uid}.ics")), "{uid}: the series' own resource");
        }
        assert_eq!(row("alone").status, "completed", "an occurrence with no series is a task of its own");
    }

    /// A task list whose sync was switched off while its fetch ran writes
    /// nothing: no tasks and no ctag, the same guard the events take. The
    /// list here is off from the start, which is what the guard sees.
    #[tokio::test]
    async fn a_task_list_switched_off_mid_sync_writes_nothing() {
        use wiremock::matchers::method;
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        let ms = |body: &str| format!(r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:cs="http://calendarserver.org/ns/">{body}</d:multistatus>"#);
        Mock::given(method("PROPFIND"))
            .respond_with(ResponseTemplate::new(207).set_body_string(ms(
                "<d:response><d:href>/tasks/</d:href><d:propstat><d:prop><cs:getctag>c1</cs:getctag></d:prop>\
                 <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>")))
            .mount(&server).await;
        Mock::given(method("REPORT"))
            .respond_with(ResponseTemplate::new(207).set_body_string(ms(
                "<d:response><d:href>/tasks/a.ics</d:href><d:propstat><d:prop><d:getetag>\"1\"</d:getetag>\
                 <c:calendar-data>BEGIN:VCALENDAR\r\nBEGIN:VTODO\r\nUID:t-1\r\nSUMMARY:Call the bank\r\nEND:VTODO\r\nEND:VCALENDAR\r\n</c:calendar-data>\
                 </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>")))
            .mount(&server).await;

        let pool = omacal_store::connect_memory().await.unwrap();
        sqlx::query("INSERT INTO accounts (google_sub, email, created_at) VALUES ('s','e@x',0)")
            .execute(&pool).await.unwrap();
        let list = format!("{}/tasks/", server.uri());
        sqlx::query(
            "INSERT INTO calendars (account_id, google_id, summary, timezone, access_role,
                                    supports_events, supports_tasks, sync_enabled)
             VALUES (1, ?1, 'Chores', 'UTC', 'owner', 0, 1, 0)",
        )
        .bind(&list).execute(&pool).await.unwrap();

        let client = omacal_caldav::CalDavClient::new(&server.uri(), "u", "p").unwrap();
        let out = sync_caldav_calendar(&pool, &client, 1, &list, false, true, 0, 0, 0).await.unwrap();
        assert_eq!(out.upserted, 0);
        let tasks: i64 = sqlx::query_scalar("SELECT count(*) FROM tasks").fetch_one(&pool).await.unwrap();
        let cursor: i64 = sqlx::query_scalar("SELECT count(*) FROM sync_state").fetch_one(&pool).await.unwrap();
        assert_eq!((tasks, cursor), (0, 0), "no tasks and no ctag for a list that is off");
    }

    /// The collection-refresh tests' server: the discovery walk of
    /// `omacal-caldav`'s own test, with the home's listing up to each test.
    mod refresh {
        use super::super::*;
        use wiremock::matchers::{header, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        const PRINCIPAL: &str = r#"<?xml version="1.0"?>
          <d:multistatus xmlns:d="DAV:"><d:response><d:href>/</d:href><d:propstat><d:prop>
          <d:current-user-principal><d:href>/principals/p/</d:href></d:current-user-principal>
          </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;

        const HOME: &str = r#"<?xml version="1.0"?>
          <d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response>
          <d:href>/principals/p/</d:href><d:propstat><d:prop>
          <c:calendar-home-set><d:href>/cals/p/</d:href></c:calendar-home-set>
          </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;

        /// One `<d:response>` for a calendar collection in the home.
        fn collection(name: &str, display: &str, component: &str) -> String {
            format!(
                r#"<d:response><d:href>/cals/p/{name}/</d:href><d:propstat><d:prop>
                <d:resourcetype><d:collection/><c:calendar/></d:resourcetype>
                <d:displayname>{display}</d:displayname>
                <c:supported-calendar-component-set><c:comp name="{component}"/></c:supported-calendar-component-set>
                <d:current-user-privilege-set><d:privilege><d:write/></d:privilege></d:current-user-privilege-set>
                </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"#
            )
        }

        /// The home's Depth-1 listing: the home itself (not a calendar), then
        /// `entries`.
        fn listing(entries: &[String]) -> String {
            format!(
                r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"
                     xmlns:cs="http://calendarserver.org/ns/" xmlns:ic="http://apple.com/ns/ical/">
                <d:response><d:href>/cals/p/</d:href><d:propstat><d:prop>
                <d:resourcetype><d:collection/></d:resourcetype></d:prop>
                <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>{}</d:multistatus>"#,
                entries.concat()
            )
        }

        /// A server whose principal and home answer, and whose home listing
        /// answers `home`.
        async fn server(home: ResponseTemplate) -> MockServer {
            let server = MockServer::start().await;
            Mock::given(method("PROPFIND")).and(path("/"))
                .respond_with(ResponseTemplate::new(207).set_body_raw(PRINCIPAL, "application/xml"))
                .mount(&server).await;
            Mock::given(method("PROPFIND")).and(path("/principals/p/"))
                .respond_with(ResponseTemplate::new(207).set_body_raw(HOME, "application/xml"))
                .mount(&server).await;
            Mock::given(method("PROPFIND")).and(path("/cals/p/")).and(header("Depth", "1"))
                .respond_with(home)
                .mount(&server).await;
            server
        }

        /// A probe of one collection, as `ctag` asks it.
        async fn probe(server: &MockServer, name: &str, answer: ResponseTemplate) {
            Mock::given(method("PROPFIND")).and(path(format!("/cals/p/{name}/"))).and(header("Depth", "0"))
                .respond_with(answer)
                .mount(server).await;
        }

        /// An account holding `work` with every user choice made: hidden,
        /// removed from syncing, its label and colour overridden, and the zone
        /// it was given when connected. Returns the pool and the row's id.
        async fn connected(server: &MockServer) -> (SqlitePool, i64) {
            let pool = omacal_store::connect_memory().await.unwrap();
            sqlx::query(
                "INSERT INTO accounts (google_sub, email, created_at, provider)
                 VALUES ('caldav:e@x', 'e@x', 0, 'caldav')",
            )
            .execute(&pool).await.unwrap();
            let id: i64 = sqlx::query_scalar(
                "INSERT INTO calendars (account_id, google_id, summary, timezone, access_role,
                                        selected, sync_enabled, label_override, color_override)
                 VALUES (1, ?1, 'Work', 'America/Chicago', 'owner', 0, 0, 'My work', '#123456')
                 RETURNING id",
            )
            .bind(format!("{}/cals/p/work/", server.uri()))
            .fetch_one(&pool).await.unwrap();
            (pool, id)
        }

        async fn add_row(pool: &SqlitePool, server: &MockServer, name: &str) -> i64 {
            let id: i64 = sqlx::query_scalar(
                "INSERT INTO calendars (account_id, google_id, summary, timezone, access_role)
                 VALUES (1, ?1, ?2, 'UTC', 'owner') RETURNING id",
            )
            .bind(format!("{}/cals/p/{name}/", server.uri()))
            .bind(name)
            .fetch_one(pool).await.unwrap();
            sqlx::query(
                "INSERT INTO events (calendar_id, google_id, start_utc, end_utc, start_tz, end_tz, updated_at)
                 VALUES (?1, 'ev', 0, 1, 'UTC', 'UTC', 0)",
            )
            .bind(id)
            .execute(pool).await.unwrap();
            id
        }

        async fn ids(pool: &SqlitePool) -> Vec<i64> {
            sqlx::query_scalar("SELECT id FROM calendars ORDER BY id").fetch_all(pool).await.unwrap()
        }

        /// A task list made on the phone after the account was connected is
        /// listed on the next refresh, as a tasks-only list, shown and synced;
        /// and the row that was already there keeps every choice the user made
        /// on it, and the zone it already had (the listing publishes none).
        #[tokio::test]
        async fn a_collection_made_elsewhere_is_added_and_the_known_one_keeps_its_choices() {
            let server = server(ResponseTemplate::new(207).set_body_string(listing(&[
                collection("work", "Work (renamed)", "VEVENT"),
                collection("bernard", "Bernard", "VTODO"),
            ])))
            .await;
            let (pool, work) = connected(&server).await;
            let client = CalDavClient::new(&server.uri(), "e@x", "pw").unwrap();

            let out = refresh_collections(&pool, 1, &client, "Europe/Sofia").await.unwrap();
            assert_eq!(out, CollectionsRefresh { added: 1, removed: 0, moved: 0 });

            type Row = (String, i64, i64, i64, i64, String);
            let bernard: Row = sqlx::query_as(
                "SELECT summary, supports_events, supports_tasks, selected, sync_enabled, timezone
                 FROM calendars WHERE google_id = ?1",
            )
            .bind(format!("{}/cals/p/bernard/", server.uri()))
            .fetch_one(&pool).await.unwrap();
            assert_eq!(bernard, ("Bernard".into(), 0, 1, 1, 1, "Europe/Sofia".into()));

            type Kept = (String, i64, i64, Option<String>, Option<String>, String);
            let kept: Kept = sqlx::query_as(
                "SELECT summary, selected, sync_enabled, label_override, color_override, timezone
                 FROM calendars WHERE id = ?1",
            )
            .bind(work)
            .fetch_one(&pool).await.unwrap();
            assert_eq!(kept, ("Work (renamed)".into(), 0, 0, Some("My work".into()), Some("#123456".into()),
                              "America/Chicago".into()),
                       "the server's name updates; hidden, removed, label, colour and zone stay");

            let again = refresh_collections(&pool, 1, &client, "Europe/Sofia").await.unwrap();
            assert_eq!(again, CollectionsRefresh::default(), "a second refresh finds nothing new");
            assert_eq!(ids(&pool).await.len(), 2);
        }

        /// A collection the listing leaves out goes only on its own 404 or
        /// 410. One that still answers, one whose probe fails, and one whose
        /// probe is refused all stay with their events — and the refusal does
        /// not fail the refresh, since the listing just succeeded.
        #[tokio::test]
        async fn an_unlisted_collection_goes_only_when_it_answers_not_found() {
            let server = server(ResponseTemplate::new(207).set_body_string(listing(&[
                collection("work", "Work", "VEVENT"),
            ])))
            .await;
            let (pool, work) = connected(&server).await;
            let deleted = add_row(&pool, &server, "deleted").await;
            let gone = add_row(&pool, &server, "gone").await;
            let alive = add_row(&pool, &server, "alive").await;
            let flaky = add_row(&pool, &server, "flaky").await;
            let refused = add_row(&pool, &server, "refused").await;
            probe(&server, "deleted", ResponseTemplate::new(404)).await;
            probe(&server, "gone", ResponseTemplate::new(410)).await;
            probe(&server, "alive", ResponseTemplate::new(207).set_body_string(
                r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:cs="http://calendarserver.org/ns/">
                <d:response><d:href>/cals/p/alive/</d:href><d:propstat><d:prop><cs:getctag>c</cs:getctag></d:prop>
                <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#,
            )).await;
            probe(&server, "flaky", ResponseTemplate::new(502)).await;
            probe(&server, "refused", ResponseTemplate::new(403)).await;
            let client = CalDavClient::new(&server.uri(), "e@x", "pw").unwrap();

            let out = refresh_collections(&pool, 1, &client, "UTC").await.unwrap();
            assert_eq!(out, CollectionsRefresh { added: 0, removed: 2, moved: 0 });
            assert_eq!(ids(&pool).await, vec![work, alive, flaky, refused]);
            assert!(!ids(&pool).await.contains(&deleted) && !ids(&pool).await.contains(&gone));
            let events: Vec<i64> = sqlx::query_scalar("SELECT calendar_id FROM events ORDER BY calendar_id")
                .fetch_all(&pool).await.unwrap();
            assert_eq!(events, vec![alive, flaky, refused], "the kept rows keep their events");
        }

        /// A listing that fails, or names nothing, changes nothing — not even
        /// for a collection that would answer 404 — and does not fail the
        /// sync. A refused password does, so the account can be marked.
        #[tokio::test]
        async fn a_failed_or_empty_listing_touches_nothing() {
            for home in [ResponseTemplate::new(502), ResponseTemplate::new(207).set_body_string(listing(&[]))] {
                let server = server(home).await;
                let (pool, work) = connected(&server).await;
                let deleted = add_row(&pool, &server, "deleted").await;
                probe(&server, "work", ResponseTemplate::new(404)).await;
                probe(&server, "deleted", ResponseTemplate::new(404)).await;
                let client = CalDavClient::new(&server.uri(), "e@x", "pw").unwrap();

                let out = refresh_collections(&pool, 1, &client, "UTC").await.unwrap();
                assert_eq!(out, CollectionsRefresh::default());
                assert_eq!(ids(&pool).await, vec![work, deleted]);
            }

            // A refusal of the account's own calendar home is a refusal of the
            // account, not of one collection: it asks for a reconnect, as a
            // wrong password does. Anything quieter and every collection
            // would go stale with nothing on screen to say why.
            for refused in [401, 403] {
                let server = server(ResponseTemplate::new(refused)).await;
                let (pool, _) = connected(&server).await;
                let client = CalDavClient::new(&server.uri(), "e@x", "pw").unwrap();
                assert!(
                    matches!(refresh_collections(&pool, 1, &client, "UTC").await, Err(CalDavError::Unauthorized)),
                    "{refused}"
                );
            }
        }

        /// The collection URL `work` had before its account moved host, as
        /// iCloud moves one between partitions: the same path, another
        /// address of the same site. (Another port, since the mock server is
        /// on an IP. The iCloud names themselves are in
        /// [`a_listing_under_another_partition_host`].)
        const OLD_WORK: &str = "http://127.0.0.1:1/cals/p/work/";

        /// A row, with one event and one task, on [`OLD_WORK`].
        async fn old_work_row(pool: &SqlitePool) -> i64 {
            let id: i64 = sqlx::query_scalar(
                "INSERT INTO calendars (account_id, google_id, summary, timezone, access_role,
                                        selected, label_override)
                 VALUES (1, ?1, 'Work', 'America/Chicago', 'owner', 0, 'My work') RETURNING id",
            )
            .bind(OLD_WORK)
            .fetch_one(pool).await.unwrap();
            sqlx::query(
                "INSERT INTO events (calendar_id, google_id, start_utc, end_utc, start_tz, end_tz, updated_at,
                                     caldav_href)
                 VALUES (?1, 'ev', 0, 1, 'UTC', 'UTC', 0, ?2)",
            )
            .bind(id)
            .bind(format!("{OLD_WORK}ev.ics"))
            .execute(pool).await.unwrap();
            sqlx::query("INSERT INTO tasks (calendar_id, uid, caldav_href, updated_at) VALUES (?1, 't', ?2, 0)")
                .bind(id)
                .bind(format!("{OLD_WORK}t.ics"))
                .execute(pool).await.unwrap();
            id
        }

        /// The account moved host (#260): the listing names `work` under the
        /// new host only, and the old host would still answer for the old
        /// URL. The row moves in place — same id, the user's choices, its
        /// event and task, their hrefs on the new host — instead of a second
        /// row joining it and every event showing twice.
        #[tokio::test]
        async fn a_collection_listed_under_another_host_moves_its_row() {
            let server = server(ResponseTemplate::new(207).set_body_string(listing(&[
                collection("work", "Work", "VEVENT"),
            ])))
            .await;
            let pool = omacal_store::connect_memory().await.unwrap();
            sqlx::query(
                "INSERT INTO accounts (google_sub, email, created_at, provider)
                 VALUES ('caldav:e@x', 'e@x', 0, 'caldav')",
            )
            .execute(&pool).await.unwrap();
            let work = old_work_row(&pool).await;
            let client = CalDavClient::new(&server.uri(), "e@x", "pw").unwrap();

            let out = refresh_collections(&pool, 1, &client, "UTC").await.unwrap();
            assert_eq!(out, CollectionsRefresh { added: 0, removed: 0, moved: 1 });
            assert_eq!(ids(&pool).await, vec![work], "one row, the same one");

            let new_work = format!("{}/cals/p/work/", server.uri());
            type Row = (String, i64, Option<String>);
            let row: Row = sqlx::query_as("SELECT google_id, selected, label_override FROM calendars WHERE id = ?1")
                .bind(work)
                .fetch_one(&pool).await.unwrap();
            assert_eq!(row, (new_work.clone(), 0, Some("My work".into())), "new URL; still hidden, still renamed");
            let event: String = sqlx::query_scalar("SELECT caldav_href FROM events WHERE calendar_id = ?1")
                .bind(work)
                .fetch_one(&pool).await.unwrap();
            assert_eq!(event, format!("{new_work}ev.ics"));
            let task: String = sqlx::query_scalar("SELECT caldav_href FROM tasks WHERE calendar_id = ?1")
                .bind(work)
                .fetch_one(&pool).await.unwrap();
            assert_eq!(task, format!("{new_work}t.ics"));

            let again = refresh_collections(&pool, 1, &client, "UTC").await.unwrap();
            assert_eq!(again, CollectionsRefresh::default(), "a second refresh finds nothing to move");
        }

        /// An account already split by a host move before the rule above: the
        /// original row, with everything the user set on it, and a second one
        /// on the listed URL. They become the original row on the listed URL,
        /// without a probe — the old host would answer it, which is how the
        /// split survived — and each event is there once.
        #[tokio::test]
        async fn a_split_calendar_becomes_the_original_row_again() {
            let server = server(ResponseTemplate::new(207).set_body_string(listing(&[
                collection("work", "Work", "VEVENT"),
            ])))
            .await;
            let pool = omacal_store::connect_memory().await.unwrap();
            sqlx::query(
                "INSERT INTO accounts (google_sub, email, created_at, provider)
                 VALUES ('caldav:e@x', 'e@x', 0, 'caldav')",
            )
            .execute(&pool).await.unwrap();
            let original = old_work_row(&pool).await;
            let twin = add_row(&pool, &server, "work").await;
            let client = CalDavClient::new(&server.uri(), "e@x", "pw").unwrap();

            let out = refresh_collections(&pool, 1, &client, "UTC").await.unwrap();
            assert_eq!(out, CollectionsRefresh { added: 0, removed: 1, moved: 1 });
            assert_eq!(ids(&pool).await, vec![original], "not {twin}, which has none of the user's choices");

            let work = format!("{}/cals/p/work/", server.uri());
            let row: (String, Option<String>) =
                sqlx::query_as("SELECT google_id, label_override FROM calendars").fetch_one(&pool).await.unwrap();
            assert_eq!(row, (work.clone(), Some("My work".into())));
            let events: Vec<(i64, String)> =
                sqlx::query_as("SELECT calendar_id, caldav_href FROM events").fetch_all(&pool).await.unwrap();
            assert_eq!(events, vec![(original, format!("{work}ev.ics"))], "the event once, on the new host");
            let cancelled: i64 =
                sqlx::query_scalar("SELECT count(*) FROM event_changes").fetch_one(&pool).await.unwrap();
            assert_eq!(cancelled, 0, "a folded row is not a cancelled meeting");

            let again = refresh_collections(&pool, 1, &client, "UTC").await.unwrap();
            assert_eq!(again, CollectionsRefresh::default(), "a second refresh finds nothing to fold");
        }

        /// iCloud's address for `work` on partition `p`.
        fn icloud(p: u32) -> String {
            format!("https://p{p}-caldav.icloud.com/17/calendars/work/")
        }

        fn discovered(url: &str) -> DiscoveredCalendar {
            DiscoveredCalendar {
                url: url.into(),
                display_name: "Work".into(),
                color: None,
                ctag: None,
                supports_events: true,
                supports_tasks: false,
                read_only: false,
                timezone: None,
            }
        }

        /// One account with a row on each of `urls`, `(selected,
        /// sync_enabled)` as given, ids from 1 in that order, and the client
        /// iCloud accounts get. [`record_collections`] asks the server
        /// nothing, so neither do these tests.
        async fn icloud_account(rows: &[(&str, i64, i64)]) -> (sqlx::SqlitePool, CalDavClient) {
            let pool = omacal_store::connect_memory().await.unwrap();
            sqlx::query(
                "INSERT INTO accounts (google_sub, email, created_at, provider)
                 VALUES ('caldav:e@x', 'e@x', 0, 'caldav')",
            )
            .execute(&pool).await.unwrap();
            for (url, selected, synced) in rows {
                sqlx::query(
                    "INSERT INTO calendars (account_id, google_id, summary, timezone, access_role,
                                            selected, sync_enabled)
                     VALUES (1, ?1, 'Work', 'UTC', 'owner', ?2, ?3)",
                )
                .bind(url).bind(selected).bind(synced)
                .execute(&pool).await.unwrap();
            }
            (pool, CalDavClient::new(omacal_caldav::ICLOUD_BASE, "e@x", "pw").unwrap())
        }

        /// `(id, url, selected, sync_enabled)` of every calendar.
        async fn calendars(pool: &SqlitePool) -> Vec<(i64, String, i64, i64)> {
            sqlx::query_as("SELECT id, google_id, selected, sync_enabled FROM calendars ORDER BY id")
                .fetch_all(pool).await.unwrap()
        }

        /// Reconnecting records a listing without a refresh. When the account
        /// has moved host it has to move the rows too: adding the new ones
        /// first left the next refresh two rows to choose from, and it threw
        /// out the one the user had hidden and named.
        #[tokio::test]
        async fn a_listing_under_another_partition_host() {
            let (pool, client) = icloud_account(&[(&icloud(122), 0, 1)]).await;

            let out = record_collections(&pool, 1, &client, &[discovered(&icloud(23))], "UTC").await.unwrap();

            assert_eq!(out, CollectionsRefresh { added: 0, removed: 0, moved: 1 });
            assert_eq!(calendars(&pool).await, vec![(1, icloud(23), 0, 1)], "the same row, still hidden");
        }

        /// Somebody who saw every event twice hid or removed one of the two,
        /// and there is no telling which. Either way one calendar is left,
        /// and it is shown and synced if either copy was.
        #[tokio::test]
        async fn a_split_calendar_is_shown_and_synced_if_either_copy_was() {
            const SHOWN: (i64, i64) = (1, 1);
            const HIDDEN: (i64, i64) = (0, 1);
            const REMOVED: (i64, i64) = (1, 0);
            for (original, twin, kept, left) in [
                (SHOWN, SHOWN, 1, SHOWN),
                (HIDDEN, SHOWN, 1, SHOWN),
                (SHOWN, HIDDEN, 1, SHOWN),
                (HIDDEN, HIDDEN, 1, HIDDEN),
                (SHOWN, REMOVED, 1, SHOWN),
                // The removed row has no events, so the synced one is kept.
                (REMOVED, SHOWN, 2, SHOWN),
                // A removed row's own `selected` is not a wish to see it.
                (HIDDEN, REMOVED, 1, HIDDEN),
                (REMOVED, HIDDEN, 2, HIDDEN),
                (REMOVED, REMOVED, 1, REMOVED),
            ] {
                let (pool, client) =
                    icloud_account(&[(&icloud(122), original.0, original.1), (&icloud(23), twin.0, twin.1)]).await;
                record_collections(&pool, 1, &client, &[discovered(&icloud(23))], "UTC").await.unwrap();
                assert_eq!(
                    calendars(&pool).await,
                    vec![(kept, icloud(23), left.0, left.1)],
                    "original {original:?}, twin {twin:?}"
                );
            }
        }

        /// Moved twice, split the first time: neither row is on the listed
        /// address, and one of them still goes there.
        #[tokio::test]
        async fn an_account_that_moved_twice_is_left_one_row() {
            let (pool, client) = icloud_account(&[(&icloud(122), 1, 1), (&icloud(23), 1, 1)]).await;
            let out = record_collections(&pool, 1, &client, &[discovered(&icloud(45))], "UTC").await.unwrap();
            assert_eq!(out, CollectionsRefresh { added: 0, removed: 1, moved: 1 });
            assert_eq!(calendars(&pool).await, vec![(1, icloud(45), 1, 1)]);
        }

        /// A path the server lists on two hosts at once is two collections.
        #[tokio::test]
        async fn a_path_listed_on_two_hosts_is_two_collections() {
            let (pool, client) = icloud_account(&[(&icloud(122), 1, 1), (&icloud(23), 1, 1)]).await;
            let both = [discovered(&icloud(122)), discovered(&icloud(23))];
            let out = record_collections(&pool, 1, &client, &both, "UTC").await.unwrap();
            assert_eq!(out, CollectionsRefresh::default());
            assert_eq!(calendars(&pool).await.len(), 2);
        }

        /// What calendar 1 holds, in every table keyed to it.
        async fn contents(pool: &SqlitePool) -> (i64, i64, i64, i64) {
            sqlx::query_as(
                "SELECT (SELECT count(*) FROM events WHERE calendar_id = 1),
                        (SELECT count(*) FROM tasks WHERE calendar_id = 1),
                        (SELECT count(*) FROM sync_state WHERE calendar_id = 1),
                        (SELECT count(*) FROM event_changes)",
            )
            .fetch_one(pool).await.unwrap()
        }

        /// Gives calendar 1 an upcoming event, a task and a sync cursor.
        async fn fill(pool: &SqlitePool) {
            for sql in [
                "INSERT INTO events (calendar_id, google_id, start_utc, end_utc, start_tz, end_tz, updated_at)
                 VALUES (1, 'ev', 0, 1, 'UTC', 'UTC', 0)",
                "INSERT INTO tasks (calendar_id, uid, updated_at) VALUES (1, 't', 0)",
                "INSERT INTO sync_state (calendar_id, sync_token) VALUES (1, 'old-ctag')",
            ] {
                sqlx::query(sql).execute(pool).await.unwrap();
            }
        }

        /// A home server that went from an IP address to a name and https.
        /// Its calendars keep their rows, and so their names, whether they are
        /// shown, and the settings that name them. What they hold is fetched
        /// again: nothing proves it is the same server. Also when the account
        /// was reconnected before this rule, and has a second row by now.
        #[tokio::test]
        async fn a_server_under_a_new_address_keeps_its_calendars() {
            const OLD: &str = "http://192.168.1.10:5232/ana/work/";
            const NEW: &str = "https://cal.home.example/ana/work/";
            for (rows, shown, removed) in
                [(vec![(OLD, 0, 1)], 0, 0), (vec![(OLD, 1, 1), (NEW, 1, 1)], 1, 1)]
            {
                let (pool, _) = icloud_account(&rows).await;
                let client = CalDavClient::new("https://cal.home.example/", "ana", "pw").unwrap();
                sqlx::query("UPDATE calendars SET label_override = 'Mine' WHERE id = 1").execute(&pool).await.unwrap();
                sqlx::query("INSERT INTO settings (key, value) VALUES (?1, '1')")
                    .bind(omacal_store::DEFAULT_CALENDAR_KEY)
                    .execute(&pool).await.unwrap();
                fill(&pool).await;

                let out = record_collections(&pool, 1, &client, &[discovered(NEW)], "UTC").await.unwrap();

                assert_eq!(out, CollectionsRefresh { added: 0, removed, moved: 1 });
                assert_eq!(calendars(&pool).await, vec![(1, NEW.into(), shown, 1)]);
                let label: String =
                    sqlx::query_scalar("SELECT label_override FROM calendars").fetch_one(&pool).await.unwrap();
                assert_eq!(label, "Mine");
                let default: String = sqlx::query_scalar("SELECT value FROM settings").fetch_one(&pool).await.unwrap();
                assert_eq!(default, "1");
                assert_eq!(contents(&pool).await, (0, 0, 0, 0), "fetched again, and no meeting reads as cancelled");
            }
        }

        /// The same host going from http to https is the same site and the
        /// same calendar, contents and all.
        #[tokio::test]
        async fn https_on_the_same_host_is_the_same_calendar() {
            let (pool, _) = icloud_account(&[("http://nas.lan/ana/work/", 1, 1)]).await;
            let client = CalDavClient::new("https://nas.lan/", "ana", "pw").unwrap();
            fill(&pool).await;
            let out = record_collections(&pool, 1, &client, &[discovered("https://nas.lan/ana/work/")], "UTC")
                .await.unwrap();
            assert_eq!(out, CollectionsRefresh { added: 0, removed: 0, moved: 1 });
            assert_eq!(calendars(&pool).await, vec![(1, "https://nas.lan/ana/work/".into(), 1, 1)]);
            assert_eq!(contents(&pool).await, (1, 1, 1, 0));
        }

        /// The same email connected to another server: the first one's
        /// calendars go, since nothing can sync them any more. An unlisted
        /// calendar on the account's own site stays, and so does a row whose
        /// address cannot be read, which says nothing about where it was.
        #[tokio::test]
        async fn calendars_of_a_server_the_account_left_are_removed() {
            let own = icloud(23).replace("/work/", "/unlisted/");
            let (pool, client) = icloud_account(&[
                (&own, 1, 1),
                ("not an address", 1, 1),
                ("https://dav.old.example/ana/home/", 1, 1),
                ("https://dav.old.example/ana/removed/", 1, 0),
            ])
            .await;

            let out = record_collections(&pool, 1, &client, &[discovered(&icloud(23))], "UTC").await.unwrap();

            assert_eq!(out, CollectionsRefresh { added: 1, removed: 2, moved: 0 });
            let left: Vec<String> = calendars(&pool).await.into_iter().map(|(_, url, ..)| url).collect();
            assert_eq!(left, [own, "not an address".into(), icloud(23)]);
        }
    }

    /// Pause after the REPORT reaches the server, then shorten history before
    /// its old response is applied. No scheduling sleep decides the ordering.
    #[tokio::test]
    async fn a_caldav_fetch_cannot_undo_a_history_shrink() {
        use wiremock::matchers::method;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        let entered = std::sync::Arc::new(tokio::sync::Notify::new());
        let seen = entered.clone();
        Mock::given(method("PROPFIND"))
            .respond_with(ResponseTemplate::new(207).set_body_string(
                r#"<d:multistatus xmlns:d="DAV:" xmlns:cs="http://calendarserver.org/ns/"><d:response><d:propstat><d:prop><cs:getctag>new</cs:getctag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#))
            .mount(&server).await;
        Mock::given(method("REPORT"))
            .respond_with(move |_: &wiremock::Request| {
                seen.notify_one();
                ResponseTemplate::new(207).set_body_string(
                    "<d:multistatus xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\"><d:response><d:href>/old.ics</d:href><d:propstat><d:prop><c:calendar-data>BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:old\r\nDTSTART:20000101T090000Z\r\nDTEND:20000101T100000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n</c:calendar-data></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>")
            }).mount(&server).await;
        let pool = super::super::tests::seeded_pool().await;
        const DAY: i64 = 86_400_000;
        // The event ends one minute into the gap between fetch and shrink.
        let event_end = "2000-01-01T10:00:00Z".parse::<jiff::Timestamp>().unwrap().as_millisecond();
        let now = event_end + 180 * DAY - 60_000;
        let later = now + 120_000;
        let floor = later - 180 * DAY;
        // Stop polling the sync after REPORT is observed, commit the shorter
        // span, then resume it: apply necessarily sees the committed change.
        let client = CalDavClient::new(&server.uri(), "u", "p").unwrap();
        let collection = format!("{}/cal/", server.uri());
        let fetched = sync_caldav_calendar(&pool, &client, 1, &collection,
            true, false, -2_208_988_800_000, now + 365 * DAY, now);
        tokio::pin!(fetched);
        tokio::select! {
            _ = entered.notified() => {},
            result = &mut fetched => panic!("sync finished before shrink: {result:?}"),
        }
        omacal_store::history::set_span(&pool, 6, later).await.unwrap();
        let outcome = fetched.await.unwrap();
        assert_eq!(outcome.upserted, 1, "the old event really reached apply");
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM events WHERE google_id = 'old'")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(count, 0, "the in-flight REPORT must not restore old rows");
        let recorded: i64 = sqlx::query_scalar("SELECT window_start FROM sync_state WHERE calendar_id = 1")
            .fetch_one(&pool).await.unwrap();
        assert!(recorded >= floor, "the recorded start cannot move behind the shrink");
    }

    #[tokio::test]
    async fn an_ordinary_caldav_report_keeps_history_outside_the_saved_window() {
        use wiremock::{matchers::method, Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        for verb in ["PROPFIND", "REPORT"] {
            Mock::given(method(verb)).respond_with(ResponseTemplate::new(207)
                .set_body_string(r#"<d:multistatus xmlns:d="DAV:"/>"#))
                .expect(1).mount(&server).await;
        }
        let pool = super::super::tests::seeded_pool().await;
        let now = 1_700_000_000_000;
        let (start, end) = omacal_store::history::history_window(now, 6);
        sqlx::query("INSERT INTO settings (key, value) VALUES ('history_span_months','6')")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO events (calendar_id, google_id, start_utc, end_utc, start_tz, end_tz, updated_at)
                     VALUES (1,'cached',?1,?2,'UTC','UTC',0)")
            .bind(start - 2).bind(start - 1).execute(&pool).await.unwrap();
        let client = CalDavClient::new(&server.uri(), "u", "p").unwrap();
        sync_caldav_calendar(&pool, &client, 1, &format!("{}/cal/", server.uri()), true, false, start, end, now)
            .await.unwrap();
        let cached: i64 = sqlx::query_scalar("SELECT count(*) FROM events WHERE google_id = 'cached'")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(cached, 1);
        let recorded: i64 = sqlx::query_scalar("SELECT window_start FROM sync_state WHERE calendar_id = 1")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(recorded, start);
    }

    /// A ctag describes server edits, not how much history was requested.
    /// Widening must REPORT even when that tag has not changed; the same
    /// window and a shorter one need no additional download.
    #[tokio::test]
    async fn wider_caldav_history_refetches_an_unchanged_collection() {
        use wiremock::matchers::method;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("PROPFIND"))
            .respond_with(ResponseTemplate::new(207).set_body_string(
                r#"<d:multistatus xmlns:d="DAV:" xmlns:cs="http://calendarserver.org/ns/"><d:response><d:propstat><d:prop><cs:getctag>same</cs:getctag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#))
            .mount(&server).await;
        Mock::given(method("REPORT"))
            .respond_with(ResponseTemplate::new(207).set_body_string(
                r#"<d:multistatus xmlns:d="DAV:"/>"#))
            .expect(2).mount(&server).await;
        let pool = super::super::tests::seeded_pool().await;
        let client = CalDavClient::new(&server.uri(), "u", "p").unwrap();
        let collection = format!("{}/cal/", server.uri());
        const DAY: i64 = 86_400_000;
        let now = 1_786_341_600_000;
        sqlx::query("INSERT INTO sync_state (calendar_id, sync_token, window_start, window_end)
                     VALUES (1, 'same', ?1, ?2)")
            .bind(now - 180 * DAY).bind(now + 365 * DAY).execute(&pool).await.unwrap();
        for (start, reports) in [(now - 180 * DAY, 0), (now - 730 * DAY, 1),
                                 (-2_208_988_800_000, 2), (now - 180 * DAY, 2)] {
            sync_caldav_calendar(&pool, &client, 1, &collection, true, false,
                start, now + 365 * DAY, now).await.unwrap();
            let count = server.received_requests().await.unwrap().iter()
                .filter(|r| r.method.as_str() == "REPORT").count();
            assert_eq!(count, reports, "start {start}");
        }
    }

    #[tokio::test]
    async fn reinstated_notice_check_matches_grid_and_skips_inactive_rows() {
        use wiremock::{matchers::method, Mock, MockServer, ResponseTemplate};

        async fn serve(server: &MockServer, tag: &str, master: &str, exception: &str) {
            server.reset().await;
            let guest = "ORGANIZER:mailto:organizer@example.test\nATTENDEE;PARTSTAT=ACCEPTED:mailto:guest@example.test";
            let ics = format!(
                "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:s\nSUMMARY:Meeting\nDTSTART{master}\n{guest}\nEND:VEVENT\n{exception}END:VCALENDAR"
            );
            for (verb, path, prop) in [
                ("PROPFIND", "/cal/", format!("<cs:getctag>{tag}</cs:getctag>")),
                ("REPORT", "/cal/s.ics", format!("<d:getetag>{tag}</d:getetag><c:calendar-data>{ics}</c:calendar-data>")),
            ] {
                let xml = format!(
                    r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:cs="http://calendarserver.org/ns/"><d:response><d:href>{path}</d:href><d:propstat><d:prop>{prop}</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#
                );
                Mock::given(method(verb))
                    .respond_with(ResponseTemplate::new(207).set_body_string(xml))
                    .mount(server)
                    .await;
            }
        }

        let server = MockServer::start().await;
        let url = format!("{}/cal/", server.uri());
        let client = CalDavClient::new(&server.uri(), "guest@example.test", "pw").unwrap();
        let pool = omacal_store::connect_memory().await.unwrap();
        sqlx::query(
            "INSERT INTO accounts (google_sub, email, created_at, provider)
             VALUES ('caldav:guest', 'guest@example.test', 0, 'caldav')",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO calendars (account_id, google_id, summary, timezone, access_role)
             VALUES (1, ?1, 'Meetings', 'America/Havana', 'owner')",
        )
        .bind(&url)
        .execute(&pool)
        .await
        .unwrap();

        let ms = |s: &str| s.parse::<jiff::Timestamp>().unwrap().as_millisecond();
        let now = ms("2026-03-07T12:00:00Z");
        let end = ms("2026-04-01T00:00:00Z");
        let sync = || sync_caldav_calendar(&pool, &client, 1, &url, true, false, now - 7 * DAY_MS, end, now);

        // All-day series crossing Havana's skipped midnight (2026-03-08):
        // move March 8, then genuinely cancel via EXDATE, then restore it.
        let master = ";VALUE=DATE:20260306\nRRULE:FREQ=DAILY;COUNT=5";
        let moved = "BEGIN:VEVENT\nUID:s\nRECURRENCE-ID;VALUE=DATE:20260308\nDTSTART;VALUE=DATE:20260312\nSUMMARY:Meeting\nORGANIZER:mailto:organizer@example.test\nATTENDEE;PARTSTAT=ACCEPTED:mailto:guest@example.test\nEND:VEVENT\n";
        serve(&server, "t1", master, moved).await;
        sync().await.unwrap();

        serve(&server, "t2", &format!("{master}\nEXDATE;VALUE=DATE:20260308"), "").await;
        sync().await.unwrap();
        let cancelled = omacal_store::changed_meetings(&pool, now).await.unwrap();
        assert_eq!(cancelled.len(), 1, "genuine EXDATE keeps the guest notice");
        assert_eq!(cancelled[0].kind, "cancelled");

        // Seed two inactive orphan rows on the same series whose slots the
        // restored master also produces: one dismissed future row, one past row.
        let dismissed_slot = ms("2026-03-09T04:00:00Z"); // 2026-03-09 midnight Havana (CDT -4)
        let past_slot = ms("2026-03-06T05:00:00Z"); // 2026-03-06 midnight Havana (CST -5)
        let dismissed_gid = format!("s#{dismissed_slot}");
        let past_gid = format!("s#{past_slot}");
        for (gid, start, end_utc, dismissed) in [
            (&dismissed_gid, dismissed_slot, dismissed_slot + DAY_MS, 1i64),
            (&past_gid, past_slot, past_slot + DAY_MS, 0i64),
        ] {
            sqlx::query(
                "INSERT INTO event_changes
                 (calendar_id, gid, series_gid, kind, is_all_day, old_start_utc, old_end_utc, dismissed, changed_at_ms)
                 VALUES (1, ?1, 's', 'cancelled', 1, ?2, ?3, ?4, 0)",
            )
            .bind(gid)
            .bind(start)
            .bind(end_utc)
            .bind(dismissed)
            .execute(&pool)
            .await
            .unwrap();
        }

        // Restoring March 8 clears the active future notice, while dismissed
        // and past rows are never touched.
        serve(&server, "t3", master, "").await;
        sync().await.unwrap();
        assert!(
            omacal_store::changed_meetings(&pool, now).await.unwrap().is_empty(),
            "restored slot clears the active cancellation notice"
        );
        let remaining: Vec<String> = sqlx::query_scalar(
            "SELECT gid FROM event_changes WHERE calendar_id = 1 ORDER BY gid",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        let mut expected = vec![dismissed_gid, past_gid];
        expected.sort();
        assert_eq!(
            remaining, expected,
            "dismissed and past orphan notices are skipped by clear_reinstated_notices"
        );
    }

    #[test]
    fn dense_rule_truncation_keeps_notice_safely() {
        let start = "2026-08-01T00:00:00Z".parse::<jiff::Timestamp>().unwrap().as_millisecond();
        let slot = "2026-08-10T12:00:00Z".parse::<jiff::Timestamp>().unwrap().as_millisecond();
        let master = StoredEvent {
            id: 1,
            calendar_id: 1,
            google_id: "dense".into(),
            summary: Some("Dense".into()),
            location: None,
            start_utc: start,
            end_utc: start + 60_000,
            start_tz: "UTC".into(),
            end_tz: "UTC".into(),
            is_all_day: false,
            recurrence: Some("RRULE:FREQ=MINUTELY".into()),
            recurring_event_id: None,
            original_start_utc: None,
            status: "confirmed".into(),
            self_response: None,
            conference_uri: None,
            color_hex: None,
            calendar_timezone: "UTC".into(),
            description: None,
            etag: None,
            sequence: 0,
            organizer_email: None,
            guests_can_modify: false,
            transparency: "opaque".into(),
            visibility: "default".into(),
            attendees: Vec::new(),
            reminders: Default::default(),
            calendar_default_reminders: Vec::new(),
        };
        // Over [slot - 1 day, slot + 1 day), FREQ=MINUTELY hits the expansion
        // cap well before `slot`, so it returns quickly and leaves the notice.
        assert!(!master_includes_slot(&master, slot));
    }

}
