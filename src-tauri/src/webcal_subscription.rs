//! Read-only WebCal subscriptions: one public feed URL syncing into one `reader`
//! calendar.
//!
//! The CalDAV connect flow's shape, minus everything a feed does not have:
//! no credentials (nothing in the keyring, nothing to revoke), no discovery
//! walk (a GET that parses is the whole validation), one account row per URL
//! holding one calendar. What is shared is honest: the same `reader` role
//! every write path already refuses, the same `sync_enabled` unsubscribe
//! semantics, the same `https_or_private` refusal for cleartext off-LAN.

use sqlx::SqlitePool;

use crate::AppState;

/// Subscribes to a public WebCal feed: normalizes + validates the URL, proves it
/// parses with a first fetch, then stores the account/calendar rows and syncs.
///
/// `name` is the display name; blank falls back to the feed's host. Returns
/// the calendar id the feed syncs into.
#[tauri::command]
pub async fn subscribe_webcal(
    state: tauri::State<'_, AppState>,
    url: String,
    name: Option<String>,
) -> Result<i64, String> {
    crate::demo_sync_guard(state.demo)?;
    let feed_url = omacal_sync::webcal_feed::normalize_feed_url(&url)
        .map_err(|e| crate::errors::user_facing(&e))?;
    let name = webcal_subscription_fallback_name(&feed_url, name.as_deref());

    // The fetch is the credential check: a URL that does not answer with a
    // parseable calendar dies here, before anything at all is written.
    let fetched = omacal_sync::webcal_feed::fetch_feed(&feed_url, None)
        .await
        .map_err(user_facing_feed)?
        .ok_or_else(|| "The server answered with no calendar".to_string())?;
    if omacal_caldav::parse(&fetched.body).is_none() {
        return Err("The URL did not return a calendar".to_string());
    }

    let fallback_tz = jiff::tz::TimeZone::system()
        .iana_name()
        .unwrap_or("UTC")
        .to_string();
    let (_account_id, calendar_id) = omacal_store::ensure_webcal_subscription(
        &state.pool,
        &feed_url,
        &name,
        &fallback_tz,
        crate::now_ms(),
    )
    .await
    .map_err(|e| crate::errors::user_facing(&e))?;

    // Immediate first sync so the calendar is not empty until the ticker.
    // A failure here is not fatal: the rows exist and the loop will retry.
    if let Err(e) = omacal_sync::webcal_feed::sync_webcal_calendar(&state.pool, calendar_id, &feed_url)
        .await
    {
        tracing::warn!(%e, calendar_id, "subscribed feed did not sync on its first try");
    }
    crate::upcoming::refresh_soon(state.pool.clone(), state.demo);
    Ok(calendar_id)
}

fn user_facing_feed(e: omacal_sync::webcal_feed::WebcalFeedError) -> String {
    match e {
        omacal_sync::webcal_feed::WebcalFeedError::Http(status) => crate::errors::server_answered(status),
        omacal_sync::webcal_feed::WebcalFeedError::Other(e) => crate::errors::user_facing(&e),
    }
}

/// Syncs every enabled calendar of one subscribed-feeds account. One bad feed
/// never stops the others — the same per-calendar isolation Google gets.
///
/// Takes no window: a feed arrives whole, so there is no slice to ask for.
/// No `dead`/reauth concept: feeds hold no credentials, so every failure is
/// a plain `failed` label, never a reconnect banner.
pub(crate) async fn sync_account(pool: &SqlitePool, account_id: i64) -> (u64, Vec<String>) {
    let account_name: String = sqlx::query_scalar("SELECT email FROM accounts WHERE id = ?1")
        .bind(account_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .flatten()
        .unwrap_or_else(|| format!("webcal:{account_id}"));
    let cals: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT id, google_id, COALESCE(label_override, summary) FROM calendars
          WHERE account_id = ?1 AND sync_enabled = 1 ORDER BY id",
    )
    .bind(account_id)
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    let mut total = 0u64;
    let mut failed = Vec::new();
    for (cal_id, feed_url, cal_name) in cals {
        match omacal_sync::webcal_feed::sync_webcal_calendar(pool, cal_id, &feed_url)
            .await
        {
            Ok(out) => total += (out.upserted + out.deleted) as u64,
            Err(e) => {
                // **The name and the host, never the address.** For a
                // subscription the URL is frequently the credential itself —
                // a private calendar's "secret address in iCal format" grants
                // read access to anyone holding it — so neither the log nor
                // the `sync-failed` banner (#237) may carry it, even if an
                // older row or a user put a URL into the name column.
                let host = omacal_sync::webcal_feed::default_name_for(&feed_url);
                let label = failure_label(&cal_name, &account_name, &feed_url);
                tracing::warn!(subscription = %label, calendar_id = cal_id, %host, %e,
                               "subscribed feed sync failed");
                failed.push(label);
            }
        }
    }
    (total, failed)
}

/// How the `sync-failed` banner names a WebCal subscription (#237): its
/// display name (or `label_override`), falling back to the host if the stored
/// name is blank or looks like a URL (`://` / `webcal:`).
pub(crate) fn failure_label(cal_name: &str, account_name: &str, feed_url: &str) -> String {
    let is_url_or_key = |s: &str| {
        s.is_empty() || s.contains("://") || s.to_ascii_lowercase().starts_with("webcal:")
    };
    [cal_name, account_name]
        .into_iter()
        .map(str::trim)
        .find(|s| !is_url_or_key(s))
        .map(str::to_string)
        .unwrap_or_else(|| omacal_sync::webcal_feed::default_name_for(feed_url))
}

/// Test seam for the name fallback (kept free of Tauri state).
pub(crate) fn webcal_subscription_fallback_name(feed_url: &str, name: Option<&str>) -> String {
    name.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| omacal_sync::webcal_feed::default_name_for(feed_url))
}

#[cfg(test)]
mod tests {
    use super::{failure_label, sync_account, webcal_subscription_fallback_name};
    use wiremock::matchers::method;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn a_blank_name_falls_back_to_the_host() {
        assert_eq!(
            webcal_subscription_fallback_name("https://cal.example.com/x.ics", Some("  ")),
            "cal.example.com"
        );
        assert_eq!(
            webcal_subscription_fallback_name("https://cal.example.com/x.ics", Some("Team")),
            "Team"
        );
    }

    #[tokio::test]
    async fn a_failing_subscription_names_itself_by_title_and_never_by_its_secret_url() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;

        let pool = omacal_store::connect_memory().await.unwrap();
        let secret_url = format!("{}/ical/secret-token-999/basic.ics", server.uri());
        let (named_acct, _) = omacal_store::ensure_webcal_subscription(
            &pool, &secret_url, "School Holidays", "UTC", 0,
        )
        .await
        .unwrap();
        let (_, failed) = sync_account(&pool, named_acct).await;
        assert_eq!(failed, vec!["School Holidays".to_string()]);
        assert!(!failed[0].contains("secret-token-999") && !failed[0].contains("://"));

        // Even if a legacy row or user stored the URL itself in `summary` and
        // `email`, `failure_label` strips it down to the host alone.
        let url_as_name = format!("{}/ical/another-secret/basic.ics", server.uri());
        let (raw_acct, _) = omacal_store::ensure_webcal_subscription(
            &pool, &url_as_name, &url_as_name, "UTC", 0,
        )
        .await
        .unwrap();
        let (_, failed_raw) = sync_account(&pool, raw_acct).await;
        assert_eq!(failed_raw, vec!["127.0.0.1".to_string()]);
        assert!(!failed_raw[0].contains("another-secret") && !failed_raw[0].contains("://"));
        assert_eq!(
            failure_label("webcal://example.com/secret.ics", "webcal:4", "https://feeds.example.com/secret.ics"),
            "feeds.example.com"
        );
    }
}

