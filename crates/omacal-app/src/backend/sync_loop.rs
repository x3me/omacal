//! Background sync ticker (spec §5): syncs on a timer, on window focus, and
//! implicitly on wake-from-sleep (a long-asleep clock makes `due` fire on the
//! next tick after waking). Demo mode never reaches Google here — both
//! `spawn` and `request_now` route their decision through `may_sync`/
//! `should_sync` rather than carrying their own untested `if demo` check.

use sqlx::SqlitePool;
use crate::{BackendEvent, BackendHandle};

pub const DEFAULT_INTERVAL_MS: i64 = 5 * 60 * 1_000;
/// Floor on the poll interval. Google's quota is finite and a desktop app has
/// no business polling faster than this.
pub const MIN_INTERVAL_MS: i64 = 60 * 1_000;
/// The floor `request_now` applies. Focusing the window is an explicit "give
/// me fresh data" signal, so it gets a far shorter interval than the ticker —
/// but an interval all the same: twenty alt-tabs used to mean twenty token
/// refreshes and twenty per-calendar syncs against Google's quota.
pub const FOCUS_MIN_INTERVAL_MS: i64 = 30 * 1_000;
const SETTING_KEY: &str = "sync_interval_ms";
/// How often the ticker wakes to *consider* syncing. Short enough that a
/// wake-from-sleep is noticed promptly, cheap because `due` is pure.
const TICK: std::time::Duration = std::time::Duration::from_secs(30);

/// Reads the configured interval, clamped to something sane. Any unparseable
/// or absent value yields the default.
pub async fn interval_ms(pool: &SqlitePool) -> i64 {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?1")
        .bind(SETTING_KEY)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();

    raw.and_then(|v| v.parse::<i64>().ok())
        .map(|v| v.max(MIN_INTERVAL_MS))
        .unwrap_or(DEFAULT_INTERVAL_MS)
}

/// Whether a sync should run now.
///
/// Uses absolute elapsed distance, so both a long sleep (clock far ahead of
/// the last sync) and a clock moved backwards (last sync in the future) read
/// as due rather than wedging sync off.
pub fn due(last_sync_ms: Option<i64>, now_ms: i64, interval_ms: i64) -> bool {
    match last_sync_ms {
        None => true,
        Some(last) => (now_ms - last).abs() >= interval_ms,
    }
}

/// Whether the loop is allowed to reach Google at all. Demo mode has no
/// credentials and must produce no network traffic — every sync decision,
/// ticked or on-demand, is gated on this first.
pub fn may_sync(demo: bool) -> bool {
    !demo
}

/// Whether the ticker should sync right now: allowed (not demo) and due.
pub fn should_sync(demo: bool, last_sync_ms: Option<i64>, now_ms: i64, interval_ms: i64) -> bool {
    may_sync(demo) && due(last_sync_ms, now_ms, interval_ms)
}

/// Whether a window-focus event should sync. Same rule as the ticker, against
/// [`FOCUS_MIN_INTERVAL_MS`] instead of the configured interval — named so
/// that the constant `request_now` actually applies is the one under test.
pub fn focus_should_sync(demo: bool, last_sync_ms: Option<i64>, now_ms: i64) -> bool {
    should_sync(demo, last_sync_ms, now_ms, FOCUS_MIN_INTERVAL_MS)
}

/// What the UI is told when a sync fails without naming a target (for
/// instance, before any account was reached).
///
/// Fixed text, deliberately: the underlying error is not safe to forward. A
/// malformed `config.toml` makes `load_config` return a `toml` parse error
/// that quotes the offending line back verbatim — and that line may be
/// `client_secret = "…"`. `ApiError::Transport` likewise carries a reqwest
/// error that can include a request URL with a sync token in it. Neither
/// belongs in a payload that crosses into the webview, so the detail stays in
/// the local log and the user gets a sentence they can act on.
pub const SYNC_FAILED_MESSAGE: &str = "Sync failed. OmaCal will keep trying.";

/// The error [`crate::sync_all`] raises when one or more accounts or feeds
/// failed (#237).
///
/// Its `Display` stays the count-only sentence from `sync_result` — that is
/// what `sync_now` hands to `errors::user_facing`, which withholds it behind
/// `OPAQUE`. Only [`sync_failed_payload`] downcasts this type to name the
/// targets on the background banner, and only safe display labels (never raw
/// errors or WebCal URLs) may enter `targets`.
pub(crate) struct SyncFailed {
    summary: String,
    targets: Vec<String>,
}

impl SyncFailed {
    pub(crate) fn new(summary: String, targets: Vec<String>) -> Self {
        let mut deduped: Vec<String> = Vec::new();
        for t in targets {
            let trimmed = t.trim();
            if !trimmed.is_empty() && !deduped.iter().any(|seen| seen == trimmed) {
                deduped.push(trimmed.to_string());
            }
        }
        Self { summary, targets: deduped }
    }

    pub(crate) fn targets(&self) -> &[String] {
        &self.targets
    }
}

impl std::fmt::Debug for SyncFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncFailed")
            .field("summary", &self.summary)
            .field("target_count", &self.targets.len())
            .finish()
    }
}

impl std::fmt::Display for SyncFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.summary)
    }
}

impl std::error::Error for SyncFailed {}

/// Formats the `sync-failed` banner sentence from deduplicated target labels:
/// up to two named, then `and N more`.
pub(crate) fn format_sync_failed(targets: &[String]) -> String {
    let mut unique: Vec<&str> = Vec::new();
    for t in targets {
        let trimmed = t.trim();
        if !trimmed.is_empty() && !unique.contains(&trimmed) {
            unique.push(trimmed);
        }
    }
    match unique.as_slice() {
        [] => SYNC_FAILED_MESSAGE.to_string(),
        [a] => format!("Sync failed for {a}. OmaCal will keep trying."),
        [a, b] => format!("Sync failed for {a} and {b}. OmaCal will keep trying."),
        [a, b, rest @ ..] => {
            format!("Sync failed for {a}, {b} and {} more. OmaCal will keep trying.", rest.len())
        }
    }
}

/// The `sync-failed` banner text. Downcasts [`SyncFailed`] to name the failing
/// accounts or subscriptions; every other error gets [`SYNC_FAILED_MESSAGE`]
/// with its underlying text dropped.
pub(crate) fn sync_failed_message(e: &anyhow::Error) -> String {
    match e.downcast_ref::<SyncFailed>() {
        Some(failed) => format_sync_failed(failed.targets()),
        None => SYNC_FAILED_MESSAGE.to_string(),
    }
}

/// The `sync-failed` payload. Downcasts [`SyncFailed`] to name the failing
/// accounts or subscriptions; every other error gets [`SYNC_FAILED_MESSAGE`]
/// with its underlying text dropped.
pub(crate) fn sync_failed_payload(e: &anyhow::Error) -> serde_json::Value {
    serde_json::json!({ "message": sync_failed_message(e) })
}

/// Runs one sync and reports the outcome to the UI. Shared by the ticker and
/// the focus path so both record the timestamp and, crucially, both *say* when
/// a sync fails — silence on this path is what let the header read "Synced 4
/// min ago" all night with the network down.
async fn sync_and_report(backend: &BackendHandle) {
    let state = &backend.state;
    match crate::sync_all(state).await {
        Ok(n) => {
            if let Err(e) = crate::status::record_sync(&state.pool, crate::now_ms()).await {
                tracing::warn!(%e, "sync succeeded but recording it failed");
            }
            backend.emit(BackendEvent::SyncFinished { upserted: n });
            crate::upcoming::refresh(&state.pool, state.demo).await;
            // The bar widget re-reads the file above by itself; the tray is
            // in this process and has to be told (spec 2026-08-29 §3).
            crate::tray::refresh(backend);
            crate::invites::after_sync(backend).await;
        }
        // No token yet, offline, revoked consent — all normal. Retry next tick.
        Err(e) => {
            tracing::warn!(%e, "background sync failed");
            backend.emit(BackendEvent::SyncFailed {
                message: sync_failed_message(&e),
            });
        }
    }
}

/// Starts the background ticker. Never panics the app: a failed sync is logged
/// and retried on the next tick.
pub fn spawn(backend: BackendHandle) {
    let task_backend = backend.clone();
    backend.spawn(async move {
        let mut ticker = tokio::time::interval(TICK);
        loop {
            ticker.tick().await;
            let (pool, demo) = (task_backend.state.pool.clone(), task_backend.state.demo);

            let now = crate::now_ms();
            let last = crate::status::last_sync_ms(&pool).await.ok().flatten();

            if !should_sync(demo, last, now, interval_ms(&pool).await)
                || crate::sync_turn().try_lock().is_err()
            {
                continue;
            }

            sync_and_report(&task_backend).await;
        }
    });
}

pub enum SyncRequest {
    Focus,
    WiderHistory,
}

impl SyncRequest {
    async fn should_start(self, pool: &SqlitePool, demo: bool) -> bool {
        if !may_sync(demo) {
            return false;
        }
        match self {
            // A recent or running sync covered the old window. The new
            // pass waits its turn in sync_all and reads the wider setting.
            Self::WiderHistory => true,
            Self::Focus => {
                let last = crate::status::last_sync_ms(pool).await.ok().flatten();
                focus_should_sync(demo, last, crate::now_ms()) && crate::sync_turn().try_lock().is_ok()
            }
        }
    }

    pub fn request(self, backend: &BackendHandle) {
        let backend = backend.clone();
        let spawn_backend = backend.clone();
        backend.spawn(async move {
            if self
                .should_start(&spawn_backend.state.pool, spawn_backend.state.demo)
                .await
            {
                sync_and_report(&spawn_backend).await;
            }
        });
    }
}

/// Window focus is throttled to avoid starting one sync per alt-tab.
pub fn request_now(backend: &BackendHandle) {
    SyncRequest::Focus.request(backend);
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_785_715_200_000;

    #[tokio::test]
    async fn wider_history_starts_a_pass_even_after_a_recent_sync_or_during_one() {
        let pool = omacal_store::connect_memory().await.unwrap();
        crate::status::record_sync(&pool, crate::now_ms()).await.unwrap();
        assert!(!SyncRequest::Focus.should_start(&pool, false).await);
        assert!(SyncRequest::WiderHistory.should_start(&pool, false).await);

        crate::status::record_sync(&pool, 0).await.unwrap();
        let _running = crate::sync_turn().lock().await;
        assert!(!SyncRequest::Focus.should_start(&pool, false).await);
        assert!(SyncRequest::WiderHistory.should_start(&pool, false).await);
        assert!(!SyncRequest::WiderHistory.should_start(&pool, true).await);
    }

    #[test]
    fn a_never_synced_store_is_due_immediately() {
        assert!(due(None, NOW, DEFAULT_INTERVAL_MS));
    }

    #[test]
    fn a_recent_sync_is_not_due() {
        assert!(!due(Some(NOW - 60_000), NOW, DEFAULT_INTERVAL_MS));
    }

    #[test]
    fn a_stale_sync_is_due() {
        assert!(due(Some(NOW - 6 * 60_000), NOW, DEFAULT_INTERVAL_MS));
    }

    #[test]
    fn exactly_at_the_interval_is_due() {
        assert!(due(Some(NOW - DEFAULT_INTERVAL_MS), NOW, DEFAULT_INTERVAL_MS));
    }

    /// After the laptop sleeps, the clock jumps far forward. That must read as
    /// due, not as a negative elapsed time.
    #[test]
    fn a_long_sleep_reads_as_due() {
        assert!(due(Some(NOW - 8 * 3_600_000), NOW, DEFAULT_INTERVAL_MS));
    }

    /// A clock moved backwards must not wedge sync off forever.
    #[test]
    fn a_future_timestamp_is_treated_as_due() {
        assert!(due(Some(NOW + 3_600_000), NOW, DEFAULT_INTERVAL_MS));
    }

    /// `due()` alone would return true for both cases here — this only passes
    /// because `should_sync` also carries the demo term.
    #[test]
    fn demo_mode_never_syncs_however_overdue() {
        assert!(!should_sync(true, None, NOW, DEFAULT_INTERVAL_MS));
        assert!(!should_sync(true, Some(NOW - 8 * 3_600_000), NOW, DEFAULT_INTERVAL_MS));
    }

    #[test]
    fn a_real_account_still_syncs_when_due() {
        assert_eq!(
            should_sync(false, None, NOW, DEFAULT_INTERVAL_MS),
            due(None, NOW, DEFAULT_INTERVAL_MS),
        );
        assert_eq!(
            should_sync(false, Some(NOW - 60_000), NOW, DEFAULT_INTERVAL_MS),
            due(Some(NOW - 60_000), NOW, DEFAULT_INTERVAL_MS),
        );
        assert_eq!(
            should_sync(false, Some(NOW - 6 * 60_000), NOW, DEFAULT_INTERVAL_MS),
            due(Some(NOW - 6 * 60_000), NOW, DEFAULT_INTERVAL_MS),
        );
    }

    #[test]
    fn may_sync_is_false_in_demo_mode_and_true_otherwise() {
        assert!(!may_sync(true));
        assert!(may_sync(false));
    }

    /// Alt-tabbing back into the window a few seconds after a sync must not
    /// spend another round of Google's quota on data that cannot have changed.
    #[test]
    fn a_focus_immediately_after_a_sync_does_not_sync_again() {
        assert!(!focus_should_sync(false, Some(NOW - 1_000), NOW));
        assert!(!focus_should_sync(false, Some(NOW - (FOCUS_MIN_INTERVAL_MS - 1)), NOW));
    }

    /// But focus is still the "give me fresh data" gesture, so the wait is
    /// seconds rather than the ticker's minutes.
    #[test]
    fn a_focus_after_the_focus_interval_syncs() {
        assert!(focus_should_sync(false, Some(NOW - FOCUS_MIN_INTERVAL_MS), NOW));
        assert!(focus_should_sync(false, Some(NOW - 10 * 60_000), NOW));
        // A store that has never synced syncs on the first focus.
        assert!(focus_should_sync(false, None, NOW));
    }

    /// A focus one minute after a sync would be refused by the ticker's
    /// interval and allowed by the focus one — that difference is the point.
    #[test]
    fn the_focus_floor_is_shorter_than_the_tick_interval() {
        const { assert!(FOCUS_MIN_INTERVAL_MS < DEFAULT_INTERVAL_MS) };
        let a_minute_ago = Some(NOW - 60_000);
        assert!(focus_should_sync(false, a_minute_ago, NOW));
        assert!(!should_sync(false, a_minute_ago, NOW, DEFAULT_INTERVAL_MS));
    }

    /// Demo mode is refused on the focus path too, however overdue.
    #[test]
    fn a_focus_in_demo_mode_never_syncs() {
        assert!(!focus_should_sync(true, None, NOW));
        assert!(!focus_should_sync(true, Some(NOW - 8 * 3_600_000), NOW));
    }

    /// The failure the user sees must be a sentence they can act on, and must
    /// not carry the underlying error: a `toml` parse failure in `config.toml`
    /// quotes the offending line, which may be the client secret.
    #[test]
    fn the_sync_failed_payload_carries_no_error_detail() {
        let secret = "GOCSPX-pretend-client-secret";
        let e = anyhow::anyhow!(
            "TOML parse error at line 2\n  |\n2 | client_secret = \"{secret}\"\n  | ^"
        );
        let printed = sync_failed_payload(&e).to_string();

        assert!(!printed.contains(secret), "the error leaked into the UI payload: {printed}");
        assert!(!printed.contains("TOML"), "the raw error leaked into the UI payload: {printed}");
        assert!(!printed.contains("Google"), "an untyped failure must not blame Google: {printed}");
        assert!(printed.contains("Sync failed"));
        assert_eq!(sync_failed_payload(&e), sync_failed_payload(&anyhow::anyhow!("anything else")));
    }

    #[test]
    fn sync_failed_names_one_two_or_more_targets_and_deduplicates() {
        let msg_of = |targets: Vec<&str>| {
            let err: anyhow::Error = SyncFailed::new(
                "failed".into(),
                targets.into_iter().map(str::to_string).collect(),
            )
            .into();
            sync_failed_payload(&err)["message"].as_str().unwrap().to_string()
        };

        assert_eq!(
            msg_of(vec!["mragg (dav.example.org)"]),
            "Sync failed for mragg (dav.example.org). OmaCal will keep trying."
        );
        assert_eq!(
            msg_of(vec!["Google (me@gmail.com)", "Google (me@gmail.com)"]),
            "Sync failed for Google (me@gmail.com). OmaCal will keep trying.",
            "several calendars failing on one account name the account once"
        );
        assert_eq!(
            msg_of(vec!["Google (me@gmail.com)", "mragg (dav.example.org)"]),
            "Sync failed for Google (me@gmail.com) and mragg (dav.example.org). OmaCal will keep trying."
        );
        assert_eq!(
            msg_of(vec![
                "Google (me@gmail.com)",
                "mragg (dav.example.org)",
                "School Holidays",
            ]),
            "Sync failed for Google (me@gmail.com), mragg (dav.example.org) and 1 more. OmaCal will keep trying."
        );
        assert_eq!(
            msg_of(vec![
                "Google (me@gmail.com)",
                "mragg (dav.example.org)",
                "School Holidays",
                "ana@uni.edu (sogo.uni.edu)",
            ]),
            "Sync failed for Google (me@gmail.com), mragg (dav.example.org) and 2 more. OmaCal will keep trying."
        );
        assert_eq!(msg_of(vec![]), SYNC_FAILED_MESSAGE);
    }

    #[tokio::test]
    async fn the_interval_defaults_when_unset() {
        let pool = omacal_store::connect_memory().await.unwrap();
        assert_eq!(interval_ms(&pool).await, DEFAULT_INTERVAL_MS);
    }

    #[tokio::test]
    async fn the_interval_is_configurable_from_settings() {
        let pool = omacal_store::connect_memory().await.unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('sync_interval_ms', '120000')")
            .execute(&pool).await.unwrap();
        assert_eq!(interval_ms(&pool).await, 120_000);
    }

    #[tokio::test]
    async fn an_absurd_interval_is_clamped_not_obeyed() {
        let pool = omacal_store::connect_memory().await.unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('sync_interval_ms', '100')")
            .execute(&pool).await.unwrap();
        // A 100 ms poll would hammer Google and burn quota.
        assert_eq!(interval_ms(&pool).await, MIN_INTERVAL_MS);
    }

    #[tokio::test]
    async fn a_garbage_interval_falls_back_to_the_default() {
        let pool = omacal_store::connect_memory().await.unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('sync_interval_ms', 'soon')")
            .execute(&pool).await.unwrap();
        assert_eq!(interval_ms(&pool).await, DEFAULT_INTERVAL_MS);
    }
}
