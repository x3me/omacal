//! "Copy link" on an event: Google Calendar's own link to the occurrence the
//! user clicked, to paste into a chat so somebody else can open it.
//!
//! Google only. A CalDAV server has no web page for an event to link to, and
//! the details card offers the button only where
//! [`crate::events::EventDetail::has_web_link`] says there is one.
//!
//! Who can open the link is Google's decision, not this app's: the event's
//! guests, and whoever can see the calendar it is on. Anyone else gets
//! Google's "could not find the requested event".
//!
//! "Open in Google" on the same card opens that page for the user: what
//! Google Calendar does and its API does not offer (a guest's proposed new
//! time, proposing one) is there.

use crate::AppState;
use omacal_store::StoredEvent;

/// The link for one occurrence of `event`, on the calendar Google knows as
/// `calendar_google_id`.
///
/// A series master is a rule, not a meeting, so it is linked through the
/// occurrence that was clicked, named the way Google names it (see
/// [`omacal_google::link::occurrence_id`]). An exception is already one
/// occurrence, stored under Google's id for it, and a one-off is itself.
///
/// The occurrence's original start is `occurrence_start_ms` because an
/// occurrence that was moved is an exception row of its own, so any
/// occurrence still drawn from the master starts where the rule put it. An
/// all-day occurrence is named by its date on the calendar's own clock, the
/// date the grid draws it on.
pub(crate) fn link_for(event: &StoredEvent, occurrence_start_ms: i64, calendar_google_id: &str) -> String {
    let event_id = if event.recurrence.is_some() && event.recurring_event_id.is_none() {
        let start = if event.is_all_day {
            omacal_core::zone::date_in_zone(occurrence_start_ms, &event.calendar_timezone).replace('-', "")
        } else {
            utc_basic(occurrence_start_ms)
        };
        omacal_google::link::occurrence_id(&event.google_id, &start)
    } else {
        event.google_id.clone()
    };
    omacal_google::link::event_link(&event_id, calendar_google_id)
}

/// `20270106T203000Z`: the instant in UTC, in iCalendar's basic format.
fn utc_basic(ms: i64) -> String {
    jiff::Timestamp::from_millisecond(ms)
        .unwrap_or(jiff::Timestamp::UNIX_EPOCH)
        .strftime("%Y%m%dT%H%M%SZ")
        .to_string()
}

/// Not a Google event, or the demo, whose events are not on Google at all.
/// The card hides the button in both cases, so this is only reached by a
/// stale card. A fixed literal in `errors::SAFE_EXACT`.
pub(crate) const NO_EVENT_LINK: &str = "Only events on a Google calendar have a link to share.";

/// The link for the occurrence starting at `start_ms` of event `id`.
#[tauri::command]
pub(crate) async fn event_link(
    state: tauri::State<'_, AppState>,
    id: i64,
    start_ms: i64,
) -> Result<String, String> {
    event_link_impl(&state, id, start_ms).await.map_err(|e| crate::errors::user_facing(&e))
}

pub(crate) async fn event_link_impl(state: &AppState, id: i64, start_ms: i64) -> anyhow::Result<String> {
    if state.demo {
        anyhow::bail!(NO_EVENT_LINK);
    }
    let (event, _, calendar_google_id, _, _) = omacal_store::event_for_detail(&state.pool, id)
        .await?
        .ok_or_else(|| anyhow::anyhow!(crate::export::EXPORT_GONE))?;
    // A calendar that mails guests is a Google one: the one provider test.
    if !crate::caldav_write::calendar_mails_guests(&state.pool, event.calendar_id).await? {
        anyhow::bail!(NO_EVENT_LINK);
    }
    Ok(link_for(&event, start_ms, &calendar_google_id))
}

/// The browser did not open. A fixed literal in `errors::SAFE_EXACT`.
pub(crate) const NO_EVENT_PAGE: &str = "The browser could not be opened.";

/// Opens the occurrence's page in Google Calendar, in the browser.
#[tauri::command]
pub(crate) async fn open_event_link(
    state: tauri::State<'_, AppState>,
    id: i64,
    start_ms: i64,
) -> Result<(), String> {
    let page = event_page(&state, id, start_ms).await.map_err(|e| crate::errors::user_facing(&e))?;
    crate::browser::open_external(&page).map_err(|e| {
        tracing::warn!(%e, "open in Google: the browser did not open");
        NO_EVENT_PAGE.to_string()
    })
}

/// The user's own way in to the page: [`event_link_impl`]'s link, naming the
/// account the calendar is on. A browser signed in to two Google accounts
/// opens the first otherwise, which may not have the event. Never on the link
/// "Copy link" hands out, which is for somebody else.
pub(crate) async fn event_page(state: &AppState, id: i64, start_ms: i64) -> anyhow::Result<String> {
    let link = event_link_impl(state, id, start_ms).await?;
    let (_, _, _, account_email, _) = omacal_store::event_for_detail(&state.pool, id)
        .await?
        .ok_or_else(|| anyhow::anyhow!(crate::export::EXPORT_GONE))?;
    let mut page = tauri::Url::parse(&link)?;
    page.query_pairs_mut().append_pair("authuser", &account_email);
    Ok(page.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use omacal_google::link::event_link as google_link;

    fn event(google_id: &str) -> StoredEvent {
        StoredEvent {
            id: 1, calendar_id: 1, google_id: google_id.into(),
            summary: None, location: None, start_utc: 0, end_utc: 0,
            start_tz: "UTC".into(), end_tz: "UTC".into(), is_all_day: false,
            recurrence: None, recurring_event_id: None, original_start_utc: None,
            status: "confirmed".into(), self_response: None,
            conference_uri: None, color_hex: None, calendar_timezone: "UTC".into(),
            description: None, etag: None, sequence: 0, organizer_email: None,
            guests_can_modify: false, transparency: "opaque".into(), visibility: "default".into(),
            attendees: Vec::new(), reminders: Default::default(), calendar_default_reminders: Vec::new(),
        }
    }

    /// 2027-01-06 20:30 UTC.
    const OCCURRENCE: i64 = 1_799_267_400_000;

    #[test]
    fn a_one_off_links_to_itself() {
        let link = link_for(&event("abc"), OCCURRENCE, "ana@example.com");
        assert_eq!(link, google_link("abc", "ana@example.com"));
    }

    /// An exception is already Google's id for that one occurrence; adding
    /// the start again would name an occurrence that does not exist.
    #[test]
    fn a_moved_occurrence_links_to_its_own_id() {
        let mut ev = event("abc_20270106T203000Z");
        ev.recurring_event_id = Some("abc".into());
        ev.original_start_utc = Some(OCCURRENCE);
        ev.start_utc = OCCURRENCE + 3_600_000;
        let link = link_for(&ev, OCCURRENCE + 3_600_000, "ana@example.com");
        assert_eq!(link, google_link("abc_20270106T203000Z", "ana@example.com"));
    }

    #[test]
    fn an_occurrence_of_a_series_links_to_that_occurrence() {
        let mut ev = event("abc_R20260826T123000");
        ev.recurrence = Some("RRULE:FREQ=WEEKLY".into());
        let link = link_for(&ev, OCCURRENCE, "team@group.calendar.google.com");
        assert_eq!(link, google_link("abc_20270106T203000Z", "team@group.calendar.google.com"));
    }

    /// Named by the date on the calendar's clock: in Auckland, 2027-01-06
    /// begins at 11:00 UTC on the 5th, so a UTC date would name the 5th.
    #[test]
    fn an_all_day_occurrence_is_named_by_its_date_on_the_calendars_clock() {
        let mut ev = event("abc");
        ev.recurrence = Some("RRULE:FREQ=YEARLY".into());
        ev.is_all_day = true;
        ev.calendar_timezone = "Pacific/Auckland".into();
        let auckland_midnight = 1_799_146_800_000; // 2027-01-05T11:00:00Z
        let link = link_for(&ev, auckland_midnight, "ana@example.com");
        assert_eq!(link, google_link("abc_20270106", "ana@example.com"));
    }

    async fn seeded(provider: &str, calendar_google_id: &str) -> (sqlx::SqlitePool, i64) {
        let pool = omacal_store::connect_memory().await.unwrap();
        sqlx::query("INSERT INTO accounts (google_sub, email, created_at, provider) VALUES ('s', 'ana@example.com', 0, ?1)")
            .bind(provider).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO calendars (account_id, google_id, summary, timezone, access_role) VALUES (1, ?1, 'Work', 'UTC', 'owner')")
            .bind(calendar_google_id).execute(&pool).await.unwrap();
        let id = omacal_store::upsert_event(&pool, &event("abc")).await.unwrap();
        (pool, id)
    }

    fn state(pool: sqlx::SqlitePool, demo: bool) -> AppState {
        AppState { pool, demo, tokens: Default::default(), reauth: Default::default(), update: Default::default(), update_checked_at: Default::default(), system_tz_change: Default::default(), quit_on_close: Default::default(), open_date: Default::default(), history_months: tokio::sync::Mutex::new(crate::settings::DEFAULT_HISTORY_MONTHS) }
    }

    #[tokio::test]
    async fn the_command_links_a_google_event_through_its_calendar() {
        let (pool, id) = seeded("google", "team@group.calendar.google.com").await;
        let link = event_link_impl(&state(pool, false), id, OCCURRENCE).await.unwrap();
        assert_eq!(link, google_link("abc", "team@group.calendar.google.com"));
    }

    /// The page opens as the account the calendar is on; the link to share
    /// says nothing about whose it was.
    #[tokio::test]
    async fn the_page_names_the_account_and_the_link_to_share_does_not() {
        let (pool, id) = seeded("google", "team@group.calendar.google.com").await;
        sqlx::query("UPDATE accounts SET email = 'ana+cal@example.com'").execute(&pool).await.unwrap();
        let state = state(pool, false);
        let link = event_link_impl(&state, id, OCCURRENCE).await.unwrap();
        assert!(!link.contains("ana"), "{link}");
        assert_eq!(
            event_page(&state, id, OCCURRENCE).await.unwrap(),
            format!("{link}&authuser=ana%2Bcal%40example.com"),
        );
        assert!(event_page(&state, id + 1, OCCURRENCE).await.is_err());
    }

    #[tokio::test]
    async fn a_caldav_event_and_the_demo_have_no_link() {
        let (pool, id) = seeded("caldav", "https://dav.example.com/cal/").await;
        let err = event_link_impl(&state(pool, false), id, OCCURRENCE).await.unwrap_err();
        assert_eq!(crate::errors::user_facing(&err), NO_EVENT_LINK);

        let (pool, id) = seeded("google", "ana@example.com").await;
        let err = event_link_impl(&state(pool, true), id, OCCURRENCE).await.unwrap_err();
        assert_eq!(crate::errors::user_facing(&err), NO_EVENT_LINK);
    }

    #[tokio::test]
    async fn an_event_that_is_gone_says_so() {
        let (pool, id) = seeded("google", "ana@example.com").await;
        let err = event_link_impl(&state(pool, false), id + 1, OCCURRENCE).await.unwrap_err();
        assert_eq!(crate::errors::user_facing(&err), crate::export::EXPORT_GONE);
    }
}
