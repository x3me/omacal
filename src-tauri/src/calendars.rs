use crate::AppState;
use omacal_store::CalendarRow;

#[tauri::command]
pub async fn get_calendars(state: tauri::State<'_, AppState>) -> Result<Vec<CalendarRow>, String> {
    omacal_store::list_calendars(&state.pool)
        .await
        .map_err(|e| crate::errors::user_facing(&e))
}

#[tauri::command]
pub async fn set_calendar_selected(
    state: tauri::State<'_, AppState>,
    id: i64,
    on: bool,
) -> Result<(), String> {
    omacal_store::set_selected(&state.pool, id, on)
        .await
        .map_err(|e| crate::errors::user_facing(&e))
}

/// Shows exactly these calendars and hides the rest of the sync-enabled ones
/// (the ones the picker can toggle): applying a calendar group.
/// All-or-nothing, and display only — see
/// `omacal_store::set_selected_exactly`. The UI refreshes the way it does
/// after a single toggle.
#[tauri::command]
pub async fn set_calendars_shown(
    state: tauri::State<'_, AppState>,
    ids: Vec<i64>,
) -> Result<(), String> {
    omacal_store::set_selected_exactly(&state.pool, &ids)
        .await
        .map_err(|e| crate::errors::user_facing(&e))
}

/// `add_google_calendar`'s refusal of something that is no address, before
/// anything is asked of Google. Fixed literal.
pub(crate) const NOT_A_CALENDAR_ADDRESS: &str =
    "That is not a calendar's address. One looks like name@example.com.";

/// What adding a calendar says when Google knows none at the address: a 404,
/// which Google gives both for an address that is no calendar and for one the
/// account may not see, without saying which. Fixed literal, and without the
/// address: the UI names what was asked for beside it.
pub(crate) const NO_CALENDAR_AT_ADDRESS: &str =
    "Google has no calendar at that address that this account can see.";

/// `add_google_calendar` asked of an account that is not Google's (or of no
/// account): the address of a calendar means something to Google alone, a
/// CalDAV server's collections are discovered, not named. Fixed literal.
pub(crate) const NOT_A_GOOGLE_ACCOUNT: &str =
    "Only a Google account can add a calendar by its address.";

/// The shape the calendar list offers to add, checked again here because the
/// command is the boundary: `name@host.tld`, one `@`, no whitespace. Every
/// Google calendar id has it, a person's and a holiday calendar's
/// (`en.usa#holiday@group.v.calendar.google.com`) alike. Without the check an
/// empty address reads the whole list off `calendarList/` and fails as a
/// parse error, which says nothing a person can act on.
fn is_calendar_address(s: &str) -> bool {
    let Some((name, host)) = s.split_once('@') else { return false };
    !name.is_empty()
        && !host.contains('@')
        && host.split_once('.').is_some_and(|(label, rest)| !label.is_empty() && !rest.is_empty())
        && !s.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// The email of Google account `account_id`, which is what its token is kept
/// under, or [`NOT_A_GOOGLE_ACCOUNT`].
async fn google_account_email(pool: &sqlx::SqlitePool, account_id: i64) -> anyhow::Result<String> {
    sqlx::query_scalar("SELECT email FROM accounts WHERE id = ?1 AND provider = 'google'")
        .bind(account_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| anyhow::anyhow!(NOT_A_GOOGLE_ACCOUNT))
}

/// Puts the calendar at `address` on Google account `account_id`, shown, and
/// answers its row id. A colleague's calendar is the case: its address is
/// theirs, and nothing here could reach it, since the calendars an account
/// has are read at sign-in and only those it had already subscribed to.
///
/// **The one calendar command that changes the Google account.** When the
/// calendar is not in the account's list it is added to it
/// (`subscribe_to_calendar`), so it shows in Google Calendar on the web and on
/// the phone too. The list is asked first: a calendar already in it (added in
/// Google Calendar since the last sign-in) is recorded here and nothing is
/// written to Google.
///
/// Recorded by the same upsert as sign-in, under the id Google answered with
/// and not the address typed, so the next sign-in finds this row and does not
/// make a second. That upsert leaves `selected` and `sync_enabled` alone on a
/// row already here, as a sign-in must; here both are what was just asked
/// for, so a calendar removed here earlier is switched back on.
///
/// No events come with it: the caller syncs the calendar it is handed
/// (`sync_now` with its id), as it does after a sign-in. A failure after
/// Google took the subscription needs no undoing and no marker: asked again,
/// the list has the calendar and only the recording is redone.
pub(crate) async fn add_by_address(
    pool: &sqlx::SqlitePool,
    client: &omacal_google::CalendarClient,
    account_id: i64,
    address: &str,
) -> anyhow::Result<i64> {
    let address = address.trim();
    anyhow::ensure!(is_calendar_address(address), NOT_A_CALENDAR_ADDRESS);

    let entry = match client.calendar_list_entry(address).await? {
        Some(entry) => entry,
        None => client
            .subscribe_to_calendar(address)
            .await?
            .ok_or_else(|| anyhow::anyhow!(NO_CALENDAR_AT_ADDRESS))?,
    };

    crate::upsert_calendar(pool, account_id, &entry).await?;
    let id: i64 = sqlx::query_scalar("SELECT id FROM calendars WHERE account_id = ?1 AND google_id = ?2")
        .bind(account_id)
        .bind(&entry.id)
        .fetch_one(pool)
        .await?;
    omacal_store::set_sync_enabled(pool, id, true).await?;
    omacal_store::set_selected(pool, id, true).await?;
    Ok(id)
}

/// Adds the calendar at `address` to a Google account: see
/// [`add_by_address`]. Answers the calendar's id, for the sync that brings
/// its events.
#[tauri::command]
pub async fn add_google_calendar(
    state: tauri::State<'_, AppState>,
    account_id: i64,
    address: String,
) -> Result<i64, String> {
    // The demo account was never through OAuth, so there is no token to ask
    // Google with: refused before the config or the keyring is read.
    crate::demo_sync_guard(state.demo)?;
    let added = async {
        let email = google_account_email(&state.pool, account_id).await?;
        let cfg = crate::load_config()?;
        let token = crate::access_token_for(&state, &cfg, &email).await?;
        let client = omacal_google::CalendarClient::new(crate::GOOGLE_CALENDAR_API, &token);
        add_by_address(&state.pool, &client, account_id, &address).await
    };
    added.await.map_err(|e| crate::errors::user_facing(&e))
}

/// Sets or clears a calendar's colour, **locally and only locally**.
///
/// `hex` of `None` clears the override and the calendar follows Google's own
/// colour again — a different state from setting it to whatever Google happens
/// to use today, which would silently stop following it.
///
/// **Nothing here reaches Google.** This is a display preference of this
/// install's: the user's phone, the web UI, and anyone else subscribed to the
/// same calendar are untouched. That is the whole reason it is a column beside
/// Google's colour rather than a `calendarList.patch`.
#[tauri::command]
pub async fn set_calendar_color(
    state: tauri::State<'_, AppState>,
    id: i64,
    hex: Option<String>,
) -> Result<(), String> {
    omacal_store::set_color_override(&state.pool, id, hex.as_deref())
        .await
        .map_err(|e| crate::errors::user_facing(&e))
}

/// Returns how many events were removed, so the UI can say what happened.
#[tauri::command]
pub async fn set_calendar_sync(
    state: tauri::State<'_, AppState>,
    id: i64,
    on: bool,
) -> Result<u64, String> {
    omacal_store::set_sync_enabled(&state.pool, id, on)
        .await
        .map_err(|e| crate::errors::user_facing(&e))
}

#[tauri::command]
pub async fn set_calendar_label(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    id: i64,
    label: Option<String>,
) -> Result<(), String> {
    omacal_store::set_label_override(&state.pool, id, label.as_deref())
        .await.map_err(|e| crate::errors::user_facing(&e))?;
    crate::settings::refresh_menu_surfaces(&app, &state).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{any, body_json_string, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn google_account(pool: &sqlx::SqlitePool, email: &str) -> i64 {
        sqlx::query_scalar("INSERT INTO accounts (google_sub, email, created_at) VALUES (?1, ?1, 0) RETURNING id")
            .bind(email)
            .fetch_one(pool)
            .await
            .unwrap()
    }

    /// One calendar-list entry as Google answers it.
    fn entry(id: &str, summary: &str) -> serde_json::Value {
        serde_json::json!({
            "id": id, "summary": summary, "backgroundColor": "#9fc6e7",
            "timeZone": "Europe/Sofia", "accessRole": "freeBusyReader"
        })
    }

    /// `(google_id, summary, access_role, selected, sync_enabled)` of every
    /// calendar row, in id order.
    async fn rows(pool: &sqlx::SqlitePool) -> Vec<(String, String, String, i64, i64)> {
        sqlx::query_as("SELECT google_id, summary, access_role, selected, sync_enabled FROM calendars ORDER BY id")
            .fetch_all(pool)
            .await
            .unwrap()
    }

    /// The whole of the new case: the list does not have the calendar, so it
    /// is subscribed to, and what Google answers is recorded, shown and
    /// syncing. What was typed is trimmed before it is sent, and the row is
    /// kept under Google's spelling of the id, the one a later sign-in's
    /// upsert will look for.
    #[tokio::test]
    async fn a_calendar_not_in_the_list_is_subscribed_to_recorded_and_shown() {
        let pool = omacal_store::connect_memory().await.unwrap();
        let account = google_account(&pool, "me@work.example").await;
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/users/me/calendarList/Dana%40Work.Example"))
            .respond_with(ResponseTemplate::new(404))
            .expect(1).mount(&server).await;
        Mock::given(method("POST")).and(path("/users/me/calendarList"))
            .and(body_json_string(r#"{"id":"Dana@Work.Example"}"#))
            .respond_with(ResponseTemplate::new(200).set_body_json(entry("dana@work.example", "Dana Ivanova")))
            .expect(1).mount(&server).await;
        let client = omacal_google::CalendarClient::new(server.uri(), "t");

        let id = add_by_address(&pool, &client, account, "  Dana@Work.Example\n").await.unwrap();

        assert_eq!(
            rows(&pool).await,
            [("dana@work.example".to_string(), "Dana Ivanova".to_string(), "freeBusyReader".to_string(), 1, 1)],
        );
        let listed = omacal_store::list_calendars(&pool).await.unwrap();
        assert_eq!((listed[0].id, listed[0].account_id), (id, account));
    }

    /// A calendar subscribed to in Google Calendar since the last sign-in is
    /// in Google's list and not here. It is recorded, and Google is written
    /// nothing.
    #[tokio::test]
    async fn a_calendar_already_in_googles_list_is_recorded_without_writing_to_google() {
        let pool = omacal_store::connect_memory().await.unwrap();
        let account = google_account(&pool, "me@work.example").await;
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/users/me/calendarList/dana%40work.example"))
            .respond_with(ResponseTemplate::new(200).set_body_json(entry("dana@work.example", "Dana Ivanova")))
            .mount(&server).await;
        Mock::given(method("POST")).respond_with(ResponseTemplate::new(200)).expect(0).mount(&server).await;
        let client = omacal_google::CalendarClient::new(server.uri(), "t");

        add_by_address(&pool, &client, account, "dana@work.example").await.unwrap();

        assert_eq!(rows(&pool).await.len(), 1);
        assert_eq!(rows(&pool).await[0].0, "dana@work.example");
    }

    /// The upsert keeps a removal and a hide across a sign-in. Adding the
    /// calendar by name is the opposite request, so both switches go back on,
    /// on the row that was already here and no second one.
    #[tokio::test]
    async fn adding_a_calendar_removed_here_switches_it_back_on() {
        let pool = omacal_store::connect_memory().await.unwrap();
        let account = google_account(&pool, "me@work.example").await;
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/users/me/calendarList/dana%40work.example"))
            .respond_with(ResponseTemplate::new(200).set_body_json(entry("dana@work.example", "Dana Ivanova")))
            .mount(&server).await;
        let client = omacal_google::CalendarClient::new(server.uri(), "t");
        let first = add_by_address(&pool, &client, account, "dana@work.example").await.unwrap();
        omacal_store::set_sync_enabled(&pool, first, false).await.unwrap();
        omacal_store::set_selected(&pool, first, false).await.unwrap();
        let before = rows(&pool).await;
        assert_eq!((before[0].3, before[0].4), (0, 0), "removed and hidden first");

        let again = add_by_address(&pool, &client, account, "dana@work.example").await.unwrap();

        assert_eq!(again, first);
        assert_eq!(
            rows(&pool).await,
            [("dana@work.example".to_string(), "Dana Ivanova".to_string(), "freeBusyReader".to_string(), 1, 1)],
        );
    }

    /// Google's 404 on the subscription is said in words a person can act
    /// on, any other refusal keeps its status (from either request), and
    /// none of them records a calendar.
    #[tokio::test]
    async fn a_refusal_is_said_in_words_and_records_nothing() {
        let pool = omacal_store::connect_memory().await.unwrap();
        let account = google_account(&pool, "me@work.example").await;
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/users/me/calendarList/down%40work.example"))
            .respond_with(ResponseTemplate::new(503)).mount(&server).await;
        Mock::given(method("GET")).respond_with(ResponseTemplate::new(404)).mount(&server).await;
        Mock::given(method("POST")).and(body_json_string(r#"{"id":"nobody@work.example"}"#))
            .respond_with(ResponseTemplate::new(404)).mount(&server).await;
        Mock::given(method("POST")).and(body_json_string(r#"{"id":"limit@work.example"}"#))
            .respond_with(ResponseTemplate::new(403)).mount(&server).await;
        let client = omacal_google::CalendarClient::new(server.uri(), "t");
        let shown = |address: &'static str| {
            let (pool, client) = (&pool, &client);
            async move {
                let err = add_by_address(pool, client, account, address).await.unwrap_err();
                crate::errors::user_facing(&err)
            }
        };

        assert_eq!(shown("nobody@work.example").await, NO_CALENDAR_AT_ADDRESS);
        assert_eq!(shown("limit@work.example").await, "The server answered 403 Forbidden");
        assert_eq!(shown("down@work.example").await, "The server answered 503 Service Unavailable");
        assert_eq!(rows(&pool).await, []);
    }

    /// Something that is no address is refused before Google is asked
    /// anything, in words that say what one looks like.
    #[tokio::test]
    async fn what_is_no_address_is_refused_before_google_is_asked() {
        let pool = omacal_store::connect_memory().await.unwrap();
        let account = google_account(&pool, "me@work.example").await;
        let server = MockServer::start().await;
        Mock::given(any()).respond_with(ResponseTemplate::new(200).set_body_json(entry("x@y.example", "X")))
            .expect(0).mount(&server).await;
        let client = omacal_google::CalendarClient::new(server.uri(), "t");

        for not_one in ["", "  ", "dana", "dana@", "@work.example", "dana@work", "dana@.example", "dana@work.",
            "dana ivanova@work.example", "dana@work.example@work.example"]
        {
            let err = add_by_address(&pool, &client, account, not_one).await.unwrap_err();
            assert_eq!(crate::errors::user_facing(&err), NOT_A_CALENDAR_ADDRESS, "{not_one:?}");
        }
        assert_eq!(rows(&pool).await, []);
    }

    /// The token is looked up under a Google account's email, so the account
    /// has to be one: a CalDAV account's id, or an id that is nobody's, is
    /// refused in words.
    #[tokio::test]
    async fn only_a_google_account_is_asked() {
        let pool = omacal_store::connect_memory().await.unwrap();
        let google = google_account(&pool, "me@work.example").await;
        let caldav: i64 = sqlx::query_scalar(
            "INSERT INTO accounts (google_sub, email, created_at, provider) VALUES ('dav', 'me@dav.example', 0, 'caldav')
             RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();

        assert_eq!(google_account_email(&pool, google).await.unwrap(), "me@work.example");
        for other in [caldav, 999] {
            let err = google_account_email(&pool, other).await.unwrap_err();
            assert_eq!(crate::errors::user_facing(&err), NOT_A_GOOGLE_ACCOUNT);
        }
    }
}
