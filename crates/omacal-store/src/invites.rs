//! The invitation ledger: which unanswered invitations exist that have not
//! been announced, and which calendars have had their pre-existing backlog
//! seeded so it never gets announced at all.
//!
//! Policy lives with the caller (`src-tauri`'s invite pass): this module only
//! answers the two questions a pass asks — "what is new?" and "is this
//! calendar's history already swallowed?" — and records the answers it is
//! told. See 0008_invite_notices.sql for why there is no prune here.

use crate::events::Attendee;
use sqlx::{Row, SqlitePool};

/// One unanswered invitation the pass has not yet dealt with, carrying
/// everything the notification and its Accept action need — nothing here
/// requires a second read at posting time.
#[derive(Debug, Clone, PartialEq)]
pub struct InviteCandidate {
    pub event_id: i64,
    pub calendar_id: i64,
    pub summary: Option<String>,
    pub start_utc: i64,
    pub is_all_day: bool,
    pub organizer_email: Option<String>,
    /// The owning calendar's zone — what an all-day date resolves against.
    pub calendar_timezone: String,
    /// Hidden calendars (`selected = 0`) stay in the result on purpose: the
    /// caller skips them *without recording them*, so an invitation that is
    /// still unanswered when the calendar is shown again gets announced then
    /// rather than never.
    pub calendar_selected: bool,
    /// The owning account's provider — `google` | `caldav` | `webcal` | `local`.
    /// Only Google can send an RSVP; every other provider lists buttonless.
    pub provider: String,
    pub access_role: String,
    pub attendees: Vec<Attendee>,
    /// The colour the calendar draws in — override first, Google's second,
    /// the same `COALESCE` the event queries use.
    pub color_hex: Option<String>,
    pub end_utc: i64,
    /// The occurrence the invitation is next about — what the tray jumps to
    /// (#247). For a one-off, the event itself. For a series, the first
    /// occurrence ending after `now`, from its rule or a moved exception,
    /// **not** the master's own start, which for a weekly meeting created in
    /// 2023 is in 2023 and whose popover's "This event" would answer for it.
    /// `None` only when the rule cannot be read (the row stays listed; see
    /// [`series_next_occurrence`]).
    pub next: Option<NextOccurrence>,
}

/// One occurrence of an invitation: which row it is and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NextOccurrence {
    /// The master's own id for a slot its rule generates; an exception's id
    /// for a slot that was moved — the row the grid draws, and the one whose
    /// popover answers for that occurrence.
    pub event_id: i64,
    pub start_utc: i64,
    pub end_utc: i64,
}

/// What [`series_next_occurrence`] found ahead of `now`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ahead {
    /// Nothing left: the series is over and leaves the lists (#238).
    Gone,
    At(NextOccurrence),
    /// Something may be left, but OmaCal cannot say when: an unreadable rule,
    /// or more overridden slots than the expansion's cap. Listed (#238
    /// review), with no occurrence to jump to.
    Unknown,
}

/// A recurring master row, as [`series_next_occurrence`] reads it: the
/// invitation readers and the change ledger (`changes.rs`) select it under
/// different column names, so each hands over its own.
pub(crate) struct SeriesMaster<'a> {
    pub id: i64,
    pub calendar_id: i64,
    pub gid: &'a str,
    pub start_utc: i64,
    pub end_utc: i64,
    pub start_tz: &'a str,
    pub calendar_tz: &'a str,
    pub is_all_day: bool,
    pub rule: &'a str,
}

/// How far ahead a recurring master is checked for a remaining occurrence
/// (#238): ten calendar years (leap days included).
const SERIES_HORIZON_MS: i64 = 10 * 366 * 24 * 3_600_000;

/// The first occurrence of a recurring master ending after `now_ms`, either
/// from its own rule (skipping slots replaced by a cancelled or moved
/// exception) or a non-cancelled exception row, whichever starts first.
/// [`Ahead::Gone`] is what takes an ended series off both lists (#238).
pub(crate) async fn series_next_occurrence(
    pool: &SqlitePool,
    master: &SeriesMaster<'_>,
    now_ms: i64,
) -> anyhow::Result<Ahead> {
    let &SeriesMaster {
        id: master_id,
        calendar_id,
        gid: master_gid,
        start_utc,
        end_utc,
        start_tz,
        calendar_tz,
        is_all_day,
        rule,
    } = master;

    let exceptions: Vec<(i64, String, i64, i64, Option<i64>)> = sqlx::query_as(
        "SELECT id, status, start_utc, end_utc, original_start_utc FROM events
          WHERE calendar_id = ?1 AND recurring_event_id = ?2",
    )
    .bind(calendar_id)
    .bind(master_gid)
    .fetch_all(pool)
    .await?;

    // A moved occurrence still ahead is a real one, wherever it was moved to.
    let next_exception = exceptions
        .iter()
        .filter(|(_, status, _, exc_end, _)| status != "cancelled" && *exc_end > now_ms)
        .map(|&(id, _, s, e, _)| NextOccurrence { event_id: id, start_utc: s, end_utc: e })
        .min_by_key(|n| n.start_utc);
    // The earlier of the rule's next slot and the next moved occurrence.
    let earliest = |from_rule: Option<NextOccurrence>| -> Option<NextOccurrence> {
        match (from_rule, next_exception) {
            (Some(a), Some(b)) => Some(if b.start_utc < a.start_utc { b } else { a }),
            (a, b) => a.or(b),
        }
    };

    let lines: Vec<String> = rule
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect();
    if lines.is_empty() {
        let own = (end_utc > now_ms)
            .then_some(NextOccurrence { event_id: master_id, start_utc, end_utc });
        return Ok(earliest(own).map_or(Ahead::Gone, Ahead::At));
    }

    // Every exception's original slot is the exception's to answer for:
    // cancelled, it is gone; moved, it happens where `next_exception` saw it.
    let overridden: std::collections::HashSet<i64> = exceptions
        .iter()
        .filter_map(|(_, _, _, _, orig)| *orig)
        .collect();

    // `+ 2` rather than `1`: `rrule`'s `after(now - duration)` inside `expand`
    // is inclusive, so at the exact end of an occurrence (or in the first hour
    // after midnight when an all-day master fell on a 25-hour fall-back day)
    // the first generated date is the occurrence that just ended, which
    // `expand`'s `end_ms > now_ms` filter then drops. With that many slots at
    // most `overridden.len()` can be overridden, so one is always left to
    // name unless the cap below cuts in.
    let limit = overridden.len().saturating_add(2).min(256) as u16;
    let to_ms = now_ms.saturating_add(SERIES_HORIZON_MS);
    let duration_ms = (end_utc - start_utc).max(0);

    for tz in [start_tz, calendar_tz, "UTC"] {
        let series = omacal_core::recur::Series {
            dtstart_ms: start_utc,
            dtstart_tz: tz,
            duration_ms,
            is_all_day,
            recurrence: &lines,
        };
        match omacal_core::recur::expand(&series, now_ms, to_ms, limit) {
            Ok(expanded) => {
                let from_rule = expanded
                    .intervals
                    .iter()
                    .filter(|iv| !overridden.contains(&iv.start_ms))
                    .min_by_key(|iv| iv.start_ms)
                    .map(|iv| NextOccurrence {
                        event_id: master_id,
                        start_utc: iv.start_ms,
                        end_utc: iv.end_ms,
                    });
                return Ok(match earliest(from_rule) {
                    Some(next) => Ahead::At(next),
                    None if expanded.truncated => Ahead::Unknown,
                    None => Ahead::Gone,
                });
            }
            Err(omacal_core::recur::RecurError::UnknownTimeZone(_)) => continue,
            // A rule OmaCal cannot read keeps the invitation: hiding a request
            // is worse than one row too many, and the row's x can hide it.
            Err(_) => return Ok(Ahead::Unknown),
        }
    }
    Ok(earliest(None).map_or(Ahead::Gone, Ahead::At))
}

/// The query both readers below share; `extra_clause` is the one line they
/// differ by. "Invitation" means: the user's own attendee row says
/// `needsAction`, on a non-cancelled master row (an exception inherits its
/// series' answer — surfacing it separately would ring twice for one
/// meeting), on a calendar that is still syncing. Past events are skipped,
/// including repeating series whose rule and exceptions have no occurrence
/// left after `now_ms` (#238).
async fn invites_where(
    pool: &SqlitePool,
    now_ms: i64,
    extra_clause: &str,
) -> anyhow::Result<Vec<InviteCandidate>> {
    let sql = invites_sql(extra_clause);
    let rows = sqlx::query(&sql).bind(now_ms).fetch_all(pool).await?;
    invites_from_rows(pool, &rows, now_ms).await
}

/// The invitation query's text, apart so its plan can be tested as it runs.
fn invites_sql(extra_clause: &str) -> String {
    format!(
        "SELECT e.id, e.calendar_id, e.google_id, e.summary, e.start_utc, e.end_utc,
                e.start_tz, e.is_all_day, e.recurrence,
                e.organizer_email, e.attendees_json,
                c.timezone, c.selected, c.access_role, a.provider,
                COALESCE(c.color_override, c.color_hex) AS color_hex
           FROM events e
           JOIN calendars c ON c.id = e.calendar_id
           JOIN accounts a ON a.id = c.account_id
          WHERE e.self_response = 'needsAction'
            AND e.status != 'cancelled'
            AND e.recurring_event_id IS NULL
            AND (e.end_utc > ?1 OR e.recurrence IS NOT NULL)
            AND c.sync_enabled = 1
            -- Never a meeting the user organizes, whatever their own
            -- attendee row says: an event created with the creator in its
            -- guest list (a paste did this, 2026-08-20) comes back from
            -- Google with a needsAction self row, and announcing it invites
            -- the user to their own meeting. Same identity rule as
            -- `declines.rs` (`is_users_own`): the account's address, or on
            -- Google the calendar's own, whose google_id is the address.
            AND (e.organizer_email IS NULL
                 OR (LOWER(e.organizer_email) != LOWER(a.email)
                     AND LOWER(e.organizer_email) != LOWER(c.google_id)))
            -- Nor one the user hid (0023): hiding it was the answer to
            -- how to be rid of it without replying.
            AND {not_hidden}
            {extra_clause}
          ORDER BY e.start_utc, e.id",
        not_hidden = crate::hidden::NOT_HIDDEN,
    )
}

async fn invites_from_rows(
    pool: &SqlitePool,
    rows: &[sqlx::sqlite::SqliteRow],
    now_ms: i64,
) -> anyhow::Result<Vec<InviteCandidate>> {
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let next = match row.get::<Option<String>, _>("recurrence") {
            Some(rule) => {
                let master = SeriesMaster {
                    id: row.get("id"),
                    calendar_id: row.get("calendar_id"),
                    gid: row.get("google_id"),
                    start_utc: row.get("start_utc"),
                    end_utc: row.get("end_utc"),
                    start_tz: row.get("start_tz"),
                    calendar_tz: row.get("timezone"),
                    is_all_day: row.get::<i64, _>("is_all_day") != 0,
                    rule: &rule,
                };
                match series_next_occurrence(pool, &master, now_ms).await? {
                    Ahead::Gone => continue,
                    Ahead::At(next) => Some(next),
                    Ahead::Unknown => None,
                }
            }
            None => Some(NextOccurrence {
                event_id: row.get("id"),
                start_utc: row.get("start_utc"),
                end_utc: row.get("end_utc"),
            }),
        };
        out.push(InviteCandidate {
            event_id: row.get("id"),
            calendar_id: row.get("calendar_id"),
            summary: row.get("summary"),
            start_utc: row.get("start_utc"),
            end_utc: row.get("end_utc"),
            is_all_day: row.get::<i64, _>("is_all_day") != 0,
            organizer_email: row.get("organizer_email"),
            calendar_timezone: row.get("timezone"),
            calendar_selected: row.get::<i64, _>("selected") != 0,
            provider: row.get("provider"),
            access_role: row.get("access_role"),
            attendees: row
                .get::<Option<String>, _>("attendees_json")
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default(),
            color_hex: row.get("color_hex"),
            next,
        });
    }
    Ok(out)
}

/// Every unanswered invitation not yet in `invite_notices`, oldest start
/// first — what the announcement pass consumes. Hidden calendars stay in the
/// result on purpose; see [`InviteCandidate::calendar_selected`].
pub async fn unanswered_invites(
    pool: &SqlitePool,
    now_ms: i64,
) -> anyhow::Result<Vec<InviteCandidate>> {
    invites_where(pool, now_ms, "AND e.id NOT IN (SELECT event_id FROM invite_notices)").await
}

/// Every unanswered invitation on a *shown* calendar, announced or not —
/// what the app's own invitation tray lists. The ledger deliberately plays
/// no part: it records what was said out loud, and a missed notification is
/// precisely the case this list exists for (2026-08-17, after the first
/// live click test's toast evaporated unseen).
pub async fn pending_invites(
    pool: &SqlitePool,
    now_ms: i64,
) -> anyhow::Result<Vec<InviteCandidate>> {
    invites_where(
        pool,
        now_ms,
        "AND c.selected = 1 AND e.id NOT IN (SELECT event_id FROM dismissed_invites)",
    )
    .await
}

/// Hides one invitation from the tray without sending a reply (#238).
/// Idempotent, and a no-op if the event was already deleted by sync.
pub async fn dismiss_invite(
    pool: &SqlitePool,
    event_id: i64,
    now_ms: i64,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO dismissed_invites (event_id, dismissed_at_ms)
         SELECT id, ?2 FROM events WHERE id = ?1
         ON CONFLICT (event_id) DO NOTHING",
    )
    .bind(event_id)
    .bind(now_ms)
    .execute(pool)
    .await?;
    Ok(())
}

/// Syncing calendars whose backlog has not been seeded yet — each one's
/// current candidates must be recorded without being announced.
pub async fn unseeded_calendars(pool: &SqlitePool) -> anyhow::Result<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM calendars
          WHERE sync_enabled = 1
            AND id NOT IN (SELECT calendar_id FROM invite_scan)
          ORDER BY id",
    )
    .fetch_all(pool)
    .await?)
}

/// Records that one invitation has been dealt with — `posted` says whether a
/// notification actually went out or the row was seeded silently. Idempotent,
/// so a pass that crashes between posting and recording can run again without
/// failing on the half-written row (it will re-post once; the other order
/// would swallow the invitation forever).
pub async fn record_invite_notice(
    pool: &SqlitePool,
    event_id: i64,
    posted: bool,
    now_ms: i64,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO invite_notices (event_id, noticed_at_ms, posted)
         VALUES (?1, ?2, ?3)
         ON CONFLICT (event_id) DO NOTHING",
    )
    .bind(event_id)
    .bind(now_ms)
    .bind(posted as i64)
    .execute(pool)
    .await?;
    Ok(())
}

/// Marks one calendar's backlog as seeded, after its rows are in the ledger.
pub async fn mark_invites_seeded(
    pool: &SqlitePool,
    calendar_id: i64,
    now_ms: i64,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO invite_scan (calendar_id, seeded_at_ms)
         VALUES (?1, ?2)
         ON CONFLICT (calendar_id) DO NOTHING",
    )
    .bind(calendar_id)
    .bind(now_ms)
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{connect_memory, upsert_event, StoredEvent};

    const NOW: i64 = 1_786_352_400_000;
    const HOUR: i64 = 3_600_000;

    /// The tray's read, as it runs, starts from the unanswered rows through
    /// their own index (migration 0022). Without `ANALYZE`, as real installs
    /// run: statistics from this near-empty fixture would steer the planner
    /// somewhere no install goes.
    #[tokio::test]
    async fn the_invitation_query_starts_from_its_index() {
        let pool = seeded_pool().await;
        for clause in ["AND c.selected = 1 AND e.id NOT IN (SELECT event_id FROM dismissed_invites)",
                       "AND e.id NOT IN (SELECT event_id FROM invite_notices)"] {
            let plan: Vec<String> = sqlx::query(&format!("EXPLAIN QUERY PLAN {}", invites_sql(clause)))
                .bind(0_i64).fetch_all(&pool).await.unwrap()
                .iter().map(|r| r.get::<String, _>("detail")).collect();
            assert!(plan.iter().any(|d| d.contains("idx_events_needs_action")), "{plan:?}");
        }
    }

    async fn seeded_pool() -> SqlitePool {
        let pool = connect_memory().await.unwrap();
        sqlx::query(
            "INSERT INTO accounts (google_sub, email, created_at, provider)
             VALUES ('s', 'me@x.com', 0, 'google')",
        )
        .execute(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO calendars (account_id, google_id, summary, timezone, access_role)
             VALUES (1, 'primary', 'Work', 'Europe/Sofia', 'owner')",
        )
        .execute(&pool).await.unwrap();
        pool
    }

    /// The user's own CalDAV meeting, with the user on its guest list, is not
    /// an invitation to it. The calendar id cannot say so on CalDAV (it is a
    /// URL), so the account's address does, case aside.
    #[tokio::test]
    async fn the_users_own_caldav_meeting_is_not_an_invitation() {
        let pool = seeded_pool().await;
        sqlx::query(
            "INSERT INTO accounts (google_sub, email, created_at, provider)
             VALUES ('caldav:me@icloud.com', 'me@icloud.com', 0, 'caldav')",
        )
        .execute(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO calendars (account_id, google_id, summary, timezone, access_role)
             VALUES (2, 'https://caldav.example.com/me/home/', 'Home', 'Europe/Sofia', 'owner')",
        )
        .execute(&pool).await.unwrap();
        let mut own = event("own", NOW + HOUR);
        own.calendar_id = 2;
        own.self_response = Some("needsAction".into());
        own.organizer_email = Some("Me@iCloud.com".into());
        upsert_event(&pool, &own).await.unwrap();

        assert!(pending_invites(&pool, NOW).await.unwrap().is_empty());
    }

    fn event(gid: &str, start: i64) -> StoredEvent {
        StoredEvent {
            id: 0,
            calendar_id: 1,
            google_id: gid.into(),
            summary: Some("Planning".into()),
            location: None,
            start_utc: start,
            end_utc: start + HOUR,
            start_tz: "Europe/Sofia".into(),
            end_tz: "Europe/Sofia".into(),
            is_all_day: false,
            recurrence: None,
            recurring_event_id: None,
            original_start_utc: None,
            status: "confirmed".into(),
            self_response: Some("needsAction".into()),
            conference_uri: None,
            color_hex: None,
            calendar_timezone: "Europe/Sofia".into(),
            description: None,
            etag: None,
            sequence: 0,
            organizer_email: Some("ana@x.com".into()),
            guests_can_modify: false,
            transparency: "opaque".into(), visibility: "default".into(),
            attendees: vec![Attendee {
                email: "me@x.com".into(),
                display_name: None,
                response_status: "needsAction".into(),
                optional: false,
                is_self: true,
                comment: None,
                additional_guests: 0,
            }],
            reminders: Default::default(),
            calendar_default_reminders: Vec::new(),
        }
    }

    #[tokio::test]
    async fn an_unanswered_future_invite_is_a_candidate_once() {
        let pool = seeded_pool().await;
        let id = upsert_event(&pool, &event("inv-1", NOW + HOUR)).await.unwrap();

        let found = unanswered_invites(&pool, NOW).await.unwrap();
        assert_eq!(found.len(), 1);
        let c = &found[0];
        assert_eq!(c.event_id, id);
        assert_eq!(c.summary.as_deref(), Some("Planning"));
        assert_eq!(c.provider, "google");
        assert_eq!(c.access_role, "owner");
        assert!(c.calendar_selected);
        assert!(c.attendees.iter().any(|a| a.is_self));

        record_invite_notice(&pool, id, true, NOW).await.unwrap();
        assert!(unanswered_invites(&pool, NOW).await.unwrap().is_empty(),
                "a noticed invitation must never come back");
    }

    #[tokio::test]
    async fn a_meeting_the_user_organizes_is_never_an_invitation() {
        // Whatever the self row says: an event created with its creator in
        // the guest list (a paste did this, 2026-08-20) comes back from
        // Google carrying a needsAction self row on a meeting the user
        // organizes, and the pass rang for it — an invitation to their own
        // copy. The organizer's copy lives on the organizer's calendar, so
        // `organizer_email = c.google_id` is the identity, the same rule
        // `declines.rs` reads "my meeting" by.
        let pool = seeded_pool().await;
        sqlx::query("UPDATE calendars SET google_id = 'me@x.com' WHERE id = 1")
            .execute(&pool).await.unwrap();

        let mut own = event("own-1", NOW + HOUR);
        own.organizer_email = Some("me@x.com".into());
        upsert_event(&pool, &own).await.unwrap();
        assert!(unanswered_invites(&pool, NOW).await.unwrap().is_empty(),
                "an event the user organizes must never ring as an invitation");

        // The control, or the clause proves nothing: the same shape with
        // somebody else's name on it is still a candidate.
        upsert_event(&pool, &event("inv-2", NOW + HOUR)).await.unwrap();
        assert_eq!(unanswered_invites(&pool, NOW).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn answered_past_cancelled_and_exception_rows_are_not_candidates() {
        let pool = seeded_pool().await;

        let mut answered = event("answered", NOW + HOUR);
        answered.self_response = Some("accepted".into());
        upsert_event(&pool, &answered).await.unwrap();

        let mut solo = event("solo", NOW + HOUR);
        solo.self_response = None; // no guests at all
        upsert_event(&pool, &solo).await.unwrap();

        upsert_event(&pool, &event("gone-by", NOW - 2 * HOUR)).await.unwrap();

        let mut cancelled = event("cancelled", NOW + HOUR);
        cancelled.status = "cancelled".into();
        upsert_event(&pool, &cancelled).await.unwrap();

        let mut exception = event("series_x", NOW + HOUR);
        exception.recurring_event_id = Some("series".into());
        upsert_event(&pool, &exception).await.unwrap();

        assert!(unanswered_invites(&pool, NOW).await.unwrap().is_empty());
    }

    /// A recurring master's `end_utc` is its first occurrence's end, which
    /// may be long past while the series is still very much alive.
    #[tokio::test]
    async fn a_recurring_master_stays_a_candidate_past_its_first_occurrence() {
        let pool = seeded_pool().await;
        let mut series = event("series", NOW - 24 * HOUR);
        series.recurrence = Some("RRULE:FREQ=WEEKLY".into());
        upsert_event(&pool, &series).await.unwrap();

        assert_eq!(unanswered_invites(&pool, NOW).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_hidden_calendars_invite_is_reported_as_such() {
        let pool = seeded_pool().await;
        upsert_event(&pool, &event("inv-1", NOW + HOUR)).await.unwrap();
        sqlx::query("UPDATE calendars SET selected = 0 WHERE id = 1")
            .execute(&pool).await.unwrap();

        let found = unanswered_invites(&pool, NOW).await.unwrap();
        assert_eq!(found.len(), 1, "hidden is the caller's decision, not this query's");
        assert!(!found[0].calendar_selected);
    }

    #[tokio::test]
    async fn a_disabled_calendars_invite_is_no_candidate() {
        let pool = seeded_pool().await;
        upsert_event(&pool, &event("inv-1", NOW + HOUR)).await.unwrap();
        sqlx::query("UPDATE calendars SET sync_enabled = 0 WHERE id = 1")
            .execute(&pool).await.unwrap();

        assert!(unanswered_invites(&pool, NOW).await.unwrap().is_empty());
    }

    /// The tray's list and the announcer's worklist part ways on exactly two
    /// clauses, both asserted here: the ledger silences the announcer but
    /// never the tray, and hiding a calendar empties the tray but leaves the
    /// announcer's (deliberately broader) view intact.
    #[tokio::test]
    async fn the_tray_ignores_the_ledger_and_honours_hiding() {
        let pool = seeded_pool().await;
        let id = upsert_event(&pool, &event("inv-1", NOW + HOUR)).await.unwrap();

        record_invite_notice(&pool, id, true, NOW).await.unwrap();
        assert!(unanswered_invites(&pool, NOW).await.unwrap().is_empty(),
                "announced once means announced");
        let pending = pending_invites(&pool, NOW).await.unwrap();
        assert_eq!(pending.len(), 1, "still unanswered, so still in the tray");
        assert_eq!(pending[0].end_utc, NOW + 2 * HOUR);
        assert!(pending[0].color_hex.is_none(), "no colour seeded on this calendar");

        sqlx::query("UPDATE calendars SET selected = 0 WHERE id = 1")
            .execute(&pool).await.unwrap();
        assert!(pending_invites(&pool, NOW).await.unwrap().is_empty(),
                "a hidden calendar is muted in the app too");
        assert_eq!(unanswered_invites(&pool, NOW).await.unwrap().len(), 0,
                   "(ledgered either way)");
    }

    /// The field failure of 2026-08-17, reproduced: delete a noticed
    /// invitation, let SQLite hand its rowid to a brand-new one, and the
    /// stale notice must not silence it. The 0009 trigger is what passes
    /// this; before it, the new invitation simply never announced.
    #[tokio::test]
    async fn a_reused_rowid_does_not_inherit_the_old_events_notice() {
        let pool = seeded_pool().await;
        let id = upsert_event(&pool, &event("doomed", NOW + HOUR)).await.unwrap();
        record_invite_notice(&pool, id, true, NOW).await.unwrap();
        crate::delete_event(&pool, 1, "doomed").await.unwrap();

        let reused = upsert_event(&pool, &event("fresh-invite", NOW + 2 * HOUR)).await.unwrap();
        assert_eq!(reused, id, "the premise: SQLite reuses the freed rowid");
        let found = unanswered_invites(&pool, NOW).await.unwrap();
        assert_eq!(found.len(), 1, "a stale notice silenced a brand-new invitation");
        assert_eq!(found[0].summary.as_deref(), Some("Planning"));
    }

    /// The trigger walks every deletion path — `delete_series` included.
    #[tokio::test]
    async fn a_series_delete_takes_its_notices_with_it() {
        let pool = seeded_pool().await;
        let mut series = event("series", NOW + HOUR);
        series.recurrence = Some("RRULE:FREQ=WEEKLY".into());
        let id = upsert_event(&pool, &series).await.unwrap();
        record_invite_notice(&pool, id, true, NOW).await.unwrap();

        crate::delete_series(&pool, 1, "series").await.unwrap();
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM invite_notices")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(left, 0);
    }

    #[tokio::test]
    async fn seeding_is_once_per_calendar_and_idempotent() {
        let pool = seeded_pool().await;
        assert_eq!(unseeded_calendars(&pool).await.unwrap(), vec![1]);

        mark_invites_seeded(&pool, 1, NOW).await.unwrap();
        mark_invites_seeded(&pool, 1, NOW + 1).await.unwrap(); // no conflict error
        assert!(unseeded_calendars(&pool).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn recording_a_notice_twice_keeps_the_first() {
        let pool = seeded_pool().await;
        let id = upsert_event(&pool, &event("inv-1", NOW + HOUR)).await.unwrap();
        record_invite_notice(&pool, id, false, NOW).await.unwrap();
        record_invite_notice(&pool, id, true, NOW + 1).await.unwrap();

        let (at, posted): (i64, i64) = sqlx::query_as(
            "SELECT noticed_at_ms, posted FROM invite_notices WHERE event_id = ?1",
        )
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!((at, posted), (NOW, 0), "the first record stands");
    }

    /// #238: a repeating series whose `UNTIL` has passed or whose `COUNT` has
    /// run out leaves both `pending_invites` and `unanswered_invites`, unless a
    /// non-cancelled exception still ends after `now`; a series whose only
    /// remaining occurrence was cancelled leaves too, while an active series
    /// checked at the exact end of today's occurrence stays.
    /// #247: what the tray jumps to. A one-off is itself; a weekly series
    /// running for over a year is its *next* occurrence, not the master's
    /// own start (whose popover's "This event" would answer for 2025); a
    /// cancelled next slot is skipped to the week after; a moved one is the
    /// exception row, at the time it was moved to; an unreadable rule has no
    /// answer and says so rather than guessing.
    #[tokio::test]
    async fn each_invitation_names_its_next_occurrence() {
        let pool = seeded_pool().await;
        let day = 24 * HOUR;
        let week = 7 * day;
        let next_of = |list: &[InviteCandidate], id: i64| {
            list.iter().find(|c| c.event_id == id).expect("listed").next
        };

        let one_off = upsert_event(&pool, &event("one-off", NOW + 3 * HOUR)).await.unwrap();

        // Weekly, 60 weeks old, two days off-phase: next is NOW + 2 days.
        let mut weekly = event("weekly", NOW + 2 * day - 60 * week);
        weekly.recurrence = Some("RRULE:FREQ=WEEKLY".into());
        let weekly_id = upsert_event(&pool, &weekly).await.unwrap();

        // Same shape, its next slot cancelled: the week after.
        let mut skipped = event("skipped", NOW + 2 * day - 60 * week);
        skipped.recurrence = Some("RRULE:FREQ=WEEKLY".into());
        let skipped_id = upsert_event(&pool, &skipped).await.unwrap();
        let mut gone = event("skipped_exc", NOW + 2 * day);
        gone.recurring_event_id = Some("skipped".into());
        gone.original_start_utc = Some(NOW + 2 * day);
        gone.status = "cancelled".into();
        upsert_event(&pool, &gone).await.unwrap();

        // Same shape, its next slot moved a day earlier: the exception.
        let mut moved = event("moved", NOW + 2 * day - 60 * week);
        moved.recurrence = Some("RRULE:FREQ=WEEKLY".into());
        let moved_id = upsert_event(&pool, &moved).await.unwrap();
        let mut exc = event("moved_exc", NOW + day);
        exc.recurring_event_id = Some("moved".into());
        exc.original_start_utc = Some(NOW + 2 * day);
        let exc_id = upsert_event(&pool, &exc).await.unwrap();

        let mut garbled = event("garbled", NOW - 400 * day);
        garbled.recurrence = Some("RRULE:FREQ=SOMETIMES;BYDAY=XX".into());
        let garbled_id = upsert_event(&pool, &garbled).await.unwrap();

        let at = |event_id, start_utc: i64| {
            Some(NextOccurrence { event_id, start_utc, end_utc: start_utc + HOUR })
        };
        for list in [pending_invites(&pool, NOW).await.unwrap(),
                     unanswered_invites(&pool, NOW).await.unwrap()] {
            assert_eq!(next_of(&list, one_off), at(one_off, NOW + 3 * HOUR));
            assert_eq!(next_of(&list, weekly_id), at(weekly_id, NOW + 2 * day));
            assert_eq!(next_of(&list, skipped_id), at(skipped_id, NOW + 2 * day + week));
            assert_eq!(next_of(&list, moved_id), at(exc_id, NOW + day));
            assert_eq!(next_of(&list, garbled_id), None);
        }
    }

    /// #238 review: a series whose rule OmaCal cannot read stays in the
    /// tray rather than vanishing; the row's x can hide it.
    #[tokio::test]
    async fn a_series_with_an_unreadable_rule_stays_listed() {
        let pool = seeded_pool().await;
        let mut series = event("garbled", NOW - 400 * 24 * HOUR);
        series.summary = Some("Garbled".into());
        series.recurrence = Some("RRULE:FREQ=SOMETIMES;BYDAY=XX".into());
        upsert_event(&pool, &series).await.unwrap();
        let listed = pending_invites(&pool, NOW).await.unwrap();
        assert!(listed.iter().any(|c| c.summary.as_deref() == Some("Garbled")), "kept, not hidden");
    }

    #[tokio::test]
    async fn ended_repeating_series_leave_both_lists_unless_a_future_exception_remains() {
        let pool = seeded_pool().await;
        let day = 24 * HOUR;

        // 1. Ended via UNTIL (the "this and following" split pattern in #238).
        let mut ended_until = event("ended-until", NOW - 30 * day);
        ended_until.recurrence = Some("RRULE:FREQ=WEEKLY;UNTIL=20260701T000000Z".into());
        upsert_event(&pool, &ended_until).await.unwrap();

        // 2. Ended via exhausted COUNT (3 daily occurrences a week ago).
        let mut ended_count = event("ended-count", NOW - 7 * day);
        ended_count.recurrence = Some("RRULE:FREQ=DAILY;COUNT=3".into());
        upsert_event(&pool, &ended_count).await.unwrap();

        // 3. COUNT=2 where the second (future) occurrence was cancelled.
        let mut cancelled_tail = event("cancelled-tail", NOW - 6 * day);
        cancelled_tail.recurrence = Some("RRULE:FREQ=WEEKLY;COUNT=2".into());
        upsert_event(&pool, &cancelled_tail).await.unwrap();
        let mut tombstone = event("cancelled-tail_exc", NOW + day);
        tombstone.recurring_event_id = Some("cancelled-tail".into());
        tombstone.original_start_utc = Some(NOW + day);
        tombstone.status = "cancelled".into();
        upsert_event(&pool, &tombstone).await.unwrap();

        // 4. Exhausted COUNT whose last occurrence was moved to tomorrow.
        let mut rescued = event("rescued", NOW - 10 * day);
        rescued.recurrence = Some("RRULE:FREQ=DAILY;COUNT=2".into());
        let rescued_id = upsert_event(&pool, &rescued).await.unwrap();
        let mut moved_exc = event("rescued_exc", NOW + day);
        moved_exc.recurring_event_id = Some("rescued".into());
        moved_exc.original_start_utc = Some(NOW - 9 * day);
        upsert_event(&pool, &moved_exc).await.unwrap();

        // 5. Open weekly series checked at the exact instant today's 1h
        // occurrence ended (`start = NOW - HOUR`, `end = NOW`).
        let mut boundary_live = event("boundary-live", NOW - 7 * day - HOUR);
        boundary_live.recurrence = Some("RRULE:FREQ=WEEKLY".into());
        let live_id = upsert_event(&pool, &boundary_live).await.unwrap();

        let pending_ids: Vec<i64> = pending_invites(&pool, NOW)
            .await
            .unwrap()
            .into_iter()
            .map(|c| c.event_id)
            .collect();
        let unanswered_ids: Vec<i64> = unanswered_invites(&pool, NOW)
            .await
            .unwrap()
            .into_iter()
            .map(|c| c.event_id)
            .collect();

        assert_eq!(pending_ids, vec![rescued_id, live_id]);
        assert_eq!(unanswered_ids, vec![rescued_id, live_id]);
    }

    /// #238: dismissing an invitation hides it from `pending_invites`, survives
    /// an in-place sync update, and cascades away on delete so a reused SQLite
    /// rowid is never silenced.
    #[tokio::test]
    async fn dismissing_an_invitation_hides_it_and_cascades_on_delete() {
        let pool = seeded_pool().await;
        let id = upsert_event(&pool, &event("inv-dismiss", NOW + HOUR)).await.unwrap();
        let keep_id = upsert_event(&pool, &event("inv-keep", NOW + 2 * HOUR)).await.unwrap();

        dismiss_invite(&pool, id, NOW).await.unwrap();
        dismiss_invite(&pool, id, NOW + 1).await.unwrap(); // idempotent
        dismiss_invite(&pool, 999_999, NOW).await.unwrap(); // missing event is a no-op

        let pending: Vec<i64> = pending_invites(&pool, NOW)
            .await
            .unwrap()
            .into_iter()
            .map(|c| c.event_id)
            .collect();
        assert_eq!(pending, vec![keep_id]);

        // An in-place sync update keeps the rowid and its dismissal.
        let mut updated = event("inv-dismiss", NOW + HOUR);
        updated.summary = Some("Planning (updated)".into());
        assert_eq!(upsert_event(&pool, &updated).await.unwrap(), id);
        let pending_after_sync: Vec<i64> = pending_invites(&pool, NOW)
            .await
            .unwrap()
            .into_iter()
            .map(|c| c.event_id)
            .collect();
        assert_eq!(pending_after_sync, vec![keep_id]);

        // Deleting the dismissed event cascades `dismissed_invites`, so a fresh
        // event that reuses the freed rowid shows up in the tray.
        crate::delete_event(&pool, 1, "inv-dismiss").await.unwrap();
        crate::delete_event(&pool, 1, "inv-keep").await.unwrap();
        let reused = upsert_event(&pool, &event("fresh-after-delete", NOW + 3 * HOUR)).await.unwrap();
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM dismissed_invites")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(left, 0, "ON DELETE CASCADE must remove the dismissal with the event");
        let after_reuse: Vec<i64> = pending_invites(&pool, NOW)
            .await
            .unwrap()
            .into_iter()
            .map(|c| c.event_id)
            .collect();
        assert_eq!(after_reuse, vec![reused]);
    }
}
