pub mod backend;
pub mod desktop;
pub mod ui;

// Re-export backend modules at crate root so internal `crate::<module>` paths
// remain uniform across migrated modules and tests.
#[allow(unused_imports)]
pub(crate) use backend::{
    accounts, browser, caldav_account, caldav_write, calendars, cli, cli_skill, cli_tasks,
    cli_write, combined, commands, errors, event_link, events, export, fixtures, font, geocode,
    hidden, import, invites, ipc, logging, maps, menubar, notify, notify_loop, proposal, restart,
    resume, search, settings, snooze, status, sync_loop, system_theme, tasks, theme, theme_watch,
    tray, tray_date, tz_watch, upcoming, update, weather, webcal_subscription, write,
};
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use backend::golden;
#[cfg(target_os = "macos")]
pub(crate) use backend::notify_mac;
#[cfg(target_os = "linux")]
pub(crate) use backend::omarchy_plugin;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    actions, point, px, size, App, AppContext, Bounds, Entity, KeyBinding, QuitMode,
    TitlebarOptions, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowOptions,
};
use sqlx::SqlitePool;

use desktop::tray_controller::{tray_rect_to_gpui_bounds, TrayController, TraySnapshotData};

pub(crate) const DEFAULT_WINDOW_WIDTH: f32 = 1280.0;
pub(crate) const DEFAULT_WINDOW_HEIGHT: f32 = 800.0;
pub(crate) const MACOS_TITLEBAR_STYLE: status::TitleBarStyle = status::TitleBarStyle::Overlay;

actions!(omacal, [Quit]);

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
    pub tokens: tokio::sync::Mutex<std::collections::HashMap<String, CachedTokens>>,
    /// Accounts whose refresh token the token endpoint has pronounced dead.
    pub reauth: std::sync::Mutex<std::collections::BTreeSet<String>>,
    /// A newer published release, once the daily check has found one.
    pub update: std::sync::Mutex<Option<update::UpdateNotice>>,
    /// When the release endpoint was last asked, ms epoch; `0` for never.
    pub update_checked_at: std::sync::atomic::AtomicI64,
    /// The `quit_on_close` setting, mirrored where a synchronous handler can read it.
    pub quit_on_close: std::sync::atomic::AtomicBool,
    /// The system zone's new IANA name, once `tz_watch` has seen it move.
    pub system_tz_change: std::sync::Mutex<Option<String>>,
    /// The date a *fresh* launch was asked to open on (`omacal 2026-09-01`).
    pub open_date: std::sync::Mutex<Option<String>>,
    /// Requested history span, seeded from settings at startup.
    pub history_months: tokio::sync::Mutex<i64>,
}

/// Typed events pushed from the Tokio backend & tray callbacks to the GPUI foreground thread.
#[derive(Debug, Clone)]
pub enum BackendEvent {
    SyncFinished { upserted: u64 },
    SyncFailed { message: String },
    ThemeChanged(theme::Palette),
    FontChanged,
    WeatherChanged,
    SystemTzChanged(String),
    UpdateNotice,
    MenubarChanged,
    TraySnapshot(TraySnapshotData),
    SetTrayVisible(bool),
    OpenDate(String),
    OpenEvent { id: i64, start_ms: i64, end_ms: i64 },
    OpenTask { id: i64 },
    OpenFile(String),
    AppOpened,
    QuickAddRequested,
    PreferencesRequested,
    SyncRequested,
    QuitRequested,
    TrayLeftClick(tray_icon::Rect),
    TrayRightClick,
    TrayMiddleClick,
    JoinFromTray,
}

/// Bridge between GPUI's foreground UI thread and the multi-threaded Tokio runtime.
#[derive(Clone)]
pub struct BackendHandle {
    pub state: Arc<AppState>,
    pub rt: tokio::runtime::Handle,
    pub events_tx: async_channel::Sender<BackendEvent>,
    pub app_version: String,
    notifier: Arc<std::sync::OnceLock<Arc<dyn notify::Notifier>>>,
    #[cfg(any(test, feature = "test-support"))]
    inline_for_test: bool,
}

impl gpui::Global for BackendHandle {}

impl BackendHandle {
    pub fn new(
        state: Arc<AppState>,
        rt: tokio::runtime::Handle,
        events_tx: async_channel::Sender<BackendEvent>,
        app_version: String,
    ) -> Self {
        Self {
            state,
            rt,
            events_tx,
            app_version,
            notifier: Arc::new(std::sync::OnceLock::new()),
            #[cfg(any(test, feature = "test-support"))]
            inline_for_test: false,
        }
    }

    pub fn emit(&self, event: BackendEvent) {
        let _ = self.events_tx.try_send(event);
    }

    pub fn spawn<F>(&self, fut: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        self.rt.spawn(fut);
    }

    /// Runs an async backend call on the Tokio runtime and awaits its result from GPUI.
    pub async fn run<T, F, Fut>(&self, f: F) -> T
    where
        T: Send + 'static,
        F: FnOnce(Arc<AppState>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = T> + Send + 'static,
    {
        #[cfg(any(test, feature = "test-support"))]
        if self.inline_for_test && tokio::runtime::Handle::try_current().is_err() {
            return self.rt.block_on(f(self.state.clone()));
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        let state = self.state.clone();
        self.rt.spawn(async move {
            let result = f(state).await;
            let _ = tx.send(result);
        });
        rx.await.expect("tokio task dropped before replying")
    }

    pub(crate) fn set_notifier(&self, notifier: Arc<dyn notify::Notifier>) {
        let _ = self.notifier.set(notifier);
    }

    pub(crate) fn notifier(&self) -> Option<Arc<dyn notify::Notifier>> {
        self.notifier.get().cloned()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(
        pool: SqlitePool,
        rt: tokio::runtime::Handle,
    ) -> (Self, async_channel::Receiver<BackendEvent>) {
        Self::for_test_with_demo(pool, rt, false)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test_with_demo(
        pool: SqlitePool,
        rt: tokio::runtime::Handle,
        demo: bool,
    ) -> (Self, async_channel::Receiver<BackendEvent>) {
        let (tx, rx) = async_channel::unbounded();
        let state = Arc::new(AppState {
            pool,
            demo,
            tokens: Default::default(),
            reauth: Default::default(),
            update: Default::default(),
            update_checked_at: Default::default(),
            quit_on_close: Default::default(),
            system_tz_change: Default::default(),
            open_date: Default::default(),
            history_months: tokio::sync::Mutex::new(settings::DEFAULT_HISTORY_MONTHS),
        });
        let mut h = Self::new(state, rt, tx, env!("CARGO_PKG_VERSION").to_string());
        h.inline_for_test = true;
        (h, rx)
    }
}

pub async fn get_status(backend: &BackendHandle) -> Result<status::AppStatus, String> {
    let version = backend.app_version.clone();
    backend
        .run(move |state| async move {
            let overlay =
                status::controls_overlay_content(MACOS_TITLEBAR_STYLE, cfg!(target_os = "macos"));
            let needs_reauth: Vec<String> =
                state.reauth.lock().expect("reauth mark poisoned").iter().cloned().collect();
            let update = state.update.lock().expect("update notice poisoned").clone();
            let tz_change = state.system_tz_change.lock().expect("tz change poisoned").clone();
            let self_update = update::may_self_update(
                update::running_as_appimage(),
                cfg!(target_os = "macos"),
                state.demo,
            );
            status::read_status(
                &state.pool,
                state.demo,
                overlay,
                self_update,
                needs_reauth,
                update,
                tz_change,
                version,
            )
            .await
            .map_err(|e| e.to_string())
        })
        .await
}

#[derive(serde::Serialize)]
pub struct AppearancePreview {
    pub appearance: theme::Appearance,
    pub palette: theme::Palette,
}

pub async fn appearance_previews(state: &AppState) -> Result<Vec<AppearancePreview>, String> {
    use theme::Appearance as A;
    let auto = settings::auto_pair(&state.pool).await;
    Ok([
        A::Auto,
        A::Light,
        A::Dark,
        A::TokyoNight,
        A::CatppuccinMocha,
        A::CatppuccinLatte,
        A::RosePineDawn,
        A::RetroBloom,
        A::Daylight,
        A::DaylightDark,
    ]
    .into_iter()
    .map(|appearance| AppearancePreview {
        appearance,
        palette: theme::resolve(theme::omarchy_theme_dir().as_deref(), appearance, auto),
    })
    .collect())
}

pub async fn get_palette(state: &AppState) -> Result<theme::Palette, String> {
    Ok(theme::resolve(
        theme::omarchy_theme_dir().as_deref(),
        settings::appearance(&state.pool).await,
        settings::auto_pair(&state.pool).await,
    ))
}

pub fn take_open_date(state: &AppState) -> Option<String> {
    state.open_date.lock().expect("open date poisoned").take()
}

pub(crate) fn display_tz(pool: &SqlitePool) -> String {
    let _ = pool;
    effective_timezone()
}

const MAX_PAD_DAYS: u8 = 14;

fn checked_pad(pad: Option<u8>) -> Result<usize, String> {
    let pad = pad.unwrap_or(0);
    if pad > MAX_PAD_DAYS {
        return Err(format!("padding is at most {MAX_PAD_DAYS} days"));
    }
    Ok(pad as usize)
}

pub async fn get_week(
    state: &AppState,
    week_start_ms: i64,
    pad: Option<u8>,
) -> Result<commands::WeekPayload, String> {
    get_days_impl(&state.pool, week_start_ms, 7, checked_pad(pad)?).await
}

pub async fn get_day(
    state: &AppState,
    day_start_ms: i64,
    pad: Option<u8>,
) -> Result<commands::WeekPayload, String> {
    get_days_impl(&state.pool, day_start_ms, 1, checked_pad(pad)?).await
}

pub async fn get_range(
    state: &AppState,
    day_start_ms: i64,
    day_count: u8,
    pad: Option<u8>,
) -> Result<commands::WeekPayload, String> {
    if !matches!(day_count, 3 | 5 | 7) {
        return Err("the rolling week can show 3, 5, or 7 days".to_string());
    }
    get_days_impl(&state.pool, day_start_ms, day_count as usize, checked_pad(pad)?).await
}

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

pub async fn get_month(
    state: &AppState,
    year: i32,
    month: u32,
) -> Result<commands::MonthPayload, String> {
    let tz = display_tz(&state.pool);
    let week_start = settings::read_settings(&state.pool).await.week_start;
    let grid_start_ms = commands::month_grid_start_ms(year, month, &tz, week_start);
    get_month_window(state, grid_start_ms, 6, year, month).await
}

pub async fn get_month_window(
    state: &AppState,
    grid_start_ms: i64,
    num_rows: usize,
    focus_year: i32,
    focus_month: u32,
) -> Result<commands::MonthPayload, String> {
    let tz = display_tz(&state.pool);
    let week_start = settings::read_settings(&state.pool).await.week_start;
    let num_rows = num_rows.max(1);
    const DAY: i64 = 24 * 3_600_000;
    let events = omacal_store::events_in_window(
        &state.pool,
        grid_start_ms - DAY,
        grid_start_ms + (num_rows as i64 * 7 + 1) * DAY,
    )
    .await
    .map_err(|e| e.to_string())?;
    let events = settings::shown_events(&state.pool, events).await;
    let combine = settings::combine_identical_events(&state.pool).await;
    Ok(commands::assemble_month_rows_combining(
        &events,
        grid_start_ms,
        num_rows,
        focus_year,
        focus_month,
        &tz,
        week_start,
        combine,
    ))
}

pub async fn get_year(
    state: &AppState,
    year: i32,
) -> Result<commands::YearPayload, String> {
    let tz = display_tz(&state.pool);
    let week_start = settings::read_settings(&state.pool).await.week_start;
    get_year_impl(
        &state.pool,
        year,
        &tz,
        week_start,
        synced_window(state, now_ms()).await,
        state.demo,
    )
    .await
}

async fn year_coverage(pool: &SqlitePool, requested: (i64, i64), demo: bool) -> Result<(i64, i64), String> {
    if demo {
        return Ok(requested);
    }
    omacal_store::history::displayed_window(pool, requested)
        .await
        .map_err(|e| e.to_string())
}

async fn get_year_impl(
    pool: &SqlitePool,
    year: i32,
    tz: &str,
    week_start: settings::WeekStart,
    requested: (i64, i64),
    demo: bool,
) -> Result<commands::YearPayload, String> {
    let covered = year_coverage(pool, requested, demo).await?;
    let year_start_ms = commands::year_start_ms(year, tz);
    let next_year_start_ms = commands::year_start_ms(year + 1, tz);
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

pub async fn get_big_year(
    state: &AppState,
    year: i32,
) -> Result<commands::BigYearPayload, String> {
    let tz = display_tz(&state.pool);
    let week_start = settings::read_settings(&state.pool).await.week_start;
    get_big_year_impl(
        &state.pool,
        year,
        &tz,
        week_start,
        synced_window(state, now_ms()).await,
        state.demo,
    )
    .await
}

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
    Ok(commands::assemble_big_year_combining(
        &events, year, tz, week_start, combine, covered,
    ))
}

pub(crate) const KEYRING_SERVICE: &str = "omacal";
const GOOGLE_CALENDAR_API: &str = "https://www.googleapis.com/calendar/v3";

#[derive(serde::Deserialize)]
struct Config {
    client_id: String,
    client_secret: String,
}

const EMBEDDED_CLIENT_ID: Option<&str> = option_env!("OMACAL_CLIENT_ID");
const EMBEDDED_CLIENT_SECRET: Option<&str> = option_env!("OMACAL_CLIENT_SECRET");

fn load_config() -> anyhow::Result<Config> {
    let home = std::env::var("HOME")?;
    let path = std::path::Path::new(&home).join(".config/omacal/config.toml");
    load_config_from(&path, EMBEDDED_CLIENT_ID, EMBEDDED_CLIENT_SECRET)
}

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

fn store_refresh_token(email: &str, token: &str) -> anyhow::Result<()> {
    keyring::Entry::new(KEYRING_SERVICE, email)?.set_password(token)?;
    Ok(())
}

fn load_refresh_token(email: &str) -> anyhow::Result<String> {
    Ok(keyring::Entry::new(KEYRING_SERVICE, email)?.get_password()?)
}

#[derive(Default)]
pub struct SignInAttempt(
    pub std::sync::Mutex<Option<std::sync::Arc<std::sync::atomic::AtomicBool>>>,
);

pub fn cancel_sign_in(attempt: &SignInAttempt) {
    if let Some(cancelled) = attempt.0.lock().expect("sign-in lock poisoned").as_ref() {
        cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

pub async fn sign_in(attempt: &SignInAttempt, state: &AppState) -> Result<String, String> {
    let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let mut active = attempt.0.lock().expect("sign-in lock poisoned");
        if active.is_some() {
            return Err("Sign-in is already in progress.".into());
        }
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

fn forget_stale_credentials(
    tokens: &mut std::collections::HashMap<String, CachedTokens>,
    reauth: &mut std::collections::BTreeSet<String>,
    email: &str,
) {
    tokens.remove(email);
    reauth.remove(email);
}

pub(crate) const BROWSER_FAILED: &str =
    "Could not open a browser. Open your browser once and try again.";

async fn sign_in_impl(
    pool: &SqlitePool,
    demo: bool,
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<String, String> {
    demo_sync_guard(demo)?;

    async fn inner(
        pool: &SqlitePool,
        cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> anyhow::Result<String> {
        let cfg = load_config()?;
        let pkce = omacal_google::auth::generate_pkce();
        let (listener, redirect_uri) = omacal_google::auth::bind_loopback()?;
        let csrf = omacal_google::auth::generate_pkce().verifier;

        let url = omacal_google::auth::authorize_url(
            &cfg.client_id,
            &redirect_uri,
            &pkce.challenge,
            &csrf,
        );
        let listener_cancelled = cancelled.clone();
        let waiting = tokio::task::spawn_blocking(move || {
            omacal_google::auth::wait_for_redirect_cancellable(
                listener,
                omacal_google::auth::SIGN_IN_TIMEOUT,
                &listener_cancelled,
            )
        });

        tracing::info!("sign-in: opening the consent page");
        if let Err(e) = crate::browser::open_external(&url) {
            tracing::warn!(%e, "sign-in: could not open a browser");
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
            &cfg.client_id,
            &cfg.client_secret,
            &redirect.code,
            &pkce.verifier,
            &redirect_uri,
        )
        .await?;

        let client = omacal_google::CalendarClient::new(GOOGLE_CALENDAR_API, &tokens.access_token);
        let calendars = client.list_calendars().await?;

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

    inner(pool, cancelled)
        .await
        .map_err(|e| errors::user_facing(&e))
}

async fn upsert_calendar(
    pool: &SqlitePool,
    account_id: i64,
    c: &omacal_google::model::Calendar,
) -> anyhow::Result<()> {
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

const DEMO_SYNC_MESSAGE: &str =
    "Demo mode — this is synthetic data, so there is nothing to connect or sync.";

pub(crate) fn demo_sync_guard(demo: bool) -> Result<(), String> {
    if demo {
        Err(DEMO_SYNC_MESSAGE.to_string())
    } else {
        Ok(())
    }
}

fn cached_is_usable(entry: Option<&CachedTokens>, now_ms: i64) -> bool {
    entry.is_some_and(|t| t.expires_at_ms > now_ms)
}

async fn access_token_for(state: &AppState, cfg: &Config, email: &str) -> anyhow::Result<String> {
    {
        let cache = state.tokens.lock().await;
        if cached_is_usable(cache.get(email), now_ms()) {
            return Ok(cache[email].access_token.clone());
        }
    }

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
            refresh_token: fresh.refresh_token.unwrap_or(refresh_token),
            access_token: fresh.access_token,
            expires_at_ms: fresh.expires_at_ms,
        },
    );
    Ok(access_token)
}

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
                pool,
                &client,
                cal_id,
                &google_id,
                window_start_ms,
                window_end_ms,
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
    pool: &SqlitePool,
    account_id: i64,
    client: &omacal_google::CalendarClient,
) -> anyhow::Result<()> {
    let calendars = client.list_calendars().await?;
    let mut names = Vec::new();
    for c in calendars {
        let mut name = c.display_name().to_string();
        if name == c.id
            && c.primary
            && c.summary_override
                .as_deref()
                .is_none_or(|s| s.trim().is_empty())
        {
            if let Ok(title) = client.calendar_title(&c.id).await {
                if !title.trim().is_empty() {
                    name = title;
                }
            }
        }
        names.push((c.id, name));
    }
    let mut tx = pool.begin().await?;
    for (id, name) in names {
        sqlx::query("UPDATE calendars SET summary = ?3 WHERE account_id = ?1 AND google_id = ?2")
            .bind(account_id)
            .bind(id)
            .bind(name)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

fn accounts_to_attempt(
    accounts: Vec<(i64, String)>,
    marked: &std::collections::BTreeSet<String>,
) -> Vec<(i64, String)> {
    accounts
        .into_iter()
        .filter(|(_, email)| !marked.contains(email))
        .collect()
}

fn sync_result(total: u64, failed: &[String]) -> anyhow::Result<u64> {
    if !failed.is_empty() {
        anyhow::bail!("{} of this sync's targets failed; see the log", failed.len());
    }
    Ok(total)
}

fn google_failure_labels(failed: &[String]) -> Vec<String> {
    failed
        .iter()
        .map(|entry| {
            let email = entry.split(" / ").next().unwrap_or(entry).trim();
            format!("Google ({email})")
        })
        .collect()
}

fn sync_outcome(
    total: u64,
    failed: &[String],
    banner_targets: Vec<String>,
) -> anyhow::Result<u64> {
    sync_result(total, failed)
        .map_err(|e| sync_loop::SyncFailed::new(e.to_string(), banner_targets).into())
}

pub(crate) fn today_of_month(now_ms: i64, tz: &jiff::tz::TimeZone) -> u32 {
    jiff::Timestamp::from_millisecond(now_ms)
        .map(|t| t.to_zoned(tz.clone()).day() as u32)
        .unwrap_or(0)
}

#[cfg(test)]
mod today_of_month_tests {
    use super::today_of_month;

    #[test]
    fn the_day_is_read_in_the_menus_zone() {
        let ms = 1_788_564_600_000; // 2026-09-04T23:30:00Z
        let sofia = jiff::tz::TimeZone::get("Europe/Sofia").unwrap();
        let kolkata = jiff::tz::TimeZone::get("Asia/Kolkata").unwrap();
        assert_eq!(today_of_month(ms, &sofia), 5, "02:30 on the 5th in Sofia");
        assert_eq!(today_of_month(ms, &kolkata), 5, "05:00 on the 5th in Kolkata");
        let earlier = ms - 4 * 3_600_000;
        assert_eq!(today_of_month(earlier, &sofia), 4);
        assert_eq!(today_of_month(earlier, &kolkata), 5, "01:00 on the 5th there");
    }

    #[test]
    fn an_unreadable_instant_asks_for_no_date() {
        assert_eq!(today_of_month(i64::MAX, &jiff::tz::TimeZone::UTC), 0);
    }
}

pub(crate) async fn synced_window(state: &AppState, now_ms: i64) -> (i64, i64) {
    settings::history_window(now_ms, *state.history_months.lock().await)
}

pub(crate) async fn sync_one_calendar(state: &AppState, calendar_id: i64) -> anyhow::Result<()> {
    let _turn = sync_turn().lock().await;
    let row: Option<(String, String, String)> = sqlx::query_as(
        "SELECT a.provider, a.email, c.google_id FROM calendars c JOIN accounts a ON a.id = c.account_id
         WHERE c.id = ?1 AND c.sync_enabled = 1",
    )
    .bind(calendar_id)
    .fetch_optional(&state.pool)
    .await?;
    let Some((provider, email, google_id)) = row else {
        return Ok(());
    };
    let (window_start, window_end) = synced_window(state, now_ms()).await;
    match provider.as_str() {
        "google" => {
            let cfg = load_config()?;
            let token = access_token_for(state, &cfg, &email).await?;
            let client = omacal_google::CalendarClient::new(GOOGLE_CALENDAR_API, &token);
            omacal_sync::sync_calendar(
                &state.pool,
                &client,
                calendar_id,
                &google_id,
                window_start,
                window_end,
            )
            .await?;
        }
        "caldav" => caldav_write::resync(state, calendar_id).await?,
        _ => {}
    }
    Ok(())
}

pub(crate) fn sync_turn() -> &'static tokio::sync::Mutex<()> {
    static TURN: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    TURN.get_or_init(Default::default)
}

pub(crate) async fn sync_all(state: &AppState) -> anyhow::Result<u64> {
    let _turn = sync_turn().lock().await;
    let pool = &state.pool;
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
        let (t, f) = webcal_subscription::sync_account(pool, *account_id).await;
        total += t;
        banner_targets.extend(f.iter().cloned());
        failed.extend(f);
    }

    for (account_id, email, _, server_url, username) in
        all.iter().filter(|(_, _, p, _, _)| p == "caldav")
    {
        if marked.contains(&caldav_account::reauth_key(email)) {
            continue;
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

pub async fn sync_now(
    backend: &BackendHandle,
    calendar_id: Option<i64>,
) -> Result<u64, String> {
    let state = &backend.state;
    demo_sync_guard(state.demo)?;
    if let Some(calendar_id) = calendar_id {
        sync_one_calendar(state, calendar_id)
            .await
            .map_err(|e| errors::user_facing(&e))?;
        invites::after_sync(backend).await;
        return Ok(0);
    }

    let n = sync_all(state)
        .await
        .map_err(|e| errors::user_facing(&e))?;
    status::record_sync(&state.pool, now_ms())
        .await
        .map_err(|e| e.to_string())?;
    invites::after_sync(backend).await;
    Ok(n)
}

pub fn apply_display_tz_early() {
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

static EFFECTIVE_TZ: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub fn freeze_effective_timezone() {
    let _ = EFFECTIVE_TZ.set(system_zone_name());
}

pub fn effective_timezone() -> String {
    EFFECTIVE_TZ
        .get()
        .cloned()
        .unwrap_or_else(system_zone_name)
}

fn system_zone_name() -> String {
    jiff::tz::TimeZone::system()
        .iana_name()
        .unwrap_or("UTC")
        .to_string()
}

pub(crate) const TZ_MARKER: &str = "OMACAL_SET_TZ";

#[derive(Debug, PartialEq)]
enum TzAction {
    Set(String),
    Clear,
    Leave,
}

fn tz_action(sidecar: Option<&str>, we_set_it: bool) -> TzAction {
    match (sidecar, we_set_it) {
        (Some(tz), _) => TzAction::Set(tz.to_string()),
        (None, true) => TzAction::Clear,
        (None, false) => TzAction::Leave,
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn dispatch_notification_action(backend: &BackendHandle, action: notify::Action) {
    match action {
        notify::Action::AcceptInvite { event_id, start_ms } => {
            let b = backend.clone();
            backend.spawn(async move {
                invites::respond_from_notification(
                    b,
                    event_id,
                    start_ms,
                    notify::InviteResponse::Accept,
                )
                .await;
            });
        }
        notify::Action::RespondInvite {
            event_id,
            start_ms,
            response,
        } => {
            let b = backend.clone();
            backend.spawn(async move {
                invites::respond_from_notification(b, event_id, start_ms, response).await;
            });
        }
        notify::Action::Join(uri) => {
            if let Err(e) = crate::browser::open_external(&uri) {
                tracing::warn!(%e, "could not open the meeting link");
            }
        }
        notify::Action::Snooze5m {
            event_id,
            occurrence_ms,
            minutes,
        } => {
            snooze::queue().snooze(
                omacal_core::remind::FiredKey {
                    event_id,
                    occurrence_ms,
                    minutes,
                },
                now_ms(),
            );
        }
        notify::Action::OpenTask { task_id } => {
            backend.emit(BackendEvent::OpenTask { id: task_id });
        }
        notify::Action::OpenEvent {
            event_id,
            start_ms,
            end_ms,
        } => {
            backend.emit(BackendEvent::OpenEvent {
                id: event_id,
                start_ms,
                end_ms,
            });
        }
    }
}

pub(crate) fn main_window_options(
    macos: bool,
    frame: settings::WindowFrame,
) -> WindowOptions {
    let bounds = Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(DEFAULT_WINDOW_WIDTH), px(DEFAULT_WINDOW_HEIGHT)),
    );
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: if macos {
            Some(TitlebarOptions {
                title: Some("OmaCal".into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(14.0), px(14.0))),
            })
        } else {
            None
        },
        window_background: if macos {
            WindowBackgroundAppearance::Opaque
        } else {
            WindowBackgroundAppearance::Transparent
        },
        window_decorations: if macos {
            None
        } else {
            Some(settings::window_decorations(frame))
        },
        app_id: Some("com.omacal.app".into()),
        ..Default::default()
    }
}

fn open_or_focus_main_window(
    main_window: &Rc<RefCell<Option<WindowHandle<ui::app_window::OmacalApp>>>>,
    opening_main: &Rc<RefCell<bool>>,
    store: &Entity<ui::state::CalendarStore>,
    bench_epoch: &Rc<Cell<Option<std::time::Instant>>>,
    cx: &mut App,
) {
    if let Some(handle) = *main_window.borrow() {
        let alive = handle
            .update(cx, |_, window, cx| {
                window.activate_window();
                cx.activate(true);
            })
            .is_ok();
        if alive {
            return;
        }
        *main_window.borrow_mut() = None;
    }

    if *opening_main.borrow() {
        return;
    }
    *opening_main.borrow_mut() = true;

    let frame = store
        .read(cx)
        .settings
        .as_ref()
        .and_then(|s| s.window_frame)
        .unwrap_or(settings::WindowFrame::Auto);
    let mut opts = main_window_options(cfg!(target_os = "macos"), frame);
    opts.window_bounds = Some(WindowBounds::Windowed(Bounds::centered(
        None,
        size(px(DEFAULT_WINDOW_WIDTH), px(DEFAULT_WINDOW_HEIGHT)),
        cx,
    )));

    let store = store.clone();
    let epoch = bench_epoch.take();
    let slot = main_window.clone();
    let opening_flag = opening_main.clone();
    let opening = cx.open_window(opts, move |window, cx| {
        cx.new(|cx| ui::app_window::OmacalApp::new(store, epoch, window, cx))
    });
    cx.spawn(async move |cx| {
        let res = opening.await;
        *opening_flag.borrow_mut() = false;
        match res {
            Ok(handle) => {
                *slot.borrow_mut() = Some(handle);
                cx.update(|cx| {
                    let _ = handle.update(cx, |_, window, cx| {
                        window.activate_window();
                        cx.activate(true);
                    });
                });
            }
            Err(e) => {
                tracing::error!(%e, "could not open main window");
            }
        }
    })
    .detach();
}

pub fn run() {
    // The CLI door, before anything else exists — before tracing (a --json
    // stream must not carry log lines), before single-instance forwarding.
    cli::maybe_run_and_exit();

    logging::init();

    let argv: Vec<String> = std::env::args().collect();
    if desktop::single_instance::try_forward_to_running(&argv) {
        std::process::exit(0);
    }
    if argv.iter().any(|a| a == "--quit") {
        std::process::exit(0);
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    // Keep the Tokio context active on the main thread (including inside GPUI
    // callbacks) so any helper calling `tokio::spawn` never panics.
    let _rt_guard = rt.enter();

    let dir = cli::app_data_dir().expect("could not determine application data directory");
    std::fs::create_dir_all(&dir).expect("could not create application data directory");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }

    let demo = fixtures::demo_mode();
    let db_name = if demo { "omacal-demo.db" } else { "omacal.db" };
    let url = format!("sqlite://{}", dir.join(db_name).display());
    let pool = rt
        .block_on(omacal_store::connect(&url))
        .expect("could not open calendar database");

    {
        let tz = rt.block_on(settings::read_settings(&pool)).display_timezone;
        if let Err(e) = settings::write_tz_sidecar(&dir, tz.as_deref()) {
            tracing::warn!(%e, "could not re-sync the display-tz sidecar");
        }
    }

    if demo {
        let now = now_ms();
        let seeded = rt
            .block_on(fixtures::seed_demo(&pool, now))
            .expect("could not seed demo database");
        tracing::warn!(seeded, db = db_name, "DEMO MODE — synthetic data, not your calendar");
    }

    rt.block_on(settings::retire_plain_themes(
        &pool,
        theme::omarchy_theme_dir().is_some(),
    ));

    let startup_settings = rt.block_on(settings::read_settings(&pool));
    let bench_epoch = std::env::var_os("OMACAL_BENCH_STARTUP").map(|_| std::time::Instant::now());
    let start_on_login = startup_settings.start_on_login;
    let quit_on_close = startup_settings.quit_on_close;
    let history_months = startup_settings.history_span;
    let tray_visible = startup_settings.tray_icon;

    let open_date = match tray::instance_action(&argv) {
        tray::TrayAction::OpenAt(ymd) => Some(ymd),
        _ => None,
    };

    let state = Arc::new(AppState {
        pool: pool.clone(),
        demo,
        tokens: Default::default(),
        reauth: Default::default(),
        update: Default::default(),
        update_checked_at: Default::default(),
        quit_on_close: std::sync::atomic::AtomicBool::new(quit_on_close),
        system_tz_change: Default::default(),
        open_date: std::sync::Mutex::new(open_date),
        history_months: tokio::sync::Mutex::new(history_months),
    });

    let (events_tx, events_rx) = async_channel::unbounded();
    let backend = BackendHandle::new(
        state,
        rt.handle().clone(),
        events_tx.clone(),
        env!("CARGO_PKG_VERSION").to_string(),
    );

    if let Some(home) = std::env::var_os("HOME") {
        cli_skill::refresh_if_version_changed(std::path::Path::new(&home));
    }

    tray::apply_autostart(demo, start_on_login.registers());

    // Spawn background services inside the Tokio runtime.
    sync_loop::spawn(backend.clone());
    theme_watch::spawn(backend.clone());
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    tz_watch::spawn(backend.clone());
    upcoming::refresh_soon(backend.state.pool.clone(), backend.state.demo);
    #[cfg(target_os = "linux")]
    omarchy_plugin::spawn(backend.state.pool.clone(), backend.state.demo);
    tray::spawn_ticker(backend.clone());
    update::spawn(backend.clone());
    weather::spawn(backend.clone());
    #[cfg(target_os = "linux")]
    resume::spawn(backend.clone());
    #[cfg(unix)]
    ipc::spawn(backend.clone());
    #[cfg(unix)]
    desktop::single_instance::spawn_listener(backend.clone());

    #[cfg(target_os = "linux")]
    {
        let dbus = Arc::new(notify::DbusNotifier::default());
        let b = backend.clone();
        dbus.set_on_action(Arc::new(move |action| {
            dispatch_notification_action(&b, action);
        }));
        backend.set_notifier(dbus.clone());
        notify_loop::spawn(backend.clone(), dbus);
    }
    #[cfg(target_os = "macos")]
    {
        let b = backend.clone();
        let notifier: Arc<dyn notify::Notifier> = match notify_mac::UnNotifier::new(Arc::new(
            move |action| {
                dispatch_notification_action(&b, action);
            },
        )) {
            Some(un) => Arc::new(un),
            None => Arc::new(notify::UnbundledMacNotifier),
        };
        backend.set_notifier(notifier.clone());
        notify_loop::spawn(backend.clone(), notifier);
    }

    let opens_window = tray::opens_window(&argv, start_on_login);
    let initial_palette = rt.block_on(async {
        theme::resolve(
            theme::omarchy_theme_dir().as_deref(),
            settings::appearance(&pool).await,
            settings::auto_pair(&pool).await,
        )
    });

    let app = gpui_platform::application().with_quit_mode(QuitMode::Explicit);

    {
        let tx = events_tx.clone();
        app.on_open_urls(move |urls| {
            for url in urls {
                let path = url.strip_prefix("file://").unwrap_or(&url);
                if std::path::Path::new(path)
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("ics"))
                {
                    let _ = tx.try_send(BackendEvent::OpenFile(path.to_string()));
                }
            }
        });
    }

    {
        let tx = events_tx.clone();
        app.on_reopen(move |_cx| {
            let _ = tx.try_send(BackendEvent::AppOpened);
        });
    }

    app.run(move |cx: &mut App| {
        cx.set_global(backend.clone());
        cx.bind_keys([
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("ctrl-q", Quit, None),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());

        system_theme::init(&backend, None);

        let tray_ctrl = Rc::new(RefCell::new(
            match TrayController::build(events_tx.clone(), tray_visible) {
                Ok(ctrl) => ctrl,
                Err(e) => {
                    tracing::warn!(%e, "could not build the tray icon");
                    TrayController::unavailable()
                }
            },
        ));
        tray::refresh(&backend);

        let store = cx.new(|cx| {
            let mut s = ui::state::CalendarStore::new(
                initial_palette.clone(),
                effective_timezone(),
                Some(backend.clone()),
                now_ms(),
            );
            s.apply_settings_snapshot(startup_settings.clone());
            s.bootstrap(cx);
            if let Some(ymd) = take_open_date(&backend.state) {
                s.apply_backend_event(&BackendEvent::OpenDate(ymd), cx);
            }
            s
        });

        let main_window: Rc<RefCell<Option<WindowHandle<ui::app_window::OmacalApp>>>> =
            Rc::new(RefCell::new(None));
        let opening_main: Rc<RefCell<bool>> = Rc::new(RefCell::new(false));
        let menubar_window: Rc<RefCell<Option<WindowHandle<ui::menubar_window::MenubarPopup>>>> =
            Rc::new(RefCell::new(None));
        let opening_menubar: Rc<RefCell<bool>> = Rc::new(RefCell::new(false));
        let popup_guard = Rc::new(RefCell::new(ui::menubar_window::PopupToggleGuard::default()));
        let bench_slot = Rc::new(std::cell::Cell::new(bench_epoch));

        if opens_window {
            open_or_focus_main_window(
                &main_window,
                &opening_main,
                &store,
                &bench_slot,
                cx,
            );
        }

        let loop_backend = backend.clone();
        let loop_tray = tray_ctrl.clone();
        let loop_window = main_window.clone();
        let loop_opening = opening_main.clone();
        let loop_menubar = menubar_window.clone();
        let loop_opening_mb = opening_menubar.clone();
        let loop_popup_guard = popup_guard.clone();
        let loop_store = store.clone();
        let loop_bench = bench_slot;
        cx.spawn(async move |cx| {
            while let Ok(event) = events_rx.recv().await {
                let mut open_main = false;
                match &event {
                    BackendEvent::QuitRequested => {
                        cx.update(|cx| cx.quit());
                        break;
                    }
                    BackendEvent::TraySnapshot(snap) => {
                        loop_tray.borrow_mut().apply_snapshot(snap);
                    }
                    BackendEvent::SetTrayVisible(on) => {
                        loop_tray.borrow_mut().set_visible(*on);
                    }
                    BackendEvent::SyncRequested => {
                        sync_loop::request_now(&loop_backend);
                    }
                    BackendEvent::JoinFromTray => {
                        let b = loop_backend.clone();
                        loop_backend.spawn(async move {
                            if let Err(e) = menubar::menubar_action(&b, "join".into()).await {
                                tracing::warn!(%e, "could not join the meeting");
                            }
                        });
                    }
                    BackendEvent::TrayLeftClick(rect) => {
                        let scale = loop_tray.borrow().status_item_scale_factor();
                        let rect = *rect;
                        let mb_slot = loop_menubar.clone();
                        let mb_opening = loop_opening_mb.clone();
                        let mb_guard = loop_popup_guard.clone();
                        let mb_backend = loop_backend.clone();
                        let mb_store = loop_store.clone();
                        cx.update(|cx| {
                            let window_alive = mb_slot
                                .borrow()
                                .is_some_and(|h| h.update(cx, |_, _, _| {}).is_ok());
                            match mb_guard
                                .borrow_mut()
                                .decide(std::time::Instant::now(), window_alive)
                            {
                                ui::menubar_window::PopupToggleAction::Close => {
                                    if let Some(handle) = mb_slot.borrow_mut().take() {
                                        let _ = handle.update(cx, |_, window, _| {
                                            window.remove_window();
                                        });
                                    }
                                }
                                ui::menubar_window::PopupToggleAction::Suppress => {
                                    *mb_slot.borrow_mut() = None;
                                }
                                ui::menubar_window::PopupToggleAction::Open => {
                                    if *mb_opening.borrow() {
                                        return;
                                    }
                                    *mb_opening.borrow_mut() = true;
                                    let popup_size = size(
                                        px(ui::menubar_window::MENUBAR_POPUP_WIDTH),
                                        px(ui::menubar_window::MENUBAR_POPUP_HEIGHT),
                                    );
                                    let displays: Vec<_> = cx
                                        .displays()
                                        .into_iter()
                                        .map(|d| (d.bounds(), d.visible_bounds()))
                                        .collect();
                                    let primary_visible =
                                        cx.primary_display().map(|d| d.visible_bounds());
                                    let bounds =
                                        desktop::tray_controller::select_display_visible_bounds(
                                            rect,
                                            scale,
                                            displays,
                                            primary_visible,
                                        )
                                        .map(|visible| {
                                            tray_rect_to_gpui_bounds(
                                                rect,
                                                scale,
                                                popup_size,
                                                visible,
                                            )
                                        })
                                        .unwrap_or_else(|| {
                                            Bounds::new(point(px(100.0), px(30.0)), popup_size)
                                        });
                                    let palette = mb_store.read(cx).palette.clone();
                                    let guard_for_win = mb_guard.clone();
                                    let opening = cx.open_window(
                                        ui::menubar_window::menubar_window_options(bounds),
                                        move |window, cx| {
                                            cx.new(|cx| {
                                                ui::menubar_window::MenubarPopup::new(
                                                    Some(mb_backend),
                                                    palette,
                                                    Some(guard_for_win),
                                                    window,
                                                    cx,
                                                )
                                            })
                                        },
                                    );
                                    let slot_done = mb_slot.clone();
                                    let flag_done = mb_opening.clone();
                                    cx.spawn(async move |cx| {
                                        let res = opening.await;
                                        *flag_done.borrow_mut() = false;
                                        if let Ok(handle) = res {
                                            *slot_done.borrow_mut() = Some(handle);
                                            cx.update(|cx| {
                                                let _ = handle.update(cx, |_, window, _| {
                                                    window.activate_window();
                                                });
                                            });
                                        }
                                    })
                                    .detach();
                                }
                            }
                        });
                    }
                    BackendEvent::MenubarChanged | BackendEvent::SyncFinished { .. } => {
                        if let Some(handle) = *loop_menubar.borrow() {
                            cx.update(|cx| {
                                let _ = handle.update(cx, |popup, _, cx| popup.refresh(cx));
                            });
                        }
                    }
                    BackendEvent::ThemeChanged(palette) => {
                        if let Some(handle) = *loop_menubar.borrow() {
                            let pal = palette.clone();
                            cx.update(|cx| {
                                let _ = handle.update(cx, |popup, _, cx| popup.set_palette(pal, cx));
                            });
                        }
                    }
                    BackendEvent::AppOpened
                    | BackendEvent::OpenDate(_)
                    | BackendEvent::OpenFile(_)
                    | BackendEvent::OpenEvent { .. }
                    | BackendEvent::OpenTask { .. }
                    | BackendEvent::QuickAddRequested
                    | BackendEvent::PreferencesRequested
                    | BackendEvent::TrayRightClick
                    | BackendEvent::TrayMiddleClick => {
                        open_main = true;
                    }
                    _ => {}
                }

                let ev_for_store = if matches!(event, BackendEvent::TrayRightClick) {
                    BackendEvent::QuickAddRequested
                } else {
                    event.clone()
                };
                cx.update(|cx| {
                    let mut handled_by_window = false;
                    if matches!(ev_for_store, BackendEvent::AppOpened) {
                        if let Some(handle) = *loop_window.borrow() {
                            handled_by_window = handle
                                .update(cx, |app_view, _window, cx| {
                                    app_view.apply_event(&ev_for_store, cx);
                                })
                                .is_ok();
                        }
                    }
                    if !handled_by_window {
                        loop_store.update(cx, |s, cx| {
                            s.apply_backend_event(&ev_for_store, cx);
                        });
                    }
                    if open_main {
                        open_or_focus_main_window(
                            &loop_window,
                            &loop_opening,
                            &loop_store,
                            &loop_bench,
                            cx,
                        );
                    }
                });
            }
        })
        .detach();
    });

    // Keep Tokio runtime alive until GPUI exits, then drop cleanly.
    drop(_rt_guard);
    drop(rt);
}

#[cfg(feature = "test-support")]
pub mod test_support {
    pub use crate::backend::fixtures::seed_demo;
    pub use crate::backend::settings::{
        read_settings, set_setting, AppSettings, DateFormat, EventCornerStyle, LocationClick,
        MenubarEarlier, Setting, StartOnLogin, TemperatureUnit, TimeFormat, WeekStart,
        WindowFrame, INTERVAL_TOO_SHORT,
    };
    pub use crate::backend::status::AppStatus;
    pub use crate::backend::theme::{Appearance, Palette};
    pub use crate::backend::upcoming::{
        Feed, FeedAgendaDay, FeedEvent, FeedPanel, FeedTask, FeedToday,
    };
    pub fn tray_rect_to_gpui_bounds(
        rect: tray_icon::Rect,
        scale_factor: f32,
        popup_size: gpui::Size<gpui::Pixels>,
        visible_bounds: gpui::Bounds<gpui::Pixels>,
    ) -> gpui::Bounds<gpui::Pixels> {
        crate::desktop::tray_controller::tray_rect_to_gpui_bounds(
            rect,
            scale_factor,
            popup_size,
            visible_bounds,
        )
    }

    pub async fn menubar_feed(state: &crate::AppState) -> Result<Feed, String> {
        crate::backend::menubar::menubar_feed(state).await
    }

    pub async fn hide_event(state: &crate::AppState, event_id: i64) -> Result<(), String> {
        crate::backend::hidden::hide_event(state, event_id)
            .await
            .map(|_| ())
    }

    pub async fn hidden_events_count(state: &crate::AppState) -> usize {
        crate::backend::hidden::hidden_events(state)
            .await
            .map(|v| v.len())
            .unwrap_or(0)
    }

    pub fn make_rect(x: f64, y: f64, w: u32, h: u32) -> tray_icon::Rect {
        tray_icon::Rect {
            position: tray_icon::dpi::PhysicalPosition::new(x, y),
            size: tray_icon::dpi::PhysicalSize::new(w, h),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn a_sync_waits_for_the_one_already_running() {
        use wiremock::{matchers::method, Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("PROPFIND"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;
        crate::caldav_account::test_passwords::set("serial@x.test", "p");
        let pool = omacal_store::connect_memory().await.unwrap();
        sqlx::query(
            "INSERT INTO accounts (google_sub, email, created_at, provider, server_url, username)
             VALUES ('caldav:serial@x.test', 'serial@x.test', 0, 'caldav', ?1, 'serial@x.test')",
        )
        .bind(server.uri())
        .execute(&pool)
        .await
        .unwrap();
        let state = std::sync::Arc::new(AppState {
            pool,
            demo: false,
            tokens: Default::default(),
            reauth: Default::default(),
            update: Default::default(),
            update_checked_at: Default::default(),
            system_tz_change: Default::default(),
            quit_on_close: Default::default(),
            open_date: Default::default(),
            history_months: tokio::sync::Mutex::new(settings::DEFAULT_HISTORY_MONTHS),
        });

        let running = sync_turn().lock().await;
        let second = tokio::spawn({
            let state = state.clone();
            async move { sync_all(&state).await }
        });
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        assert!(
            server.received_requests().await.unwrap().is_empty(),
            "the second sync went ahead"
        );
        assert!(!second.is_finished());

        drop(running);
        let _ = second.await.unwrap();
        assert!(
            !server.received_requests().await.unwrap().is_empty(),
            "and ran once its turn came"
        );
    }

    #[tokio::test]
    async fn the_sync_after_a_write_covers_the_calendar_written_and_only_it() {
        use wiremock::{
            matchers::{header, method},
            Mock, MockServer, ResponseTemplate,
        };
        let ns = r#"xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:cs="http://calendarserver.org/ns/""#;
        let healthy = MockServer::start().await;
        Mock::given(method("PROPFIND"))
            .and(header("Depth", "0"))
            .respond_with(ResponseTemplate::new(207).set_body_string(format!(
                r#"<?xml version="1.0"?><d:multistatus {ns}><d:response><d:href>/cal/</d:href>
                <d:propstat><d:prop><cs:getctag>c1</cs:getctag></d:prop>
                <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#
            )))
            .mount(&healthy)
            .await;
        Mock::given(method("REPORT"))
            .respond_with(
                ResponseTemplate::new(207)
                    .set_body_string(format!(r#"<?xml version="1.0"?><d:multistatus {ns}></d:multistatus>"#)),
            )
            .mount(&healthy)
            .await;
        let down = MockServer::start().await;
        Mock::given(method("PROPFIND"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&down)
            .await;
        crate::caldav_account::test_passwords::set("healthy@x.test", "p");
        crate::caldav_account::test_passwords::set("down@x.test", "p");

        let pool = omacal_store::connect_memory().await.unwrap();
        for (email, server) in [("healthy@x.test", &healthy), ("down@x.test", &down)] {
            let account: i64 = sqlx::query_scalar(
                "INSERT INTO accounts (google_sub, email, created_at, provider, server_url, username)
                 VALUES (?1, ?2, 0, 'caldav', ?3, ?2) RETURNING id",
            )
            .bind(format!("caldav:{email}"))
            .bind(email)
            .bind(server.uri())
            .fetch_one(&pool)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO calendars (account_id, google_id, summary, timezone, access_role)
                 VALUES (?1, ?2, 'Work', 'UTC', 'owner')",
            )
            .bind(account)
            .bind(format!("{}/cal/", server.uri()))
            .execute(&pool)
            .await
            .unwrap();
        }
        let state = AppState {
            pool,
            demo: false,
            tokens: Default::default(),
            reauth: Default::default(),
            update: Default::default(),
            update_checked_at: Default::default(),
            system_tz_change: Default::default(),
            quit_on_close: Default::default(),
            open_date: Default::default(),
            history_months: tokio::sync::Mutex::new(settings::DEFAULT_HISTORY_MONTHS),
        };
        assert!(sync_all(&state).await.is_err());
        let written: i64 = sqlx::query_scalar(
            "SELECT c.id FROM calendars c JOIN accounts a ON a.id = c.account_id WHERE a.email = 'healthy@x.test'",
        )
        .fetch_one(&state.pool)
        .await
        .unwrap();

        sync_one_calendar(&state, written).await.unwrap();

        let down_reached = down.received_requests().await.unwrap().len();
        let _ = sync_one_calendar(&state, written).await;
        assert_eq!(down.received_requests().await.unwrap().len(), down_reached);
    }

    #[tokio::test]
    async fn a_rejected_caldav_password_marks_the_caldav_account_alone() {
        use wiremock::{matchers::method, Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("PROPFIND"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        crate::caldav_account::test_passwords::set("both@x.test", "p");
        let pool = omacal_store::connect_memory().await.unwrap();
        sqlx::query(
            "INSERT INTO accounts (google_sub, email, created_at, provider, server_url, username)
             VALUES ('caldav:both@x.test', 'both@x.test', 0, 'caldav', ?1, 'both@x.test')",
        )
        .bind(server.uri())
        .execute(&pool)
        .await
        .unwrap();
        let state = AppState {
            pool,
            demo: false,
            tokens: Default::default(),
            reauth: Default::default(),
            update: Default::default(),
            update_checked_at: Default::default(),
            system_tz_change: Default::default(),
            quit_on_close: Default::default(),
            open_date: Default::default(),
            history_months: tokio::sync::Mutex::new(settings::DEFAULT_HISTORY_MONTHS),
        };

        let _ = sync_all(&state).await;

        let marked = state.reauth.lock().unwrap().clone();
        assert_eq!(
            marked,
            std::collections::BTreeSet::from(["caldav:both@x.test".to_string()])
        );
    }

    #[tokio::test]
    async fn both_year_views_show_only_history_fetched_by_every_visible_event_calendar() {
        let pool = omacal_store::connect_memory().await.unwrap();
        sqlx::query(
            "INSERT INTO accounts (google_sub,email,created_at) VALUES ('s','user',0);
             INSERT INTO calendars (account_id,google_id,summary,timezone,access_role)
             VALUES (1,'one','One','UTC','owner'), (1,'two','Two','UTC','owner')",
        )
        .execute(&pool)
        .await
        .unwrap();
        let now = 1_786_341_600_000;
        let (recent, end) = settings::history_window(now, 6);
        let (wide, _) = settings::history_window(now, 24);
        let update = |id: i64, start: i64| {
            sqlx::query(
                "INSERT OR REPLACE INTO sync_state(calendar_id,window_start,window_end)
                 VALUES (?1,?2,?3)",
            )
            .bind(id)
            .bind(start)
            .bind(end)
            .execute(&pool)
        };
        let january = commands::year_start_ms(2026, "UTC");
        let flags = async |start| {
            let week = settings::WeekStart::Monday;
            let grid = get_year_impl(&pool, 2026, "UTC", week, (start, end), false)
                .await
                .unwrap();
            let ribbon = get_big_year_impl(&pool, 2026, "UTC", week, (start, end), false)
                .await
                .unwrap();
            (
                grid.months[0].days[0].unsynced,
                ribbon
                    .rows
                    .iter()
                    .flat_map(|r| &r.days)
                    .find(|d| d.start_ms == january)
                    .unwrap()
                    .unsynced,
            )
        };
        update(1, wide).await.unwrap();
        assert_eq!(flags(wide).await, (true, true));
        update(2, recent).await.unwrap();
        assert_eq!(flags(wide).await, (true, true));

        use wiremock::{matchers::path, Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        let client = omacal_google::CalendarClient::new(server.uri(), "fixture");
        Mock::given(path("/calendars/two/events"))
            .respond_with(ResponseTemplate::new(403))
            .expect(1)
            .mount(&server)
            .await;
        assert!(omacal_sync::sync_calendar(&pool, &client, 2, "two", wide, end)
            .await
            .is_err());
        assert_eq!(flags(wide).await, (true, true));

        server.verify().await;
        server.reset().await;
        Mock::given(path("/calendars/two/events"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"items": [], "nextSyncToken": "wider"})),
            )
            .expect(1)
            .mount(&server)
            .await;
        omacal_sync::sync_calendar(&pool, &client, 2, "two", wide, end)
            .await
            .unwrap();
        assert_eq!(flags(wide).await, (false, false));
        update(2, recent).await.unwrap();
        sqlx::query("UPDATE calendars SET sync_enabled = 0 WHERE id = 2")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(flags(wide).await, (true, true));
        sqlx::query("UPDATE calendars SET selected = 0 WHERE id = 2")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(flags(wide).await, (false, false));
        sqlx::query("UPDATE calendars SET selected = 0")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(flags(recent).await, (true, true));
        assert_eq!(flags(wide).await, (false, false));
    }

    #[tokio::test]
    #[ignore = "writes the website's screenshot payloads; run by ui/showcase/dump.sh"]
    async fn showcase_payloads() {
        let out = std::path::PathBuf::from(
            std::env::var("OMACAL_SHOWCASE_OUT").expect("OMACAL_SHOWCASE_OUT"),
        );
        let now: i64 = std::env::var("OMACAL_SHOWCASE_NOW")
            .expect("OMACAL_SHOWCASE_NOW")
            .parse()
            .unwrap();
        std::fs::create_dir_all(&out).unwrap();
        let pool = omacal_store::connect_memory().await.unwrap();
        fixtures::seed_demo(&pool, now).await.unwrap();
        let tz = display_tz(&pool);
        let week_start = settings::read_settings(&pool).await.week_start;
        let write = |name: &str, v: serde_json::Value| {
            std::fs::write(
                out.join(format!("{name}.json")),
                serde_json::to_string_pretty(&v).unwrap(),
            )
            .unwrap();
        };

        let zoned = jiff::Timestamp::from_millisecond(now)
            .unwrap()
            .to_zoned(jiff::tz::TimeZone::get(&tz).unwrap());
        let today = zoned.date();
        let monday = today
            .checked_sub(jiff::Span::new().days(i64::from(today.weekday().to_monday_zero_offset())))
            .unwrap();
        let ms = |d: jiff::civil::Date| {
            d.to_zoned(jiff::tz::TimeZone::get(&tz).unwrap())
                .unwrap()
                .timestamp()
                .as_millisecond()
        };
        write(
            "week",
            serde_json::to_value(get_days_impl(&pool, ms(monday), 7, 0).await.unwrap()).unwrap(),
        );
        write(
            "day",
            serde_json::to_value(get_days_impl(&pool, ms(today), 1, 0).await.unwrap()).unwrap(),
        );

        let (year, month) = (i32::from(today.year()), today.month() as u32);
        let grid_start = commands::month_grid_start_ms(year, month, &tz, week_start);
        const DAY: i64 = 24 * 3_600_000;
        let events = omacal_store::events_in_window(&pool, grid_start - DAY, grid_start + 43 * DAY)
            .await
            .unwrap();
        write(
            "month",
            serde_json::to_value(commands::assemble_month(&events, year, month, &tz, week_start))
                .unwrap(),
        );
        let history_months = settings::history_months(&pool).await;
        write(
            "bigyear",
            serde_json::to_value(
                get_big_year_impl(
                    &pool,
                    year,
                    &tz,
                    week_start,
                    settings::history_window(now, history_months),
                    true,
                )
                .await
                .unwrap(),
            )
            .unwrap(),
        );

        write(
            "calendars",
            serde_json::to_value(omacal_store::list_calendars(&pool).await.unwrap()).unwrap(),
        );
        let rows = omacal_store::tasks_for_ui(&pool, now - 7 * DAY)
            .await
            .unwrap();
        write(
            "tasks",
            serde_json::to_value(rows.iter().map(|r| tasks::to_vm(r, false)).collect::<Vec<_>>())
                .unwrap(),
        );
        write(
            "upcoming",
            serde_json::to_value(upcoming::current(&pool, now).await.unwrap()).unwrap(),
        );

        let id: i64 = sqlx::query_scalar("SELECT id FROM events WHERE summary = 'Excitel weekly'")
            .fetch_one(&pool)
            .await
            .unwrap();
        let state = AppState {
            pool: pool.clone(),
            demo: false,
            tokens: Default::default(),
            reauth: Default::default(),
            update: Default::default(),
            update_checked_at: Default::default(),
            system_tz_change: Default::default(),
            quit_on_close: Default::default(),
            open_date: Default::default(),
            history_months: tokio::sync::Mutex::new(settings::DEFAULT_HISTORY_MONTHS),
        };
        write(
            "event_detail",
            serde_json::to_value(events::event_detail_impl(&state, id).await.unwrap()).unwrap(),
        );

        if let (Ok(root), Ok(names)) = (
            std::env::var("OMACAL_SHOWCASE_THEME_ROOT"),
            std::env::var("OMACAL_SHOWCASE_THEMES"),
        ) {
            let palettes: serde_json::Map<String, serde_json::Value> = names
                .split(',')
                .map(|name| {
                    let dir = std::path::Path::new(&root).join(name);
                    let palette = theme::resolve(
                        Some(&dir),
                        theme::Appearance::Auto,
                        theme::AutoPair::default(),
                    );
                    (name.to_string(), serde_json::to_value(palette).unwrap())
                })
                .collect();
            write("palettes", serde_json::Value::Object(palettes));
        }
        write(
            "meta",
            serde_json::json!({ "now": now, "tz": tz, "weekStart": ms(monday), "year": year, "month": month }),
        );
    }

    #[test]
    fn the_tz_decision_sets_clears_ours_and_leaves_theirs() {
        assert_eq!(
            tz_action(Some("Europe/Sofia"), false),
            TzAction::Set("Europe/Sofia".into())
        );
        assert_eq!(
            tz_action(Some("Asia/Kolkata"), true),
            TzAction::Set("Asia/Kolkata".into()),
        );
        assert_eq!(tz_action(None, true), TzAction::Clear);
        assert_eq!(tz_action(None, false), TzAction::Leave);
    }

    #[test]
    fn the_demo_gate_blocks_sync_with_a_friendly_message_and_lets_real_accounts_through() {
        assert_eq!(demo_sync_guard(true), Err(DEMO_SYNC_MESSAGE.to_string()));
        assert!(!DEMO_SYNC_MESSAGE.to_lowercase().contains("credential"));
        assert_eq!(demo_sync_guard(false), Ok(()));
    }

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

    #[test]
    fn a_malformed_config_file_fails_rather_than_falling_back() {
        let path = scratch_config("malformed");
        std::fs::write(&path, "client_id = ").unwrap();
        let err = match load_config_from(&path, Some("embedded-id"), Some("embedded-secret")) {
            Ok(_) => panic!("a malformed file must not produce a Config"),
            Err(e) => e.to_string(),
        };
        std::fs::remove_file(&path).unwrap();
        assert!(!err.starts_with("no config at "), "{err}");
    }

    #[test]
    fn the_embedded_pair_applies_only_when_the_file_is_absent() {
        let path = scratch_config("absent-embedded");
        let cfg = load_config_from(&path, Some("embedded-id"), Some("embedded-secret")).unwrap();
        assert_eq!(cfg.client_id, "embedded-id");
        assert_eq!(cfg.client_secret, "embedded-secret");
    }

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
        assert!(!cached_is_usable(Some(&cached(NOW)), NOW));
    }

    #[test]
    fn the_linux_desktop_entry_names_its_categories() {
        let entry = include_str!("../../../packaging/linux/omacal.desktop");
        let categories: Vec<&str> = entry.lines().filter(|l| l.starts_with("Categories=")).collect();
        assert_eq!(categories, ["Categories=Office;Calendar;"]);
    }

    #[tokio::test]
    async fn the_week_leaves_out_a_declined_meeting_until_asked_for() {
        const DAY: i64 = 24 * 3_600_000;
        let pool = omacal_store::connect_memory().await.unwrap();
        sqlx::query("INSERT INTO accounts (google_sub, email, created_at) VALUES ('s','e@x',0)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO calendars (account_id, google_id, summary, timezone, access_role)
             VALUES (1, 'cal@x.com', 'Cal', 'UTC', 'owner')",
        )
        .execute(&pool)
        .await
        .unwrap();
        let noon = 1_786_363_200_000;
        sqlx::query(
            "INSERT INTO events (calendar_id, google_id, summary, start_utc, end_utc, start_tz, end_tz,
                                 updated_at, status, self_response)
             VALUES (1, 'review', 'Weekly review', ?1, ?2, 'UTC', 'UTC', 0, 'confirmed', 'declined')",
        )
        .bind(noon)
        .bind(noon + 3_600_000)
        .execute(&pool)
        .await
        .unwrap();
        let count = |w: commands::WeekPayload| w.days.iter().map(|d| d.events.len()).sum::<usize>();

        let week = get_days_impl(&pool, noon - 3 * DAY, 7, 0).await.unwrap();
        assert_eq!(count(week), 0);
        settings::store(&pool, &settings::Setting::ShowDeclinedEvents(true))
            .await
            .unwrap();
        let week = get_days_impl(&pool, noon - 3 * DAY, 7, 0).await.unwrap();
        assert_eq!(count(week), 1);
    }

    #[tokio::test]
    async fn the_synced_window_reads_the_span_on_this_state() {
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
        assert_eq!(
            synced_window(&state, now).await.0,
            settings::history_window(now, 0).0
        );
        assert_eq!(synced_window(&state, now).await.1, now + 365 * DAY);
    }

    #[test]
    fn the_demo_message_reads_correctly_for_sign_in_as_well_as_sync() {
        let m = DEMO_SYNC_MESSAGE.to_lowercase();
        assert!(m.contains("connect"));
        assert!(m.contains("sync"));
    }

    #[tokio::test]
    async fn sign_in_refuses_in_demo_mode_without_touching_config_keyring_or_google() {
        let pool = omacal_store::connect_memory().await.unwrap();
        assert_eq!(
            sign_in_impl(&pool, true, Default::default()).await,
            Err(DEMO_SYNC_MESSAGE.to_string())
        );
        let accounts: i64 = sqlx::query_scalar("SELECT count(*) FROM accounts")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(accounts, 0);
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
        let day = jiff::Timestamp::from_millisecond(now)
            .unwrap()
            .to_zoned(jiff::tz::TimeZone::system())
            .date()
            .to_zoned(jiff::tz::TimeZone::system())
            .unwrap()
            .timestamp()
            .as_millisecond();
        sqlx::query(
            "INSERT INTO events (calendar_id, google_id, summary, start_utc, end_utc, start_tz, end_tz, updated_at)
             SELECT id, 'copy', 'Design sync', ?1, ?2, 'UTC', 'UTC', 0 FROM calendars",
        )
        .bind(now)
        .bind(now + 60000)
        .execute(&pool)
        .await
        .unwrap();
        assert!(!settings::read_settings(&pool).await.combine_identical_events);
        assert_eq!(get_days_impl(&pool, day, 1, 0).await.unwrap().days[0].events.len(), 2);
        for (value, count) in [("1", 1), ("0", 2)] {
            settings::write(&pool, "combine_identical_events", value).await.unwrap();
            assert_eq!(
                settings::read_settings(&pool).await.combine_identical_events,
                value == "1"
            );
            let grid = get_days_impl(&pool, day, 1, 0).await.unwrap();
            assert_eq!(grid.days[0].events.len(), count);
            let feed = upcoming::current(&pool, now).await.unwrap();
            assert_eq!(feed.events.len(), count);
            let panel = feed.panel.unwrap();
            assert_eq!(panel.events.len(), count);
            assert_eq!(panel.agenda_days[0].events.len(), count);
            if count == 1 {
                assert_eq!(grid.days[0].events[0].copies.len(), 2);
                assert_eq!(
                    serde_json::to_value(&panel.events[0]).unwrap()["colors"]
                        .as_array()
                        .unwrap()
                        .len(),
                    2
                );
            }
        }
        let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM events")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(rows, 2);
        sqlx::query("UPDATE calendars SET selected = 0 WHERE google_id = 'home'")
            .execute(&pool)
            .await
            .unwrap();
        settings::write(&pool, "combine_identical_events", "1").await.unwrap();
        let grid = get_days_impl(&pool, day, 1, 0).await.unwrap();
        assert!(grid.days[0].events[0].copies.is_empty());
    }

    #[tokio::test]
    async fn a_hidden_calendar_is_still_fetched() {
        let pool = omacal_store::connect_memory().await.unwrap();
        let account_id = seed_account(&pool, "sub", "e@x").await;
        seed_calendar(&pool, account_id, "hidden-but-synced", 0, 1).await;
        let cals = calendars_to_sync(&pool, account_id).await.unwrap();
        assert_eq!(cals.len(), 1);
        assert_eq!(cals[0].1, "hidden-but-synced");
    }

    #[tokio::test]
    async fn a_removed_calendar_is_not_fetched() {
        let pool = omacal_store::connect_memory().await.unwrap();
        let account_id = seed_account(&pool, "sub", "e@x").await;
        seed_calendar(&pool, account_id, "shown-but-not-synced", 1, 0).await;
        let cals = calendars_to_sync(&pool, account_id).await.unwrap();
        assert!(cals.is_empty());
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
        assert_eq!(cals[0].1, "cal-1");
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
        assert_eq!(accounts[0].1, "revoked@x");

        let (total, failed, _) = sync_accounts(
            &pool,
            &accounts,
            &server.uri(),
            0,
            9_999_999_999_999,
            |email| async move {
                if email == "revoked@x" {
                    anyhow::bail!("invalid_grant: token has been expired or revoked");
                }
                Ok("at-healthy".to_string())
            },
        )
        .await;

        assert_eq!(failed, vec!["revoked@x".to_string()]);
        assert_eq!(total, 1);

        let synced: Vec<String> = sqlx::query_scalar(
            "SELECT c.google_id FROM events e JOIN calendars c ON c.id = e.calendar_id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(synced, vec!["cal-healthy".to_string()]);
    }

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
            &pool,
            &accounts,
            &server.uri(),
            0,
            9_999_999_999_999,
            |email| async move {
                if email == "dead@x" {
                    return Err(omacal_google::auth::TokenRejected::new(
                        "invalid_grant",
                        "Token has been expired or revoked.",
                    )
                    .into());
                }
                Ok("at-healthy".to_string())
            },
        )
        .await;

        assert_eq!(dead, vec!["dead@x".to_string()]);
        assert!(failed.is_empty());
        assert_eq!(total, 1);
        assert!(sync_result(total, &failed).is_ok());
    }

    #[test]
    fn a_marked_account_is_left_out_of_the_attempt_list() {
        let accounts = vec![(1, "dead@x".to_string()), (2, "healthy@x".to_string())];
        let marked = std::collections::BTreeSet::from(["dead@x".to_string()]);

        let attempted = accounts_to_attempt(accounts.clone(), &marked);
        assert_eq!(attempted, vec![(2, "healthy@x".to_string())]);

        let nobody_marked = accounts_to_attempt(accounts.clone(), &Default::default());
        assert_eq!(nobody_marked, accounts);
    }

    #[tokio::test]
    async fn a_sign_in_forgets_the_accounts_stale_credentials_and_mark() {
        let mut tokens = std::collections::HashMap::from([
            (
                "dead@x".to_string(),
                CachedTokens {
                    refresh_token: "rt-dead".into(),
                    access_token: "at-dead".into(),
                    expires_at_ms: 0,
                },
            ),
            (
                "other@x".to_string(),
                CachedTokens {
                    refresh_token: "rt-other".into(),
                    access_token: "at-other".into(),
                    expires_at_ms: i64::MAX,
                },
            ),
        ]);
        let mut reauth =
            std::collections::BTreeSet::from(["dead@x".to_string(), "other@x".to_string()]);

        forget_stale_credentials(&mut tokens, &mut reauth, "dead@x");

        assert!(!tokens.contains_key("dead@x"));
        assert!(!reauth.contains("dead@x"));
        assert!(tokens.contains_key("other@x"));
        assert!(reauth.contains("other@x"));
    }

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

        assert_eq!(calendars_to_sync(&pool, account).await.unwrap()[0].1, "cal-unshared");

        let accounts = accounts_in_order(&pool).await;
        let (total, failed, _) = sync_accounts(
            &pool,
            &accounts,
            &server.uri(),
            0,
            9_999_999_999_999,
            |_| async { Ok("at".to_string()) },
        )
        .await;

        assert_eq!(failed, vec!["me@x / cal-unshared".to_string()]);
        assert_eq!(total, 1);

        let synced: Vec<String> = sqlx::query_scalar(
            "SELECT c.google_id FROM events e JOIN calendars c ON c.id = e.calendar_id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(synced, vec!["cal-ok".to_string()]);
    }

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
            &pool,
            &accounts,
            &server.uri(),
            0,
            9_999_999_999_999,
            |_| async { Ok("at".to_string()) },
        )
        .await;

        assert!(failed.is_empty());
        assert_eq!(total, 1);
    }

    #[test]
    fn a_clean_sync_reports_what_it_wrote() {
        assert_eq!(sync_result(7, &[]).unwrap(), 7);
        assert_eq!(sync_result(0, &[]).unwrap(), 0);
    }

    #[test]
    fn a_sync_where_everything_failed_is_an_error() {
        assert!(sync_result(0, &["revoked@x".to_string()]).is_err());
    }

    #[test]
    fn a_partial_sync_is_still_reported_as_a_failure() {
        assert!(sync_result(42, &["revoked@x".to_string()]).is_err());
    }

    #[test]
    fn the_reported_failure_carries_a_count_and_no_account() {
        let e = sync_result(
            0,
            &[
                "someone@example.com".to_string(),
                "someone@example.com / a-calendar".to_string(),
            ],
        )
        .unwrap_err();
        let text = e.to_string();

        assert!(!text.contains("someone@example.com"));
        assert!(!text.contains("a-calendar"));
        assert!(text.contains('2'));

        let shown = crate::errors::user_facing(&e);
        assert_ne!(shown, text);
        assert!(!shown.contains("someone@example.com"));
    }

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
            serde_json::json!({"id":"owner@x", "summary":"owner@x", "summaryOverride":"Work"}),
        )
        .unwrap();
        upsert_calendar(&pool, account, &cal).await.unwrap();
        assert_eq!(omacal_store::list_calendars(&pool).await.unwrap()[0].summary, "Work");
        cal.summary_override = None;
        upsert_calendar(&pool, other, &cal).await.unwrap();
        sqlx::query("UPDATE calendars SET selected = 0, sync_enabled = 0 WHERE account_id = ?1")
            .bind(account)
            .execute(&pool)
            .await
            .unwrap();
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/users/me/calendarList"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"items":[
                {"id":"owner@x", "summary":"owner@x", "summaryOverride":"Studio"},
                {"id":"unknown", "summary":"Do not import"}
            ]})))
            .mount(&server)
            .await;
        sync_accounts(
            &pool,
            &[(account, "owner@x".into())],
            &server.uri(),
            0,
            1,
            |_| async { Ok("test-token".into()) },
        )
        .await;
        let cals = omacal_store::list_calendars(&pool).await.unwrap();
        assert_eq!(cals.len(), 2);
        let updated = cals.iter().find(|c| c.account_id == account).unwrap();
        assert_eq!(updated.summary, "Studio");
        assert!(!updated.selected && !updated.sync_enabled);
        assert_eq!(
            cals.iter().find(|c| c.account_id == other).unwrap().summary,
            "owner@x"
        );
        for blank in [None, Some("".into()), Some("  ".into())] {
            cal.summary_override = blank;
            upsert_calendar(&pool, account, &cal).await.unwrap();
            assert_eq!(
                omacal_store::list_calendars(&pool)
                    .await
                    .unwrap()
                    .iter()
                    .find(|c| c.account_id == account)
                    .unwrap()
                    .summary,
                "owner@x"
            );
        }
    }

    #[tokio::test]
    async fn primary_calendar_email_uses_the_calendar_resource_title() {
        let pool = omacal_store::connect_memory().await.unwrap();
        let account = seed_account(&pool, "title-sub", "owner@x").await;
        let cal = google_calendar("owner@x");
        upsert_calendar(&pool, account, &cal).await.unwrap();
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/users/me/calendarList"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"items":[
                {"id":"owner@x", "summary":"owner@x", "primary":true}
            ]})))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/calendars/owner%40x"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"summary":"Jon Kinney"})),
            )
            .expect(1)
            .mount(&server)
            .await;
        refresh_calendar_names(
            &pool,
            account,
            &omacal_google::CalendarClient::new(server.uri(), "test"),
        )
        .await
        .unwrap();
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

    #[tokio::test]
    async fn re_signing_in_preserves_removals_and_hides() {
        let pool = omacal_store::connect_memory().await.unwrap();
        let account_id = seed_account(&pool, "sub", "me@x").await;

        upsert_calendar(&pool, account_id, &google_calendar("removed"))
            .await
            .unwrap();
        upsert_calendar(&pool, account_id, &google_calendar("hidden"))
            .await
            .unwrap();

        sqlx::query("UPDATE calendars SET sync_enabled = 0 WHERE google_id = 'removed'")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE calendars SET selected = 0 WHERE google_id = 'hidden'")
            .execute(&pool)
            .await
            .unwrap();

        let mut renamed = google_calendar("removed");
        renamed.summary = "Work (renamed)".into();
        upsert_calendar(&pool, account_id, &renamed).await.unwrap();
        upsert_calendar(&pool, account_id, &google_calendar("hidden"))
            .await
            .unwrap();

        let rows: Vec<(String, String, i64, i64)> = sqlx::query_as(
            "SELECT google_id, summary, selected, sync_enabled FROM calendars ORDER BY google_id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();

        assert_eq!(rows.len(), 2);

        let hidden = rows.iter().find(|r| r.0 == "hidden").unwrap();
        assert_eq!(hidden.2, 0);
        assert_eq!(hidden.3, 1);

        let removed = rows.iter().find(|r| r.0 == "removed").unwrap();
        assert_eq!(removed.3, 0);
        assert_eq!(removed.1, "Work (renamed)");
    }

    #[tokio::test]
    async fn a_calendars_default_reminders_are_stored_and_refreshed() {
        let pool = omacal_store::connect_memory().await.unwrap();
        let account_id = seed_account(&pool, "sub", "me@x").await;

        let mut cal = google_calendar("primary");
        cal.default_reminders = vec![
            omacal_google::model::Reminder {
                method: "popup".into(),
                minutes: 10,
            },
            omacal_google::model::Reminder {
                method: "email".into(),
                minutes: 1440,
            },
        ];
        upsert_calendar(&pool, account_id, &cal).await.unwrap();

        let stored: Option<String> = sqlx::query_scalar(
            "SELECT default_reminders_json FROM calendars WHERE google_id = 'primary'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let parsed: Vec<omacal_store::Reminder> =
            serde_json::from_str(&stored.expect("column written"))
                .expect("stored as StoredEvent reads back");
        assert_eq!(
            parsed,
            vec![
                omacal_store::Reminder {
                    method: "popup".into(),
                    minutes: 10
                },
                omacal_store::Reminder {
                    method: "email".into(),
                    minutes: 1440
                },
            ]
        );

        cal.default_reminders = vec![omacal_google::model::Reminder {
            method: "popup".into(),
            minutes: 5,
        }];
        upsert_calendar(&pool, account_id, &cal).await.unwrap();

        let stored: Option<String> = sqlx::query_scalar(
            "SELECT default_reminders_json FROM calendars WHERE google_id = 'primary'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let parsed: Vec<omacal_store::Reminder> = serde_json::from_str(&stored.unwrap()).unwrap();
        assert_eq!(
            parsed,
            vec![omacal_store::Reminder {
                method: "popup".into(),
                minutes: 5
            }],
        );
    }
}

#[cfg(all(test, feature = "test-support"))]
mod gpui_shell_tests {
    use super::*;
    use gpui::{ClipboardItem, Focusable, Keystroke, Modifiers};

    #[gpui::test]
    fn omacal_app_renders_switches_views_handles_escape_stack_and_live_theme(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let pool = rt.block_on(omacal_store::connect_memory()).unwrap();
        let (backend, _rx) = BackendHandle::for_test(pool, rt.handle().clone());
        let dark = theme::Palette::named(theme::Appearance::DaylightDark).unwrap();
        let store = cx.new(|_cx| {
            let mut s = ui::state::CalendarStore::new(
                dark,
                "UTC".into(),
                Some(backend),
                1_788_564_600_000,
            );
            s.status = Some(status::AppStatus {
                accounts: vec![],
                needs_reauth: vec![],
                caldav_reauth: vec![],
                update: None,
                version: "6.22.0".into(),
                system_tz_change: None,
                last_sync_ms: None,
                demo: true,
                overlay_titlebar: cfg!(target_os = "macos"),
                self_update: false,
            });
            s.login_prompt_visible = true;
            s.push_toast("Imported 3 events", None);
            s
        });

        let (view, vcx) = cx.add_window_view(|window, cx| {
            ui::app_window::OmacalApp::new(store.clone(), None, window, cx)
        });
        vcx.run_until_parked();

        // View switching and Filmstrip guard on Year/BigYear
        view.update(vcx, |app, cx| {
            app.switch_view(ui::logic::views::View::Month, cx);
            assert_eq!(app.store.read(cx).view, ui::logic::views::View::Month);

            app.toggle_list_mode(cx);
            assert!(app.store.read(cx).filmstrip_mode);

            app.switch_view(ui::logic::views::View::Year, cx);
            assert_eq!(app.store.read(cx).view, ui::logic::views::View::Year);
            app.toggle_list_mode(cx);
            // Filmstrip toggle is a no-op in Year view
            assert!(app.store.read(cx).filmstrip_mode);
        });
        vcx.run_until_parked();

        // Modal Escape stack closes strictly highest-rank overlay one at a time
        store.update(vcx, |s, cx| {
            s.push_overlay(ui::state::OverlayLayer::HamburgerMenu);
            s.push_overlay(ui::state::OverlayLayer::SettingsModal(
                ui::state::SettingsTab::General,
            ));
            s.push_overlay(ui::state::OverlayLayer::QuickEventModal {
                now_ms: 0,
                anchor_day_ms: 0,
            });
            cx.notify();
        });
        vcx.run_until_parked();

        let win_handle = vcx.windows()[0];
        let esc = Keystroke {
            modifiers: Modifiers::default(),
            key: "escape".into(),
            key_char: None,
        };
        vcx.dispatch_keystroke(win_handle, esc.clone());
        vcx.read(|cx| assert_eq!(store.read(cx).overlays.len(), 2));
        vcx.dispatch_keystroke(win_handle, esc.clone());
        vcx.read(|cx| assert_eq!(store.read(cx).overlays.len(), 1));
        vcx.dispatch_keystroke(win_handle, esc);
        vcx.read(|cx| assert!(store.read(cx).overlays.is_empty()));

        // Live ThemeChanged updates ThemeTokens immediately
        let light = theme::Palette::named(theme::Appearance::Daylight).unwrap();
        view.update(vcx, |app, cx| {
            app.apply_event(&BackendEvent::ThemeChanged(light.clone()), cx);
        });
        vcx.run_until_parked();
        vcx.read(|cx| {
            assert!(store.read(cx).year.is_some());
            assert_eq!(store.read(cx).palette, light);
            assert!(!store.read(cx).tokens.is_dark);
            assert!(!store
                .read(cx)
                .backend
                .as_ref()
                .unwrap()
                .state
                .quit_on_close
                .load(std::sync::atomic::Ordering::Relaxed));
        });
    }

    #[gpui::test]
    fn text_input_text_area_and_selectable_text_editing_clipboard_and_undo(
        cx: &mut gpui::TestAppContext,
    ) {
        let palette = theme::Palette::named(theme::Appearance::DaylightDark).unwrap();
        let tokens = ui::theme_gpui::ThemeTokens::from_palette(
            &palette,
            ui::theme_gpui::ThemeAppearanceConfig::default(),
        );

        let (input_view, vcx) = cx.add_window_view(|_window, cx| {
            ui::components::TextInput::new("", "Title", &tokens, cx)
        });
        let win = vcx.windows()[0];
        vcx.update_window(win, |_, window, cx| {
            input_view.read(cx).focus_handle(cx).focus(window, cx);
        })
        .unwrap();
        vcx.run_until_parked();
        vcx.simulate_input("Standup");
        vcx.read(|cx| assert_eq!(input_view.read(cx).value(), "Standup"));

        // Select all + paste replacement
        input_view.update(vcx, |inp, cx| inp.select_all(cx));
        vcx.write_to_clipboard(ClipboardItem::new_string("Review".into()));
        let paste_key = Keystroke {
            modifiers: if cfg!(target_os = "macos") {
                Modifiers {
                    platform: true,
                    ..Default::default()
                }
            } else {
                Modifiers {
                    control: true,
                    ..Default::default()
                }
            },
            key: "v".into(),
            key_char: None,
        };
        vcx.dispatch_keystroke(win, paste_key);
        vcx.read(|cx| assert_eq!(input_view.read(cx).value(), "Review"));

        // Multi-line TextArea undo/redo
        let (area_view, vcx2) = cx.add_window_view(|_window, cx| {
            ui::components::TextArea::new("Line 1", "Notes", &tokens, cx)
        });
        let win2 = *vcx2.windows().last().unwrap();
        vcx2.update_window(win2, |_, window, cx| {
            area_view.read(cx).focus_handle(cx).focus(window, cx);
        })
        .unwrap();
        vcx2.run_until_parked();
        vcx2.simulate_input(" updated");
        vcx2.read(|cx| {
            assert_eq!(area_view.read(cx).value(), "Line 1 updated");
            assert!(area_view.read(cx).can_undo());
        });
        vcx2.update_window(win2, |_, window, cx| {
            area_view.update(cx, |a, cx| {
                assert!(a.undo(window, cx));
            });
        })
        .unwrap();
        vcx2.read(|cx| {
            assert_eq!(area_view.read(cx).value(), "Line 1");
            assert!(area_view.read(cx).can_redo());
        });
        vcx2.update_window(win2, |_, window, cx| {
            area_view.update(cx, |a, cx| {
                assert!(a.redo(window, cx));
            });
        })
        .unwrap();
        vcx2.read(|cx| assert_eq!(area_view.read(cx).value(), "Line 1 updated"));

        // SelectableText copy
        let (sel_view, vcx3) = cx.add_window_view(|_window, cx| {
            ui::components::SelectableText::new("Meet at Room 4B", &tokens, cx)
        });
        sel_view.update(vcx3, |st, cx| {
            st.select_all(cx);
            st.copy_selection(cx);
        });
        assert_eq!(
            vcx3.read_from_clipboard().and_then(|c| c.text()),
            Some("Meet at Room 4B".to_string())
        );
    }

    #[gpui::test]
    fn quit_mode_explicit_keeps_app_alive_and_reopens_store(cx: &mut gpui::TestAppContext) {
        use std::sync::atomic::Ordering;

        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let pool = rt.block_on(omacal_store::connect_memory()).unwrap();
        let (backend, _rx) = BackendHandle::for_test(pool, rt.handle().clone());
        let dark = theme::Palette::named(theme::Appearance::DaylightDark).unwrap();

        cx.update(|app| {
            app.set_quit_mode(QuitMode::Explicit);
        });

        let store = cx.new(|_cx| {
            ui::state::CalendarStore::new(dark, "UTC".into(), Some(backend.clone()), 1_788_564_600_000)
        });

        // Case 1: quit_on_close = false -> closing window leaves 0 windows while store stays alive
        let (view1, vcx1) = cx.add_window_view(|window, cx| {
            ui::app_window::OmacalApp::new(store.clone(), None, window, cx)
        });
        view1.update(vcx1, |app, cx| {
            app.switch_view(ui::logic::views::View::Month, cx);
        });
        vcx1.run_until_parked();
        assert!(vcx1.simulate_close());
        let win1 = vcx1.windows()[0];
        vcx1.update_window(win1, |_, window, _| window.remove_window())
            .unwrap();
        vcx1.run_until_parked();
        assert!(vcx1.windows().is_empty());

        // Reopen a fresh window attached to the preserved Entity<CalendarStore>
        let (view2, vcx2) = cx.add_window_view(|window, cx| {
            ui::app_window::OmacalApp::new(store.clone(), None, window, cx)
        });
        vcx2.read(|cx| {
            assert_eq!(view2.read(cx).store.read(cx).view, ui::logic::views::View::Month);
        });

        // Case 2: quit_on_close = true -> closing window invokes cx.quit() cleanly
        backend.state.quit_on_close.store(true, Ordering::SeqCst);
        assert!(vcx2.simulate_close());
        vcx2.run_until_parked();
    }

    #[gpui::test]
    fn date_field_time_field_select_and_slider_components(cx: &mut gpui::TestAppContext) {
        let palette = theme::Palette::named(theme::Appearance::DaylightDark).unwrap();
        let tokens = ui::theme_gpui::ThemeTokens::from_palette(
            &palette,
            ui::theme_gpui::ThemeAppearanceConfig::default(),
        );
        let ny = jiff::tz::TimeZone::get("America/New_York").unwrap();

        let (df, vcx_df) = cx.add_window_view(|_window, cx| {
            ui::components::DateField::new(
                "2026-03-08",
                settings::WeekStart::Monday,
                ny.clone(),
                &tokens,
                cx,
            )
        });
        vcx_df.read(|cx| assert_eq!(df.read(cx).value(), "2026-03-08"));

        let (tf, vcx_tf) = cx.add_window_view(|_window, cx| {
            ui::components::TimeField::new(
                "02:30",
                "Add time",
                settings::TimeFormat::H24,
                ny.clone(),
                &tokens,
                cx,
            )
        });
        tf.update(vcx_tf, |f, cx| {
            f.set_date_context(Some("2026-03-08".into()), false, cx);
            assert_eq!(f.dst_status(), ui::components::DstTimeStatus::Gap);
            f.set_value("01:30", cx);
            f.set_date_context(Some("2026-11-01".into()), false, cx);
            assert_eq!(f.dst_status(), ui::components::DstTimeStatus::Ambiguous);
        });

        let (sel, vcx_sel) = cx.add_window_view(|_window, cx| {
            ui::components::Select::new(
                vec![
                    ui::components::SelectOption {
                        value: 1,
                        label: "One".into(),
                    },
                    ui::components::SelectOption {
                        value: 2,
                        label: "Two".into(),
                    },
                ],
                1,
                &tokens,
                cx,
            )
        });
        vcx_sel.read(|cx| assert_eq!(*sel.read(cx).selected(), 1));

        let (slider, vcx_sl) = cx.add_window_view(|_window, cx| {
            ui::components::Slider::new(75.0, 200.0, 5.0, 125.0, &tokens, cx)
        });
        vcx_sl.read(|cx| assert_eq!(slider.read(cx).value(), 125.0));
    }
}
