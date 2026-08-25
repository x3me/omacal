// Learn more about Tauri commands at https://tauri.app/develop/calling-rust/

mod accounts;
mod browser;
mod caldav_account;
mod cli;
mod cli_skill;
mod cli_tasks;
mod cli_write;
mod caldav_write;
mod calendars;
mod commands;
mod combined;
#[cfg(target_os = "linux")]
mod edge_cursor;
mod errors;
mod event_link;
mod events;
mod export;
mod fixtures;
mod font;
mod geocode;
mod hidden;
/// Test-only: the golden-file mechanism the UI fixtures read. Gated so nothing
/// that reads or writes `ui/tests/` is compiled into the shipped app.
#[cfg(test)]
mod golden;
pub(crate) mod webcal_subscription;
mod icu_tz;
mod import;
mod invites;
mod ipc;
mod logging;
mod maps;
mod notify;
#[cfg(target_os = "macos")]
mod notify_mac;
mod notify_loop;
#[cfg(target_os = "linux")]
mod nvidia;
mod pinch;
mod proposal;
mod restart;
mod resume;
mod search;
mod settings;
mod snooze;
mod status;
mod sync_loop;
mod tasks;
mod theme;
mod system_theme;
mod theme_watch;
mod tray;
mod menubar;
mod tray_date;
mod tz_watch;
#[cfg(target_os = "linux")]
mod omarchy_plugin;
mod upcoming;
mod update;
mod weather;
mod webkit_exit;
mod write;
mod zoom;

use sqlx::SqlitePool;
use tauri::Manager;

/// Live credentials for one account, held for the process lifetime.
///
/// Deliberately has no `Debug`: a derived one would print both secrets, and a
/// leaked refresh token never expires.
pub struct CachedTokens {
    refresh_token: String,
    access_token: String,
    /// When the access token stops being usable, already carrying its safety margin.
    expires_at_ms: i64,
}

pub struct AppState {
    pub pool: SqlitePool,
    /// True when running on synthetic demo data; surfaced to the UI via
    /// `get_status` so it can show the `DEMO DATA` badge.
    pub demo: bool,
    /// Keyed by account email.
    ///
    /// Without this, every sync re-read the Keychain and re-exchanged a refresh
    /// token that was still valid for the best part of an hour. macOS prompts
    /// for Keychain access per binary, and an unsigned `cargo tauri dev` build
    /// changes hash on every rebuild — so "Always Allow" never stuck and the
    /// prompt returned every few minutes. One read per launch instead.
    pub tokens: tokio::sync::Mutex<std::collections::HashMap<String, CachedTokens>>,
    /// Accounts whose refresh token the token endpoint has pronounced dead —
    /// `invalid_grant` and its siblings, the answers that never change on
    /// retry. Sync skips these instead of re-asking Google every five minutes,
    /// and `get_status` surfaces them so the UI can offer the one thing that
    /// helps: signing in again. Cleared per account by a successful sign-in.
    ///
    /// In memory only, deliberately: on relaunch the first sync re-discovers a
    /// dead token in one request, which is cheaper than keeping a database
    /// column truthful.
    ///
    /// A `BTreeSet` so `get_status` reports a stable order; a blocking mutex
    /// because no holder crosses an await.
    pub reauth: std::sync::Mutex<std::collections::BTreeSet<String>>,
    /// A newer published release, once the daily check has found one —
    /// `None` until then. Set by `update::spawn`, carried to the UI on
    /// `get_status`, and read back by `open_latest_release` for the URL to
    /// open. In memory only: on relaunch the first check re-learns it in one
    /// request, same reasoning as `reauth`.
    pub update: std::sync::Mutex<Option<update::UpdateNotice>>,
    /// When the release endpoint was last asked, ms epoch; `0` for never.
    /// What `update::check_on_focus` rates its floor against, so an
    /// alt-tab is not a request to poll GitHub. Atomic rather than another
    /// mutex: one stamp, written after each check, read on each focus.
    pub update_checked_at: std::sync::atomic::AtomicI64,
    /// The `quit_on_close` setting, mirrored where a synchronous handler can
    /// read it. `WindowEvent::CloseRequested` has to decide before the window
    /// goes, with no runtime to await a query on, so the row is read once at
    /// startup and re-stored by `settings::Setting::QuitOnClose`. Atomic for
    /// `update_checked_at`'s reason: one flag, written on a toggle, read on
    /// a close.
    pub quit_on_close: std::sync::atomic::AtomicBool,
    /// The system zone's new IANA name, once `tz_watch` has seen it move out
    /// from under this process — `None` until then. Carried to the UI on
    /// `get_status`, where it becomes the restart banner. In memory only,
    /// and deliberately never cleared while the process lives: the process
    /// zone is fixed at launch, so nothing short of the restart the banner
    /// offers can make the fact stop being true.
    pub system_tz_change: std::sync::Mutex<Option<String>>,
    /// The date a *fresh* launch was asked to open on (`omacal 2026-09-01`
    /// with no instance yet running — the running-instance case never lands
    /// here, it arrives over the single-instance channel while a webview
    /// already listens). Parked because the webview does not exist yet, and
    /// collected exactly once by `take_open_date`: a date is an instruction,
    /// not a state, and a later reader replaying it would yank the calendar
    /// back to a day the user has already navigated away from.
    pub open_date: std::sync::Mutex<Option<String>>,
    /// Requested history span, seeded from settings at startup. A settings
    /// writer holds this mutex through the database commit and cache update.
    /// Fetches copy the span before making any network requests.
    pub history_months: tokio::sync::Mutex<i64>,
}

/// The notification transport, managed on its own rather than inside
/// [`AppState`]: it exists only on desktop and only once `setup` has built
/// it, and `AppState` is constructed by tests that must not need one.
/// Readers use `try_state`, so its absence means "post nowhere" instead of a
/// panic.
pub(crate) struct NotifierHandle(pub(crate) std::sync::Arc<dyn notify::Notifier>);

/// The title bar style the shipped `tauri.conf.json` actually asked for.
///
/// Read back off the resolved config rather than restated here, so the window
/// and the header cannot disagree about whether the controls overlay the
/// content — see `status::controls_overlay_content`. `first()`, because this
/// app has exactly one window and the config's own list is what defines it;
/// a config with no window at all cannot have an overlaid title bar, and
/// `TitleBarStyle`'s default (`Visible`) says so.
fn configured_title_bar_style(app: &tauri::AppHandle) -> tauri::TitleBarStyle {
    app.config().app.windows.first().map(|w| w.title_bar_style).unwrap_or_default()
}

#[tauri::command]
async fn get_status(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<status::AppStatus, String> {
    // `cfg!`, not a runtime probe: this is decided when the binary is built,
    // and the Omarchy build and the macOS build are different binaries.
    let overlay = status::controls_overlay_content(
        configured_title_bar_style(&app),
        cfg!(target_os = "macos"),
    );
    let needs_reauth: Vec<String> =
        state.reauth.lock().expect("reauth mark poisoned").iter().cloned().collect();
    let update = state.update.lock().expect("update notice poisoned").clone();
    let tz_change = state.system_tz_change.lock().expect("tz change poisoned").clone();
    let version = app.package_info().version.to_string();
    let self_update = update::may_self_update(
        update::running_as_appimage(), cfg!(target_os = "macos"), state.demo,
    );
    status::read_status(
        &state.pool, state.demo, overlay, self_update, needs_reauth, update, tz_change, version,
    )
    .await
    .map_err(|e| e.to_string())
}

/// Every appearance the settings pane offers, with the palette it would
/// paint — for the theme picker's previews, so a card is drawn in exactly the
/// colours choosing it gives. `Auto` is previewed as it resolves right now:
/// the Omarchy theme, or the theme chosen for the system's light or dark.
#[tauri::command]
async fn appearance_previews(state: tauri::State<'_, AppState>) -> Result<Vec<AppearancePreview>, String> {
    use theme::Appearance as A;
    let auto = settings::auto_pair(&state.pool).await;
    Ok([A::Auto, A::Light, A::Dark, A::TokyoNight, A::CatppuccinMocha, A::CatppuccinLatte, A::RosePineDawn, A::RetroBloom, A::Daylight, A::DaylightDark]
        .into_iter()
        .map(|appearance| AppearancePreview {
            appearance,
            palette: theme::resolve(theme::omarchy_theme_dir().as_deref(), appearance, auto),
        })
        .collect())
}

#[derive(serde::Serialize)]
struct AppearancePreview {
    appearance: theme::Appearance,
    palette: theme::Palette,
}

#[tauri::command]
async fn get_palette(state: tauri::State<'_, AppState>) -> Result<theme::Palette, String> {
    // The stored choice decides this, not the theme directory alone — see
    // `theme::resolve`. Read per call rather than cached: this runs once at
    // startup and again on a settings change, and a cache would be a second
    // authority on which palette is current.
    Ok(theme::resolve(
        theme::omarchy_theme_dir().as_deref(),
        settings::appearance(&state.pool).await,
        settings::auto_pair(&state.pool).await,
    ))
}

/// WebKitGTK draws its form-control popups — the `<select>` menu, the date
/// picker's calendar — with the **GTK theme**, not the page's `color-scheme`,
/// so the webview's own dark declaration (theme.ts) never reaches them and
/// they open white over a dark app. GTK has to be told separately. Main
/// thread only: GTK settings are not Send, so the theme watcher routes its
/// calls through `run_on_main_thread`.
pub(crate) fn apply_gtk_dark_hint(is_dark: bool) {
    #[cfg(target_os = "linux")]
    {
        use gtk::prelude::GtkSettingsExt;
        if let Some(settings) = gtk::Settings::default() {
            // Inside an AppImage the widget theme is the bundled GTK's own
            // Adwaita, whatever the desktop names — the launch hook's rule
            // ("custom themes are broken" against a bundled toolkit), kept
            // here now that `apply_gtk_theme_early` has taken the hook's
            // `GTK_THEME` away so that the *variant* can follow the palette.
            if std::env::var_os("APPIMAGE").is_some() {
                settings.set_gtk_theme_name(Some("Adwaita"));
            }
            settings.set_gtk_application_prefer_dark_theme(is_dark);
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = is_dark;
}

/// The date this process was launched to show, if any — and taking it *is*
/// the read, so a remount can never replay it. See `AppState::open_date`.
#[tauri::command]
fn take_open_date(state: tauri::State<'_, AppState>) -> Option<String> {
    state.open_date.lock().expect("open date poisoned").take()
}

/// The display zone: every day boundary in the week grid is computed
/// against this. The zone frozen at launch ([`effective_timezone`]), the
/// same one every label and every written `TZID` come from. It used to read
/// the system zone live, so after the machine's zone changed the grid's
/// days moved to the new zone (within jiff's five-minute cache) while the
/// labels, the writes and the webview's own clock stayed in the old one.
fn display_tz(pool: &SqlitePool) -> String {
    let _ = pool;
    effective_timezone()
}

/// `pad` on every day-grid command (2026-09-03): that many days either side
/// of the window asked for, in the same payload, so the grid can slide into
/// them under a finger before a fetch for the new window lands. The window
/// itself is what the caller names; the padding is the backend's to walk
/// out in the display zone. Bounded so a malformed invoke cannot widen one
/// view into an unbounded query, the same reason `get_range` checks its
/// count.
const MAX_PAD_DAYS: u8 = 14;

fn checked_pad(pad: Option<u8>) -> Result<usize, String> {
    let pad = pad.unwrap_or(0);
    if pad > MAX_PAD_DAYS {
        return Err(format!("padding is at most {MAX_PAD_DAYS} days"));
    }
    Ok(pad as usize)
}

#[tauri::command]
async fn get_week(
    state: tauri::State<'_, AppState>,
    week_start_ms: i64,
    pad: Option<u8>,
) -> Result<commands::WeekPayload, String> {
    get_days_impl(&state.pool, week_start_ms, 7, checked_pad(pad)?).await
}

#[tauri::command]
async fn get_day(
    state: tauri::State<'_, AppState>,
    day_start_ms: i64,
    pad: Option<u8>,
) -> Result<commands::WeekPayload, String> {
    get_days_impl(&state.pool, day_start_ms, 1, checked_pad(pad)?).await
}

/// A rolling Week-view window beginning at `day_start_ms`. The settings UI
/// offers exactly these three sizes; validate again at the command boundary so
/// a malformed invoke cannot turn one calendar view into an unbounded query.
#[tauri::command]
async fn get_range(
    state: tauri::State<'_, AppState>,
    day_start_ms: i64,
    day_count: u8,
    pad: Option<u8>,
) -> Result<commands::WeekPayload, String> {
    if !matches!(day_count, 3 | 5 | 7) {
        return Err("the rolling week can show 3, 5, or 7 days".to_string());
    }
    get_days_impl(&state.pool, day_start_ms, day_count as usize, checked_pad(pad)?).await
}

/// `day_count` days from `day_start_ms`, with `pad` more on either side —
/// see `MAX_PAD_DAYS`. The padded start is walked back in the display zone,
/// so the window the caller named begins exactly `pad` columns in.
async fn get_days_impl(
    pool: &SqlitePool,
    day_start_ms: i64,
    day_count: usize,
    pad: usize,
) -> Result<commands::WeekPayload, String> {
    let tz = display_tz(pool);
    let start_ms = if pad == 0 {
        day_start_ms
    } else {
        commands::day_start_shifted(day_start_ms, -(pad as i64), &tz)
    };
    let n = day_count + 2 * pad;
    // Widen by a day either side so an event that begins just before the range
    // (or a DST-lengthened final day) is not missed.
    const DAY: i64 = 24 * 3_600_000;
    let events = omacal_store::events_in_window(
        pool,
        start_ms - DAY,
        start_ms + (n as i64 + 1) * DAY,
    )
    .await
    .map_err(|e| e.to_string())?;
    let events = settings::shown_events(pool, events).await;
    Ok(if settings::combine_identical_events(pool).await {
        commands::assemble_days_combining(&events, start_ms, n, &tz, true)
    } else if n == 7 {
        commands::assemble_week(&events, start_ms, &tz)
    } else {
        commands::assemble_days(&events, start_ms, n, &tz)
    })
}

#[tauri::command]
async fn get_month(
    state: tauri::State<'_, AppState>,
    year: i32,
    month: u32,
) -> Result<commands::MonthPayload, String> {
    let tz = display_tz(&state.pool);
    // Read once and passed to both, deliberately: `month_grid_start_ms` sizes
    // the fetch window and `assemble_month` recomputes the same anchor, so two
    // separate reads could straddle a settings change and leave the window
    // short of the grid by up to six days.
    let week_start = settings::read_settings(&state.pool).await.week_start;
    let grid_start_ms = commands::month_grid_start_ms(year, month, &tz, week_start);
    // Same widening as `get_week`/`get_day`, for the same reason: an event
    // that begins just before the 42-day grid, or a DST-lengthened edge day,
    // must not be missed.
    const DAY: i64 = 24 * 3_600_000;
    let events = omacal_store::events_in_window(
        &state.pool,
        grid_start_ms - DAY,
        grid_start_ms + 43 * DAY,
    )
    .await
    .map_err(|e| e.to_string())?;
    let events = settings::shown_events(&state.pool, events).await;
    Ok(if settings::combine_identical_events(&state.pool).await {
        commands::assemble_month_combining(&events, year, month, &tz, week_start, true)
    } else { commands::assemble_month(&events, year, month, &tz, week_start) })
}

#[tauri::command]
async fn get_year(
    state: tauri::State<'_, AppState>,
    year: i32,
) -> Result<commands::YearPayload, String> {
    let tz = display_tz(&state.pool);
    let week_start = settings::read_settings(&state.pool).await.week_start;
    get_year_impl(&state.pool, year, &tz, week_start, synced_window(&state, now_ms()).await, state.demo).await
}

async fn year_coverage(pool: &SqlitePool, requested: (i64, i64), demo: bool) -> Result<(i64, i64), String> {
    if demo { return Ok(requested); }
    omacal_store::history::displayed_window(pool, requested).await.map_err(|e| e.to_string())
}

async fn get_year_impl(
    pool: &SqlitePool, year: i32, tz: &str, week_start: settings::WeekStart,
    requested: (i64, i64), demo: bool,
) -> Result<commands::YearPayload, String> {
    let covered = year_coverage(pool, requested, demo).await?;
    let year_start_ms = commands::year_start_ms(year, tz);
    let next_year_start_ms = commands::year_start_ms(year + 1, tz);
    // Same widening as `get_week`/`get_day`/`get_month`, for the same reason:
    // an event that begins just before the year, or a DST-lengthened edge
    // day, must not be missed.
    const DAY: i64 = 24 * 3_600_000;
    let events = omacal_store::all_day_events_in_window(
        pool,
        year_start_ms - DAY,
        next_year_start_ms + DAY,
    )
    .await
    .map_err(|e| e.to_string())?;
    let events = settings::shown_events(pool, events).await;
    Ok(commands::assemble_year_with(&events, year, tz, week_start, covered))
}

#[tauri::command]
async fn get_big_year(
    state: tauri::State<'_, AppState>,
    year: i32,
) -> Result<commands::BigYearPayload, String> {
    let tz = display_tz(&state.pool);
    let week_start = settings::read_settings(&state.pool).await.week_start;
    get_big_year_impl(&state.pool, year, &tz, week_start, synced_window(&state, now_ms()).await, state.demo).await
}

/// The body of `get_big_year`, minus the Tauri `State` wrapper so it is
/// reachable from a test — same reasoning as `sign_in_impl`.
async fn get_big_year_impl(
    pool: &SqlitePool,
    year: i32,
    tz: &str,
    week_start: settings::WeekStart,
    requested: (i64, i64),
    demo: bool,
) -> Result<commands::BigYearPayload, String> {
    let covered = year_coverage(pool, requested, demo).await?;
    let ribbon_start_ms = commands::big_year_start_ms(year, tz, week_start);
    // Same widening as `get_week`/`get_day`/`get_month`/`get_year`, for the
    // same reason: an event that begins just before the 392-day ribbon, or a
    // DST-lengthened edge day, must not be missed.
    const DAY: i64 = 24 * 3_600_000;
    let events = omacal_store::all_day_events_in_window(
        pool,
        ribbon_start_ms - DAY,
        ribbon_start_ms + 393 * DAY,
    )
    .await
    .map_err(|e| e.to_string())?;
    let events = settings::shown_events(pool, events).await;
    let combine = settings::combine_identical_events(pool).await;
    Ok(commands::assemble_big_year_combining(&events, year, tz, week_start, combine, covered))
}

pub(crate) const KEYRING_SERVICE: &str = "omacal";

/// Google's Calendar API root. A constant so the one place that overrides it —
/// a test pointing `sync_accounts` at a local mock — is the only place a
/// different value can come from.
const GOOGLE_CALENDAR_API: &str = "https://www.googleapis.com/calendar/v3";

#[derive(serde::Deserialize)]
struct Config {
    client_id: String,
    client_secret: String,
}

/// The pair baked into official release builds, and only those: absent unless
/// the build ran with `OMACAL_CLIENT_ID`/`OMACAL_CLIENT_SECRET` set
/// (distribution.md §1). `option_env!` reads them at *compile* time, so a dev
/// build on a machine without the env vars carries `None` and behaves exactly
/// as it always has. The values arrive in CI as repository secrets; they are
/// extractable from any shipped binary regardless — Google's own position for
/// installed apps — and keeping them out of source is what keeps rotation
/// meaningful.
const EMBEDDED_CLIENT_ID: Option<&str> = option_env!("OMACAL_CLIENT_ID");
const EMBEDDED_CLIENT_SECRET: Option<&str> = option_env!("OMACAL_CLIENT_SECRET");
/// Zoom's native/public OAuth client id. Unlike Google's installed-app client,
/// a Zoom PKCE client has no secret; official builds may therefore carry this
/// one non-secret value independently of the Google pair above.
const EMBEDDED_ZOOM_PUBLIC_CLIENT_ID: Option<&str> = option_env!("OMACAL_ZOOM_PUBLIC_CLIENT_ID");

/// Reads `~/.config/omacal/config.toml`, which holds the Google Cloud client
/// credentials (spec §9), falling back to the embedded pair when the file is
/// absent.
fn load_config() -> anyhow::Result<Config> {
    let home = std::env::var("HOME")?;
    let path = std::path::Path::new(&home).join(".config/omacal/config.toml");
    load_config_from(&path, EMBEDDED_CLIENT_ID, EMBEDDED_CLIENT_SECRET)
}

/// The precedence, stated once: **a present `config.toml` always wins** —
/// including by failing loudly when it is malformed or unreadable, because
/// falling back to the embedded pair on a broken file would silently sign the
/// user into a client they did not choose. The embedded pair applies only
/// when the file is *absent* (and only when the build actually baked one in;
/// an empty env var counts as not baked). Only when neither exists does the
/// "no config at …" error appear — the same message as always, which
/// `errors.rs` safelists by that exact prefix.
///
/// Separate from `load_config` and parameterised on the embedded pair because
/// `option_env!` is decided when the binary compiles: a test cannot vary it,
/// but it can vary these arguments, and the precedence is the entire behaviour
/// worth pinning.
fn load_config_from(
    path: &std::path::Path,
    embedded_id: Option<&str>,
    embedded_secret: Option<&str>,
) -> anyhow::Result<Config> {
    match std::fs::read_to_string(path) {
        Ok(src) => Ok(toml::from_str(&src)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            fn baked(v: Option<&str>) -> Option<&str> {
                v.filter(|s| !s.trim().is_empty())
            }
            match (baked(embedded_id), baked(embedded_secret)) {
                (Some(id), Some(secret)) => Ok(Config {
                    client_id: id.to_string(),
                    client_secret: secret.to_string(),
                }),
                _ => Err(anyhow::anyhow!(
                    "no config at {}: {e}. Create it with client_id and client_secret.",
                    path.display()
                )),
            }
        }
        Err(e) => Err(anyhow::anyhow!("config at {} is unreadable: {e}", path.display())),
    }
}

#[derive(Default, serde::Deserialize)]
struct ZoomConfig {
    zoom_public_client_id: Option<String>,
}

/// Reads the optional Zoom native-app client id without requiring Google to be
/// configured. This matters for a CalDAV-only user: Zoom conferencing is an
/// independent connection and must not fail merely because `client_id` and
/// `client_secret` are absent from the same file.
pub(crate) fn load_zoom_public_client_id() -> anyhow::Result<Option<String>> {
    let home = std::env::var("HOME")?;
    let path = std::path::Path::new(&home).join(".config/omacal/config.toml");
    load_zoom_public_client_id_from(&path, EMBEDDED_ZOOM_PUBLIC_CLIENT_ID)
}

fn load_zoom_public_client_id_from(
    path: &std::path::Path,
    embedded_id: Option<&str>,
) -> anyhow::Result<Option<String>> {
    let clean = |value: Option<String>| value.filter(|s| !s.trim().is_empty());
    match std::fs::read_to_string(path) {
        Ok(src) => {
            let cfg: ZoomConfig = toml::from_str(&src)?;
            Ok(clean(cfg.zoom_public_client_id))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Ok(clean(embedded_id.map(str::to_string)))
        }
        Err(e) => Err(anyhow::anyhow!("config at {} is unreadable: {e}", path.display())),
    }
}

fn store_refresh_token(email: &str, token: &str) -> anyhow::Result<()> {
    keyring::Entry::new(KEYRING_SERVICE, email)?.set_password(token)?;
    Ok(())
}

fn load_refresh_token(email: &str) -> anyhow::Result<String> {
    Ok(keyring::Entry::new(KEYRING_SERVICE, email)?.get_password()?)
}

/// One pending consent attempt across windows; cancellation stops its listener.
#[derive(Default)]
struct SignInAttempt(std::sync::Mutex<Option<std::sync::Arc<std::sync::atomic::AtomicBool>>>);

#[tauri::command]
fn cancel_sign_in(attempt: tauri::State<'_, SignInAttempt>) {
    if let Some(cancelled) = attempt.0.lock().expect("sign-in lock poisoned").as_ref() {
        cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Runs interactive consent, code exchange, keyring write and account bootstrap.
#[tauri::command]
async fn sign_in(attempt: tauri::State<'_, SignInAttempt>, state: tauri::State<'_, AppState>) -> Result<String, String> {
    let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let mut active = attempt.0.lock().expect("sign-in lock poisoned");
        if active.is_some() { return Err("Sign-in is already in progress.".into()); }
        *active = Some(cancelled.clone());
    }
    let result = sign_in_impl(&state.pool, state.demo, cancelled).await;
    *attempt.0.lock().expect("sign-in lock poisoned") = None;
    let email = result?;
    forget_stale_credentials(
        &mut *state.tokens.lock().await,
        &mut state.reauth.lock().expect("reauth mark poisoned"),
        &email,
    );
    Ok(email)
}

/// What a successful (re-)sign-in resets for its account.
///
/// The cached tokens first: `access_token_for` prefers the cache's refresh
/// token over the keyring's, so after a re-sign-in the cache still holds the
/// dead pair that forced it — and would keep presenting it, turning the fresh
/// consent into no fix at all. The reauth mark second, so the account rejoins
/// the sync rotation. Other accounts' entries are none of this function's
/// business: reconnecting one account must not log out another's cache.
fn forget_stale_credentials(
    tokens: &mut std::collections::HashMap<String, CachedTokens>,
    reauth: &mut std::collections::BTreeSet<String>,
    email: &str,
) {
    tokens.remove(email);
    reauth.remove(email);
}

/// What the user reads when no browser could be started. Fixed literal, in
/// `errors::SAFE_EXACT`: a launcher failure carries no secret, and the
/// opaque fallback is what cost issue #1's reporter their afternoon — the
/// one fact that pointed at the cause was the one thing withheld.
pub(crate) const BROWSER_FAILED: &str =
    "Could not open a browser. Open your browser once and try again.";

/// The body of `sign_in`, minus the Tauri `State` wrapper so it is reachable
/// from a test. The demo gate is the first statement for the same reason it is
/// in `sync_now`: everything below it reads the config file, the keyring and
/// Google, and demo mode has no business touching any of the three.
async fn sign_in_impl(pool: &SqlitePool, demo: bool, cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>) -> Result<String, String> {
    demo_sync_guard(demo)?;

    async fn inner(pool: &SqlitePool, cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>) -> anyhow::Result<String> {
        let cfg = load_config()?;
        let pkce = omacal_google::auth::generate_pkce();
        let (listener, redirect_uri) = omacal_google::auth::bind_loopback()?;
        let csrf = omacal_google::auth::generate_pkce().verifier;

        let url = omacal_google::auth::authorize_url(
            &cfg.client_id, &redirect_uri, &pkce.challenge, &csrf,
        );
        // Accepting starts BEFORE the consent page opens, not after it
        // (issue #100). Google redirects the moment the user approves, and
        // opening the browser first left a window in which the request could
        // arrive with nothing yet reading the socket — the connection
        // completed into the kernel's backlog and the tab waited on a reply
        // nobody would write. The listener is bound by now either way, so
        // this is ordering, not a new guarantee; what it removes is a race
        // that only ever resolved by luck.
        //
        // Deadline on the listener, not on this future: a `tokio::time::timeout`
        // here would return while the blocking thread stayed parked in
        // `accept()` for the life of the process.
        let listener_cancelled = cancelled.clone();
        let waiting = tokio::task::spawn_blocking(move || {
            omacal_google::auth::wait_for_redirect_cancellable(
                listener,
                omacal_google::auth::SIGN_IN_TIMEOUT,
                &listener_cancelled,
            )
        });

        // Through `browser`, not `open::that`: an AppImage's environment
        // crashes the browser it spawns (issue #1). And loudly on failure —
        // this exact spot failed silently on Arch for three releases, with
        // nothing logged and the message withheld by `errors::user_facing`.
        tracing::info!("sign-in: opening the consent page");
        if let Err(e) = crate::browser::open_external(&url) {
            tracing::warn!(%e, "sign-in: could not open a browser");
            // Nothing will ever arrive on that socket, so the accept loop is
            // told to stop rather than left parked for the full three-minute
            // sign-in timeout. The flag is this attempt's own — `sign_in`
            // makes a fresh one per call — so setting it cannot reach a
            // later sign-in.
            cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
            let _ = waiting.await;
            anyhow::bail!(BROWSER_FAILED);
        }

        let redirect = waiting.await??;

        if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
            anyhow::bail!(omacal_google::auth::CANCELLED);
        }
        if redirect.state != csrf {
            anyhow::bail!("state mismatch — possible CSRF, sign-in aborted");
        }

        let tokens = omacal_google::auth::exchange_code(
            omacal_google::auth::TOKEN_ENDPOINT,
            &cfg.client_id, &cfg.client_secret,
            &redirect.code, &pkce.verifier, &redirect_uri,
        )
        .await?;

        let client =
            omacal_google::CalendarClient::new(GOOGLE_CALENDAR_API, &tokens.access_token);
        let calendars = client.list_calendars().await?;

        // The primary calendar's id is the account's email address, so we get
        // the identity without requesting a userinfo scope.
        let email = calendars
            .iter()
            .find(|c| c.primary)
            .map(|c| c.id.clone())
            .ok_or_else(|| anyhow::anyhow!("account has no primary calendar"))?;

        if let Some(rt) = &tokens.refresh_token {
            store_refresh_token(&email, rt)?;
        } else {
            anyhow::bail!("Google returned no refresh token — revoke the app's access and retry");
        }

        // `google_sub` keys the account. We use the email, which is stable for
        // our single-user case; Plan 5 may switch to the real `sub` from an
        // id_token when multiple accounts land.
        let account_id: i64 = sqlx::query_scalar(
            "INSERT INTO accounts (google_sub, email, created_at) VALUES (?1, ?1, ?2)
             ON CONFLICT (google_sub) DO UPDATE SET email = excluded.email
             RETURNING id",
        )
        .bind(&email)
        .bind(now_ms())
        .fetch_one(pool)
        .await?;

        for c in &calendars {
            upsert_calendar(pool, account_id, c).await?;
        }

        Ok(email)
    }

    inner(pool, cancelled).await.map_err(|e| errors::user_facing(&e))
}

/// Records one calendar Google listed for an account.
///
/// The `ON CONFLICT` clause updates Google's own fields and *deliberately*
/// omits `selected` and `sync_enabled`. Those two belong to the user, not to
/// Google, and this statement runs on every sign-in — including the re-sign-in
/// that "Add account" plus `prompt=select_account` makes one click away. Adding
/// them here would silently undo every removal and every hide the moment the
/// user re-picked an account they had already connected, and nothing else in
/// the codebase would notice.
///
/// `default_reminders_json` *is* updated, on the other side of that same line:
/// it is Google's value, not the user's, and this app has no UI that sets it.
///
/// This is the only writer of that column, and it runs on sign-in alone —
/// nothing refreshes the calendar list on a timer. A calendar whose defaults
/// change in Google's own settings keeps the values from the last sign-in
/// until the account is re-connected.
///
/// One caller besides sign-in: `calendars::add_by_address`, for the single
/// calendar it adds. It wants both of the user's switches on, and sets them
/// itself after this, so the rule above holds for it too.
async fn upsert_calendar(
    pool: &SqlitePool,
    account_id: i64,
    c: &omacal_google::model::Calendar,
) -> anyhow::Result<()> {
    // Mapped through `omacal_sync` rather than serialising the wire type
    // directly, so the stored shape is the same one `StoredEvent` reads back.
    let default_reminders =
        serde_json::to_string(&omacal_sync::from_google_reminders(&c.default_reminders))?;
    sqlx::query(
        "INSERT INTO calendars
             (account_id, google_id, summary, color_hex, timezone, access_role, is_primary,
              default_reminders_json)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
         ON CONFLICT (account_id, google_id) DO UPDATE SET
             summary = excluded.summary, color_hex = excluded.color_hex,
             timezone = excluded.timezone, access_role = excluded.access_role,
             default_reminders_json = excluded.default_reminders_json",
    )
    .bind(account_id)
    .bind(&c.id)
    .bind(c.display_name())
    .bind(&c.background_color)
    .bind(c.time_zone.as_deref().unwrap_or("UTC"))
    .bind(&c.access_role)
    .bind(c.primary as i64)
    .bind(default_reminders)
    .execute(pool)
    .await?;
    Ok(())
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// The message every Google-reaching command returns in demo mode, before any
/// config or keyring I/O runs. The demo account (`fixtures::seed_demo`) is a
/// real `accounts` row but was never through OAuth, so without this gate
/// `load_config` or `load_refresh_token` would fail and surface a raw
/// technical string — `"No matching credential found"` — as the very first
/// thing a new user sees.
///
/// Worded for both actions it guards: Sync now, and Connect Google Calendar.
///
/// A second, separate demo refusal exists at `events::create_impl` ("demo
/// mode — there is nothing to create") rather than reusing this constant.
/// Two reasons, not one: this message's own wording ("nothing to connect or
/// sync") does not describe creating an event, and it starts with a capital
/// D — `create_impl`'s own guard test asserts `err.contains("demo")` on the
/// raw `anyhow` message (checked before that error ever reaches
/// `errors::user_facing`), which a leading-capital string cannot satisfy.
/// If a third demo-gated write command shows up, give it the same treatment
/// rather than growing this constant's wording to cover three unrelated
/// actions.
const DEMO_SYNC_MESSAGE: &str =
    "Demo mode — this is synthetic data, so there is nothing to connect or sync.";

/// `Err` when `demo` is true, `Ok` otherwise. A plain function of the flag —
/// no config or keyring I/O anywhere near it — so callers that check it first
/// (`sync_now`, `sign_in`, and the background loop) cannot reach that I/O in
/// demo mode.
pub(crate) fn demo_sync_guard(demo: bool) -> Result<(), String> {
    if demo {
        Err(DEMO_SYNC_MESSAGE.to_string())
    } else {
        Ok(())
    }
}

/// Whether a cached entry can be used as-is.
///
/// Pulled out so the decision is testable: an untested condition guarding a
/// Keychain read is what produced the prompt-every-few-minutes behaviour.
fn cached_is_usable(entry: Option<&CachedTokens>, now_ms: i64) -> bool {
    entry.is_some_and(|t| t.expires_at_ms > now_ms)
}

/// Returns a usable access token for `email`, reading the Keychain and
/// refreshing only when the cached one is absent or expired.
///
/// This is the whole reason the cache exists: the Keychain read is what raises
/// the macOS access prompt, and doing it on every sync made the app unusable.
async fn access_token_for(state: &AppState, cfg: &Config, email: &str) -> anyhow::Result<String> {
    {
        let cache = state.tokens.lock().await;
        if cached_is_usable(cache.get(email), now_ms()) {
            return Ok(cache[email].access_token.clone());
        }
    } // lock dropped before the network call

    // Prefer a refresh token we already hold; only touch the Keychain if we
    // have none for this account yet.
    let refresh_token = {
        let cache = state.tokens.lock().await;
        cache.get(email).map(|t| t.refresh_token.clone())
    };
    let refresh_token = match refresh_token {
        Some(rt) => rt,
        None => load_refresh_token(email)?,
    };

    let fresh = omacal_google::auth::refresh(
        omacal_google::auth::TOKEN_ENDPOINT,
        &cfg.client_id,
        &cfg.client_secret,
        &refresh_token,
    )
    .await?;

    let access_token = fresh.access_token.clone();
    let mut cache = state.tokens.lock().await;
    cache.insert(
        email.to_string(),
        CachedTokens {
            // Google omits refresh_token on refresh; keep the one we used.
            refresh_token: fresh.refresh_token.unwrap_or(refresh_token),
            access_token: fresh.access_token,
            expires_at_ms: fresh.expires_at_ms,
        },
    );
    Ok(access_token)
}

/// The calendars a sync should fetch for one account.
///
/// `sync_enabled`, deliberately — not `selected`. Hiding a calendar in the UI
/// must not stop it syncing, or re-showing it would reveal a gap until the
/// next full sync.
///
/// `ORDER BY id` for the same reason `sync_all` orders its accounts: without
/// it, which calendar is fetched first is whatever the query planner's chosen
/// index happens to yield, and that decided whose failure was visible.
pub(crate) async fn calendars_to_sync(
    pool: &SqlitePool,
    account_id: i64,
) -> anyhow::Result<Vec<(i64, String)>> {
    let cals = sqlx::query_as(
        "SELECT id, google_id FROM calendars
         WHERE account_id = ?1 AND sync_enabled = 1
         ORDER BY id",
    )
    .bind(account_id)
    .fetch_all(pool)
    .await?;
    Ok(cals)
}

/// Syncs every calendar of every account, isolating failures.
///
/// The token source is injected so this is reachable from a test: the real one
/// reads the Keychain and talks to Google, neither of which belongs in a test,
/// and the property worth proving is precisely what happens when it fails.
///
/// Nothing here uses `?`. Before multi-account, "this account failed" and "the
/// sync failed" were the same sentence and a `?` was the honest spelling of
/// both. They are different sentences now: one account with revoked consent
/// answers `invalid_grant` on every refresh forever, and a shared calendar
/// unshared behind our back answers 403 or 404 forever — neither is a reason to
/// stop syncing anything else.
///
/// Returns the rows written, a label per failed account or calendar, and the
/// accounts whose refresh token is dead for good. The labels are for the log;
/// the caller turns their *count* into the user-facing failure, because an
/// email address has no business being handed to a user-facing string.
///
/// Dead tokens are their own list, not entries in `failed`: a transient
/// failure's story is "it will keep trying", and for a dead grant that story
/// is false — retrying is quota spent on an answer that cannot change. The
/// caller marks these accounts, sync stops touching them, and the UI offers
/// the only fix there is (sign in again). Their emails *are* shown to the
/// user, which is fine on this path: it is the user's own account list, in
/// the status payload — not an error string crossing `errors::user_facing`.
async fn sync_accounts<F, Fut>(
    pool: &SqlitePool,
    accounts: &[(i64, String)],
    api_base: &str,
    window_start_ms: i64,
    window_end_ms: i64,
    token_for: F,
) -> (u64, Vec<String>, Vec<String>)
where
    F: Fn(String) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<String>>,
{
    let mut total = 0u64;
    let mut failed: Vec<String> = Vec::new();
    let mut dead: Vec<String> = Vec::new();

    for (account_id, email) in accounts {
        // `%e`, never the token: `Tokens` has a hand-written redacting `Debug`
        // and no credential is interpolated anywhere on this path.
        let access_token = match token_for(email.clone()).await {
            Ok(t) => t,
            Err(e) if omacal_google::auth::needs_reauth(&e) => {
                tracing::warn!(account = %email, %e,
                    "refresh token is dead; the account needs to be reconnected");
                dead.push(email.clone());
                continue;
            }
            Err(e) => {
                tracing::warn!(account = %email, %e, "no usable access token; skipping this account");
                failed.push(email.clone());
                continue;
            }
        };

        let client = omacal_google::CalendarClient::new(api_base, &access_token);
        // Names can change without reconnecting an account. Update only known
        // calendars: this must not import or re-enable calendars during sync.
        if let Err(e) = refresh_calendar_names(pool, *account_id, &client).await {
            tracing::warn!(%e, "could not refresh calendar names; keeping cached names");
        }

        let cals = match calendars_to_sync(pool, *account_id).await {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!(account = %email, %e, "could not list calendars; skipping this account");
                failed.push(email.clone());
                continue;
            }
        };

        for (cal_id, google_id) in cals {
            match omacal_sync::sync_calendar(
                pool, &client, cal_id, &google_id, window_start_ms, window_end_ms,
            )
            .await
            {
                Ok(out) => total += (out.upserted + out.deleted) as u64,
                Err(e) => {
                    tracing::warn!(account = %email, calendar = %google_id, %e, "calendar sync failed");
                    failed.push(format!("{email} / {google_id}"));
                }
            }
        }
    }

    (total, failed, dead)
}

async fn refresh_calendar_names(
    pool: &SqlitePool, account_id: i64, client: &omacal_google::CalendarClient,
) -> anyhow::Result<()> {
    let calendars = client.list_calendars().await?;
    let mut names = Vec::new();
    for c in calendars {
        let mut name = c.display_name().to_string();
        if name == c.id && c.primary && c.summary_override.as_deref().is_none_or(|s| s.trim().is_empty()) {
            if let Ok(title) = client.calendar_title(&c.id).await {
                if !title.trim().is_empty() { name = title; }
            }
        }
        names.push((c.id, name));
    }
    let mut tx = pool.begin().await?;
    for (id, name) in names {
        sqlx::query("UPDATE calendars SET summary = ?3 WHERE account_id = ?1 AND google_id = ?2")
            .bind(account_id).bind(id).bind(name)
            .execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// The accounts a sync should even attempt: everyone not marked as needing
/// re-consent. A marked account's refresh is a request whose answer is
/// already known — `invalid_grant` does not get better with retrying — spent
/// from a shared quota and logged as a fresh warning every five minutes. The
/// account rejoins the rotation when a sign-in clears its mark.
fn accounts_to_attempt(
    accounts: Vec<(i64, String)>,
    marked: &std::collections::BTreeSet<String>,
) -> Vec<(i64, String)> {
    accounts.into_iter().filter(|(_, email)| !marked.contains(email)).collect()
}

/// Turns what a sync managed to do into what it reports.
///
/// The whole point of isolating failures is that they still get *reported*.
/// Drop this decision and a sync in which every account failed returns `Ok`:
/// `record_sync` runs, the header reads "Synced just now", and no `sync-failed`
/// event ever fires. That is strictly worse than the `?` this replaced — the
/// `?` at least stopped loudly, whereas silent isolation fails forever without
/// telling anyone.
///
/// A count, never the labels. This string is what `errors::user_facing` sees,
/// and the labels are account email addresses; the detail is already in the
/// log, at the level the rest of this file uses. Partial success is still
/// failure: rows written by the accounts that worked do not make the account
/// that did not any less stale.
///
/// A separate function so the decision can be asserted directly — `sync_all`
/// itself is not reachable from a test, because it reads the real config file.
fn sync_result(total: u64, failed: &[String]) -> anyhow::Result<u64> {
    if !failed.is_empty() {
        anyhow::bail!("{} of this sync's targets failed; see the log", failed.len());
    }
    Ok(total)
}

/// Banner labels for failing Google entries from [`sync_accounts`], each
/// either `"{email}"` or `"{email} / {calendar_id}"`.
fn google_failure_labels(failed: &[String]) -> Vec<String> {
    failed
        .iter()
        .map(|entry| {
            let email = entry.split(" / ").next().unwrap_or(entry).trim();
            format!("Google ({email})")
        })
        .collect()
}

/// Keeps [`sync_result`]'s count-only `Display` intact for `sync_now` /
/// `errors::user_facing`, while attaching `banner_targets` for the
/// `sync-failed` event banner (#237).
fn sync_outcome(
    total: u64,
    failed: &[String],
    banner_targets: Vec<String>,
) -> anyhow::Result<u64> {
    sync_result(total, failed).map_err(|e| {
        sync_loop::SyncFailed::new(e.to_string(), banner_targets).into()
    })
}

/// The window the app keeps synced.
///
/// Extracted so the year views and the sync loop cannot disagree about where
/// the edge is: both render decisions ("is this date fetched?") and fetch
/// The day of the month `now_ms` falls on, in the display zone.
///
/// Shared by the two surfaces that draw it — the tray icon and the bar
/// widget's feed — so they cannot disagree about which day it is. Falls back to a day no icon exists for — which draws the mark — when
/// the instant cannot be read at all, rather than guessing a date.
pub(crate) fn today_of_month(now_ms: i64, tz: &jiff::tz::TimeZone) -> u32 {
    jiff::Timestamp::from_millisecond(now_ms)
        .map(|t| t.to_zoned(tz.clone()).day() as u32)
        .unwrap_or(0)
}

#[cfg(test)]
mod today_of_month_tests {
    use super::today_of_month;

    /// The date the tray wears is the date in the menu's own zone, not UTC's.
    /// 2026-09-04T23:30Z is already the 5th in Kolkata and still the 4th in
    /// Sofia; a tray that read UTC would show the wrong number for a third
    /// of every day to anyone east of it.
    #[test]
    fn the_day_is_read_in_the_menus_zone() {
        let ms = 1_788_564_600_000; // 2026-09-04T23:30:00Z
        let sofia = jiff::tz::TimeZone::get("Europe/Sofia").unwrap();
        let kolkata = jiff::tz::TimeZone::get("Asia/Kolkata").unwrap();
        assert_eq!(today_of_month(ms, &sofia), 5, "02:30 on the 5th in Sofia");
        assert_eq!(today_of_month(ms, &kolkata), 5, "05:00 on the 5th in Kolkata");
        let earlier = ms - 4 * 3_600_000; // 19:30Z, the 4th in both
        assert_eq!(today_of_month(earlier, &sofia), 4);
        assert_eq!(today_of_month(earlier, &kolkata), 5, "01:00 on the 5th there");
    }

    /// An instant no clock produces falls back to a day outside the month,
    /// which `icon_for` answers with the mark rather than a panic.
    #[test]
    fn an_unreadable_instant_asks_for_no_date() {
        assert_eq!(today_of_month(i64::MAX, &jiff::tz::TimeZone::UTC), 0);
    }
}

/// The requested fetch window. Year views intersect it with recorded coverage.
pub(crate) async fn synced_window(state: &AppState, now_ms: i64) -> (i64, i64) {
    settings::history_window(now_ms, *state.history_months.lock().await)
}

/// Syncs the one calendar a write just changed, and nothing else.
///
/// What the UI's pending queue waits on after a write (`sync_now` with a
/// calendar),
/// in place of the full [`sync_all`] it used to wait on. That full sync
/// failed whenever *any* target did, and a failed post-write sync leaves the
/// written event dimmed and locked until a later sync succeeds, so one
/// broken WebCal feed or one unreachable account froze every edit for the
/// session. A write's own calendar is the only thing whose state it has to
/// know, so it is the only one asked.
///
/// Takes the same turn as [`sync_all`]: a pass over this calendar must not
/// overlap a full pass over it.
pub(crate) async fn sync_one_calendar(state: &AppState, calendar_id: i64) -> anyhow::Result<()> {
    let _turn = sync_turn().lock().await;
    let row: Option<(String, String, String)> = sqlx::query_as(
        "SELECT a.provider, a.email, c.google_id FROM calendars c JOIN accounts a ON a.id = c.account_id
         WHERE c.id = ?1 AND c.sync_enabled = 1",
    )
    .bind(calendar_id)
    .fetch_optional(&state.pool)
    .await?;
    let Some((provider, email, google_id)) = row else { return Ok(()) };
    let (window_start, window_end) = synced_window(state, now_ms()).await;
    match provider.as_str() {
        "google" => {
            let cfg = load_config()?;
            let token = access_token_for(state, &cfg, &email).await?;
            let client = omacal_google::CalendarClient::new(GOOGLE_CALENDAR_API, &token);
            omacal_sync::sync_calendar(&state.pool, &client, calendar_id, &google_id, window_start, window_end)
                .await?;
        }
        "caldav" => caldav_write::resync(state, calendar_id).await?,
        // A WebCal feed or this device's own list: no write reaches a server.
        _ => {}
    }
    Ok(())
}



/// The lock [`sync_all`] holds for its whole run. The background paths
/// (`sync_loop`) check it first and skip rather than queue, because a sync
/// already running answers what they would have asked.
pub(crate) fn sync_turn() -> &'static tokio::sync::Mutex<()> {
    static TURN: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    TURN.get_or_init(Default::default)
}

/// Refreshes the access token and syncs every calendar of every account.
///
/// Pure sync work, with no demo check and no status bookkeeping of its own —
/// shared by the `sync_now` command and the background loop (Task 4), each of
/// which handles the demo gate and `record_sync` itself.
pub(crate) async fn sync_all(state: &AppState) -> anyhow::Result<u64> {
    // One sync at a time. Three callers can start one (the ticker, a window
    // focus, the sync command) and nothing else stopped them overlapping, so
    // two passes over one calendar raced each other's transactions and
    // reaps. A caller that finds one running waits its turn rather than being
    // turned away: a sync asked for after a write must see that write, and
    // the one already running may have read the calendar before it.
    let _turn = sync_turn().lock().await;
    let pool = &state.pool;
    // `ORDER BY id`, so which account goes first is a decision rather than
    // whatever rowid order happens to be — it used to decide whose failure
    // stopped the rest.
    // (id, email, provider, server_url, username)
    type AccountRow = (i64, String, String, Option<String>, Option<String>);
    let all: Vec<AccountRow> = sqlx::query_as(
        "SELECT id, email, provider, server_url, username FROM accounts ORDER BY id",
    )
    .fetch_all(pool)
    .await?;

    let marked = state.reauth.lock().expect("reauth mark poisoned").clone();
    let google: Vec<(i64, String)> = all
        .iter()
        .filter(|(_, _, p, _, _)| p == "google")
        .map(|(id, email, _, _, _)| (*id, email.clone()))
        .collect();
    let google = accounts_to_attempt(google, &marked);

    let now = now_ms();
    let (window_start, window_end) = synced_window(state, now).await;

    let mut total = 0u64;
    let mut failed: Vec<String> = Vec::new();
    let mut banner_targets: Vec<String> = Vec::new();
    let mut dead: Vec<String> = Vec::new();

    // `load_config` moved inside the Google branch: a CalDAV-only install
    // has no Google client pair anywhere and must not need one to sync.
    if !google.is_empty() {
        let cfg = load_config()?;
        let cfg = &cfg;
        let (t, f, d) = sync_accounts(
            pool,
            &google,
            GOOGLE_CALENDAR_API,
            window_start,
            window_end,
            move |email| async move { access_token_for(state, cfg, &email).await },
        )
        .await;
        total += t;
        banner_targets.extend(google_failure_labels(&f));
        failed.extend(f);
        dead.extend(d);
    }

    for (account_id, _, _, _, _) in all.iter().filter(|(_, _, p, _, _)| p == "webcal") {
        let (t, f) =
            webcal_subscription::sync_account(pool, *account_id).await;
        total += t;
        banner_targets.extend(f.iter().cloned());
        failed.extend(f);
    }

    for (account_id, email, _, server_url, username) in
        all.iter().filter(|(_, _, p, _, _)| p == "caldav")
    {
        if marked.contains(&caldav_account::reauth_key(email)) {
            continue; // dead credentials; the banner is already up
        }
        let client =
            match caldav_account::client_for(email, server_url.as_deref(), username.as_deref()) {
                Ok(c) => c,
                Err(e) => {
                    tracing::warn!(account = %email, %e, "no usable CalDAV credentials");
                    failed.push(email.clone());
                    banner_targets.push(caldav_account::failure_label(
                        email,
                        username.as_deref(),
                        server_url.as_deref(),
                    ));
                    continue;
                }
            };
        match caldav_account::sync_account(pool, *account_id, &client, window_start, window_end)
            .await
        {
            Ok(n) => total += n,
            Err(e) if e.needs_reauth() => {
                tracing::warn!(account = %email,
                    "the CalDAV password was rejected; the account needs to be reconnected");
                dead.push(caldav_account::reauth_key(email));
            }
            Err(e) => {
                tracing::warn!(account = %email, %e, "CalDAV sync failed");
                failed.push(email.clone());
                banner_targets.push(caldav_account::failure_label(
                    email,
                    username.as_deref(),
                    server_url.as_deref(),
                ));
            }
        }
    }

    if !dead.is_empty() {
        state.reauth.lock().expect("reauth mark poisoned").extend(dead);
    }

    sync_outcome(total, &failed, banner_targets)
}

/// Refreshes the access token and syncs every calendar of every account, or,
/// given `calendar_id`, that calendar alone.
///
/// The second form is what the pending queue waits on after a write (see
/// [`sync_one_calendar`] for why it must not be the full sync). It answers 0
/// and records no sync time: one calendar brought up to date is not the
/// "Synced 2 min ago" the header reports.
#[tauri::command]
async fn sync_now(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    calendar_id: Option<i64>,
) -> Result<u64, String> {
    // Checked here, at the command boundary, rather than inside `sync_all` —
    // Task 4's background sync loop is a second caller that needs its own
    // demo check, and burying this one inside `sync_all` would leave that
    // caller with no way to see it.
    demo_sync_guard(state.demo)?;
    if let Some(calendar_id) = calendar_id {
        sync_one_calendar(&state, calendar_id).await.map_err(|e| errors::user_facing(&e))?;
        invites::after_sync(&app).await;
        return Ok(0);
    }

    let n = sync_all(&state).await.map_err(|e| errors::user_facing(&e))?;
    status::record_sync(&state.pool, now_ms()).await.map_err(|e| e.to_string())?;
    invites::after_sync(&app).await;
    Ok(n)
}

/// The values linuxdeploy-plugin-gtk's launch hook exports as `GTK_THEME`
/// inside every AppImage Tauri builds: `Adwaita:<variant>`, the variant
/// chosen by asking `gsettings` for the desktop's theme name. It asks with
/// the bundled GLib already on `LD_LIBRARY_PATH`, which cannot reach the
/// desktop's dconf, so the answer is the schema default and the variant is
/// `light` — measured on a box whose desktop theme is Adwaita-dark, where
/// the running process carried `GTK_THEME=Adwaita:light`. Both spellings
/// are listed because the hook can in principle produce either, and neither
/// is a person's choice. The hook honours `APPIMAGE_GTK_THEME` as a user
/// override; so does [`drop_hook_gtk_theme`].
const APPIMAGE_HOOK_GTK_THEMES: [&str; 2] = ["Adwaita:light", "Adwaita:dark"];

/// Whether `GTK_THEME` should be taken out of the environment before GTK
/// reads it: it holds the AppImage hook's value rather than a person's, no
/// override was given, and the process is in fact an AppImage. Pure, so the
/// table is testable; [`apply_gtk_theme_early`] does the environment.
fn drop_hook_gtk_theme(gtk_theme: Option<&str>, user_override: Option<&str>, in_appimage: bool) -> bool {
    in_appimage
        && user_override.is_none()
        && gtk_theme.is_some_and(|t| APPIMAGE_HOOK_GTK_THEMES.contains(&t))
}

/// Takes the AppImage hook's `GTK_THEME` out of the environment, and **must
/// run before GTK initialises** — `main`, beside [`apply_display_tz_early`],
/// for the same reason: GTK reads the variable once, at startup, and a
/// `GTK_THEME` in the environment outranks `gtk-application-prefer-dark-theme`
/// for the life of the process. Verified on GTK 3.24 rather than read: with
/// `GTK_THEME=Adwaita:light` set, flipping the hint repaints nothing, and
/// the same is true of a variant-less `GTK_THEME=Adwaita`; with the variable
/// unset, the same flip goes dark.
///
/// That variable is why the shipped AppImage drew a white `<select>` menu
/// and a light checkbox on a dark theme while a dev build did not (reported
/// 2026-09-02): `apply_gtk_dark_hint` had been saying "dark" since v0.18.0
/// to a GTK that had been told not to listen. With the variable gone the
/// hint decides the variant and follows the palette live, which is what it
/// was written for; the hook's other job — keeping a bundled GTK on the
/// theme it ships with — moves to `apply_gtk_dark_hint`, which pins the
/// theme *name* inside an AppImage and leaves the variant to the hint.
pub fn apply_gtk_theme_early() {
    let gtk_theme = std::env::var("GTK_THEME").ok();
    let user_override = std::env::var("APPIMAGE_GTK_THEME").ok();
    let in_appimage = std::env::var_os("APPIMAGE").is_some();
    if drop_hook_gtk_theme(gtk_theme.as_deref(), user_override.as_deref(), in_appimage) {
        std::env::remove_var("GTK_THEME");
    }
    if let Some(value) = gtk_use_portal(cfg!(target_os = "linux"), std::env::var_os("GTK_USE_PORTAL").is_some()) {
        std::env::set_var("GTK_USE_PORTAL", value);
    }
}

/// What to export as `GTK_USE_PORTAL`, if anything, before GTK reads it (#182).
///
/// The file choosers (export's save dialog, the form's "Import .ics…") are
/// `tauri-plugin-dialog`'s, and on Linux that is rfd's GTK3 backend, which
/// builds a `GtkFileChooserNative`. GTK hands a native chooser to the
/// desktop portal's FileChooser only when it believes it should, which
/// outside a sandbox means `GTK_USE_PORTAL=1`; otherwise it draws its own
/// GTK3 dialog inside the app and never asks the picker the user chose in
/// `portals.conf` (GNOME's, KDE's, or a custom one like flea).
///
/// The variable, not rfd's own `xdg-portal` backend: rfd picks one backend at
/// compile time, and its portal backend's fallback is zenity and then
/// nothing, so a desktop with no FileChooser portal would get no dialog at
/// all. GTK's portal path falls back to its own dialog when the portal is not
/// there, so every desktop still gets a chooser.
///
/// GTK reads the variable once and caches it, so it must be set before the
/// first dialog, and it is inherited by what this process launches: a GTK
/// app started from here uses the desktop's picker too, which is the desktop
/// working as configured. A value someone set themselves, `0` included, is
/// theirs and left alone. Linux only: nothing else reads it.
fn gtk_use_portal(linux: bool, already_set: bool) -> Option<&'static str> {
    (linux && !already_set).then_some("1")
}

/// Exports `TZ` from the display-tz sidecar, and **must run first thing in
/// `main`** — before GTK, the webview, or anything else resolves the local
/// zone, because they all capture it at process start and never ask again.
/// That constraint is also why this cannot use Tauri's path resolver or the
/// database: neither exists yet. The directory below is `app_data_dir` for
/// identifier `com.omacal.app`, spelled by hand; if the two ever diverge the
/// failure is the soft one — the setting silently stays on the system zone —
/// and `setup`'s sidecar re-sync writes to the real dir every launch, so a
/// divergence would also heal itself there.
/// See `icu_tz` — the webview's time zone data, current, on Linux.
pub fn apply_icu_tz_early() {
    icu_tz::apply_early();
}

pub fn apply_display_tz_early() {
    // `cli::app_data_dir` is the one derivation — it was reproduced here with
    // `#[cfg]` blocks that Linux CI never compiled, and the two had drifted:
    // this copy filtered a relative `XDG_DATA_HOME` and that one did not, and
    // that one required `HOME` even when `XDG_DATA_HOME` was set. `com.omacal.app`
    // is spelled once more, rather than a fourth time.
    let Some(dir) = crate::cli::app_data_dir() else { return };
    let sidecar = std::fs::read_to_string(dir.join(settings::DISPLAY_TZ_SIDECAR))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    match tz_action(sidecar.as_deref(), std::env::var_os(TZ_MARKER).is_some()) {
        TzAction::Set(tz) => {
            std::env::set_var("TZ", tz);
            std::env::set_var(TZ_MARKER, "1");
        }
        TzAction::Clear => {
            std::env::remove_var("TZ");
            std::env::remove_var(TZ_MARKER);
        }
        TzAction::Leave => {}
    }
}

/// The IANA name of the zone this process spends its life in, frozen by
/// [`freeze_effective_timezone`].
static EFFECTIVE_TZ: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Records the zone this process runs in, and **must run after
/// [`apply_display_tz_early`]** — that is what exports `TZ`, and this is the
/// first question asked of the answer.
///
/// **Frozen rather than read per call**, for the same reason `tz_watch`'s
/// banner exists at all: the webview and libc capture the zone at process
/// start and never ask again, so a machine that moves zones under a running
/// app is still *drawing* the old one. A name that followed the move would
/// label the grid with a zone it is not in — and would make the banner read
/// "this machine moved to X, but times are still shown in X".
pub fn freeze_effective_timezone() {
    let _ = EFFECTIVE_TZ.set(system_zone_name());
}

/// The zone name every label in the UI is drawn from, and the `TZID` the
/// event form stamps on a write — see [`freeze_effective_timezone`] for why
/// it is a snapshot. A caller that never froze one (a test, a CLI path) gets
/// a live read, which is the same answer everywhere it matters.
pub fn effective_timezone() -> String {
    EFFECTIVE_TZ.get().cloned().unwrap_or_else(system_zone_name)
}

/// `UTC` when jiff cannot name the zone — a `TZ` holding a POSIX rule
/// rather than a name — which is the fallback `export` and the widget feed
/// already take.
fn system_zone_name() -> String {
    jiff::tz::TimeZone::system().iana_name().unwrap_or("UTC").to_string()
}

/// The marker that says *omacal* exported `TZ`, as opposed to the user's own
/// shell. It exists for the restart path: `app.restart()` re-execs with the
/// current environment inherited, `TZ` included — so returning to "System
/// default" found no sidecar, did nothing, and the inherited zone silently
/// survived (caught in the very first field test, 2026-08-19). Clearing must
/// undo our export and only ours; a `TZ` the user launched us under is
/// theirs to keep.
pub(crate) const TZ_MARKER: &str = "OMACAL_SET_TZ";

#[derive(Debug, PartialEq)]
enum TzAction {
    Set(String),
    Clear,
    Leave,
}

/// The whole decision, pure so it is testable without mutating the test
/// process's real environment.
fn tz_action(sidecar: Option<&str>, we_set_it: bool) -> TzAction {
    match (sidecar, we_set_it) {
        (Some(tz), _) => TzAction::Set(tz.to_string()),
        (None, true) => TzAction::Clear,
        (None, false) => TzAction::Leave,
    }
}

/// The single-instance plugin, with the one wrinkle a sandbox adds.
///
/// The bus name is `<dbus_id>.SingleInstance`, and `dbus_id` defaults to the
/// Tauri identifier — `com.omacal.app`, which is fine everywhere the app
/// owns its session bus outright. Inside a Flatpak it is not: the sandbox
/// grants only names under the Flatpak app id, and Flathub's linter refuses
/// `--own-name` for anything else as an exception it "never grants". So
/// where `FLATPAK_ID` is set — which is only ever inside a Flatpak — the
/// name becomes `<app id>.SingleInstance` and needs no permission at all.
/// Every other build keeps the name it has always had.
/// The one dispatcher for clicked notification actions, whichever transport
/// reported the click — D-Bus on Linux, the notification centre's delegate on
/// macOS. Everything it does beyond routing lives in tested functions; it is
/// a free function rather than a closure inside one platform's setup so the
/// other platform cannot grow a second, slightly different copy.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn dispatch_notification_action(handle: &tauri::AppHandle, action: notify::Action) {
    match action {
        notify::Action::AcceptInvite { event_id, start_ms } => {
            let app = handle.clone();
            tauri::async_runtime::spawn(async move {
                invites::respond_from_notification(
                    app,
                    event_id,
                    start_ms,
                    notify::InviteResponse::Accept,
                )
                .await;
            });
        }
        notify::Action::RespondInvite { event_id, start_ms, response } => {
            let app = handle.clone();
            tauri::async_runtime::spawn(async move {
                invites::respond_from_notification(app, event_id, start_ms, response).await;
            });
        }
        notify::Action::Join(uri) => {
            if let Err(e) = crate::browser::open_external(&uri) {
                tracing::warn!(%e, "could not open the meeting link");
            }
        }
        // Five minutes on, the reminder loop posts it again if the calendar
        // still holds it (`snooze.rs`).
        notify::Action::Snooze5m { event_id, occurrence_ms, minutes } => {
            snooze::queue().snooze(
                omacal_core::remind::FiredKey { event_id, occurrence_ms, minutes },
                now_ms(),
            );
        }
        // The click on a task announcement (#137): bring the window up and
        // hand the webview the task, which opens the Tasks pane on it.
        notify::Action::OpenTask { task_id } => {
            use tauri::Emitter;
            tray::show_main_window(handle);
            let _ = handle.emit(notify::OPEN_TASK_EVENT, serde_json::json!({ "id": task_id }));
        }
        // The click itself: bring the window up, then hand the webview the
        // occurrence — it lands and opens the popover exactly as a chosen
        // search hit does.
        notify::Action::OpenEvent { event_id, start_ms, end_ms } => {
            use tauri::Emitter;
            tray::show_main_window(handle);
            let _ = handle.emit(notify::OPEN_EVENT_EVENT, serde_json::json!({
                "id": event_id, "startMs": start_ms, "endMs": end_ms,
            }));
        }
    }
}

fn single_instance_plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    let mut builder = tauri_plugin_single_instance::Builder::new().callback(
        |app: &tauri::AppHandle, argv: Vec<String>, _cwd: String| {
            match tray::instance_action(&argv) {
                tray::TrayAction::Quit => exit_app(app, 0),
                tray::TrayAction::SyncNow => sync_loop::request_now(app),
                tray::TrayAction::OpenAt(ymd) => tray::open_at(app, &ymd),
                tray::TrayAction::OpenFile(path) => tray::open_file(app, &path),
                // Unreachable from argv — `instance_action` has no join
                // flag to return it — but honoured rather than discarded,
                // for the reason the tray's own match says: an arm that
                // throws an action away is how a future caller clicks
                // something that does nothing.
                tray::TrayAction::Join(url) => {
                    if let Err(e) = browser::open_external(&url) {
                        tracing::warn!(%e, "could not open the meeting link");
                    }
                }
                tray::TrayAction::Open => tray::open_plain(app),
                tray::TrayAction::QuickAdd => tray::quick_add(app),
                tray::TrayAction::Preferences => tray::preferences(app),
            }
        },
    );
    if let Ok(id) = std::env::var("FLATPAK_ID") {
        builder = builder.dbus_id(id);
    }
    builder.build()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // The CLI door, before anything else exists — before tracing (a --json
    // stream must not carry log lines), before GTK, before the
    // single-instance plugin could forward a subcommand to the running GUI.
    // A recognised subcommand runs to an exit inside this call; everything
    // else falls straight through to the app omacal has always been.
    cli::maybe_run_and_exit();

    logging::init();

    // Before the builder is even assembled: GTK and WebKit read the
    // environment when they initialise, and this may need to change it.
    #[cfg(target_os = "linux")]
    nvidia::apply_if_needed();

    #[allow(unused_mut)]
    let mut builder = tauri::Builder::default()
        .manage(SignInAttempt::default())
        .manage(tray::PreferencesRequest(std::sync::atomic::AtomicBool::new(
            tray::instance_action(&std::env::args().collect::<Vec<_>>()) == tray::TrayAction::Preferences,
        )))
        .manage(tray::QuickAddRequest(std::sync::atomic::AtomicBool::new(
            tray::instance_action(&std::env::args().collect::<Vec<_>>()) == tray::TrayAction::QuickAdd,
        )))
        // First, before every other plugin, per its own docs — a second
        // process must be turned away before anything else initialises.
        // Closing the window only hides omacal (see `tray`), so "start it
        // again" used to mean a second full instance: two schedulers, two
        // tray icons, and every reminder twice. Now it means the running
        // instance does what the argv asks — show the window on a bare
        // launch, or the tray menu's other two actions via `--sync-now` and
        // `--quit`, which is how a surface outside this process (the Omarchy
        // bar widget) drives the app. See `tray::instance_action`.
        .plugin(single_instance_plugin())
        // No opener plugin. Every link the webview shows is opened by a
        // backend command (`open_link`, `open_conference`, the About links)
        // through `browser::open_external`, which opens web links only and
        // scrubs the AppImage environment. The plugin's own spawn skipped
        // both, and its default capability let the webview open any
        // `http`, `mailto` or `tel` link it liked.
        // Only Rust calls it — the export's save dialog (#113) — so no
        // capability is granted to the webview and the frontend cannot
        // open a chooser of its own.
        .plugin(tauri_plugin_dialog::init())
        // The self-updater behind the banner's "Update" button. Registration
        // is unconditional; whether the button exists at all is
        // `update::may_self_update`'s decision — AppImage only, never demo —
        // enforced again inside `update::install_update` for a webview that
        // did not take no for an answer.
        .plugin(tauri_plugin_updater::Builder::new().build())
        // Registered unconditionally; *enabling* it is what the demo guard
        // gates, in `setup` below. Registration alone adds no login item.
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            // The entry says where the launch came from; `setup` reads the
            // preference and decides what that means. See `AUTOSTART_FLAG`
            // for why the flag cannot instead be the instruction.
            Some(vec![tray::AUTOSTART_FLAG]),
        ));

    // Registered so `app.notification()` resolves for `notify::MacNotifier`.
    // Registration alone posts nothing — it makes the transport available, and
    // Task 5 decides whether the loop that would use it ever starts.
    #[cfg(target_os = "macos")]
    {
        builder = builder.plugin(tauri_plugin_notification::init());
    }

    builder
        .setup(|app| {
            // The control flags are messages to a RUNNING instance (see
            // `tray::instance_action`), and the single-instance plugin is the
            // messenger: a second process delivers its argv during plugin
            // init and never reaches here. Reaching `setup` with `--quit`
            // therefore means there was nothing to quit — honour the intent
            // by leaving before anything is built, rather than starting a
            // whole calendar app in order to close it. Checked HERE and not
            // at the top of `run`, where it once was: an early return there
            // kills the messenger before it delivers, and `--quit` against a
            // running app silently does nothing (found live, the hard way).
            // `--sync-now` with nothing running falls through to a normal
            // launch, which syncs on startup anyway.
            if std::env::args().any(|a| a == "--quit") {
                exit_process(0);
            }

            #[cfg(target_os = "linux")]
            webkit_exit::spawn_signal_exit(app.handle().clone());

            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;

            // Owner-only on the whole directory, every launch: the store
            // tightens the database files themselves, but WebKit drops its
            // caches here too, and 0700 on the directory covers every file
            // anything adds later. Best-effort for the store's reason — a
            // filesystem without POSIX modes is no reason to refuse to start.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
            }

            // Demo mode writes to its own database file, never the real one, so
            // a user exploring the demo can never end up with synthetic events
            // mixed into their actual calendar store.
            let demo = fixtures::demo_mode();
            let db_name = if demo { "omacal-demo.db" } else { "omacal.db" };
            let url = format!("sqlite://{}", dir.join(db_name).display());

            // Block once at startup: nothing can render before migrations run.
            let pool = tauri::async_runtime::block_on(omacal_store::connect(&url))?;

            // Re-sync the display-tz sidecar from the database row — the row
            // is the truth the settings UI edits, the sidecar is what
            // `apply_display_tz_early` could reach before Tauri existed, and
            // a crash between the setter's two writes must cost one stale
            // restart, not a permanent disagreement.
            {
                let tz = tauri::async_runtime::block_on(settings::read_settings(&pool))
                    .display_timezone;
                if let Err(e) = settings::write_tz_sidecar(&dir, tz.as_deref()) {
                    tracing::warn!(%e, "could not re-sync the display-tz sidecar");
                }
            }

            if demo {
                let now = now_ms();
                let seeded = tauri::async_runtime::block_on(fixtures::seed_demo(&pool, now))?;
                tracing::warn!(seeded, db = db_name, "DEMO MODE — synthetic data, not your calendar");
            }

            // The frame, decided before the window is shown (issue #36).
            // `titleBarStyle: "Overlay"` in tauri.conf.json is the macOS half
            // of the intent — traffic lights over content, no bar — but Linux
            // ignores that option and draws a full client-side titlebar,
            // which on a tiled Hyprland desktop only duplicates the
            // compositor (SUPER+W closes, SUPER+drag moves) and costs a bar's
            // height of calendar. So it is off there and on everywhere else,
            // unless the setting says otherwise; `settings::decorated` holds
            // the rule. Runtime rather than a tauri.linux.conf.json, because
            // the platform-merge replaces the whole `windows` array and a
            // second copy of the window object is one that drifts.
            let frame = tauri::async_runtime::block_on(settings::window_frame(&pool));
            settings::apply_window_frame(app.handle(), frame);
            // The interface scale (#138), before the first paint for the
            // frame's reason: a window that draws at 100% and then jumps to
            // 150% is the flash a setting should not cost.
            let scale = tauri::async_runtime::block_on(settings::interface_scale(&pool));
            if scale != 100 {
                settings::apply_interface_scale(app.handle(), scale);
            }
            pinch::install(app.handle());
            #[cfg(target_os = "linux")]
            edge_cursor::install(app.handle());

            // **The window, as early as there is an answer.**
            //
            // It is configured `"visible": false` so that a background start
            // never *maps* one: hiding an already-painted window would flash
            // it at every login, which is most of what that mode exists to
            // avoid. The cost is that showing it is now this app's job, and
            // the placement is the whole of the care that needs — here, the
            // first line after the database is open, rather than down beside
            // the launch entry where the same answer is used again. Left
            // there, every launch would wait out demo seeding, the tray build
            // and the widget install before anything appeared on screen.
            //
            // Every way this can go wrong lands on *showing* the window: an
            // unreadable setting reads as `Off`, which still opens on any
            // launch that happens, and a launch with no login flag opens
            // regardless of the setting. The failure mode is a window somebody
            // did not want, never an omacal that cannot be opened at all.
            let start_on_login = tauri::async_runtime::block_on(settings::start_on_login(&pool));
            if tray::opens_window(&std::env::args().collect::<Vec<_>>(), start_on_login) {
                tray::show_main_window(app.handle());
            }

            // A dated fresh launch (`omacal 2026-09-01` with nothing running)
            // reaches setup rather than the single-instance channel. Read off
            // the same vocabulary that channel uses, so the two entrances
            // cannot drift.
            let open_date = match tray::instance_action(&std::env::args().collect::<Vec<_>>()) {
                tray::TrayAction::OpenAt(ymd) => Some(ymd),
                _ => None,
            };

            // Read before the pool moves into the state, alongside
            // `start_on_login` above and for the same reason: the answer is
            // needed by a synchronous handler later.
            let quit_on_close = tauri::async_runtime::block_on(settings::quit_on_close(&pool));
            let history_months = tauri::async_runtime::block_on(settings::history_months(&pool));

            app.manage(AppState {
                pool, demo,
                tokens: Default::default(),
                reauth: Default::default(),
                update: Default::default(),
                update_checked_at: Default::default(),
                system_tz_change: Default::default(),
                quit_on_close: std::sync::atomic::AtomicBool::new(quit_on_close),
                open_date: std::sync::Mutex::new(open_date),
                history_months: tokio::sync::Mutex::new(history_months),
            });
            sync_loop::spawn(app.handle().clone());
            // Before anything reads the choice: off Omarchy a stored Light or
            // Dark becomes Daylight or Daylight Dark, so the picker ticks
            // what is worn (`Appearance::on_this_desktop`).
            tauri::async_runtime::block_on(settings::retire_plain_themes(
                &app.state::<AppState>().pool,
                theme::omarchy_theme_dir().is_some(),
            ));
            // Before the first palette is resolved: off Omarchy, "Follow the
            // desktop theme" follows the system's light-or-dark.
            system_theme::init(app.handle());
            // Setup runs on the main thread, and the palette is resolved the
            // same way get_palette resolves it for the page — the two answers
            // cannot disagree on which side of dark the theme is.
            apply_gtk_dark_hint(
                theme::resolve(
                    theme::omarchy_theme_dir().as_deref(),
                    tauri::async_runtime::block_on(settings::appearance(
                        &app.state::<AppState>().pool,
                    )),
                    tauri::async_runtime::block_on(settings::auto_pair(
                        &app.state::<AppState>().pool,
                    )),
                )
                .is_dark,
            );
            theme_watch::spawn(app.handle().clone());
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            tz_watch::spawn(app.handle().clone());
            // Seed the upcoming feed from whatever is already in the store,
            // so a bar widget has an answer before the first sync completes.
            {
                let state = app.state::<AppState>();
                upcoming::refresh_soon(state.pool.clone(), state.demo);
                // And on Omarchy, make sure that widget exists at all — the
                // app is its install medium (see `omarchy_plugin`).
                #[cfg(target_os = "linux")]
                omarchy_plugin::spawn(state.pool.clone(), state.demo);
            }
            // The same snapshot, dressed onto the tray: on macOS that is the
            // menu bar item the Omarchy bar widget has always been (spec
            // 2026-08-29). Once now, then on its own minute tick.
            tray::refresh(app.handle());
            tray::spawn_ticker(app.handle().clone());
            update::spawn(app.handle().clone());
            // The forecast for the day headers — same demo gate as every
            // other loop, applied inside.
            weather::spawn(app.handle().clone());
            #[cfg(target_os = "linux")]
            resume::spawn(app.handle().clone());

            // The tray is the default way to quit, since closing the window
            // hides it. A failure here is logged rather than fatal: an app
            // that refuses to start because a system tray is unavailable is
            // worse than one running without a tray icon. Built even when the
            // setting hides it — hidden-then-shown is one toggle, while
            // never-built could not come back without a restart.
            if let Err(e) = tray::build(app.handle()) {
                tracing::warn!(%e, "could not build the tray icon");
            } else {
                let settings =
                    tauri::async_runtime::block_on(settings::read_settings(&app.state::<AppState>().pool));
                if !settings.tray_icon {
                    tray::set_visible(app.handle(), false);
                }
            }

            // Start on login (§2.6) — never in demo mode, and only once the
            // user has said yes (2026-10-08: users objected to an entry nobody
            // agreed to; unset now reads as off, and the first-run card asks).
            // Read from the database rather than assumed: this call used to be
            // an unconditional `enable()`, so an entry the user deleted by hand
            // came straight back on the next launch (issue #22, 2026-08-31).
            //
            // `start_on_login` is the answer read above, where it decided the
            // window; the entry is the same answer's other half, and is
            // applied here because nothing depends on when.
            tray::apply_autostart(app.handle(), demo, start_on_login.registers());

            // The scheduler. `run_once` refuses in demo mode on its own — see
            // `notify_loop::may_notify` — so this starts either way and the
            // guard stays in the one place a test can reach it.
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            {
                #[cfg(target_os = "linux")]
                let notifier: std::sync::Arc<dyn notify::Notifier> = {
                    let dbus = std::sync::Arc::new(notify::DbusNotifier::default());
                    // Wired here because it is the only place that has the
                    // app handle the actions need.
                    let handle = app.handle().clone();
                    dbus.set_on_action(std::sync::Arc::new(move |action| {
                        dispatch_notification_action(&handle, action);
                    }));
                    dbus
                };
                #[cfg(target_os = "macos")]
                let notifier: std::sync::Arc<dyn notify::Notifier> = {
                    // The real notification centre, with the buttons and the
                    // click — possible at all only in a signed bundle, which
                    // v0.5.0 made the shipping reality (§2.4 as amended).
                    // `new` refuses when the process runs unbundled (`cargo
                    // tauri dev`), where `UNUserNotificationCenter` would
                    // throw; the legacy plugin path stays for exactly that
                    // run, failing quietly as it always has.
                    let handle = app.handle().clone();
                    match notify_mac::UnNotifier::new(std::sync::Arc::new(move |action| {
                        dispatch_notification_action(&handle, action);
                    })) {
                        Some(un) => std::sync::Arc::new(un),
                        None => std::sync::Arc::new(notify::MacNotifier { app: app.handle().clone() }),
                    }
                };
                // Managed so the invite pass (`invites::after_sync`) and the
                // click handler can post through the same transport the
                // reminder loop uses.
                app.manage(NotifierHandle(notifier.clone()));
                notify_loop::spawn(app.handle().clone(), notifier);
            }

            // The CLI write socket (CLI-writes spec §2). After the state is
            // managed, because every request dispatches through it; bound
            // even in demo mode, where the bodies' own gates answer each
            // write with the demo refusal — the same words the form gets.
            #[cfg(unix)]
            ipc::spawn(app.handle().clone());

            // The installed agent skill follows the binary (cli_skill.rs).
            // Here as well as in the CLI path, because the user who updates
            // through the header's button may never run a CLI command — and
            // their agent must not keep reading last version's instructions.
            if let Some(home) = std::env::var_os("HOME") {
                cli_skill::refresh_if_version_changed(std::path::Path::new(&home));
            }

            Ok(())
        })
        .on_window_event(|window, event| match event {
            // macOS's appearance flipped. Only there: on Linux tao derives
            // this from GTK's dark preference, which the app sets itself, so
            // it would be our own hint echoing back; the portal is Linux's.
            tauri::WindowEvent::ThemeChanged(t) if cfg!(target_os = "macos") && window.label() == "main" => {
                system_theme::changed(window.app_handle(), system_theme::from_window_theme(*t));
            }
            tauri::WindowEvent::Focused(false) if window.label() == "menubar" => {
                let _ = window.hide();
            }
            tauri::WindowEvent::CloseRequested { api, .. } if window.label() == "menubar" => {
                api.prevent_close();
                let _ = window.hide();
            }
            // The main window only: the menubar popup takes focus on every
            // tray click, and syncing on each was a sync the user never asked
            // for. Its own feed reads the store.
            tauri::WindowEvent::Focused(true) if window.label() == "main" => {
                sync_loop::request_now(window.app_handle());
                // The update notice rides the same "the user is back" signal,
                // behind its own four-hour floor: an instance launched 45
                // minutes before a release used to stay silent about it for
                // a day — the exact day the Update button matters most.
                update::check_on_focus(window.app_handle());
            }
            // §2.6: closing hides, unless the user has said otherwise. The
            // scheduler is the whole point of the app, and a closed window
            // that silently stopped firing reminders would be a bug rather
            // than a feature — so that stays the default, and the setting
            // (issue #26) is someone deciding for themselves. Quit is
            // otherwise explicit, from the tray.
            //
            // The flag is read off `AppState` rather than the database: this
            // handler answers synchronously, before the window is gone.
            tauri::WindowEvent::CloseRequested { api, .. }
                if tray::hide_instead_of_closing(
                    window
                        .app_handle()
                        .state::<AppState>()
                        .quit_on_close
                        .load(std::sync::atomic::Ordering::Relaxed),
                ) =>
            {
                api.prevent_close();
                let _ = window.hide();
            }
            tauri::WindowEvent::CloseRequested { .. } => {
                exit_app(window.app_handle(), 0);
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            export::export_event,
            event_link::event_link,
            event_link::open_event_link,
            import::pick_ics_file,
            invites::pending_invites,
            invites::dismiss_invite,
            hidden::hide_event,
            hidden::unhide_event,
            hidden::hidden_events,
            invites::declined_guests,
            invites::dismiss_decline_notice,
            invites::dismiss_all_decline_notices,
            invites::changed_meetings,
            invites::dismiss_change_notice,
            invites::dismiss_all_change_notices,
            get_palette,
            get_week,
            get_day,
            get_range,
            get_month,
            get_year,
            get_big_year,
            get_status,
            take_open_date,
            tray::take_quick_add,
            tray::take_preferences,
            sign_in,
            cancel_sign_in,
            sync_now,
            update::open_latest_release,
            update::install_update,
            update::check_for_update,
            commands::open_conference,
            commands::open_link,
            commands::open_location,
            weather::get_weather,
            weather::set_weather_location,
            tasks::update_task,
            import::plan_ics_import,
            proposal::read_ics_proposal,
            import::run_ics_import,
            calendars::get_calendars,
            calendars::set_calendar_selected,
            calendars::add_google_calendar,
            calendars::set_calendars_shown,
            calendars::set_calendar_sync,
            calendars::set_calendar_color,
            calendars::set_calendar_label,
            search::search,
            events::known_guests,
            geocode::search_places,
            settings::get_settings,
            settings::set_setting,
            appearance_previews,
            font::get_omarchy_font,
            settings::set_display_timezone,
            settings::list_timezones,
            settings::restart_app,
            caldav_account::connect_caldav,
            webcal_subscription::subscribe_webcal,
            accounts::list_accounts,
            accounts::sign_out,
            zoom::zoom_status,
            zoom::connect_zoom,
            zoom::disconnect_zoom,
            tasks::list_tasks,
            tasks::search_done_tasks,
            tasks::set_task_completed,
            tasks::set_task_status,
            tasks::create_task,
            tasks::delete_task_cmd,
            tasks::task_lists,
            tasks::create_local_task_list,
            tasks::create_task_list,
            tasks::rename_task_list,
            tasks::delete_task_list,
            menubar::menubar_feed,
            menubar::menubar_action,
            settings::open_date_format_guide,
            settings::open_notification_settings,
            settings::open_project_link,
            settings::toggle_fullscreen,
            events::event_detail,
            events::respond_to_event,
            events::refresh_event,
            events::create_event,
            events::update_event,
            events::delete_event_cmd
        ])
        // `build` then `run` is what `Builder::run` does inside; spelled out
        // only to hand the loop a handler for the events no plugin owns.
        .build(tauri::generate_context!())
        .expect("error while building omacal")
        .run(on_run_event);
}

/// The app-level events no window or plugin handles.
///
/// One today, and it is macOS's: a click on the Dock icon, or Launchpad or
/// Finder opening the app, while it is already running. A closed window only
/// hides (see `on_window_event`), so without this the Dock click did nothing
/// at all and OmaCal looked broken until the tray was used. It reopens as the
/// tray's Open does, default view included, but only when the main window is
/// actually hidden: on a visible window macOS's own activation is the whole
/// answer, and re-applying the default view would yank the user off the
/// period they were looking at. The main window's own visibility, not the
/// event's `has_visible_windows`, because an open menu-bar popup counts as a
/// visible window and would otherwise swallow the reopen.
///
/// `#[cfg]` rather than `cfg!` because the variant itself exists only on
/// macOS; everything it calls is shared code the Linux build compiles.
/// Requests a clean application exit (`RunEvent::Exit` terminates any Linux
/// WebKit helper children before the process leaves — #249).
pub(crate) fn exit_app(app: &tauri::AppHandle, code: i32) {
    app.exit(code);
}

/// Immediate process exit on paths outside the Tauri event loop, terminating
/// any spawned Linux WebKit helper children first (#249).
pub(crate) fn exit_process(code: i32) -> ! {
    webkit_exit::shutdown_children_once();
    std::process::exit(code);
}

fn on_run_event(app: &tauri::AppHandle, event: tauri::RunEvent) {
    if let tauri::RunEvent::Exit = event {
        webkit_exit::shutdown_children_once();
    }
    #[cfg(target_os = "macos")]
    if let tauri::RunEvent::Reopen { .. } = event {
        let hidden = app
            .get_webview_window("main")
            .is_some_and(|w| !w.is_visible().unwrap_or(true));
        if hidden {
            tray::open_plain(app);
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Syncs never overlap. Three callers can start one (the ticker, a
    /// window focus, the sync command), and overlapping passes over one
    /// calendar raced each other's transactions and reaps. Witnessed without
    /// a stopwatch: while the lock a running sync holds is held, a second
    /// sync sends nothing at all, and once it is released the second sync
    /// runs. Without the lock it would have reached the server at once.
    #[tokio::test]
    async fn a_sync_waits_for_the_one_already_running() {
        use wiremock::{matchers::method, Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("PROPFIND")).respond_with(ResponseTemplate::new(500)).mount(&server).await;
        crate::caldav_account::test_passwords::set("serial@x.test", "p");
        let pool = omacal_store::connect_memory().await.unwrap();
        sqlx::query(
            "INSERT INTO accounts (google_sub, email, created_at, provider, server_url, username)
             VALUES ('caldav:serial@x.test', 'serial@x.test', 0, 'caldav', ?1, 'serial@x.test')",
        )
        .bind(server.uri())
        .execute(&pool).await.unwrap();
        let state = std::sync::Arc::new(AppState {
            pool, demo: false, tokens: Default::default(), reauth: Default::default(),
            update: Default::default(), update_checked_at: Default::default(),
            system_tz_change: Default::default(), quit_on_close: Default::default(), open_date: Default::default(),
            history_months: tokio::sync::Mutex::new(settings::DEFAULT_HISTORY_MONTHS),
        });

        let running = sync_turn().lock().await;
        let second = tokio::spawn({
            let state = state.clone();
            async move { sync_all(&state).await }
        });
        // Long enough for an unguarded sync to have reached the server even
        // on a cold first request (loading the OS root certificates alone
        // can take a few hundred milliseconds).
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        assert!(server.received_requests().await.unwrap().is_empty(), "the second sync went ahead");
        assert!(!second.is_finished());

        drop(running);
        let _ = second.await.unwrap();
        assert!(!server.received_requests().await.unwrap().is_empty(), "and ran once its turn came");
    }

    /// The sync after a write covers the calendar written, and only it: a
    /// second account whose server is down fails a full sync (asserted, or
    /// the fixture would prove nothing) but not this one. Before, the
    /// post-write sync was the full one, so any failing account or feed left
    /// every edit dimmed and locked until the app restarted.
    #[tokio::test]
    async fn the_sync_after_a_write_covers_the_calendar_written_and_only_it() {
        use wiremock::{matchers::{header, method}, Mock, MockServer, ResponseTemplate};
        let ns = r#"xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:cs="http://calendarserver.org/ns/""#;
        let healthy = MockServer::start().await;
        Mock::given(method("PROPFIND")).and(header("Depth", "0"))
            .respond_with(ResponseTemplate::new(207).set_body_string(format!(
                r#"<?xml version="1.0"?><d:multistatus {ns}><d:response><d:href>/cal/</d:href>
                <d:propstat><d:prop><cs:getctag>c1</cs:getctag></d:prop>
                <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#)))
            .mount(&healthy).await;
        Mock::given(method("REPORT"))
            .respond_with(ResponseTemplate::new(207).set_body_string(format!(
                r#"<?xml version="1.0"?><d:multistatus {ns}></d:multistatus>"#)))
            .mount(&healthy).await;
        let down = MockServer::start().await;
        Mock::given(method("PROPFIND")).respond_with(ResponseTemplate::new(500)).mount(&down).await;
        crate::caldav_account::test_passwords::set("healthy@x.test", "p");
        crate::caldav_account::test_passwords::set("down@x.test", "p");

        let pool = omacal_store::connect_memory().await.unwrap();
        for (email, server) in [("healthy@x.test", &healthy), ("down@x.test", &down)] {
            let account: i64 = sqlx::query_scalar(
                "INSERT INTO accounts (google_sub, email, created_at, provider, server_url, username)
                 VALUES (?1, ?2, 0, 'caldav', ?3, ?2) RETURNING id",
            )
            .bind(format!("caldav:{email}")).bind(email).bind(server.uri())
            .fetch_one(&pool).await.unwrap();
            sqlx::query(
                "INSERT INTO calendars (account_id, google_id, summary, timezone, access_role)
                 VALUES (?1, ?2, 'Work', 'UTC', 'owner')",
            )
            .bind(account).bind(format!("{}/cal/", server.uri()))
            .execute(&pool).await.unwrap();
        }
        let state = AppState {
            pool, demo: false, tokens: Default::default(), reauth: Default::default(),
            update: Default::default(), update_checked_at: Default::default(),
            system_tz_change: Default::default(), quit_on_close: Default::default(), open_date: Default::default(),
            history_months: tokio::sync::Mutex::new(settings::DEFAULT_HISTORY_MONTHS),
        };
        assert!(sync_all(&state).await.is_err(), "the fixture's premise: a full sync fails");
        let written: i64 = sqlx::query_scalar("SELECT c.id FROM calendars c JOIN accounts a ON a.id = c.account_id WHERE a.email = 'healthy@x.test'")
            .fetch_one(&state.pool).await.unwrap();

        sync_one_calendar(&state, written).await.unwrap();

        let down_reached = down.received_requests().await.unwrap().len();
        let _ = sync_one_calendar(&state, written).await;
        assert_eq!(down.received_requests().await.unwrap().len(), down_reached, "the other account was not asked");
    }

    /// A CalDAV password the server rejects is marked under the CalDAV key,
    /// never the bare address: the same address may be a Google account too
    /// (an Apple ID that is a Gmail address), and a bare mark would stop that
    /// account syncing and tell the user to sign in with Google.
    #[tokio::test]
    async fn a_rejected_caldav_password_marks_the_caldav_account_alone() {
        use wiremock::{matchers::method, Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("PROPFIND")).respond_with(ResponseTemplate::new(401)).mount(&server).await;
        crate::caldav_account::test_passwords::set("both@x.test", "p");
        let pool = omacal_store::connect_memory().await.unwrap();
        sqlx::query(
            "INSERT INTO accounts (google_sub, email, created_at, provider, server_url, username)
             VALUES ('caldav:both@x.test', 'both@x.test', 0, 'caldav', ?1, 'both@x.test')",
        )
        .bind(server.uri())
        .execute(&pool).await.unwrap();
        let state = AppState {
            pool, demo: false, tokens: Default::default(), reauth: Default::default(),
            update: Default::default(), update_checked_at: Default::default(),
            system_tz_change: Default::default(), quit_on_close: Default::default(), open_date: Default::default(),
            history_months: tokio::sync::Mutex::new(settings::DEFAULT_HISTORY_MONTHS),
        };

        let _ = sync_all(&state).await;

        let marked = state.reauth.lock().unwrap().clone();
        assert_eq!(marked, std::collections::BTreeSet::from(["caldav:both@x.test".to_string()]));
    }

    #[tokio::test]
    async fn both_year_views_show_only_history_fetched_by_every_visible_event_calendar() {
        let pool = omacal_store::connect_memory().await.unwrap();
        sqlx::query("INSERT INTO accounts (google_sub,email,created_at) VALUES ('s','user',0);
                     INSERT INTO calendars (account_id,google_id,summary,timezone,access_role)
                     VALUES (1,'one','One','UTC','owner'), (1,'two','Two','UTC','owner')")
            .execute(&pool).await.unwrap();
        let now = 1_786_341_600_000; // August 2026
        let (recent, end) = settings::history_window(now, 6);
        let (wide, _) = settings::history_window(now, 24);
        let update = |id: i64, start: i64| {
            sqlx::query("INSERT OR REPLACE INTO sync_state(calendar_id,window_start,window_end)
                         VALUES (?1,?2,?3)").bind(id).bind(start).bind(end).execute(&pool)
        };
        let january = commands::year_start_ms(2026, "UTC");
        let flags = async |start| {
            let week = settings::WeekStart::Monday;
            let grid = get_year_impl(&pool, 2026, "UTC", week, (start, end), false).await.unwrap();
            let ribbon = get_big_year_impl(&pool, 2026, "UTC", week, (start, end), false).await.unwrap();
            (grid.months[0].days[0].unsynced, ribbon.rows.iter().flat_map(|r| &r.days)
                .find(|d| d.start_ms == january).unwrap().unsynced)
        };
        update(1, wide).await.unwrap();
        assert_eq!(flags(wide).await, (true, true), "one visible calendar has never fetched events");
        update(2, recent).await.unwrap();
        assert_eq!(flags(wide).await, (true, true), "the wider fetch is pending");

        use wiremock::{matchers::path, Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        let client = omacal_google::CalendarClient::new(server.uri(), "fixture");
        Mock::given(path("/calendars/two/events")).respond_with(ResponseTemplate::new(403))
            .expect(1).mount(&server).await;
        assert!(omacal_sync::sync_calendar(&pool, &client, 2, "two", wide, end).await.is_err());
        assert_eq!(flags(wide).await, (true, true), "a failed fetch leaves January hatched");

        server.verify().await;
        server.reset().await;
        Mock::given(path("/calendars/two/events")).respond_with(ResponseTemplate::new(200)
            .set_body_json(serde_json::json!({"items": [], "nextSyncToken": "wider"})))
            .expect(1).mount(&server).await;
        omacal_sync::sync_calendar(&pool, &client, 2, "two", wide, end).await.unwrap();
        assert_eq!(flags(wide).await, (false, false), "both calendars have fetched January");
        update(2, recent).await.unwrap();
        sqlx::query("UPDATE calendars SET sync_enabled = 0 WHERE id = 2").execute(&pool).await.unwrap();
        assert_eq!(flags(wide).await, (true, true), "a visible paused calendar still limits coverage");
        sqlx::query("UPDATE calendars SET selected = 0 WHERE id = 2").execute(&pool).await.unwrap();
        assert_eq!(flags(wide).await, (false, false), "a hidden calendar does not limit the view");
        sqlx::query("UPDATE calendars SET selected = 0").execute(&pool).await.unwrap();
        assert_eq!(flags(recent).await, (true, true), "outside the requested span with no visible calendars");
        assert_eq!(flags(wide).await, (false, false), "inside the requested span with no visible calendars");
    }

    /// **Not a test: the website's screenshot source.** Seeds the demo data
    /// into a memory database at a fixed moment and writes what the read
    /// commands would answer, so `ui/showcase` can render the real interface
    /// from real payloads — lanes, overflow and all computed here, not by
    /// hand. Run it through `ui/showcase/dump.sh`, which fixes the zone:
    ///
    ///   OMACAL_SHOWCASE_OUT=dir OMACAL_SHOWCASE_NOW=ms TZ=Europe/Berlin \
    ///     cargo test -p omacal --lib showcase_payloads -- --ignored
    #[tokio::test]
    #[ignore = "writes the website's screenshot payloads; run by ui/showcase/dump.sh"]
    async fn showcase_payloads() {
        let out = std::path::PathBuf::from(std::env::var("OMACAL_SHOWCASE_OUT").expect("OMACAL_SHOWCASE_OUT"));
        let now: i64 = std::env::var("OMACAL_SHOWCASE_NOW").expect("OMACAL_SHOWCASE_NOW").parse().unwrap();
        std::fs::create_dir_all(&out).unwrap();
        let pool = omacal_store::connect_memory().await.unwrap();
        fixtures::seed_demo(&pool, now).await.unwrap();
        let tz = display_tz(&pool);
        let week_start = settings::read_settings(&pool).await.week_start;
        let write = |name: &str, v: serde_json::Value| {
            std::fs::write(out.join(format!("{name}.json")), serde_json::to_string_pretty(&v).unwrap()).unwrap();
        };

        let zoned = jiff::Timestamp::from_millisecond(now).unwrap().to_zoned(jiff::tz::TimeZone::get(&tz).unwrap());
        let today = zoned.date();
        let monday = today.checked_sub(jiff::Span::new().days(i64::from(today.weekday().to_monday_zero_offset()))).unwrap();
        let ms = |d: jiff::civil::Date| d.to_zoned(jiff::tz::TimeZone::get(&tz).unwrap()).unwrap().timestamp().as_millisecond();
        write("week", serde_json::to_value(get_days_impl(&pool, ms(monday), 7, 0).await.unwrap()).unwrap());
        write("day", serde_json::to_value(get_days_impl(&pool, ms(today), 1, 0).await.unwrap()).unwrap());

        let (year, month) = (i32::from(today.year()), today.month() as u32);
        let grid_start = commands::month_grid_start_ms(year, month, &tz, week_start);
        const DAY: i64 = 24 * 3_600_000;
        let events = omacal_store::events_in_window(&pool, grid_start - DAY, grid_start + 43 * DAY).await.unwrap();
        write("month", serde_json::to_value(commands::assemble_month(&events, year, month, &tz, week_start)).unwrap());
        let history_months = settings::history_months(&pool).await;
        write("bigyear", serde_json::to_value(get_big_year_impl(&pool, year, &tz, week_start, settings::history_window(now, history_months), true).await.unwrap()).unwrap());

        write("calendars", serde_json::to_value(omacal_store::list_calendars(&pool).await.unwrap()).unwrap());
        // Writable, as a signed-in user's lists are: demo mode greys the boxes.
        let rows = omacal_store::tasks_for_ui(&pool, now - 7 * DAY).await.unwrap();
        write("tasks", serde_json::to_value(rows.iter().map(|r| tasks::to_vm(r, false)).collect::<Vec<_>>()).unwrap());
        // What the Omarchy bar widget reads, for the one shot taken on the
        // real desktop (`showcase/bar-feed.sh` seeds at the real now).
        write("upcoming", serde_json::to_value(upcoming::current(&pool, now).await.unwrap()).unwrap());

        // One event's popover: the one the seed gives guests and a link.
        let id: i64 = sqlx::query_scalar("SELECT id FROM events WHERE summary = 'Excitel weekly'")
            .fetch_one(&pool).await.unwrap();
        let state = AppState {
            pool: pool.clone(), demo: false, tokens: Default::default(), reauth: Default::default(),
            update: Default::default(), update_checked_at: Default::default(),
            system_tz_change: Default::default(), quit_on_close: Default::default(), open_date: Default::default(),
            history_months: tokio::sync::Mutex::new(settings::DEFAULT_HISTORY_MONTHS),
        };
        write("event_detail", serde_json::to_value(events::event_detail_impl(&state, id).await.unwrap()).unwrap());

        // The palettes of whichever Omarchy themes are named, read by the
        // app's own resolver from the themes' own files.
        if let (Ok(root), Ok(names)) = (std::env::var("OMACAL_SHOWCASE_THEME_ROOT"), std::env::var("OMACAL_SHOWCASE_THEMES")) {
            let palettes: serde_json::Map<String, serde_json::Value> = names
                .split(',')
                .map(|name| {
                    let dir = std::path::Path::new(&root).join(name);
                    // A theme directory decides `Auto` whatever the pair says.
                    let palette = theme::resolve(Some(&dir), theme::Appearance::Auto, theme::AutoPair::default());
                    (name.to_string(), serde_json::to_value(palette).unwrap())
                })
                .collect();
            write("palettes", serde_json::Value::Object(palettes));
        }
        write("meta", serde_json::json!({ "now": now, "tz": tz, "weekStart": ms(monday), "year": year, "month": month }));
    }

    /// The hook's value goes, a person's stays, and outside an AppImage the
    /// environment is not touched at all — a `GTK_THEME` there is somebody's
    /// own choice, whatever it says.
    #[test]
    fn only_the_appimage_hooks_gtk_theme_is_dropped() {
        assert!(drop_hook_gtk_theme(Some("Adwaita:light"), None, true));
        assert!(drop_hook_gtk_theme(Some("Adwaita:dark"), None, true));
        assert!(
            !drop_hook_gtk_theme(Some("Adwaita:light"), Some("Adwaita:light"), true),
            "APPIMAGE_GTK_THEME is the user's, and the hook honours it"
        );
        assert!(!drop_hook_gtk_theme(Some("Yaru:dark"), None, true), "not a value the hook writes");
        assert!(
            !drop_hook_gtk_theme(Some("Adwaita:light"), None, false),
            "a person's own GTK_THEME, outside any AppImage"
        );
        assert!(!drop_hook_gtk_theme(None, None, true));
    }

    /// #182: the file choosers go to the desktop's portal picker on Linux,
    /// unless someone already said otherwise. `GTK_USE_PORTAL=0` is a choice,
    /// and so is `1`; only an absent variable is ours to fill. Elsewhere there
    /// is no GTK to read it.
    #[test]
    fn the_file_chooser_asks_the_portal_unless_told_otherwise() {
        assert_eq!(gtk_use_portal(true, false), Some("1"));
        assert_eq!(gtk_use_portal(true, true), None, "a value the user set stays theirs");
        assert_eq!(gtk_use_portal(false, false), None, "not on macOS");
    }
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// The restart-inheritance table, pinned. `app.restart()` re-execs with
    /// the environment inherited, so "System default" must *clear* a TZ this
    /// app exported — the first field test proved that leg (choose Sofia,
    /// return to system, stay in Sofia) — while a TZ the user launched us
    /// under, marker absent, is theirs and stays.
    #[test]
    fn the_tz_decision_sets_clears_ours_and_leaves_theirs() {
        assert_eq!(
            tz_action(Some("Europe/Sofia"), false),
            TzAction::Set("Europe/Sofia".into())
        );
        assert_eq!(
            tz_action(Some("Asia/Kolkata"), true),
            TzAction::Set("Asia/Kolkata".into()),
            "changing zones overwrites the inherited export"
        );
        assert_eq!(tz_action(None, true), TzAction::Clear, "back to system undoes OUR export");
        assert_eq!(tz_action(None, false), TzAction::Leave, "the user's own TZ is not ours to touch");
    }

    /// `sync_now` and `sign_in` both call this before doing anything else, so
    /// proving the guard itself never performs I/O — it is a pure function of
    /// the flag — proves neither command can reach `load_config` or the
    /// keyring in demo mode.
    #[test]
    fn the_demo_gate_blocks_sync_with_a_friendly_message_and_lets_real_accounts_through() {
        assert_eq!(demo_sync_guard(true), Err(DEMO_SYNC_MESSAGE.to_string()));
        assert!(!DEMO_SYNC_MESSAGE.to_lowercase().contains("credential"),
            "the demo-mode message must read as intentional, not as a leaked technical error");
        assert_eq!(demo_sync_guard(false), Ok(()));
    }

    /// A path in the OS temp dir unique to this test run, so parallel tests
    /// and stale files from an aborted run cannot collide.
    fn scratch_config(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("omacal-test-{}-{name}.toml", std::process::id()))
    }

    #[test]
    fn a_present_config_file_wins_over_the_embedded_pair() {
        let path = scratch_config("file-wins");
        std::fs::write(&path, "client_id = \"file-id\"\nclient_secret = \"file-secret\"\n").unwrap();
        let cfg = load_config_from(&path, Some("embedded-id"), Some("embedded-secret")).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(cfg.client_id, "file-id");
        assert_eq!(cfg.client_secret, "file-secret");
    }

    /// A corrupt file must fail, not fall back: signing the user into the
    /// embedded client because their own config broke would be a silent
    /// account-of-record change, which is worse than an error.
    #[test]
    fn a_malformed_config_file_fails_rather_than_falling_back() {
        let path = scratch_config("malformed");
        std::fs::write(&path, "client_id = ").unwrap();
        // `match` rather than `unwrap_err`, which would demand `Debug` on
        // `Config` — an impl a secret-bearing struct should not grow.
        let err = match load_config_from(&path, Some("embedded-id"), Some("embedded-secret")) {
            Ok(_) => panic!("a malformed file must not produce a Config"),
            Err(e) => e.to_string(),
        };
        std::fs::remove_file(&path).unwrap();
        assert!(
            !err.starts_with("no config at "),
            "a present-but-broken file must not read as absent: {err}"
        );
    }

    #[test]
    fn the_embedded_pair_applies_only_when_the_file_is_absent() {
        let path = scratch_config("absent-embedded");
        let cfg = load_config_from(&path, Some("embedded-id"), Some("embedded-secret")).unwrap();
        assert_eq!(cfg.client_id, "embedded-id");
        assert_eq!(cfg.client_secret, "embedded-secret");
    }

    /// The historical error, verbatim: `errors.rs` safelists the "no config
    /// at " prefix, and the message must keep naming the path it looked for.
    /// An empty env var at build time counts as not baked — `OMACAL_CLIENT_ID=""
    /// cargo tauri build` must not produce a binary that signs in with "".
    #[test]
    fn absent_file_and_no_embedded_pair_names_the_path_it_looked_for() {
        let path = scratch_config("absent-bare");
        for embedded in [None, Some("")] {
            let err = match load_config_from(&path, embedded, embedded) {
                Ok(_) => panic!("nothing to load from, yet a Config appeared"),
                Err(e) => e.to_string(),
            };
            assert!(err.starts_with("no config at "), "unexpected message: {err}");
            assert!(err.contains(path.to_str().unwrap()));
            assert!(err.contains("Create it with client_id and client_secret."));
        }
    }

    #[test]
    fn zoom_can_be_configured_without_google_credentials() {
        let path = scratch_config("zoom-only");
        std::fs::write(&path, "zoom_public_client_id = \"zoom-public-id\"\n").unwrap();
        let id = load_zoom_public_client_id_from(&path, Some("embedded-zoom")).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(id.as_deref(), Some("zoom-public-id"));
    }

    #[test]
    fn an_embedded_zoom_id_is_only_the_missing_file_fallback() {
        let absent = scratch_config("zoom-embedded");
        assert_eq!(
            load_zoom_public_client_id_from(&absent, Some("embedded-zoom")).unwrap().as_deref(),
            Some("embedded-zoom")
        );

        let present = scratch_config("zoom-present-without-key");
        std::fs::write(&present, "client_id = \"google\"\nclient_secret = \"secret\"\n").unwrap();
        let id = load_zoom_public_client_id_from(&present, Some("embedded-zoom")).unwrap();
        std::fs::remove_file(&present).unwrap();
        assert_eq!(id, None, "a present config file must win, including an omitted Zoom key");
    }

    fn cached(expires_at_ms: i64) -> CachedTokens {
        CachedTokens {
            refresh_token: "rt".into(),
            access_token: "at".into(),
            expires_at_ms,
        }
    }

    const NOW: i64 = 1_785_715_200_000;

    #[test]
    fn an_absent_entry_is_never_usable() {
        assert!(!cached_is_usable(None, NOW));
    }

    #[test]
    fn a_live_entry_is_usable_so_the_keychain_is_not_read() {
        assert!(cached_is_usable(Some(&cached(NOW + 60_000)), NOW));
    }

    /// The vector icon every Linux package installs (`bundle.linux.*.files`
    /// in tauri.conf.json; the Flatpak copies it). Desktops choose an image
    /// loader by content, and shared-mime-info recognises SVG only from
    /// `<svg` within the first 256 bytes. The icon used to open with a
    /// 944-byte comment, so it read as text/html, the icon theme still chose
    /// it, and Ubuntu's dock drew no OmaCal icon at all (2026-10-07).
    #[test]
    fn the_installed_svg_icon_is_recognisable_from_its_first_bytes() {
        let svg = include_str!("../icons/icon.svg");
        let at = svg.find("<svg").expect("an <svg> element");
        assert!(at < 256, "<svg starts at byte {at}, past content sniffing's 256");
    }

    #[test]
    fn an_expired_entry_is_not_usable() {
        assert!(!cached_is_usable(Some(&cached(NOW - 1)), NOW));
    }

    #[test]
    fn an_entry_expiring_exactly_now_is_not_usable() {
        // Strictly greater: a token expiring this millisecond is not worth a
        // request that will fail.
        assert!(!cached_is_usable(Some(&cached(NOW)), NOW));
    }

    /// The deb, the rpm, the AppImage and the AUR package all install this
    /// entry, so a launcher that sorts by category finds OmaCal under Office
    /// and Calendar. The bundler's `{{categories}}` slot came out empty (#187).
    #[test]
    fn the_linux_desktop_entry_names_its_categories() {
        let entry = include_str!("../../packaging/linux/omacal.desktop");
        let categories: Vec<&str> = entry.lines().filter(|l| l.starts_with("Categories=")).collect();
        assert_eq!(categories, ["Categories=Office;Calendar;"]);
    }

    /// The week the grid asks for leaves out a meeting the user declined, and
    /// brings it back once "Show meetings I've declined" is on: the views read
    /// through `settings::shown_events`, not around it.
    #[tokio::test]
    async fn the_week_leaves_out_a_declined_meeting_until_asked_for() {
        const DAY: i64 = 24 * 3_600_000;
        let pool = omacal_store::connect_memory().await.unwrap();
        sqlx::query("INSERT INTO accounts (google_sub, email, created_at) VALUES ('s','e@x',0)")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO calendars (account_id, google_id, summary, timezone, access_role)
                     VALUES (1, 'cal@x.com', 'Cal', 'UTC', 'owner')")
            .execute(&pool).await.unwrap();
        let noon = 1_786_363_200_000; // Mon 10 Aug 2026 12:00Z
        sqlx::query("INSERT INTO events (calendar_id, google_id, summary, start_utc, end_utc, start_tz, end_tz,
                                         updated_at, status, self_response)
                     VALUES (1, 'review', 'Weekly review', ?1, ?2, 'UTC', 'UTC', 0, 'confirmed', 'declined')")
            .bind(noon).bind(noon + 3_600_000).execute(&pool).await.unwrap();
        let count = |w: commands::WeekPayload| w.days.iter().map(|d| d.events.len()).sum::<usize>();

        let week = get_days_impl(&pool, noon - 3 * DAY, 7, 0).await.unwrap();
        assert_eq!(count(week), 0, "declined, so not drawn");
        settings::store(&pool, &settings::Setting::ShowDeclinedEvents(true)).await.unwrap();
        let week = get_days_impl(&pool, noon - 3 * DAY, 7, 0).await.unwrap();
        assert_eq!(count(week), 1, "asked for, so drawn (struck through)");
    }

    #[tokio::test]
    async fn the_synced_window_reads_the_span_on_this_state() {
        // The year views and the sync loop must share one edge. The spans
        // themselves are `settings::each_history_span_has_one_window`; this
        // is the half that says the number comes off the state a test built,
        // not off a process-wide flag.
        const DAY: i64 = 24 * 3_600_000;
        let now = 1_786_341_600_000;
        let state = AppState {
            pool: omacal_store::connect_memory().await.unwrap(),
            demo: false,
            tokens: Default::default(),
            reauth: Default::default(),
            update: Default::default(),
            update_checked_at: Default::default(),
            system_tz_change: Default::default(),
            quit_on_close: Default::default(),
            open_date: Default::default(),
            history_months: tokio::sync::Mutex::new(settings::SPAN_6_MONTHS),
        };
        assert_eq!(synced_window(&state, now).await, (now - 180 * DAY, now + 365 * DAY));
        *state.history_months.lock().await = 0;
        assert_eq!(synced_window(&state, now).await.0, settings::history_window(now, 0).0);
        assert_eq!(synced_window(&state, now).await.1, now + 365 * DAY);
    }

    /// The message is shown for whichever button the user pressed, so it has
    /// to make sense for the sign-in path too — not just for syncing.
    #[test]
    fn the_demo_message_reads_correctly_for_sign_in_as_well_as_sync() {
        let m = DEMO_SYNC_MESSAGE.to_lowercase();
        assert!(m.contains("connect"), "must cover the Connect button: {DEMO_SYNC_MESSAGE}");
        assert!(m.contains("sync"), "must still cover Sync now: {DEMO_SYNC_MESSAGE}");
    }

    /// The behavioural half of X1: `sign_in` in demo mode returns the demo
    /// message and leaves the database untouched. Everything after the guard —
    /// `load_config`, `open::that`, the token exchange, the keyring write, the
    /// `accounts` insert — is unreachable, so this is safe to run anywhere: it
    /// opens no browser and makes no request.
    #[tokio::test]
    async fn sign_in_refuses_in_demo_mode_without_touching_config_keyring_or_google() {
        let pool = omacal_store::connect_memory().await.unwrap();

        assert_eq!(sign_in_impl(&pool, true, Default::default()).await, Err(DEMO_SYNC_MESSAGE.to_string()));

        // Had it run past the guard it would have inserted an account row (or
        // failed with a config/keyring error instead of the demo message).
        let accounts: i64 = sqlx::query_scalar("SELECT count(*) FROM accounts")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(accounts, 0, "demo sign-in wrote to the database");
    }

    async fn seed_account(pool: &SqlitePool, sub: &str, email: &str) -> i64 {
        sqlx::query("INSERT INTO accounts (google_sub, email, created_at) VALUES (?1, ?2, 0)")
            .bind(sub)
            .bind(email)
            .execute(pool)
            .await
            .unwrap();
        sqlx::query_scalar("SELECT id FROM accounts WHERE google_sub = ?1")
            .bind(sub)
            .fetch_one(pool)
            .await
            .unwrap()
    }

    #[allow(clippy::too_many_arguments)]
    async fn seed_calendar(
        pool: &SqlitePool,
        account_id: i64,
        google_id: &str,
        selected: i64,
        sync_enabled: i64,
    ) {
        sqlx::query(
            "INSERT INTO calendars (account_id, google_id, summary, timezone, access_role,
                 selected, sync_enabled)
             VALUES (?1, ?2, 'Cal', 'UTC', 'owner', ?3, ?4)",
        )
        .bind(account_id)
        .bind(google_id)
        .bind(selected)
        .bind(sync_enabled)
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn combine_preference_controls_grid_and_menubar_without_changing_source_events() {
        let pool = omacal_store::connect_memory().await.unwrap();
        let account = seed_account(&pool, "copies", "test@example.com").await;
        seed_calendar(&pool, account, "work", 1, 1).await;
        seed_calendar(&pool, account, "home", 1, 1).await;
        let now = jiff::Timestamp::now().as_millisecond();
        let day = jiff::Timestamp::from_millisecond(now).unwrap().to_zoned(jiff::tz::TimeZone::system())
            .date().to_zoned(jiff::tz::TimeZone::system()).unwrap().timestamp().as_millisecond();
        sqlx::query("INSERT INTO events (calendar_id, google_id, summary, start_utc, end_utc, start_tz, end_tz, updated_at)
            SELECT id, 'copy', 'Design sync', ?1, ?2, 'UTC', 'UTC', 0 FROM calendars")
            .bind(now).bind(now + 60000).execute(&pool).await.unwrap();
        assert!(!settings::read_settings(&pool).await.combine_identical_events);
        assert_eq!(get_days_impl(&pool, day, 1, 0).await.unwrap().days[0].events.len(), 2);
        for (value, count) in [("1", 1), ("0", 2)] {
            settings::write(&pool, "combine_identical_events", value).await.unwrap();
            assert_eq!(settings::read_settings(&pool).await.combine_identical_events, value == "1");
            let grid = get_days_impl(&pool, day, 1, 0).await.unwrap();
            assert_eq!(grid.days[0].events.len(), count);
            let feed = upcoming::current(&pool, now).await.unwrap();
            assert_eq!(feed.events.len(), count);
            let panel = feed.panel.unwrap();
            assert_eq!(panel.events.len(), count);
            assert_eq!(panel.agenda_days[0].events.len(), count);
            if count == 1 {
                assert_eq!(grid.days[0].events[0].copies.len(), 2);
                assert_eq!(serde_json::to_value(&panel.events[0]).unwrap()["colors"].as_array().unwrap().len(), 2);
            }
        }
        let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM events").fetch_one(&pool).await.unwrap();
        assert_eq!(rows, 2, "combining must not write or delete either source");
        sqlx::query("UPDATE calendars SET selected = 0 WHERE google_id = 'home'").execute(&pool).await.unwrap();
        settings::write(&pool, "combine_identical_events", "1").await.unwrap();
        let grid = get_days_impl(&pool, day, 1, 0).await.unwrap();
        assert!(grid.days[0].events[0].copies.is_empty(), "hidden calendars are not offered for editing");
    }

    /// The safety property the whole 1c plan rests on: a calendar hidden from
    /// the UI (`selected = 0`) must still be fetched, or re-showing it later
    /// would reveal a gap until the next full sync.
    #[tokio::test]
    async fn a_hidden_calendar_is_still_fetched() {
        let pool = omacal_store::connect_memory().await.unwrap();
        let account_id = seed_account(&pool, "sub", "e@x").await;
        seed_calendar(&pool, account_id, "hidden-but-synced", 0, 1).await;

        let cals = calendars_to_sync(&pool, account_id).await.unwrap();
        assert_eq!(cals.len(), 1, "a hidden calendar must still be synced");
        assert_eq!(cals[0].1, "hidden-but-synced");
    }

    /// The other half of the split: a calendar the user removed from sync
    /// (`sync_enabled = 0`) must not be fetched, regardless of `selected`.
    #[tokio::test]
    async fn a_removed_calendar_is_not_fetched() {
        let pool = omacal_store::connect_memory().await.unwrap();
        let account_id = seed_account(&pool, "sub", "e@x").await;
        seed_calendar(&pool, account_id, "shown-but-not-synced", 1, 0).await;

        let cals = calendars_to_sync(&pool, account_id).await.unwrap();
        assert!(cals.is_empty(), "sync_enabled = 0 must exclude the calendar even if selected");
    }

    #[tokio::test]
    async fn only_the_requested_account_is_returned() {
        let pool = omacal_store::connect_memory().await.unwrap();
        let a1 = seed_account(&pool, "sub-1", "one@x").await;
        let a2 = seed_account(&pool, "sub-2", "two@x").await;
        seed_calendar(&pool, a1, "cal-1", 1, 1).await;
        seed_calendar(&pool, a2, "cal-2", 1, 1).await;

        let cals = calendars_to_sync(&pool, a1).await.unwrap();
        assert_eq!(cals.len(), 1);
        assert_eq!(cals[0].1, "cal-1", "must not bleed in the other account's calendar");
    }

    fn one_event_body() -> serde_json::Value {
        serde_json::json!({
            "items": [{
                "id": "e1", "status": "confirmed", "summary": "Standup",
                "start": {"dateTime": "2026-08-03T09:00:00Z"},
                "end":   {"dateTime": "2026-08-03T09:30:00Z"}
            }],
            "nextSyncToken": "tok-1"
        })
    }

    async fn accounts_in_order(pool: &SqlitePool) -> Vec<(i64, String)> {
        sqlx::query_as("SELECT id, email FROM accounts ORDER BY id")
            .fetch_all(pool)
            .await
            .unwrap()
    }

    /// Revoke the first account's access and every *other* account stopped
    /// syncing too: `access_token_for` returned `invalid_grant`, the `?` took
    /// all of `sync_all` with it, and `accounts` had no `ORDER BY`, so in rowid
    /// order the account that blocked everyone was the first one ever added.
    #[tokio::test]
    async fn an_account_that_cannot_get_a_token_does_not_stop_the_others() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_json(one_event_body()))
            .mount(&server)
            .await;

        let pool = omacal_store::connect_memory().await.unwrap();
        let revoked = seed_account(&pool, "sub-revoked", "revoked@x").await;
        let healthy = seed_account(&pool, "sub-healthy", "healthy@x").await;
        seed_calendar(&pool, revoked, "cal-revoked", 1, 1).await;
        seed_calendar(&pool, healthy, "cal-healthy", 1, 1).await;

        let accounts = accounts_in_order(&pool).await;
        assert_eq!(accounts[0].1, "revoked@x", "the broken account must go first");

        let (total, failed, _) = sync_accounts(
            &pool, &accounts, &server.uri(), 0, 9_999_999_999_999,
            |email| async move {
                if email == "revoked@x" {
                    anyhow::bail!("invalid_grant: token has been expired or revoked");
                }
                Ok("at-healthy".to_string())
            },
        )
        .await;

        assert_eq!(failed, vec!["revoked@x".to_string()]);
        assert_eq!(total, 1, "the healthy account still synced");

        let synced: Vec<String> = sqlx::query_scalar(
            "SELECT c.google_id FROM events e JOIN calendars c ON c.id = e.calendar_id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(synced, vec!["cal-healthy".to_string()],
                   "the healthy account's calendar must have been fetched and stored");
    }

    /// The dead-token path: a rejection `needs_reauth` classifies must land in
    /// the third list, not among the transient failures — `failed` is what
    /// makes the sync report "it will keep trying", and for a dead grant that
    /// sentence is false. The healthy account still syncs, same isolation as
    /// above.
    #[tokio::test]
    async fn a_dead_token_is_reported_for_reconnection_not_as_a_failure() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_json(one_event_body()))
            .mount(&server)
            .await;

        let pool = omacal_store::connect_memory().await.unwrap();
        seed_account(&pool, "sub-dead", "dead@x").await;
        let healthy = seed_account(&pool, "sub-healthy", "healthy@x").await;
        seed_calendar(&pool, healthy, "cal-healthy", 1, 1).await;

        let accounts = accounts_in_order(&pool).await;
        let (total, failed, dead) = sync_accounts(
            &pool, &accounts, &server.uri(), 0, 9_999_999_999_999,
            |email| async move {
                if email == "dead@x" {
                    return Err(omacal_google::auth::TokenRejected::new(
                        "invalid_grant", "Token has been expired or revoked.",
                    )
                    .into());
                }
                Ok("at-healthy".to_string())
            },
        )
        .await;

        assert_eq!(dead, vec!["dead@x".to_string()]);
        assert!(failed.is_empty(),
                "a dead grant is not a transient failure, and counting it as one \
                 re-toasts a message whose promise (\"it will keep trying\") is false: {failed:?}");
        assert_eq!(total, 1, "the healthy account still synced");
        assert!(sync_result(total, &failed).is_ok(),
                "the reconnect prompt is this state's surface; the generic failure is not");
    }

    /// The other half of going quiet: once marked, the account is not offered
    /// to the sync at all. Without the filter every tick would re-spend a
    /// token-endpoint request on an answer that cannot change.
    #[test]
    fn a_marked_account_is_left_out_of_the_attempt_list() {
        let accounts = vec![(1, "dead@x".to_string()), (2, "healthy@x".to_string())];
        let marked = std::collections::BTreeSet::from(["dead@x".to_string()]);

        let attempted = accounts_to_attempt(accounts.clone(), &marked);
        assert_eq!(attempted, vec![(2, "healthy@x".to_string())]);

        let nobody_marked = accounts_to_attempt(accounts.clone(), &Default::default());
        assert_eq!(nobody_marked, accounts, "an empty mark set must change nothing");
    }

    /// What a re-sign-in must reset, and the trap it exists for:
    /// `access_token_for` prefers the cache's refresh token over the
    /// keyring's, so a re-sign-in that leaves the cache alone keeps presenting
    /// the dead pair the user just replaced — fresh consent, no fix. The other
    /// account's entries stay: reconnecting one account is not a licence to
    /// forget another's.
    #[tokio::test]
    async fn a_sign_in_forgets_the_accounts_stale_credentials_and_mark() {
        let mut tokens = std::collections::HashMap::from([
            ("dead@x".to_string(), CachedTokens {
                refresh_token: "rt-dead".into(), access_token: "at-dead".into(),
                expires_at_ms: 0,
            }),
            ("other@x".to_string(), CachedTokens {
                refresh_token: "rt-other".into(), access_token: "at-other".into(),
                expires_at_ms: i64::MAX,
            }),
        ]);
        let mut reauth = std::collections::BTreeSet::from([
            "dead@x".to_string(), "other@x".to_string(),
        ]);

        forget_stale_credentials(&mut tokens, &mut reauth, "dead@x");

        assert!(!tokens.contains_key("dead@x"), "the dead pair would be presented again");
        assert!(!reauth.contains("dead@x"), "the account would never rejoin the sync rotation");
        assert!(tokens.contains_key("other@x"), "another account's cache was collateral");
        assert!(reauth.contains("other@x"), "another account's mark was collateral");
    }

    /// The same isolation one level down. A shared calendar unshared behind our
    /// back answers 403 forever, and it stays `sync_enabled = 1`, so it retries
    /// and re-fails on every tick — it must not take the account's other
    /// calendars with it.
    #[tokio::test]
    async fn one_calendar_returning_403_does_not_stop_the_others() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/calendars/cal-unshared/events"))
            .respond_with(ResponseTemplate::new(403))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/calendars/cal-ok/events"))
            .respond_with(ResponseTemplate::new(200).set_body_json(one_event_body()))
            .mount(&server)
            .await;

        let pool = omacal_store::connect_memory().await.unwrap();
        let account = seed_account(&pool, "sub", "me@x").await;
        seed_calendar(&pool, account, "cal-unshared", 1, 1).await;
        seed_calendar(&pool, account, "cal-ok", 1, 1).await;

        // Seeded first, and `calendars_to_sync` orders by id, so the failing
        // calendar is genuinely fetched before the healthy one. Without that
        // the healthy one might be fetched first and the assertions below
        // would hold even if the 403 aborted everything after it.
        assert_eq!(calendars_to_sync(&pool, account).await.unwrap()[0].1, "cal-unshared");

        let accounts = accounts_in_order(&pool).await;
        let (total, failed, _) = sync_accounts(
            &pool, &accounts, &server.uri(), 0, 9_999_999_999_999,
            |_| async { Ok("at".to_string()) },
        )
        .await;

        assert_eq!(failed, vec!["me@x / cal-unshared".to_string()]);
        assert_eq!(total, 1, "the account's other calendar still synced");

        let synced: Vec<String> = sqlx::query_scalar(
            "SELECT c.google_id FROM events e JOIN calendars c ON c.id = e.calendar_id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(synced, vec!["cal-ok".to_string()]);
    }

    /// A sync where nothing went wrong must still say so, or the isolation
    /// above would be indistinguishable from swallowing every failure.
    #[tokio::test]
    async fn a_sync_with_no_failures_reports_none() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_json(one_event_body()))
            .mount(&server)
            .await;

        let pool = omacal_store::connect_memory().await.unwrap();
        let account = seed_account(&pool, "sub", "me@x").await;
        seed_calendar(&pool, account, "cal-1", 1, 1).await;

        let accounts = accounts_in_order(&pool).await;
        let (total, failed, _) = sync_accounts(
            &pool, &accounts, &server.uri(), 0, 9_999_999_999_999,
            |_| async { Ok("at".to_string()) },
        )
        .await;

        assert!(failed.is_empty(), "a clean sync reported a failure: {failed:?}");
        assert_eq!(total, 1);
    }

    #[test]
    fn a_clean_sync_reports_what_it_wrote() {
        assert_eq!(sync_result(7, &[]).unwrap(), 7);
        assert_eq!(sync_result(0, &[]).unwrap(), 0, "nothing to do is not a failure");
    }

    /// The one `if` that makes isolation reportable rather than silent.
    ///
    /// Without it, a sync in which *every* account failed returns `Ok`:
    /// `record_sync` runs, the header reads "Synced just now", and no
    /// `sync-failed` event ever fires. That is the failure mode isolating the
    /// errors exists to avoid creating — the `?` it replaced at least stopped
    /// loudly.
    #[test]
    fn a_sync_where_everything_failed_is_an_error() {
        assert!(sync_result(0, &["revoked@x".to_string()]).is_err());
    }

    /// The half that a "did we write anything?" check would get wrong. Rows
    /// were written, and it is still a failure: the account that could not sync
    /// is stale, and nothing about the accounts that did sync makes it less so.
    #[test]
    fn a_partial_sync_is_still_reported_as_a_failure() {
        assert!(sync_result(42, &["revoked@x".to_string()]).is_err());
    }

    /// The failure crosses `errors::user_facing` on its way to the app header,
    /// and the labels it is built from are account email addresses.
    #[test]
    fn the_reported_failure_carries_a_count_and_no_account() {
        let e = sync_result(0, &[
            "someone@example.com".to_string(),
            "someone@example.com / a-calendar".to_string(),
        ])
        .unwrap_err();
        let text = e.to_string();

        assert!(!text.contains("someone@example.com"),
                "an account email reached a user-facing string: {text}");
        assert!(!text.contains("a-calendar"), "a calendar id reached a user-facing string: {text}");
        assert!(text.contains('2'), "the count is the whole payload: {text}");

        // And it is not accidentally on the allowlist, so even this much is
        // withheld from the header.
        let shown = crate::errors::user_facing(&e);
        assert_ne!(shown, text, "the failure must not be shown verbatim");
        assert!(!shown.contains("someone@example.com"), "{shown}");
    }

    /// #237: the typed error `sync_all` returns keeps `sync_result`'s
    /// count-only Display (so `sync_now` -> `errors::user_facing` stays
    /// opaque), while `sync_failed_payload` downcasts it to name the failing
    /// Google, CalDAV and WebCal targets on the background banner.
    #[test]
    fn sync_outcome_names_targets_on_the_banner_and_stays_opaque_to_user_facing() {
        let google_raw = vec![
            "me@gmail.com / primary".to_string(),
            "me@gmail.com / team".to_string(),
        ];
        let mut banner = google_failure_labels(&google_raw);
        banner.push(caldav_account::failure_label(
            "mragg",
            Some("mragg"),
            Some("https://dav.example.org:8443/dav.php/"),
        ));
        banner.push("School Holidays".to_string());

        let mut raw = google_raw;
        raw.push("mragg".to_string());
        raw.push("School Holidays".to_string());

        let err = sync_outcome(3, &raw, banner).unwrap_err();
        let display = err.to_string();
        assert_eq!(display, "4 of this sync's targets failed; see the log");
        assert!(!display.contains("me@gmail.com") && !display.contains("mragg"));

        let shown = crate::errors::user_facing(&err);
        assert_eq!(shown, "Sync failed. See the application log for details.");

        let payload = crate::sync_loop::sync_failed_payload(&err);
        assert_eq!(
            payload["message"],
            "Sync failed for Google (me@gmail.com), mragg (dav.example.org) and 1 more. OmaCal will keep trying."
        );

        assert_eq!(sync_outcome(5, &[], vec![]).unwrap(), 5);
    }

    #[tokio::test]
    async fn calendar_display_labels_survive_sign_in_and_refresh_during_sync() {
        let pool = omacal_store::connect_memory().await.unwrap();
        let account = seed_account(&pool, "sub-label", "owner@x").await;
        let other = seed_account(&pool, "sub-other", "other@x").await;
        let mut cal: omacal_google::model::Calendar = serde_json::from_value(
            serde_json::json!({"id":"owner@x", "summary":"owner@x", "summaryOverride":"Work"})
        ).unwrap();
        upsert_calendar(&pool, account, &cal).await.unwrap();
        assert_eq!(omacal_store::list_calendars(&pool).await.unwrap()[0].summary, "Work");
        cal.summary_override = None;
        upsert_calendar(&pool, other, &cal).await.unwrap();
        sqlx::query("UPDATE calendars SET selected = 0, sync_enabled = 0 WHERE account_id = ?1")
            .bind(account).execute(&pool).await.unwrap();
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/users/me/calendarList"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"items":[
                {"id":"owner@x", "summary":"owner@x", "summaryOverride":"Studio"},
                {"id":"unknown", "summary":"Do not import"}
            ]}))).mount(&server).await;
        sync_accounts(&pool, &[(account, "owner@x".into())], &server.uri(), 0, 1,
            |_| async { Ok("test-token".into()) }).await;
        let cals = omacal_store::list_calendars(&pool).await.unwrap();
        assert_eq!(cals.len(), 2);
        let updated = cals.iter().find(|c| c.account_id == account).unwrap();
        assert_eq!(updated.summary, "Studio");
        assert!(!updated.selected && !updated.sync_enabled);
        assert_eq!(cals.iter().find(|c| c.account_id == other).unwrap().summary, "owner@x");
        for blank in [None, Some("".into()), Some("  ".into())] {
            cal.summary_override = blank;
            upsert_calendar(&pool, account, &cal).await.unwrap();
            assert_eq!(omacal_store::list_calendars(&pool).await.unwrap().iter()
                .find(|c| c.account_id == account).unwrap().summary, "owner@x");
        }
    }

    #[tokio::test]
    async fn primary_calendar_email_uses_the_calendar_resource_title() {
        let pool = omacal_store::connect_memory().await.unwrap();
        let account = seed_account(&pool, "title-sub", "owner@x").await;
        let cal = google_calendar("owner@x");
        upsert_calendar(&pool, account, &cal).await.unwrap();
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/users/me/calendarList"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"items":[
                {"id":"owner@x", "summary":"owner@x", "primary":true}
            ]}))).mount(&server).await;
        Mock::given(method("GET")).and(path("/calendars/owner%40x"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"summary":"Jon Kinney"})))
            .expect(1).mount(&server).await;
        refresh_calendar_names(&pool, account, &omacal_google::CalendarClient::new(server.uri(), "test")).await.unwrap();
        assert_eq!(omacal_store::list_calendars(&pool).await.unwrap()[0].summary, "Jon Kinney");
    }

    fn google_calendar(id: &str) -> omacal_google::model::Calendar {
        omacal_google::model::Calendar {
            id: id.to_string(),
            summary: "Work".into(),
            summary_override: None,
            background_color: Some("#5b8def".into()),
            time_zone: Some("Europe/Sofia".into()),
            access_role: "owner".into(),
            primary: true,
            default_reminders: Vec::new(),
        }
    }

    /// What makes a removal survive the next sign-in: the calendar upsert's
    /// `ON CONFLICT` updates Google's fields and leaves `selected` and
    /// `sync_enabled` alone. "Add account" is a permanent button and
    /// `prompt=select_account` puts re-picking an already-connected account one
    /// click away, so this path is ordinary, not an edge case — and adding the
    /// two columns to that clause reverts every removal and hide with nothing
    /// else in the codebase noticing.
    #[tokio::test]
    async fn re_signing_in_preserves_removals_and_hides() {
        let pool = omacal_store::connect_memory().await.unwrap();
        let account_id = seed_account(&pool, "sub", "me@x").await;

        upsert_calendar(&pool, account_id, &google_calendar("removed")).await.unwrap();
        upsert_calendar(&pool, account_id, &google_calendar("hidden")).await.unwrap();

        sqlx::query("UPDATE calendars SET sync_enabled = 0 WHERE google_id = 'removed'")
            .execute(&pool).await.unwrap();
        sqlx::query("UPDATE calendars SET selected = 0 WHERE google_id = 'hidden'")
            .execute(&pool).await.unwrap();

        // The user picks the same account again. Google lists the same
        // calendars, with a renamed one to prove the statement still updates
        // what it is supposed to update.
        let mut renamed = google_calendar("removed");
        renamed.summary = "Work (renamed)".into();
        upsert_calendar(&pool, account_id, &renamed).await.unwrap();
        upsert_calendar(&pool, account_id, &google_calendar("hidden")).await.unwrap();

        let rows: Vec<(String, String, i64, i64)> = sqlx::query_as(
            "SELECT google_id, summary, selected, sync_enabled FROM calendars ORDER BY google_id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();

        assert_eq!(rows.len(), 2, "re-signing in must not duplicate calendars");

        let hidden = rows.iter().find(|r| r.0 == "hidden").unwrap();
        assert_eq!(hidden.2, 0, "re-signing in un-hid a hidden calendar");
        assert_eq!(hidden.3, 1);

        let removed = rows.iter().find(|r| r.0 == "removed").unwrap();
        assert_eq!(removed.3, 0, "re-signing in re-added a removed calendar");
        assert_eq!(removed.1, "Work (renamed)",
                   "Google's own fields must still be refreshed");
    }

    /// `defaultReminders` arrives on every `calendarList` entry and this is the
    /// only writer of the column that holds it. It is what an event saying
    /// `useDefault: true` resolves against, so a calendar that loses it makes
    /// every such event fire nothing at all.
    ///
    /// The second half is the refresh: unlike `selected` and `sync_enabled`,
    /// this value is Google's, not the user's, so re-signing in must *update*
    /// it rather than preserve what was there. A calendar whose defaults were
    /// changed in Google's own settings is otherwise stuck on the old list.
    #[tokio::test]
    async fn a_calendars_default_reminders_are_stored_and_refreshed() {
        let pool = omacal_store::connect_memory().await.unwrap();
        let account_id = seed_account(&pool, "sub", "me@x").await;

        let mut cal = google_calendar("primary");
        cal.default_reminders = vec![
            omacal_google::model::Reminder { method: "popup".into(), minutes: 10 },
            omacal_google::model::Reminder { method: "email".into(), minutes: 1440 },
        ];
        upsert_calendar(&pool, account_id, &cal).await.unwrap();

        let stored: Option<String> = sqlx::query_scalar(
            "SELECT default_reminders_json FROM calendars WHERE google_id = 'primary'")
            .fetch_one(&pool).await.unwrap();
        let parsed: Vec<omacal_store::Reminder> =
            serde_json::from_str(&stored.expect("the column must be written, not left NULL"))
                .expect("stored as the shape StoredEvent reads back");
        assert_eq!(parsed, vec![
            omacal_store::Reminder { method: "popup".into(), minutes: 10 },
            omacal_store::Reminder { method: "email".into(), minutes: 1440 },
        ]);

        // Google's settings change; the next sign-in must carry that through.
        cal.default_reminders =
            vec![omacal_google::model::Reminder { method: "popup".into(), minutes: 5 }];
        upsert_calendar(&pool, account_id, &cal).await.unwrap();

        let stored: Option<String> = sqlx::query_scalar(
            "SELECT default_reminders_json FROM calendars WHERE google_id = 'primary'")
            .fetch_one(&pool).await.unwrap();
        let parsed: Vec<omacal_store::Reminder> =
            serde_json::from_str(&stored.unwrap()).unwrap();
        assert_eq!(
            parsed,
            vec![omacal_store::Reminder { method: "popup".into(), minutes: 5 }],
            "re-signing in must refresh Google's own value, not preserve the old one"
        );
    }
}
