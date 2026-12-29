use serde::Serialize;
use sqlx::{Row, SqlitePool};

#[derive(Debug, Clone, Serialize)]
pub struct CalendarRow {
    pub id: i64,
    pub account_id: i64,
    pub account_email: String,
    pub summary: String,
    pub provider_summary: String,
    pub label_override: Option<String>,
    /// **The colour to draw this calendar in** — its override if it has one,
    /// and Google's own otherwise, resolved by the same `COALESCE` the event
    /// read uses. Every consumer that only wants to *draw* something reads
    /// this and needs to know nothing about overrides.
    pub color_hex: Option<String>,
    /// The override itself, or `None` when there is not one.
    ///
    /// Separate from the field above because **clearing an override is a
    /// different state from setting it to whatever Google currently uses**,
    /// and only this field can tell them apart — the settings row needs it to
    /// show which swatch is chosen and whether there is anything to clear. See
    /// `0006_calendar_colour.sql`.
    pub color_override: Option<String>,
    /// Drawn in the grid.
    pub selected: bool,
    /// Fetched from Google at all.
    pub sync_enabled: bool,
    pub is_primary: bool,
    /// Google's own word for what this account may do here: `owner`, `writer`,
    /// `reader`, `freeBusyReader`.
    ///
    /// Carried all the way to the UI because the event form has to offer only
    /// the calendars a create could actually land on — a subscribed holiday
    /// calendar is a `reader`, and offering it produces a Save that
    /// `create_impl` can only refuse. That refusal already exists and stays
    /// (`can_edit`, applied server-side against this same column via
    /// `calendar_for_write`); this field is what stops the UI walking into it.
    pub access_role: String,
    /// Whether the collection takes events at all. Always true for Google; a
    /// CalDAV collection can be tasks-only, and iCloud reports each Reminders
    /// list as one its owner may write. Carried to the UI for `access_role`'s
    /// reason: the role says nothing about what a collection holds, and an
    /// event saved to a Reminders list is a PUT iCloud can only refuse.
    pub supports_events: bool,
    /// The owning account's provider (`google` | `caldav` | `webcal` | `local`)
    /// — what the UI gates provider-specific affordances on.
    pub provider: String,
}

/// Every calendar across every account, primary first, then alphabetical —
/// stable ordering so the popover does not reshuffle between renders.
pub async fn list_calendars(pool: &SqlitePool) -> anyhow::Result<Vec<CalendarRow>> {
    let rows = sqlx::query(
        "SELECT c.id, c.account_id, a.email AS account_email, COALESCE(c.label_override, c.summary) AS summary,
                c.summary AS provider_summary, c.label_override,
                COALESCE(c.color_override, c.color_hex) AS color_hex,
                c.color_override,
                c.selected, c.sync_enabled, c.is_primary, c.access_role, c.supports_events, a.provider
         FROM calendars c
         JOIN accounts a ON a.id = c.account_id
         ORDER BY a.email, c.is_primary DESC, COALESCE(c.label_override, c.summary) COLLATE NOCASE",
    )
    .fetch_all(pool)
    .await?;

    Ok(rows
        .iter()
        .map(|r| CalendarRow {
            id: r.get("id"),
            account_id: r.get("account_id"),
            account_email: r.get("account_email"),
            summary: r.get("summary"),
            provider_summary: r.get("provider_summary"),
            label_override: r.get("label_override"),
            color_hex: r.get("color_hex"),
            color_override: r.get("color_override"),
            selected: r.get::<i64, _>("selected") != 0,
            sync_enabled: r.get::<i64, _>("sync_enabled") != 0,
            is_primary: r.get::<i64, _>("is_primary") != 0,
            access_role: r.get("access_role"),
            supports_events: r.get::<i64, _>("supports_events") != 0,
            provider: r.get("provider"),
        })
        .collect())
}

/// One calendar's `google_id`, `access_role`, owning account's email, and own
/// stored `timezone`, by the calendar's own row id.
///
/// The counterpart to [`crate::events::event_for_write`] for a write that
/// creates an event rather than changing one that already exists: there is no
/// event row yet to key a lookup on, only the calendar it will be created on,
/// so this starts from `calendars` instead of `events` and skips straight to
/// the two joins that query already does.
///
/// `timezone` is included because it must be the *calendar's own* zone that a
/// caller later hands to `omacal_sync::to_stored`, not whatever zone the
/// caller happens to be authoring an event in — see `create_via_client`'s doc
/// comment for why an all-day create is the case that makes those two differ.
pub async fn calendar_for_write(
    pool: &SqlitePool,
    id: i64,
) -> anyhow::Result<Option<(String, String, String, String)>> {
    let row = sqlx::query(
        "SELECT c.google_id, c.access_role, a.email AS account_email, c.timezone
         FROM calendars c
         JOIN accounts a ON a.id = c.account_id
         WHERE c.id = ?1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| {
        (r.get("google_id"), r.get("access_role"), r.get("account_email"), r.get("timezone"))
    }))
}

/// Show or hide a calendar. Pure display — no data is fetched or discarded.
/// The account every on-this-device list belongs to, and the list itself.
///
/// A Google account brings no tasks — Google keeps those in a different
/// product with a different API — so an install with only Google had a Tasks
/// pane that could never hold anything (Plamen, 2026-09-16). This is the
/// answer: a task list that belongs to no server.
///
/// It is an ordinary account and calendar row with `provider = 'local'`,
/// which is what keeps the rest of the app unchanged. The sync driver picks
/// accounts by provider name, so nothing ever tries to fetch or push these;
/// the Tasks pane, the CLI and the store all read them as they read any
/// other list. `sync_enabled = 0` says the same thing again, for a human
/// reading the row.
pub const LOCAL_PROVIDER: &str = "local";
/// Provider value for a read-only WebCal subscription (public `webcal://` /
/// `https://…ics` feed). One account row per feed URL; the feed URL itself
/// rides in `accounts.server_url` and in the calendar's `google_id` (the
/// "provider identifier" column), so no schema change was needed — `provider`
/// has no CHECK constraint. Always `access_role = 'reader'`, events-only.
pub const WEBCAL_PROVIDER: &str = "webcal";
const LOCAL_ACCOUNT_SUB: &str = "local:device";
const LOCAL_TASKS_ID: &str = "local:tasks";

/// Creates the on-this-device task list if it is not there, and returns its
/// calendar id either way.
///
/// Idempotent, because the button that calls it is a button: pressing it
/// twice must not leave two lists with the same name, and an install that
/// already has one must land on it.
pub async fn ensure_local_task_list(
    pool: &SqlitePool,
    name: &str,
    timezone: &str,
    now_ms: i64,
) -> anyhow::Result<i64> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT OR IGNORE INTO accounts (google_sub, email, display_name, created_at, provider)
         VALUES (?1, ?1, 'On this device', ?2, ?3)",
    )
    .bind(LOCAL_ACCOUNT_SUB)
    .bind(now_ms)
    .bind(LOCAL_PROVIDER)
    .execute(&mut *tx)
    .await?;
    let account_id: i64 =
        sqlx::query_scalar("SELECT id FROM accounts WHERE google_sub = ?1")
            .bind(LOCAL_ACCOUNT_SUB)
            .fetch_one(&mut *tx)
            .await?;
    sqlx::query(
        "INSERT OR IGNORE INTO calendars
            (account_id, google_id, summary, timezone, access_role, selected, is_primary,
             sync_enabled, supports_events, supports_tasks)
         VALUES (?1, ?2, ?3, ?4, 'owner', 1, 0, 0, 0, 1)",
    )
    .bind(account_id)
    .bind(LOCAL_TASKS_ID)
    .bind(name)
    .bind(timezone)
    .execute(&mut *tx)
    .await?;
    let calendar_id: i64 = sqlx::query_scalar(
        "SELECT id FROM calendars WHERE account_id = ?1 AND google_id = ?2",
    )
    .bind(account_id)
    .bind(LOCAL_TASKS_ID)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(calendar_id)
}

/// Another list on this device, with the name and colour the user gave it.
///
/// Not idempotent, unlike [`ensure_local_task_list`]: this is "New list", and
/// two presses with two names are two lists (the caller refuses a repeated
/// name). Each gets its own `google_id` — random, since nothing addresses it
/// but this row — under the same one on-this-device account.
pub async fn create_local_list(
    pool: &SqlitePool,
    name: &str,
    timezone: &str,
    color: &str,
    now_ms: i64,
) -> anyhow::Result<i64> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT OR IGNORE INTO accounts (google_sub, email, display_name, created_at, provider)
         VALUES (?1, ?1, 'On this device', ?2, ?3)",
    )
    .bind(LOCAL_ACCOUNT_SUB)
    .bind(now_ms)
    .bind(LOCAL_PROVIDER)
    .execute(&mut *tx)
    .await?;
    let account_id: i64 = sqlx::query_scalar("SELECT id FROM accounts WHERE google_sub = ?1")
        .bind(LOCAL_ACCOUNT_SUB)
        .fetch_one(&mut *tx)
        .await?;
    let calendar_id: i64 = sqlx::query_scalar(
        "INSERT INTO calendars
            (account_id, google_id, summary, color_hex, timezone, access_role, selected,
             is_primary, sync_enabled, supports_events, supports_tasks)
         VALUES (?1, 'local:list:' || lower(hex(randomblob(8))), ?2, ?3, ?4, 'owner', 1, 0, 0, 0, 1)
         RETURNING id",
    )
    .bind(account_id)
    .bind(name)
    .bind(color)
    .bind(timezone)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(calendar_id)
}

/// Renames a list on this device. Its own name, not a label over a
/// provider's (`set_label_override`): there is no provider name underneath
/// to go back to, so any override is cleared with it.
pub async fn rename_local_list(pool: &SqlitePool, calendar_id: i64, name: &str) -> anyhow::Result<()> {
    if !is_local_calendar(pool, calendar_id).await? {
        anyhow::bail!("only a list on this device can be renamed here");
    }
    sqlx::query("UPDATE calendars SET summary = ?2, label_override = NULL WHERE id = ?1")
        .bind(calendar_id)
        .bind(name)
        .execute(pool)
        .await?;
    Ok(())
}

/// Deletes a list on this device and every task on it, answering how many
/// tasks went. Refuses anything else: a server's list is the server's to
/// delete, and removing its row here would only bring it back on the next
/// sync.
pub async fn delete_local_list(pool: &SqlitePool, calendar_id: i64) -> anyhow::Result<u64> {
    if !is_local_calendar(pool, calendar_id).await? {
        anyhow::bail!("only a list on this device can be deleted here");
    }
    let mut tx = pool.begin().await?;
    let tasks = sqlx::query("DELETE FROM tasks WHERE calendar_id = ?1")
        .bind(calendar_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    sqlx::query("DELETE FROM calendars WHERE id = ?1")
        .bind(calendar_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(tasks)
}

/// Whether this calendar is one of the on-this-device lists: the question
/// every task write asks before reaching for a server.
pub async fn is_local_calendar(pool: &SqlitePool, calendar_id: i64) -> anyhow::Result<bool> {
    let provider: Option<String> = sqlx::query_scalar(
        "SELECT a.provider FROM calendars c JOIN accounts a ON a.id = c.account_id WHERE c.id = ?1",
    )
    .bind(calendar_id)
    .fetch_optional(pool)
    .await?;
    Ok(provider.as_deref() == Some(LOCAL_PROVIDER))
}

/// Creates (or re-opens) a read-only WebCal subscription: one `webcal` account row
/// per normalized feed URL holding one `reader` calendar.
///
/// Idempotent on the normalized URL: re-subscribing the same feed returns the
/// existing calendar rather than duplicating it. The provider's fields
/// (`summary`, `timezone`) update; the user's (`selected`, `sync_enabled`,
/// colour/label overrides) are never touched — the same contract the CalDAV
/// and Google upserts keep.
///
/// `feed_url` must already be normalized (`webcal://` → `https://`, trimmed);
/// `account_sub` is `webcal:<feed_url>`, mirroring `caldav:<email>`, so the same
/// address subscribed twice cannot collide on one row.
pub async fn ensure_webcal_subscription(
    pool: &SqlitePool,
    feed_url: &str,
    name: &str,
    timezone: &str,
    now_ms: i64,
) -> anyhow::Result<(i64, i64)> {
    let sub = format!("webcal:{feed_url}");
    let mut tx = pool.begin().await?;
    let account_id: i64 = sqlx::query_scalar(
        "INSERT INTO accounts (google_sub, email, display_name, created_at, provider, server_url)
         VALUES (?1, ?2, ?2, ?3, 'webcal', ?4)
         ON CONFLICT (google_sub) DO UPDATE SET
            email = excluded.email, display_name = excluded.display_name,
            server_url = excluded.server_url
         RETURNING id",
    )
    .bind(&sub)
    .bind(name)
    .bind(now_ms)
    .bind(feed_url)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO calendars
            (account_id, google_id, summary, timezone, access_role, selected, is_primary,
             sync_enabled, supports_events, supports_tasks)
         VALUES (?1, ?2, ?3, ?4, 'reader', 1, 0, 1, 1, 0)
         ON CONFLICT (account_id, google_id) DO UPDATE SET
            summary = excluded.summary,
            timezone = excluded.timezone,
            access_role = 'reader',
            supports_events = 1,
            supports_tasks = 0",
    )
    .bind(account_id)
    .bind(feed_url)
    .bind(name)
    .bind(timezone)
    .execute(&mut *tx)
    .await?;
    let calendar_id: i64 = sqlx::query_scalar(
        "SELECT id FROM calendars WHERE account_id = ?1 AND google_id = ?2",
    )
    .bind(account_id)
    .bind(feed_url)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((account_id, calendar_id))
}

pub async fn set_selected(pool: &SqlitePool, id: i64, on: bool) -> anyhow::Result<()> {
    sqlx::query("UPDATE calendars SET selected = ?2 WHERE id = ?1")
        .bind(id)
        .bind(on as i64)
        .execute(pool)
        .await?;
    Ok(())
}

/// Shows exactly the calendars in `ids` and hides every other **that the
/// picker can toggle**, in **one transaction** — what applying a calendar
/// group does.
///
/// "Can toggle" is `sync_enabled = 1`: the picker disables the checkbox of a
/// removed calendar and of an "On this device" local list, so a group that hid
/// one could never be undone by hand. Those rows keep whatever `selected` they
/// have, and an id naming one is ignored rather than switched on.
///
/// One statement per step and not a `set_selected` per row, so a group switch
/// is never seen half-done (the grid refreshes on the first row that landed,
/// and a failure partway would leave a mix that is neither the old view nor
/// the new one). Ids that name no calendar match nothing and are ignored, which
/// is what lets a group outlive a removed calendar. Only `selected` moves:
/// `sync_enabled` is untouched, so hiding a calendar here stops drawing it
/// and nothing else.
pub async fn set_selected_exactly(pool: &SqlitePool, ids: &[i64]) -> anyhow::Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE calendars SET selected = 0 WHERE sync_enabled = 1")
        .execute(&mut *tx)
        .await?;
    for id in ids {
        sqlx::query("UPDATE calendars SET selected = 1 WHERE id = ?1 AND sync_enabled = 1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Sets or clears a calendar's colour override.
///
/// `None` **clears** it, which is not the same as storing whatever Google
/// currently uses: a cleared calendar follows Google's colour from then on,
/// including when Google changes it. See `0006_calendar_colour.sql`.
///
/// Nothing about this reaches Google. It is a display preference of this
/// install's, and the phone, the web UI and anyone sharing the calendar are
/// untouched by it.
pub async fn set_color_override(
    pool: &SqlitePool,
    id: i64,
    hex: Option<&str>,
) -> anyhow::Result<()> {
    sqlx::query("UPDATE calendars SET color_override = ?2 WHERE id = ?1")
        .bind(id)
        .bind(hex)
        .execute(pool)
        .await?;
    Ok(())
}

/// Local display label; blank restores the provider's current name.
pub async fn set_label_override(pool: &SqlitePool, id: i64, label: Option<&str>) -> anyhow::Result<()> {
    let label = label.map(str::trim).filter(|s| !s.is_empty());
    anyhow::ensure!(label.is_none_or(|s| s.chars().count() <= 200 && !s.chars().any(char::is_control)),
        "calendar label must be at most 200 characters without control characters");
    let result = sqlx::query("UPDATE calendars SET label_override = ?2 WHERE id = ?1")
        .bind(id).bind(label).execute(pool).await?;
    anyhow::ensure!(result.rows_affected() == 1, "calendar not found");
    Ok(())
}

/// Add or remove a calendar from syncing.
///
/// Turning it off deletes its events and its sync cursor: keeping stale rows
/// that never update again would grow the store for no benefit, and a stale
/// `syncToken` would make the next re-enable fetch an incremental diff against
/// events that are no longer there. Returns the number of events removed.
pub async fn set_sync_enabled(pool: &SqlitePool, id: i64, on: bool) -> anyhow::Result<u64> {
    let mut tx = pool.begin().await?;

    sqlx::query("UPDATE calendars SET sync_enabled = ?2 WHERE id = ?1")
        .bind(id)
        .bind(on as i64)
        .execute(&mut *tx)
        .await?;

    let removed = if on {
        0
    } else {
        // The invite ledger goes with the events — through them, so before
        // them. Left behind, a stale `invite_scan` row would make a re-added
        // calendar's backlog read as news, and orphaned notices could
        // silence a fresh invitation if SQLite ever reissued a rowid.
        sqlx::query(
            "DELETE FROM invite_notices WHERE event_id IN (
                SELECT id FROM events WHERE calendar_id = ?1)",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM invite_scan WHERE calendar_id = ?1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        let n = sqlx::query("DELETE FROM events WHERE calendar_id = ?1")
            .bind(id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        // AFTER the events delete, in the same transaction: the 0011 delete
        // trigger just recorded every one of those rows as "cancelled", and
        // a removed calendar is not a hundred cancellations.
        sqlx::query("DELETE FROM event_changes WHERE calendar_id = ?1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM sync_state WHERE calendar_id = ?1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        n
    };

    tx.commit().await?;
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{connect_memory, upsert_event, StoredEvent};

    async fn seed(pool: &SqlitePool) {
        sqlx::query("INSERT INTO accounts (google_sub, email, created_at)
                     VALUES ('s','me@x.com',0)").execute(pool).await.unwrap();
        for (gid, name, primary) in [("primary", "Work", 1), ("hols", "Holidays", 0)] {
            sqlx::query(
                "INSERT INTO calendars
                     (account_id, google_id, summary, color_hex, timezone, access_role, is_primary)
                 VALUES (1, ?1, ?2, '#5b8def', 'UTC', 'owner', ?3)")
                .bind(gid).bind(name).bind(primary)
                .execute(pool).await.unwrap();
        }
    }

    /// A pool with the two seeded calendars, which is what every colour test
    /// below starts from.
    async fn seeded() -> SqlitePool {
        let pool = connect_memory().await.unwrap();
        seed(&pool).await;
        pool
    }

    /// "New list", twice, then a rename and a delete — with the server
    /// calendars beside them untouched and unreachable.
    #[tokio::test]
    async fn lists_on_this_device_are_made_renamed_and_deleted_and_nothing_else_is() {
        let pool = seeded().await;
        let default = ensure_local_task_list(&pool, "Tasks on this device", "UTC", 0).await.unwrap();
        let groceries = create_local_list(&pool, "Groceries", "UTC", "#5aa84f", 1).await.unwrap();
        let books = create_local_list(&pool, "Books", "UTC", "#e2a03f", 2).await.unwrap();
        assert_ne!(groceries, books, "two presses, two lists");
        for id in [default, groceries, books] {
            assert!(is_local_calendar(&pool, id).await.unwrap());
        }
        let row: (String, String, i64, i64, i64) = sqlx::query_as(
            "SELECT summary, color_hex, supports_tasks, supports_events, selected FROM calendars WHERE id = ?1",
        )
        .bind(groceries).fetch_one(&pool).await.unwrap();
        assert_eq!(row, ("Groceries".into(), "#5aa84f".into(), 1, 0, 1));
        let accounts: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM accounts WHERE provider = 'local'")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(accounts, 1, "one on-this-device account holds them all");

        set_label_override(&pool, groceries, Some("Shopping")).await.unwrap();
        rename_local_list(&pool, groceries, "Food").await.unwrap();
        let (summary, label): (String, Option<String>) =
            sqlx::query_as("SELECT summary, label_override FROM calendars WHERE id = ?1")
                .bind(groceries).fetch_one(&pool).await.unwrap();
        assert_eq!((summary.as_str(), label), ("Food", None), "a rename is the list's own name");

        for i in 0..3 {
            sqlx::query("INSERT INTO tasks (calendar_id, uid, status, updated_at) VALUES (?1, ?2, 'needs-action', 0)")
                .bind(groceries).bind(format!("t{i}")).execute(&pool).await.unwrap();
        }
        assert_eq!(delete_local_list(&pool, groceries).await.unwrap(), 3);
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM calendars WHERE id = ?1")
            .bind(groceries).fetch_one(&pool).await.unwrap();
        assert_eq!(left, 0);

        let work = list_calendars(&pool).await.unwrap().into_iter().find(|c| c.summary == "Work").unwrap().id;
        assert!(rename_local_list(&pool, work, "Mine").await.is_err(), "a server's calendar is not renamed here");
        assert!(delete_local_list(&pool, work).await.is_err(), "nor deleted");
        assert!(list_calendars(&pool).await.unwrap().iter().any(|c| c.id == work));
    }

    /// Applying a group shows exactly its calendars and hides the rest of the
    /// ones the picker can toggle (`sync_enabled`); an id that names nothing is
    /// ignored, an empty set hides every such calendar, and a calendar the
    /// picker cannot toggle keeps its `selected` whichever way the ids point.
    #[tokio::test]
    async fn set_selected_exactly_shows_the_named_calendars_and_only_those() {
        let pool = seeded().await;
        let locked_on = create_local_list(&pool, "Chores", "UTC", "#5aa84f", 1).await.unwrap();
        let locked_off = create_local_list(&pool, "Books", "UTC", "#e2a03f", 2).await.unwrap();
        let ids: Vec<i64> = list_calendars(&pool).await.unwrap().iter().map(|c| c.id).collect();
        let live: Vec<i64> = ids.iter().copied().filter(|i| ![locked_on, locked_off].contains(i)).collect();
        set_selected(&pool, locked_on, true).await.unwrap();
        set_selected(&pool, locked_off, false).await.unwrap();
        set_sync_enabled(&pool, locked_on, false).await.unwrap();
        set_sync_enabled(&pool, locked_off, false).await.unwrap();
        let shown = |pool: &SqlitePool| {
            let pool = pool.clone();
            async move {
                let mut v: Vec<i64> = list_calendars(&pool).await.unwrap().into_iter()
                    .filter(|c| c.selected).map(|c| c.id).collect();
                v.sort();
                v
            }
        };
        let with_locked = |mut v: Vec<i64>| { v.push(locked_on); v.sort(); v };
        set_selected_exactly(&pool, &[live[0], 9_999, locked_off]).await.unwrap();
        assert_eq!(shown(&pool).await, with_locked(vec![live[0]]), "locked_off is named and stays hidden");
        set_selected_exactly(&pool, &live[1..]).await.unwrap();
        assert_eq!(shown(&pool).await, with_locked(live[1..].to_vec()));
        set_selected_exactly(&pool, &[]).await.unwrap();
        assert_eq!(shown(&pool).await, vec![locked_on], "a calendar the picker cannot toggle is not hidden");
        let rows = list_calendars(&pool).await.unwrap();
        assert!(!rows.iter().find(|c| c.id == locked_on).unwrap().sync_enabled, "sync is not a display choice");
        assert!(live.len() >= 2 && rows.iter().filter(|c| live.contains(&c.id)).all(|c| c.sync_enabled));
    }

    #[tokio::test]
    async fn local_label_survives_provider_rename_and_resets() {
        let pool = seeded().await;
        let before = list_calendars(&pool).await.unwrap();
        let id = before[0].id;
        set_label_override(&pool, id, Some("  Jon Kinney  ")).await.unwrap();
        sqlx::query("UPDATE calendars SET summary = 'Provider renamed' WHERE id = ?")
            .bind(id).execute(&pool).await.unwrap();
        let rows = list_calendars(&pool).await.unwrap();
        let cal = rows.iter().find(|c| c.id == id).unwrap();
        assert_eq!(cal.summary, "Jon Kinney");
        assert_eq!(cal.provider_summary, "Provider renamed");
        assert_eq!(cal.label_override.as_deref(), Some("Jon Kinney"));
        assert_eq!(rows.iter().find(|c| c.id == before[1].id).unwrap().summary, before[1].summary);
        assert!(set_label_override(&pool, id, Some(&"x".repeat(201))).await.is_err());
        assert!(set_label_override(&pool, id, Some("bad\nlabel")).await.is_err());
        set_label_override(&pool, id, Some("  ")).await.unwrap();
        let rows = list_calendars(&pool).await.unwrap();
        let cal = rows.iter().find(|c| c.id == id).unwrap();
        assert_eq!(cal.summary, "Provider renamed");
        assert_eq!(cal.label_override, None);
    }

    fn ev(cal: i64, gid: &str) -> StoredEvent {
        StoredEvent {
            id: 0, calendar_id: cal, google_id: gid.into(), summary: Some("x".into()),
            location: None, start_utc: 1000, end_utc: 2000,
            start_tz: "UTC".into(), end_tz: "UTC".into(), is_all_day: false,
            recurrence: None, recurring_event_id: None, original_start_utc: None,
            status: "confirmed".into(), self_response: None, conference_uri: None,
            color_hex: None, calendar_timezone: "UTC".into(),
            description: None, etag: None, sequence: 0, organizer_email: None,
            guests_can_modify: false,
            transparency: "opaque".into(), visibility: "default".into(),
            attendees: Vec::new(),
            reminders: Default::default(), calendar_default_reminders: Vec::new(),
        }
    }

    #[tokio::test]
    async fn calendar_for_write_returns_the_calendars_google_id_role_email_and_timezone() {
        let pool = connect_memory().await.unwrap();
        seed(&pool).await;
        let (google_id, access_role, account_email, timezone) =
            calendar_for_write(&pool, 1).await.unwrap().expect("calendar exists");
        assert_eq!(google_id, "primary");
        assert_eq!(access_role, "owner");
        assert_eq!(account_email, "me@x.com");
        assert_eq!(timezone, "UTC", "seed()'s calendar timezone");
    }

    #[tokio::test]
    async fn calendar_for_write_returns_none_for_an_unknown_id() {
        let pool = connect_memory().await.unwrap();
        // Seeded first, so this proves the `WHERE` clause actually filters —
        // against a bare empty pool the same assertion would pass whether or
        // not the query filters on `id` at all.
        seed(&pool).await;
        assert!(calendar_for_write(&pool, 999).await.unwrap().is_none());
    }

    /// Crosses calendar and account ids the same way
    /// `omacal_store::events::tests::seed_two_accounts` does — calendar id 1
    /// belongs to account 2, calendar id 2 belongs to account 1 — so a join on
    /// the wrong column (`a.id = c.id` instead of `a.id = c.account_id`)
    /// still returns *an* account row, just the wrong one, rather than
    /// failing loudly. Returns the id of the calendar owned by account "a".
    async fn seed_two_accounts(pool: &SqlitePool) -> i64 {
        sqlx::query("INSERT INTO accounts (google_sub, email, created_at) VALUES ('a','a@x',0)")
            .execute(pool).await.unwrap();
        sqlx::query("INSERT INTO accounts (google_sub, email, created_at) VALUES ('b','b@x',0)")
            .execute(pool).await.unwrap();
        sqlx::query(
            "INSERT INTO calendars (account_id, google_id, summary, timezone, access_role)
             VALUES (2, 'cal-on-b', 'On B', 'UTC', 'reader')",
        ).execute(pool).await.unwrap();
        sqlx::query(
            "INSERT INTO calendars (account_id, google_id, summary, timezone, access_role)
             VALUES (1, 'cal-on-a', 'On A', 'Pacific/Auckland', 'owner')",
        ).execute(pool).await.unwrap();

        let (id, account_id): (i64, i64) =
            sqlx::query_as("SELECT id, account_id FROM calendars WHERE google_id = 'cal-on-a'")
                .fetch_one(pool)
                .await
                .unwrap();
        debug_assert_ne!(
            id, account_id,
            "cal-on-a: the calendar's id must not equal its own account_id, or a join on the \
             wrong column still returns the right row"
        );
        id
    }

    /// The account JOIN, unbound without this: `seed_two_accounts` crosses
    /// calendar and account ids so joining `accounts` on the wrong column
    /// (e.g. `a.id = c.id` instead of `a.id = c.account_id`) still returns an
    /// account, just account "b"'s instead of "a"'s. `account_email` is what
    /// `access_token_for` uses to pick a Google account's token, so a wrong
    /// join here means creating the event under a different Google account
    /// than the calendar's own.
    #[tokio::test]
    async fn calendar_for_write_resolves_the_owning_account_not_one_sharing_an_id() {
        let pool = connect_memory().await.unwrap();
        let cal_on_a = seed_two_accounts(&pool).await;

        let (google_id, _access_role, account_email, _timezone) =
            calendar_for_write(&pool, cal_on_a).await.unwrap().expect("calendar exists");
        assert_eq!(google_id, "cal-on-a");
        assert_eq!(
            account_email, "a@x",
            "must be account a's own email, not account b's merely sharing an id with cal_on_a"
        );
    }

    #[tokio::test]
    async fn listing_returns_every_calendar_with_its_account() {
        let pool = connect_memory().await.unwrap();
        seed(&pool).await;
        let cals = list_calendars(&pool).await.unwrap();
        assert_eq!(cals.len(), 2);
        assert!(cals.iter().all(|c| c.account_email == "me@x.com"));
        assert!(cals.iter().any(|c| c.is_primary));
    }

    /// Re-subscribing the same feed must not duplicate rows: the normalized
    /// URL is the identity. Provider fields update; the user's own
    /// (`selected`, `sync_enabled`, overrides) are never touched — the same
    /// contract the CalDAV and Google upserts keep.
    #[tokio::test]
    async fn webcal_resubscribe_is_idempotent_and_keeps_user_fields() {
        let pool = connect_memory().await.unwrap();
        let url = "https://example.com/feed.ics";
        let (a1, c1) = ensure_webcal_subscription(&pool, url, "Feed", "UTC", 0)
            .await
            .unwrap();
        set_selected(&pool, c1, false).await.unwrap();
        set_sync_enabled(&pool, c1, false).await.unwrap();
        set_label_override(&pool, c1, Some("Mine")).await.unwrap();

        let (a2, c2) = ensure_webcal_subscription(&pool, url, "Renamed", "Pacific/Auckland", 1)
            .await
            .unwrap();
        assert_eq!((a1, c1), (a2, c2), "same URL, same rows");
        let row: (String, String, String, i64, i64, Option<String>) = sqlx::query_as(
            "SELECT summary, timezone, access_role, selected, sync_enabled, label_override
             FROM calendars WHERE id = ?1",
        )
        .bind(c1)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(row.0, "Renamed", "provider field updates");
        assert_eq!(row.1, "Pacific/Auckland", "provider field updates");
        assert_eq!(row.2, "reader", "feeds stay read-only");
        assert_eq!((row.3, row.4, row.5.as_deref()), (0, 0, Some("Mine")), "user fields untouched");
        let (email, display, provider): (String, String, String) =
            sqlx::query_as("SELECT email, display_name, provider FROM accounts WHERE id = ?1")
                .bind(a1)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!((email.as_str(), display.as_str(), provider.as_str()), ("Renamed", "Renamed", "webcal"));
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM calendars WHERE google_id = ?1")
            .bind(url)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 1, "no duplicate calendar row");
    }

    #[tokio::test]
    async fn listing_puts_the_primary_calendar_first() {
        let pool = connect_memory().await.unwrap();
        seed(&pool).await;
        let cals = list_calendars(&pool).await.unwrap();
        assert!(cals[0].is_primary, "the primary calendar should lead the list");
    }

    /// The event form has nothing but this column to decide which calendars it
    /// may offer, and the query dropped it until Task 9 — every calendar
    /// reached the UI looking equally writable, subscribed holiday calendars
    /// included. `seed_two_accounts` seeds one `owner` and one `reader`, so a
    /// query that hard-coded either value still fails here.
    #[tokio::test]
    async fn listing_reports_each_calendars_access_role() {
        let pool = connect_memory().await.unwrap();
        seed_two_accounts(&pool).await;
        let cals = list_calendars(&pool).await.unwrap();
        let role = |summary: &str| {
            cals.iter()
                .find(|c| c.summary == summary)
                .unwrap_or_else(|| panic!("no calendar named {summary}"))
                .access_role
                .clone()
        };
        assert_eq!(role("On A"), "owner");
        assert_eq!(role("On B"), "reader");
    }

    #[tokio::test]
    async fn hiding_a_calendar_keeps_its_events_and_its_sync() {
        let pool = connect_memory().await.unwrap();
        seed(&pool).await;
        upsert_event(&pool, &ev(1, "a")).await.unwrap();

        set_selected(&pool, 1, false).await.unwrap();

        let row = list_calendars(&pool).await.unwrap();
        let c = row.iter().find(|c| c.id == 1).unwrap();
        assert!(!c.selected, "hidden");
        assert!(c.sync_enabled, "still syncing — hiding is not removing");

        let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM events WHERE calendar_id = 1")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(kept, 1, "hiding must not discard data");
    }

    #[tokio::test]
    async fn removing_a_calendar_deletes_its_events_but_keeps_the_row() {
        let pool = connect_memory().await.unwrap();
        seed(&pool).await;
        upsert_event(&pool, &ev(1, "a")).await.unwrap();
        upsert_event(&pool, &ev(1, "b")).await.unwrap();
        upsert_event(&pool, &ev(2, "c")).await.unwrap();

        let removed = set_sync_enabled(&pool, 1, false).await.unwrap();
        assert_eq!(removed, 2);

        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM events WHERE calendar_id = 1")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(left, 0);

        let other: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM events WHERE calendar_id = 2")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(other, 1, "removing one calendar must not touch another");

        // The row survives so the calendar can be re-enabled, and so the next
        // calendarList.list cannot silently re-import what was removed.
        let still_listed = list_calendars(&pool).await.unwrap();
        assert!(still_listed.iter().any(|c| c.id == 1 && !c.sync_enabled));
    }

    #[tokio::test]
    async fn re_enabling_a_calendar_leaves_it_ready_to_refetch() {
        let pool = connect_memory().await.unwrap();
        seed(&pool).await;
        upsert_event(&pool, &ev(1, "a")).await.unwrap();
        // Plant a sync cursor, or the assertion below passes whether or not the
        // code deletes anything — `seed` creates no sync_state row of its own.
        sqlx::query(
            "INSERT INTO sync_state (calendar_id, sync_token, window_start, window_end)
             VALUES (1, 'stale-token', 0, 0)")
            .execute(&pool).await.unwrap();

        set_sync_enabled(&pool, 1, false).await.unwrap();
        set_sync_enabled(&pool, 1, true).await.unwrap();

        let c = list_calendars(&pool).await.unwrap();
        let c = c.iter().find(|c| c.id == 1).unwrap();
        assert!(c.sync_enabled);
        // The cursor went with the events. Keeping it would make the next sync
        // ask Google for a diff against events that are no longer here, and the
        // calendar would come back empty until the token went stale on its own.
        let tok: Option<String> = sqlx::query_scalar(
            "SELECT sync_token FROM sync_state WHERE calendar_id = 1")
            .fetch_optional(&pool).await.unwrap().flatten();
        assert!(tok.is_none(), "a re-enabled calendar must resync from scratch");
    }

    #[tokio::test]
    async fn toggling_an_unknown_calendar_is_not_an_error() {
        let pool = connect_memory().await.unwrap();
        seed(&pool).await;
        // The popover can race a sync that removed a calendar; a no-op beats a
        // failure the user cannot act on.
        assert!(set_selected(&pool, 999, false).await.is_ok());
        assert_eq!(set_sync_enabled(&pool, 999, false).await.unwrap(), 0);
    }

    /// **The colour to draw is the override when there is one, and Google's
    /// otherwise** — resolved in the `SELECT`, which is why nothing downstream
    /// of it knows an override exists.
    #[tokio::test]
    async fn an_override_is_the_colour_the_list_reports() {
        let pool = seeded().await;
        let before = list_calendars(&pool).await.unwrap();
        let id = before[0].id;
        assert_eq!(before[0].color_hex.as_deref(), Some("#5b8def"), "Google's own");
        assert_eq!(before[0].color_override, None, "nothing chosen yet");

        set_color_override(&pool, id, Some("#e2a03f")).await.unwrap();

        let after = list_calendars(&pool).await.unwrap();
        assert_eq!(after[0].color_hex.as_deref(), Some("#e2a03f"), "the colour to draw");
        assert_eq!(after[0].color_override.as_deref(), Some("#e2a03f"), "and it is a choice");
    }

    /// **Clearing is not the same as choosing Google's current colour**, and
    /// this is the test that says so: after a clear, a *change on Google's
    /// side* is followed. Store the colour instead of a NULL and the calendar
    /// silently stops following it, with nothing recording which the user
    /// meant.
    #[tokio::test]
    async fn a_cleared_override_follows_google_again_even_when_google_changes() {
        let pool = seeded().await;
        let id = list_calendars(&pool).await.unwrap()[0].id;
        set_color_override(&pool, id, Some("#e2a03f")).await.unwrap();

        set_color_override(&pool, id, None).await.unwrap();
        let cleared = list_calendars(&pool).await.unwrap();
        assert_eq!(cleared[0].color_hex.as_deref(), Some("#5b8def"));
        assert_eq!(cleared[0].color_override, None);

        // The half that a stored-copy implementation passes right up until
        // here: Google recolours the calendar on its next sign-in.
        sqlx::query("UPDATE calendars SET color_hex = '#b58900' WHERE id = ?1")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();

        let followed = list_calendars(&pool).await.unwrap();
        assert_eq!(
            followed[0].color_hex.as_deref(),
            Some("#b58900"),
            "a cleared calendar must follow Google's colour, including its changes",
        );
    }

    /// And an override does **not** follow Google — that is what choosing one
    /// means, and without this the rule above is satisfied by never storing an
    /// override at all.
    #[tokio::test]
    async fn an_override_survives_google_changing_its_own_colour() {
        let pool = seeded().await;
        let id = list_calendars(&pool).await.unwrap()[0].id;
        set_color_override(&pool, id, Some("#e2a03f")).await.unwrap();

        sqlx::query("UPDATE calendars SET color_hex = '#b58900' WHERE id = ?1")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();

        assert_eq!(list_calendars(&pool).await.unwrap()[0].color_hex.as_deref(), Some("#e2a03f"));
    }
}

/// Removes one account and everything it owned: its calendars, their events,
/// tasks and sync cursors through the schema's cascades — and its
/// fired-reminder records by hand, because that table deliberately carries no
/// foreign key (the scheduler prunes it by time instead). Left behind, those
/// rows could suppress a reminder if SQLite ever handed a new event the same
/// rowid. Returns how many account rows went (0 or 1) — the caller decides
/// whether 0 is an error.
///
/// Lives in the store rather than in a command so the removal chain is
/// testable against the real schema: a migration that broke a CASCADE would
/// otherwise only be discovered by a user with orphaned rows.
pub async fn delete_account(pool: &SqlitePool, account_id: i64) -> anyhow::Result<u64> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "DELETE FROM fired_reminders WHERE event_id IN (
            SELECT e.id FROM events e
            JOIN calendars c ON c.id = e.calendar_id
            WHERE c.account_id = ?1)",
    )
    .bind(account_id)
    .execute(&mut *tx)
    .await?;
    // The invite ledger carries no foreign keys either, for the same reason
    // as fired_reminders — so the same by-hand sweep, and through the events
    // before the cascade takes them.
    sqlx::query(
        "DELETE FROM invite_notices WHERE event_id IN (
            SELECT e.id FROM events e
            JOIN calendars c ON c.id = e.calendar_id
            WHERE c.account_id = ?1)",
    )
    .bind(account_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "DELETE FROM invite_scan WHERE calendar_id IN (
            SELECT id FROM calendars WHERE account_id = ?1)",
    )
    .bind(account_id)
    .execute(&mut *tx)
    .await?;
    // The calendar ids, captured before the cascade takes the rows they
    // would be read from — the change-ledger sweep below needs them *after*
    // the cascade's deletes have fired the 0011 trigger.
    let calendar_ids: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM calendars WHERE account_id = ?1")
            .bind(account_id)
            .fetch_all(&mut *tx)
            .await?;
    let gone = sqlx::query("DELETE FROM accounts WHERE id = ?1")
        .bind(account_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    // Same reasoning as set_sync_enabled's sweep: the cascade just recorded
    // every deleted event as "cancelled", and signing out is not that.
    for id in calendar_ids {
        sqlx::query("DELETE FROM event_changes WHERE calendar_id = ?1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(gone)
}

/// Removes one calendar a server no longer has, and everything it owned —
/// `delete_account`'s sweep, for one calendar instead of all of an account's.
/// Returns how many calendar rows went (0 or 1).
///
/// For a CalDAV collection that is gone from the server, and only that: the
/// caller (`omacal_sync::caldav::refresh_collections`) has already heard the
/// collection itself answer 404 or 410. (A second row for a collection that
/// is still there goes through [`fold_calendar`].) A calendar the *user*
/// removes keeps its row with `sync_enabled = 0` instead (`set_sync_enabled`),
/// so that the next sign-in cannot bring it back; a collection the server
/// deleted is not coming back, and a row left for it would be a calendar
/// nothing can sync or remove.
pub async fn delete_calendar(pool: &SqlitePool, calendar_id: i64) -> anyhow::Result<u64> {
    let mut tx = pool.begin().await?;
    let gone = delete_calendar_in(&mut tx, calendar_id).await?;
    tx.commit().await?;
    Ok(gone)
}

/// [`delete_calendar`] inside a transaction the caller owns.
///
/// The settings forget the id as well. SQLite gives the highest id out again
/// once its row is gone, so a default calendar or a group still naming it
/// would come to name whichever calendar is added next.
async fn delete_calendar_in(tx: &mut sqlx::SqliteConnection, calendar_id: i64) -> anyhow::Result<u64> {
    empty_calendar(tx, calendar_id).await?;
    let gone = sqlx::query("DELETE FROM calendars WHERE id = ?1")
        .bind(calendar_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    sqlx::query("DELETE FROM settings WHERE key = ?1 AND value = ?2")
        .bind(DEFAULT_CALENDAR_KEY)
        .bind(calendar_id.to_string())
        .execute(&mut *tx)
        .await?;
    rewrite_groups(tx, calendar_id, None).await?;
    Ok(gone)
}

/// Drops everything one calendar holds and keeps the calendar, with what the
/// user set on it: its next sync reads it as a new one's first. For a
/// calendar now served by another server, whose events, tasks and sync cursor
/// are the old one's, and part of [`delete_calendar`].
pub async fn empty_calendar(tx: &mut sqlx::SqliteConnection, calendar_id: i64) -> anyhow::Result<()> {
    for sql in [
        // The ledgers with no foreign key, by hand and through the events
        // before those go — the same three sweeps as `delete_account`.
        "DELETE FROM fired_reminders WHERE event_id IN (SELECT id FROM events WHERE calendar_id = ?1)",
        "DELETE FROM invite_notices WHERE event_id IN (SELECT id FROM events WHERE calendar_id = ?1)",
        "DELETE FROM invite_scan WHERE calendar_id = ?1",
        "DELETE FROM events WHERE calendar_id = ?1",
        // After the events: the 0011 delete trigger just recorded every one
        // of them as "cancelled", and a calendar that went is not a hundred
        // cancelled meetings.
        "DELETE FROM event_changes WHERE calendar_id = ?1",
        "DELETE FROM tasks WHERE calendar_id = ?1",
        "DELETE FROM sync_state WHERE calendar_id = ?1",
    ] {
        sqlx::query(sql).bind(calendar_id).execute(&mut *tx).await?;
    }
    Ok(())
}

/// The settings that name calendars by row id. Here and not beside the other
/// keys (`settings.rs`) because [`fold_calendar`] has to rewrite them.
pub const DEFAULT_CALENDAR_KEY: &str = "default_calendar_id";
pub const CALENDAR_GROUPS_KEY: &str = "calendar_groups";

/// Folds calendar `from` into `into` and deletes it: two rows that turned out
/// to be one collection (#260), inside the caller's transaction.
///
/// What the user chose on either row outlives the fold:
/// - **Shown if either was.** Someone seeing every event twice hides or
///   removes one of the two, and which one says nothing about wanting the
///   calendar gone. A removed row's `selected` does not count; `into` must
///   not be a removed row when `from` is a synced one.
/// - The name and colour given here are `into`'s, or `from`'s where `into`
///   has none.
/// - The default calendar, the saved groups, the acknowledged declines and
///   the hidden events that named `from` name `into`.
///
/// `from`'s events and tasks are dropped, not moved: `into` holds its own
/// copy of the same ones, or is about to fetch it.
pub async fn fold_calendar(tx: &mut sqlx::SqliteConnection, from: i64, into: i64) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE calendars SET
            selected = MAX(calendars.selected, twin.selected * twin.sync_enabled),
            label_override = COALESCE(calendars.label_override, twin.label_override),
            color_override = COALESCE(calendars.color_override, twin.color_override)
         FROM (SELECT selected, sync_enabled, label_override, color_override
                 FROM calendars WHERE id = ?1) AS twin
         WHERE calendars.id = ?2",
    )
    .bind(from)
    .bind(into)
    .execute(&mut *tx)
    .await?;
    for table in ["dismissed_declines", "hidden_events"] {
        sqlx::query(&format!("UPDATE OR IGNORE {table} SET calendar_id = ?2 WHERE calendar_id = ?1"))
            .bind(from)
            .bind(into)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("UPDATE settings SET value = ?3 WHERE key = ?1 AND value = ?2")
        .bind(DEFAULT_CALENDAR_KEY)
        .bind(from.to_string())
        .bind(into.to_string())
        .execute(&mut *tx)
        .await?;

    rewrite_groups(tx, from, Some(into)).await?;

    delete_calendar_in(tx, from).await?;
    Ok(())
}

/// Makes the saved groups name calendar `into` where they named `from`, or
/// nothing there when `into` is `None`.
async fn rewrite_groups(tx: &mut sqlx::SqliteConnection, from: i64, into: Option<i64>) -> anyhow::Result<()> {
    let groups: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?1")
        .bind(CALENDAR_GROUPS_KEY)
        .fetch_optional(&mut *tx)
        .await?;
    if let Some(rewritten) = groups.and_then(|g| groups_renaming(&g, from, into)) {
        sqlx::query("UPDATE settings SET value = ?2 WHERE key = ?1")
            .bind(CALENDAR_GROUPS_KEY)
            .bind(rewritten)
            .execute(&mut *tx)
            .await?;
    }
    Ok(())
}

/// The saved groups with calendar `from` named as `into` (or left out), each
/// id once and in order, as `settings.rs` stores them. `None` when no group
/// names `from`, or the row is not what it would have written: then it is not
/// ours to touch.
fn groups_renaming(stored: &str, from: i64, into: Option<i64>) -> Option<String> {
    let mut groups: Vec<serde_json::Value> = serde_json::from_str(stored).ok()?;
    let mut renamed = false;
    for group in &mut groups {
        let ids = group.get_mut("calendarIds")?;
        let mut now: Vec<i64> = serde_json::from_value(ids.clone()).ok()?;
        if !now.contains(&from) {
            continue;
        }
        now.retain(|id| *id != from);
        now.extend(into);
        now.sort_unstable();
        now.dedup();
        *ids = now.into();
        renamed = true;
    }
    renamed.then(|| serde_json::to_string(&groups).ok()).flatten()
}

#[cfg(test)]
mod cascade_tests {
    use super::*;

    /// Folding carries over what was said about the row that goes: the name
    /// and colour the kept one lacks, the default calendar, the groups, the
    /// declines already acknowledged and the events hidden. The neighbour's
    /// are not touched.
    #[tokio::test]
    async fn folding_a_calendar_carries_the_choices_made_on_it() {
        let pool = crate::connect_memory().await.unwrap();
        sqlx::query(
            "INSERT INTO accounts (google_sub, email, created_at, provider)
             VALUES ('caldav:x', 'x@x', 0, 'caldav')",
        )
        .execute(&pool).await.unwrap();
        for (id, label, color) in [(1, Some("Mine"), None), (2, Some("Twin"), Some("#123456")), (3, None, None)] {
            sqlx::query(
                "INSERT INTO calendars (id, account_id, google_id, summary, timezone, access_role,
                                        label_override, color_override)
                 VALUES (?1, 1, 'cal-' || ?1, 'Cal', 'UTC', 'owner', ?2, ?3)",
            )
            .bind(id).bind(label).bind(color)
            .execute(&pool).await.unwrap();
        }
        for (key, value) in [
            (DEFAULT_CALENDAR_KEY, "2"),
            (CALENDAR_GROUPS_KEY,
             r#"[{"name":"Both","calendarIds":[1,2,3]},{"name":"Twin","calendarIds":[2,3]},{"name":"Other","calendarIds":[3]}]"#),
        ] {
            sqlx::query("INSERT INTO settings (key, value) VALUES (?1, ?2)")
                .bind(key).bind(value)
                .execute(&pool).await.unwrap();
        }
        for cal in [1, 2] {
            sqlx::query("INSERT INTO dismissed_declines VALUES (?1, 'both', 'g@x', 0)")
                .bind(cal)
                .execute(&pool).await.unwrap();
        }
        sqlx::query("INSERT INTO dismissed_declines VALUES (2, 'twin', 'g@x', 0)")
            .execute(&pool).await.unwrap();
        // Hidden on both rows, on the one that goes only, and on a neighbour.
        for (cal, gid, at) in [(1, "both", 10), (2, "both", 20), (2, "twin", 30), (3, "other", 40)] {
            sqlx::query("INSERT INTO hidden_events (calendar_id, gid, hidden_at_ms) VALUES (?1, ?2, ?3)")
                .bind(cal).bind(gid).bind(at)
                .execute(&pool).await.unwrap();
        }

        let mut tx = pool.begin().await.unwrap();
        fold_calendar(&mut tx, 2, 1).await.unwrap();
        tx.commit().await.unwrap();

        let rows: Vec<(i64, Option<String>, Option<String>)> =
            sqlx::query_as("SELECT id, label_override, color_override FROM calendars ORDER BY id")
                .fetch_all(&pool).await.unwrap();
        assert_eq!(rows, vec![(1, Some("Mine".into()), Some("#123456".into())), (3, None, None)]);
        let setting = |key: &'static str| {
            let pool = &pool;
            async move {
                sqlx::query_scalar::<_, String>("SELECT value FROM settings WHERE key = ?1")
                    .bind(key).fetch_one(pool).await.unwrap()
            }
        };
        assert_eq!(setting(DEFAULT_CALENDAR_KEY).await, "1");
        let groups: serde_json::Value = serde_json::from_str(&setting(CALENDAR_GROUPS_KEY).await).unwrap();
        assert_eq!(groups, serde_json::json!([
            {"name": "Both", "calendarIds": [1, 3]},
            {"name": "Twin", "calendarIds": [1, 3]},
            {"name": "Other", "calendarIds": [3]},
        ]));
        let declines: Vec<String> =
            sqlx::query_scalar("SELECT gid FROM dismissed_declines WHERE calendar_id = 1 ORDER BY gid")
                .fetch_all(&pool).await.unwrap();
        assert_eq!(declines, ["both", "twin"]);
        let hidden: Vec<(i64, String, i64)> =
            sqlx::query_as("SELECT calendar_id, gid, hidden_at_ms FROM hidden_events ORDER BY calendar_id, gid")
                .fetch_all(&pool).await.unwrap();
        assert_eq!(hidden, [(1, "both".into(), 10), (1, "twin".into(), 30), (3, "other".into(), 40)]);
    }

    /// SQLite hands a deleted calendar's id to the next one added, when it
    /// was the highest. The default calendar and the groups forget it first,
    /// or they would name a calendar nobody chose.
    #[tokio::test]
    async fn a_deleted_calendars_id_means_nothing_to_the_settings_afterwards() {
        let pool = crate::connect_memory().await.unwrap();
        sqlx::query(
            "INSERT INTO accounts (google_sub, email, created_at, provider)
             VALUES ('caldav:x', 'x@x', 0, 'caldav')",
        )
        .execute(&pool).await.unwrap();
        let add = |url: &'static str| {
            let pool = &pool;
            async move {
                sqlx::query_scalar::<_, i64>(
                    "INSERT INTO calendars (account_id, google_id, summary, timezone, access_role)
                     VALUES (1, ?1, 'Cal', 'UTC', 'owner') RETURNING id",
                )
                .bind(url).fetch_one(pool).await.unwrap()
            }
        };
        let kept = add("kept").await;
        let gone = add("gone").await;
        sqlx::query("INSERT INTO settings (key, value) VALUES (?1, ?2), (?3, ?4), ('week_view_days', ?2)")
            .bind(DEFAULT_CALENDAR_KEY).bind(gone.to_string())
            .bind(CALENDAR_GROUPS_KEY).bind(format!(r#"[{{"name":"Both","calendarIds":[{kept},{gone}]}}]"#))
            .execute(&pool).await.unwrap();

        // Deleting the other one leaves both settings as they are.
        let third = add("third").await;
        delete_calendar(&pool, third).await.unwrap();
        delete_calendar(&pool, gone).await.unwrap();

        assert_eq!(add("new").await, gone, "the id is given out again, which is the hazard");
        let settings: Vec<(String, String)> =
            sqlx::query_as("SELECT key, value FROM settings ORDER BY key").fetch_all(&pool).await.unwrap();
        assert_eq!(settings.len(), 2);
        assert_eq!(settings[0].0, CALENDAR_GROUPS_KEY);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&settings[0].1).unwrap(),
            serde_json::json!([{"name": "Both", "calendarIds": [kept]}]),
        );
        assert_eq!(settings[1], ("week_view_days".to_string(), gone.to_string()));
    }

    /// Groups this did not write are not ours to rewrite: no group naming the
    /// calendar, and a row that is not the stored shape, are both left as is.
    #[test]
    fn groups_that_do_not_name_the_calendar_are_left_alone() {
        assert_eq!(groups_renaming(r#"[{"name":"A","calendarIds":[3]}]"#, 2, Some(1)), None);
        assert_eq!(groups_renaming("not json", 2, Some(1)), None);
        assert_eq!(groups_renaming(r#"[{"name":"A"}]"#, 2, Some(1)), None);
    }

    /// `delete_calendar` takes one calendar and all it owned, ledgers
    /// included, and leaves its neighbour on the same account whole.
    #[tokio::test]
    async fn deleting_one_calendar_sweeps_it_and_nothing_beside_it() {
        let pool = crate::connect_memory().await.unwrap();
        sqlx::query(
            "INSERT INTO accounts (google_sub, email, created_at, provider)
             VALUES ('caldav:x', 'x@x', 0, 'caldav')",
        )
        .execute(&pool).await.unwrap();
        for (cal, url) in [(1, "gone"), (2, "kept")] {
            sqlx::query(
                "INSERT INTO calendars (id, account_id, google_id, summary, timezone, access_role, supports_tasks)
                 VALUES (?1, 1, ?2, 'Cal', 'UTC', 'owner', 1)",
            )
            .bind(cal).bind(url)
            .execute(&pool).await.unwrap();
            sqlx::query(
                "INSERT INTO events (id, calendar_id, google_id, start_utc, end_utc, start_tz, end_tz, updated_at)
                 VALUES (?1, ?1, 'ev', 0, 1, 'UTC', 'UTC', 0)",
            )
            .bind(cal)
            .execute(&pool).await.unwrap();
            sqlx::query("INSERT INTO tasks (calendar_id, uid, updated_at) VALUES (?1, 't', 0)")
                .bind(cal).execute(&pool).await.unwrap();
            sqlx::query(
                "INSERT INTO sync_state (calendar_id, sync_token, window_start, window_end)
                 VALUES (?1, 'ctag', 0, 1)",
            )
            .bind(cal).execute(&pool).await.unwrap();
            sqlx::query(
                "INSERT INTO fired_reminders (event_id, occurrence_ms, minutes, occurrence_end_ms, fired_at_ms)
                 VALUES (?1, 0, 5, 1, 0)",
            )
            .bind(cal).execute(&pool).await.unwrap();
            sqlx::query("INSERT INTO invite_notices (event_id, noticed_at_ms, posted) VALUES (?1, 0, 1)")
                .bind(cal).execute(&pool).await.unwrap();
            sqlx::query("INSERT INTO invite_scan (calendar_id, seeded_at_ms) VALUES (?1, 0)")
                .bind(cal).execute(&pool).await.unwrap();
        }

        assert_eq!(delete_calendar(&pool, 1).await.unwrap(), 1);
        for (table, key) in [("calendars", "id"), ("events", "calendar_id"), ("tasks", "calendar_id"),
                             ("sync_state", "calendar_id"), ("fired_reminders", "event_id"),
                             ("invite_notices", "event_id"), ("invite_scan", "calendar_id"),
                             ("event_changes", "calendar_id")] {
            let gone: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM {table} WHERE {key} = 1"))
                .fetch_one(&pool).await.unwrap();
            assert_eq!(gone, 0, "{table} still holds the deleted calendar's row");
        }
        for (table, key) in [("calendars", "id"), ("events", "calendar_id"), ("tasks", "calendar_id"),
                             ("sync_state", "calendar_id"), ("fired_reminders", "event_id"),
                             ("invite_notices", "event_id"), ("invite_scan", "calendar_id")] {
            let kept: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM {table} WHERE {key} = 2"))
                .fetch_one(&pool).await.unwrap();
            assert_eq!(kept, 1, "{table} lost the neighbouring calendar's row");
        }
        let accounts: i64 = sqlx::query_scalar("SELECT count(*) FROM accounts")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(accounts, 1, "the account outlives its calendar");
        assert_eq!(delete_calendar(&pool, 1).await.unwrap(), 0, "second delete finds nothing");
    }

    #[tokio::test]
    async fn deleting_an_account_cascades_through_everything_it_owned() {
        let pool = crate::connect_memory().await.unwrap();
        sqlx::query(
            "INSERT INTO accounts (google_sub, email, created_at, provider)
             VALUES ('caldav:x', 'x@x', 0, 'caldav')",
        )
        .execute(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO calendars (account_id, google_id, summary, timezone, access_role, supports_tasks)
             VALUES (1, 'url', 'Cal', 'UTC', 'owner', 1)",
        )
        .execute(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO events (calendar_id, google_id, start_utc, end_utc, start_tz, end_tz, updated_at)
             VALUES (1, 'ev', 0, 1, 'UTC', 'UTC', 0)",
        )
        .execute(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO tasks (calendar_id, uid, updated_at) VALUES (1, 't', 0)",
        )
        .execute(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO sync_state (calendar_id, sync_token, window_start, window_end)
             VALUES (1, 'ctag', 0, 1)",
        )
        .execute(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO fired_reminders (event_id, occurrence_ms, minutes, occurrence_end_ms, fired_at_ms)
             VALUES (1, 0, 5, 1, 0)",
        )
        .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO invite_notices (event_id, noticed_at_ms, posted) VALUES (1, 0, 1)")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO invite_scan (calendar_id, seeded_at_ms) VALUES (1, 0)")
            .execute(&pool).await.unwrap();

        // An event the cascade will delete — whatever 0011's delete trigger
        // records about it, the sweep must take back out.
        assert_eq!(delete_account(&pool, 1).await.unwrap(), 1);
        for table in ["accounts", "calendars", "events", "tasks", "sync_state", "fired_reminders",
                      "invite_notices", "invite_scan", "event_changes"] {
            let n: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM {table}"))
                .fetch_one(&pool).await.unwrap();
            assert_eq!(n, 0, "{table} should be empty after the cascade");
        }
        assert_eq!(delete_account(&pool, 1).await.unwrap(), 0, "second delete finds nothing");
    }
}
