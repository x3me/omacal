use std::collections::HashMap;
use std::sync::Arc;

use gpui::Context;
use jiff::tz::TimeZone;

use crate::backend::accounts::AccountVm;
use crate::backend::combined::EventCopy;
use crate::backend::commands::{BigYearPayload, MonthPayload, WeekPayload, YearPayload};
use crate::backend::events::{EventDetail, KnownGuestRow};
use crate::backend::geocode::PlaceHit;
use crate::backend::import::{Planned, Report as ImportReport};
use crate::backend::invites::{ChangeNotice, DeclineNotice, PendingInvite};
use crate::backend::proposal::Proposal;
use crate::backend::search::SearchResults;
use crate::backend::settings::{
    AppSettings, CalendarGroup, DateFormat, LocationClick, Setting, TaskSort, TemperatureUnit,
    TimeFormat, WeekStart, HOUR_HEIGHT_DEFAULT, TASKS_WIDTH_DEFAULT,
};
use crate::backend::status::AppStatus;
use crate::backend::tasks::{DonePage, TaskListVm, TaskVm};
use crate::backend::theme::Palette;
use crate::backend::weather::WeatherReport;
use crate::{BackendEvent, BackendHandle, SignInAttempt};
use omacal_store::CalendarRow as StoreCalendarRow;

use super::logic::daylayout::VisibleHours;
use super::logic::drag::Rect;
use super::logic::eventform::{
    create_change_in, edit_change_in, landed_but_not_stored, overlay_big_year_in,
    overlay_month_in, overlay_week_in, store_holds_shift, EventFormResult, EventFormValue,
    Occurrence, PendingChange, PendingQueueState, Scope, SendUpdates,
};
use super::logic::keyboardnav::{day_cursor, KeyboardCursor};
use super::logic::taskdates::days_away_in;
use super::logic::views::View;
use super::logic::weekwindow::{
    pad_for, start_of_week_in, step_days_in, weekday_on_or_after_in, weekdays_between_in,
};
use super::theme_gpui::{ThemeAppearanceConfig, ThemeTokens};

// ---------------------------------------------------------------------------
// Pending RSVP Response Queue (mirrors ui/src/lib/responses.svelte.ts)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RsvpAnswer {
    Accepted,
    Tentative,
    Declined,
}

impl RsvpAnswer {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Tentative => "tentative",
            Self::Declined => "declined",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RsvpScope {
    This,
    All,
}

impl RsvpScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::This => "this",
            Self::All => "all",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingResponseJob {
    pub id: i64,
    pub response: RsvpAnswer,
    pub scope: RsvpScope,
    pub occurrence_start_ms: i64,
    pub sequence: u64,
    pub saved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponseFailure {
    pub id: i64,
    pub scope: RsvpScope,
    pub occurrence_start_ms: i64,
    pub key: String,
    pub message: String,
}

#[derive(Debug, Default)]
pub struct PendingResponseQueue {
    jobs: Vec<PendingResponseJob>,
    sequence: u64,
    failures: Vec<ResponseFailure>,
}

fn rsvp_target_key(id: i64, scope: RsvpScope, occ_ms: i64) -> String {
    match scope {
        RsvpScope::All => format!("{id}:all:"),
        RsvpScope::This => format!("{id}:this:{occ_ms}"),
    }
}

impl PendingResponseQueue {
    pub fn pending_count(&self) -> usize {
        self.jobs.iter().filter(|j| !j.saved).count()
    }

    pub fn is_pending(&self, id: i64, start_ms: Option<i64>) -> bool {
        self.jobs.iter().any(|j| {
            !j.saved
                && j.id == id
                && match start_ms {
                    None => true,
                    Some(ms) => j.scope == RsvpScope::All || j.occurrence_start_ms == ms,
                }
        })
    }

    pub fn pending_response(&self, id: i64, start_ms: i64) -> Option<RsvpAnswer> {
        self.jobs
            .iter()
            .rev()
            .find(|j| j.id == id && (j.scope == RsvpScope::All || j.occurrence_start_ms == start_ms))
            .map(|j| j.response)
    }

    pub fn failures(&self) -> &[ResponseFailure] {
        &self.failures
    }

    pub fn failure_for(&self, id: i64, start_ms: Option<i64>) -> Option<&ResponseFailure> {
        self.failures.iter().rev().find(|f| {
            f.id == id
                && (f.scope == RsvpScope::All || Some(f.occurrence_start_ms) == start_ms)
        })
    }

    pub fn dismiss_failure(&mut self, key: &str) {
        self.failures.retain(|f| f.key != key);
    }

    pub fn checkpoint(&self) -> u64 {
        self.jobs
            .iter()
            .filter(|j| j.saved)
            .map(|j| j.sequence)
            .max()
            .unwrap_or(0)
    }

    pub fn reconcile(&mut self, checkpoint: u64) {
        self.jobs
            .retain(|j| !j.saved || j.sequence > checkpoint);
    }

    /// Enqueues a new RSVP job unless an identical active job already covers this target.
    /// Returns `Some(sequence)` when a backend request should be sent, or `None` if deduplicated.
    pub fn enqueue(
        &mut self,
        id: i64,
        response: RsvpAnswer,
        scope: RsvpScope,
        occurrence_start_ms: i64,
    ) -> Option<u64> {
        if let Some(prev) = self.jobs.iter().rev().find(|j| {
            j.id == id
                && (j.scope == RsvpScope::All
                    || scope == RsvpScope::All
                    || j.occurrence_start_ms == occurrence_start_ms)
        }) {
            if prev.scope == scope && prev.response == response {
                return None;
            }
        }
        self.clear_covered_failures(id, scope, occurrence_start_ms);
        self.sequence += 1;
        let seq = self.sequence;
        self.jobs.push(PendingResponseJob {
            id,
            response,
            scope,
            occurrence_start_ms,
            sequence: seq,
            saved: false,
        });
        Some(seq)
    }

    pub fn mark_saved(&mut self, seq: u64) {
        let mut target = None;
        for job in &mut self.jobs {
            if job.sequence == seq {
                job.saved = true;
                target = Some((job.id, job.scope, job.occurrence_start_ms));
                break;
            }
        }
        if let Some((id, scope, occ)) = target {
            self.clear_covered_failures(id, scope, occ);
        }
    }

    pub fn mark_failed(&mut self, seq: u64, title: &str, err: &str) {
        let Some(pos) = self.jobs.iter().position(|j| j.sequence == seq) else {
            return;
        };
        let job = self.jobs.remove(pos);
        let key = rsvp_target_key(job.id, job.scope, job.occurrence_start_ms);
        self.failures.retain(|f| f.key != key);
        self.failures.push(ResponseFailure {
            id: job.id,
            scope: job.scope,
            occurrence_start_ms: job.occurrence_start_ms,
            key,
            message: format!("{title}: could not save your response. {err}"),
        });
    }

    fn clear_covered_failures(&mut self, id: i64, scope: RsvpScope, occurrence_start_ms: i64) {
        self.failures.retain(|f| {
            f.id != id
                || (scope != RsvpScope::All
                    && (f.scope == RsvpScope::All || f.occurrence_start_ms != occurrence_start_ms))
        });
    }
}

// ---------------------------------------------------------------------------
// Overlays, Modal Escape Stack, and Toasts
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Appearance,
    Menubar,
    Calendars,
    Accounts,
    Notifications,
    About,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub(crate) struct PendingMoveConfirm {
    pub occurrence: Occurrence,
    pub start_ms: i64,
    pub end_ms: i64,
    pub anchor: Rect,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub(crate) struct PendingDeleteConfirm {
    pub occurrence: Occurrence,
    pub anchor: Rect,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PendingSaveConfirm {
    pub value: EventFormValue,
    pub initial: EventFormValue,
    pub calendar_id: i64,
    pub scope: Scope,
    pub is_create: bool,
    pub pending_token: Option<u64>,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub(crate) struct FormRequest {
    pub value: EventFormValue,
    pub initial: EventFormValue,
    pub editing: Option<Occurrence>,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub(crate) struct PopoverState {
    pub detail: Arc<EventDetail>,
    pub start_ms: i64,
    pub end_ms: i64,
    pub anchor: Rect,
    pub copies: Vec<EventCopy>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WeatherPopoverState {
    pub day_start_ms: i64,
    pub anchor: Rect,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub(crate) enum OverlayLayer {
    SaveConfirm(PendingSaveConfirm),
    DeleteConfirm(PendingDeleteConfirm),
    MoveConfirm(PendingMoveConfirm),
    EventForm(FormRequest),
    EventPopover(PopoverState),
    QuickEventModal { now_ms: i64, anchor_day_ms: i64 },
    ImportPanel { path: String },
    ProposalPanel(Proposal),
    SearchOverlay,
    CommandPalette,
    SettingsModal(SettingsTab),
    ShortcutSheet,
    CalendarPopover,
    HamburgerMenu,
    CalendarGroupSwitcher,
    InviteTray,
    WeatherPopover(WeatherPopoverState),
}

#[allow(dead_code)]
impl OverlayLayer {
    /// Strict Escape priority rank (higher pops first), matching SPEC §2.5:
    /// Confirm dialogs > EventForm > EventPopover > QuickEvent/Import/Proposal
    /// > SearchOverlay > CommandPalette > SettingsModal > ShortcutSheet
    /// > CalendarPopover > HamburgerMenu / CalendarGroupSwitcher / InviteTray / WeatherPopover.
    pub fn escape_rank(&self) -> u8 {
        match self {
            Self::SaveConfirm(_) | Self::DeleteConfirm(_) | Self::MoveConfirm(_) => 10,
            Self::EventForm(_) => 9,
            Self::EventPopover(_) => 8,
            Self::QuickEventModal { .. } | Self::ImportPanel { .. } | Self::ProposalPanel(_) => 7,
            Self::SearchOverlay => 6,
            Self::CommandPalette => 5,
            Self::SettingsModal(_) => 4,
            Self::ShortcutSheet => 3,
            Self::CalendarPopover => 2,
            Self::HamburgerMenu
            | Self::CalendarGroupSwitcher
            | Self::InviteTray
            | Self::WeatherPopover(_) => 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToastAction {
    ReopenDraft,
    OpenUrl(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastItem {
    pub id: u64,
    pub text: String,
    pub action: Option<ToastAction>,
}

// ---------------------------------------------------------------------------
// CalendarStore GPUI Entity
// ---------------------------------------------------------------------------

pub struct CalendarStore {
    pub backend: Option<BackendHandle>,
    pub sign_in_attempt: Arc<SignInAttempt>,

    // View & navigation
    pub view: View,
    pub anchor_ms: i64,
    pub week_pan_days: i64,
    pub month_top_ms: Option<i64>,
    pub year_num: i32,
    pub big_year_num: i32,
    pub reveal_now_request: u64,
    pub filmstrip_mode: bool,
    pub today_ms: i64,
    pub tracked_today_ms: i64,

    // View settings & layout
    pub week_starts_today: bool,
    pub week_start: WeekStart,
    pub show_week_numbers: bool,
    pub week_view_days: u8,
    pub hide_weekends: bool,
    pub visible_hours: VisibleHours,
    pub hour_px: f64,
    pub tasks_open: bool,
    pub tasks_width: i64,
    pub focus_task_id: Option<i64>,
    pub default_calendar_id: Option<i64>,
    pub default_event_duration_minutes: u32,
    pub time_format: TimeFormat,
    pub date_format: DateFormat,
    pub temperature_unit: TemperatureUnit,
    pub location_click: LocationClick,
    pub task_sort: TaskSort,
    pub effective_timezone: String,
    pub second_timezone: Option<String>,
    pub window_active: bool,

    // Loaded payloads & domain collections
    pub week: Option<WeekPayload>,
    pub month: Option<MonthPayload>,
    pub year: Option<YearPayload>,
    pub year_cache: HashMap<i32, YearPayload>,
    pub big_year: Option<BigYearPayload>,
    pub tasks: Vec<TaskVm>,
    pub task_lists: Vec<TaskListVm>,
    pub calendars: Vec<StoreCalendarRow>,
    pub calendar_groups: Vec<CalendarGroup>,
    pub accounts: Vec<AccountVm>,
    pub(crate) invites: Vec<PendingInvite>,
    pub(crate) declines: Vec<DeclineNotice>,
    pub(crate) changes: Vec<ChangeNotice>,
    pub weather: Option<WeatherReport>,
    pub settings: Option<AppSettings>,
    pub status: Option<AppStatus>,
    pub palette: Palette,
    pub tokens: ThemeTokens,
    pub appearance_config: ThemeAppearanceConfig,
    pub use_omarchy_font: bool,
    pub omarchy_font: Option<String>,
    pub(crate) known_guests: Vec<KnownGuestRow>,

    // Optimistic queues
    pub pending_queue: PendingQueueState,
    pub pending_responses: PendingResponseQueue,

    // Selection & keyboard cursor
    pub keyboard_cursor: KeyboardCursor,
    pub keyboard_active: bool,
    pub pending_event_move: Option<i8>,
    pub pending_keyboard_day: Option<i64>,
    pub pending_keyboard_event: Option<(i64, i64)>,
    pub copied_event: Option<EventFormValue>,
    pub reopen_draft: Option<EventFormValue>,

    // Modal stack, toasts, and corner prompt
    pub(crate) overlays: Vec<OverlayLayer>,
    pub toast_queue: Vec<ToastItem>,
    next_toast_id: u64,
    pub login_prompt_visible: bool,

    // Sync / status / errors
    pub busy: bool,
    pub syncing: bool,
    pub signing_in: bool,
    pub error: Option<String>,
    pub sync_error: Option<String>,
    pub write_error: Option<String>,
    pub healing: Option<String>,

    // Race-free search and view-load sequence guards
    search_seq: u64,
    view_load_seq: u64,
    pub last_search_results: Option<SearchResults>,
}

pub(crate) enum ViewLoadPayload {
    Week(WeekPayload),
    Month(MonthPayload),
    YearWindow { center: i32, years: Vec<YearPayload> },
    BigYear(BigYearPayload),
}

pub const YEAR_MIN: i32 = 1970;
pub const YEAR_MAX: i32 = 9998;

impl CalendarStore {
    pub fn new(
        palette: Palette,
        effective_timezone: String,
        backend: Option<BackendHandle>,
        now_ms: i64,
    ) -> Self {
        let tz = TimeZone::get(&effective_timezone).unwrap_or(TimeZone::UTC);
        let today_start = day_start_in(now_ms, &tz);
        let now_year = super::logic::format::zoned_at(now_ms, &tz).year() as i32;
        let cfg = ThemeAppearanceConfig::default();
        let tokens = ThemeTokens::from_palette(&palette, cfg);
        Self {
            backend,
            sign_in_attempt: Arc::new(SignInAttempt::default()),
            view: View::Week,
            anchor_ms: today_start,
            week_pan_days: 0,
            month_top_ms: None,
            year_num: now_year,
            big_year_num: now_year,
            reveal_now_request: 0,
            filmstrip_mode: false,
            today_ms: today_start,
            tracked_today_ms: today_start,
            week_starts_today: false,
            week_start: WeekStart::Monday,
            show_week_numbers: false,
            week_view_days: 7,
            hide_weekends: false,
            visible_hours: VisibleHours::default(),
            hour_px: HOUR_HEIGHT_DEFAULT as f64,
            tasks_open: false,
            tasks_width: TASKS_WIDTH_DEFAULT,
            focus_task_id: None,
            default_calendar_id: None,
            default_event_duration_minutes: 60,
            time_format: TimeFormat::H24,
            date_format: DateFormat::Locale,
            temperature_unit: TemperatureUnit::Celsius,
            location_click: LocationClick::MapApp,
            task_sort: TaskSort::Date,
            effective_timezone,
            second_timezone: None,
            window_active: true,
            week: None,
            month: None,
            year: None,
            year_cache: HashMap::new(),
            big_year: None,
            tasks: Vec::new(),
            task_lists: Vec::new(),
            calendars: Vec::new(),
            calendar_groups: Vec::new(),
            accounts: Vec::new(),
            invites: Vec::new(),
            declines: Vec::new(),
            changes: Vec::new(),
            weather: None,
            settings: None,
            status: None,
            palette,
            tokens,
            appearance_config: cfg,
            use_omarchy_font: false,
            omarchy_font: None,
            known_guests: Vec::new(),
            pending_queue: PendingQueueState::default(),
            pending_responses: PendingResponseQueue::default(),
            keyboard_cursor: day_cursor(today_start),
            keyboard_active: false,
            pending_event_move: None,
            pending_keyboard_day: None,
            pending_keyboard_event: None,
            copied_event: None,
            reopen_draft: None,
            overlays: Vec::new(),
            toast_queue: Vec::new(),
            next_toast_id: 0,
            login_prompt_visible: false,
            busy: false,
            syncing: false,
            signing_in: false,
            error: None,
            sync_error: None,
            write_error: None,
            healing: None,
            search_seq: 0,
            view_load_seq: 0,
            last_search_results: None,
        }
    }

    pub fn tz(&self) -> TimeZone {
        TimeZone::get(&self.effective_timezone).unwrap_or(TimeZone::UTC)
    }

    pub fn week_start_ms(&self) -> i64 {
        let tz = self.tz();
        if self.week_starts_today {
            self.anchor_ms
        } else {
            start_of_week_in(self.anchor_ms, self.week_start, &tz)
        }
    }

    pub fn panned_week_start_ms(&self) -> i64 {
        if self.week_pan_days == 0 {
            self.week_start_ms()
        } else {
            let tz = self.tz();
            step_days_in(self.week_start_ms(), self.week_pan_days, false, &tz)
        }
    }

    pub fn pan_align_columns(&self) -> i64 {
        if self.hide_weekends {
            let tz = self.tz();
            weekdays_between_in(
                self.week_start_ms(),
                weekday_on_or_after_in(self.panned_week_start_ms(), &tz),
                &tz,
            )
        } else {
            self.week_pan_days
        }
    }

    pub fn effective_week(&self) -> Option<WeekPayload> {
        let w = self.week.as_ref()?;
        let changes = self.pending_queue.changes();
        if changes.is_empty() {
            Some(w.clone())
        } else {
            Some(overlay_week_in(w, &changes, &self.tz()))
        }
    }

    pub fn month_visible_start_ms(&self) -> i64 {
        if let Some(top) = self.month_top_ms {
            return top;
        }
        let tz = self.tz();
        let z = super::logic::format::zoned_at(self.anchor_ms, &tz);
        let first_ms = jiff::civil::Date::new(z.year(), z.month(), 1)
            .ok()
            .and_then(|d| d.at(0, 0, 0, 0).to_zoned(tz.clone()).ok())
            .map_or(self.anchor_ms, |t| t.timestamp().as_millisecond());
        start_of_week_in(first_ms, self.week_start, &tz)
    }

    pub fn pan_month_weeks(&mut self, weeks: i64) {
        if weeks == 0 {
            return;
        }
        let tz = self.tz();
        let cur_top = self.month_visible_start_ms();
        let next_top = step_days_in(cur_top, weeks * 7, false, &tz);
        self.month_top_ms = Some(next_top);
        // Day 20 of the 42-day visible window always lands in the majority month.
        self.anchor_ms = step_days_in(next_top, 20, false, &tz);
    }

    pub fn pan_year(&mut self, delta: i32) -> bool {
        let next = (self.year_num + delta).clamp(YEAR_MIN, YEAR_MAX);
        if next == self.year_num {
            return false;
        }
        self.year_num = next;
        if let Some(cached) = self.year_cache.get(&next).cloned() {
            self.year = Some(cached);
        }
        true
    }

    pub fn effective_month(&self) -> Option<MonthPayload> {
        let m = self.month.as_ref()?;
        let changes = self.pending_queue.changes();
        if changes.is_empty() {
            Some(m.clone())
        } else {
            Some(overlay_month_in(m, &changes, &self.tz()))
        }
    }

    pub fn effective_visible_month(&self) -> Option<MonthPayload> {
        let mut m = self.effective_month()?;
        if m.rows.len() <= 6 {
            return Some(m);
        }
        let top_ms = self.month_visible_start_ms();
        let start = m
            .rows
            .iter()
            .position(|r| r.cells.first().is_some_and(|c| c.start_ms == top_ms))
            .unwrap_or_else(|| m.rows.len().saturating_sub(6) / 2);
        let end = (start + 6).min(m.rows.len());
        m.rows = m.rows[start..end].to_vec();
        Some(m)
    }

    pub fn effective_big_year(&self) -> Option<BigYearPayload> {
        let b = self.big_year.as_ref()?;
        let changes = self.pending_queue.changes();
        if changes.is_empty() {
            Some(b.clone())
        } else {
            Some(overlay_big_year_in(b, &changes, &self.tz()))
        }
    }

    pub fn switch_view(&mut self, next: View) {
        if next == View::Year && self.view != View::Year {
            let tz = self.tz();
            self.year_num = (super::logic::format::zoned_at(self.anchor_ms, &tz).year() as i32)
                .clamp(YEAR_MIN, YEAR_MAX);
        }
        if next == View::Month && self.view != View::Month {
            self.month_top_ms = None;
        }
        self.view = next;
        self.view_load_seq = self.view_load_seq.wrapping_add(1);
    }

    pub fn go_today(&mut self, now_ms: i64) {
        let tz = self.tz();
        let today = day_start_in(now_ms, &tz);
        self.today_ms = today;
        self.tracked_today_ms = today;
        self.anchor_ms = today;
        self.week_pan_days = 0;
        self.month_top_ms = None;
        self.year_num = (super::logic::format::zoned_at(today, &tz).year() as i32)
            .clamp(YEAR_MIN, YEAR_MAX);
        self.big_year_num = self.year_num;
        self.reveal_now_request += 1;
        self.view_load_seq = self.view_load_seq.wrapping_add(1);
    }

    pub fn pan_view(&mut self, days: i64) {
        let tz = self.tz();
        self.view_load_seq = self.view_load_seq.wrapping_add(1);
        if self.view == View::Day {
            self.anchor_ms = step_days_in(self.anchor_ms, days, self.hide_weekends, &tz);
            return;
        }
        if self.hide_weekends {
            let target = step_days_in(
                weekday_on_or_after_in(self.panned_week_start_ms(), &tz),
                days,
                true,
                &tz,
            );
            self.week_pan_days = days_away_in(target, self.week_start_ms(), &tz);
        } else {
            self.week_pan_days += days;
        }
    }

    pub fn toggle_filmstrip(&mut self) -> bool {
        if !self.view.is_listable() {
            return false;
        }
        self.filmstrip_mode = !self.filmstrip_mode;
        true
    }

    pub fn snap_today_if_midnight(&mut self, now_ms: i64) {
        let tz = self.tz();
        let next = day_start_in(now_ms, &tz);
        self.today_ms = next;
        if self.week_starts_today && self.anchor_ms == self.tracked_today_ms && next != self.tracked_today_ms
        {
            self.anchor_ms = next;
        }
        self.tracked_today_ms = next;
    }

    pub fn apply_palette(&mut self, palette: Palette) {
        self.palette = palette;
        self.rebuild_tokens();
    }

    pub fn set_window_active(&mut self, active: bool) {
        if self.window_active != active {
            self.window_active = active;
            self.appearance_config.window_active = active;
            self.rebuild_tokens();
        }
    }

    pub fn apply_settings_snapshot(&mut self, s: AppSettings) {
        self.week_starts_today = s.week_starts_today;
        self.week_start = s.week_start;
        self.show_week_numbers = s.show_week_numbers;
        self.week_view_days = s.week_view_days;
        self.hide_weekends = s.hide_weekends;
        self.visible_hours = VisibleHours {
            start: s.visible_start_hour,
            end: s.visible_end_hour,
            fit: s.visible_hours_fit,
        };
        self.hour_px = s.hour_height as f64;
        self.tasks_width = s.tasks_width;
        self.default_calendar_id = s.default_calendar_id;
        self.default_event_duration_minutes = s.default_event_duration_minutes;
        self.time_format = s.time_format;
        self.date_format = s.date_format;
        self.temperature_unit = s.temperature_unit;
        self.location_click = s.location_click;
        self.task_sort = s.task_sort;
        self.effective_timezone = s.effective_timezone.clone();
        self.second_timezone = s.second_timezone.clone();
        self.filmstrip_mode = s.list_mode;
        self.calendar_groups = s.calendar_groups.clone();
        self.login_prompt_visible = !s.start_on_login_asked;
        self.appearance_config = ThemeAppearanceConfig {
            bg_transparency_active: s.background_transparency,
            bg_transparency_inactive: s.inactive_background_transparency,
            event_transparency: s.event_transparency,
            event_corner_style: s.event_corner_style,
            interface_scale_percent: s.interface_scale_percent,
            window_active: self.window_active,
            transparent_window: s.transparent_window,
        };
        self.use_omarchy_font = s.use_omarchy_font;
        self.settings = Some(s);
        self.rebuild_tokens();
    }

    pub fn active_omarchy_font(&self) -> Option<&str> {
        self.omarchy_font.as_deref().filter(|_| self.use_omarchy_font)
    }

    fn rebuild_tokens(&mut self) {
        self.tokens = ThemeTokens::from_palette(&self.palette, self.appearance_config);
    }

    pub(crate) fn push_overlay(&mut self, layer: OverlayLayer) {
        self.overlays.push(layer);
    }

    #[allow(dead_code)]
    pub(crate) fn topmost_overlay(&self) -> Option<&OverlayLayer> {
        self.overlays.iter().max_by_key(|o| o.escape_rank())
    }

    /// Closes exactly the highest-priority modal/overlay layer on Escape.
    #[allow(dead_code)]
    pub(crate) fn pop_top_overlay(&mut self) -> Option<OverlayLayer> {
        if self.overlays.is_empty() {
            return None;
        }
        let max_rank = self.overlays.iter().map(|o| o.escape_rank()).max().unwrap_or(0);
        if let Some(pos) = self
            .overlays
            .iter()
            .rposition(|o| o.escape_rank() == max_rank)
        {
            Some(self.overlays.remove(pos))
        } else {
            None
        }
    }

    pub fn has_overlays(&self) -> bool {
        !self.overlays.is_empty()
    }

    pub fn push_toast(&mut self, text: impl Into<String>, action: Option<ToastAction>) -> u64 {
        self.next_toast_id += 1;
        let id = self.next_toast_id;
        self.toast_queue.push(ToastItem {
            id,
            text: text.into(),
            action,
        });
        id
    }

    pub fn dismiss_toast(&mut self, id: u64) {
        self.toast_queue.retain(|t| t.id != id);
    }

    pub fn apply_backend_event(&mut self, event: &BackendEvent, cx: &mut Context<Self>) {
        match event {
            BackendEvent::ThemeChanged(palette) => {
                self.apply_palette(palette.clone());
                cx.notify();
            }
            BackendEvent::FontChanged => {
                self.refresh_font(cx);
            }
            BackendEvent::WeatherChanged => {
                self.refresh_weather(cx);
            }
            BackendEvent::SystemTzChanged(_) | BackendEvent::UpdateNotice => {
                self.refresh_status(cx);
            }
            BackendEvent::SyncFinished { .. } => {
                self.syncing = false;
                self.sync_error = None;
                self.refresh_after_sync(cx);
            }
            BackendEvent::SyncFailed { message } => {
                self.syncing = false;
                self.sync_error = Some(message.clone());
                cx.notify();
            }
            BackendEvent::OpenDate(ymd) => {
                if let Some(ms) = parse_ymd_ms_in(ymd, &self.tz()) {
                    self.anchor_ms = ms;
                    self.load_active_view(cx);
                    cx.notify();
                }
            }
            BackendEvent::OpenEvent { id, start_ms, .. } => {
                let tz = self.tz();
                let day_ms = day_start_in(*start_ms, &tz);
                self.anchor_ms = day_ms;
                if !self.view.is_listable() {
                    self.view = View::Week;
                }
                self.keyboard_active = true;
                self.pending_keyboard_day = Some(day_ms);
                self.pending_event_move = None;
                self.pending_keyboard_event = Some((*id, *start_ms));
                self.keyboard_cursor = day_cursor(day_ms);
                self.load_active_view(cx);
                cx.notify();
            }
            BackendEvent::OpenTask { id } => {
                self.tasks_open = true;
                self.focus_task_id = Some(*id);
                self.refresh_tasks(cx);
                cx.notify();
            }
            BackendEvent::OpenFile(path) => {
                self.open_ics(path.clone(), cx);
            }
            BackendEvent::AppOpened => {
                if let Some(ref s) = self.settings {
                    let target = if s.default_view_follows_last {
                        View::from_default_view(s.last_view)
                    } else {
                        View::from_default_view(s.default_view)
                    };
                    self.switch_view(target);
                    self.load_active_view(cx);
                    cx.notify();
                }
            }
            BackendEvent::QuickAddRequested => {
                let now_ms = crate::now_ms();
                self.overlays
                    .retain(|o| !matches!(o, OverlayLayer::QuickEventModal { .. }));
                self.push_overlay(OverlayLayer::QuickEventModal {
                    now_ms,
                    anchor_day_ms: self.anchor_ms,
                });
                cx.notify();
            }
            BackendEvent::PreferencesRequested => {
                self.overlays
                    .retain(|o| !matches!(o, OverlayLayer::SettingsModal(_)));
                self.push_overlay(OverlayLayer::SettingsModal(SettingsTab::General));
                cx.notify();
            }
            BackendEvent::SyncRequested => {
                self.sync_now(None, cx);
            }
            BackendEvent::QuitRequested => {
                cx.quit();
            }
            _ => {}
        }
    }

    // --- Async BackendHandle command bridges (cx.spawn + Tokio oneshot) ---

    pub fn bootstrap(&mut self, cx: &mut Context<Self>) {
        self.refresh_settings(cx);
        self.refresh_status(cx);
        self.refresh_calendars(cx);
        self.refresh_tasks(cx);
        self.refresh_invites(cx);
        self.refresh_weather(cx);
        self.refresh_accounts(cx);
        self.refresh_palette(cx);
        self.refresh_font(cx);
        self.load_active_view(cx);
    }

    pub fn refresh_after_sync(&mut self, cx: &mut Context<Self>) {
        self.refresh_status(cx);
        self.refresh_calendars(cx);
        self.refresh_tasks(cx);
        self.refresh_invites(cx);
        self.load_active_view(cx);
    }

    pub fn load_active_view(&mut self, cx: &mut Context<Self>) {
        self.view_load_seq = self.view_load_seq.wrapping_add(1);
        let seq = self.view_load_seq;
        let Some(backend) = self.backend.clone() else {
            return;
        };
        let cp_pending = self.pending_queue.checkpoint();
        let cp_resp = self.pending_responses.checkpoint();
        let view = self.view;
        let anchor_ms = self.anchor_ms;
        let panned_week_start_ms = self.panned_week_start_ms();
        let month_visible_start_ms = self.month_visible_start_ms();
        let week_starts_today = self.week_starts_today;
        let week_view_days = self.week_view_days;
        let year_num = self.year_num;
        let big_year_num = self.big_year_num;
        let tz = self.tz();

        cx.spawn(async move |this, cx| {
            let res: Result<ViewLoadPayload, String> = backend
                .run(move |state| async move {
                    match view {
                        View::Day => {
                            let pad = Some(pad_for(1) as u8);
                            crate::get_day(&state, anchor_ms, pad)
                                .await
                                .map(ViewLoadPayload::Week)
                        }
                        View::Week => {
                            if week_starts_today {
                                let pad = Some(pad_for(week_view_days as usize) as u8);
                                crate::get_range(&state, panned_week_start_ms, week_view_days, pad)
                                    .await
                                    .map(ViewLoadPayload::Week)
                            } else {
                                let pad = Some(pad_for(7) as u8);
                                crate::get_week(&state, panned_week_start_ms, pad)
                                    .await
                                    .map(ViewLoadPayload::Week)
                            }
                        }
                        View::Month => {
                            const MONTH_PAD_WEEKS: i64 = 6;
                            let z = super::logic::format::zoned_at(anchor_ms, &tz);
                            let fetch_start =
                                step_days_in(month_visible_start_ms, -MONTH_PAD_WEEKS * 7, false, &tz);
                            let total_rows = 6 + (MONTH_PAD_WEEKS as usize) * 2;
                            crate::get_month_window(
                                &state,
                                fetch_start,
                                total_rows,
                                z.year() as i32,
                                z.month() as u32,
                            )
                            .await
                            .map(ViewLoadPayload::Month)
                        }
                        View::Year => {
                            let mut targets = Vec::with_capacity(3);
                            for offset in [-1, 0, 1] {
                                let y = (year_num + offset).clamp(YEAR_MIN, YEAR_MAX);
                                if !targets.contains(&y) {
                                    targets.push(y);
                                }
                            }
                            let mut years = Vec::with_capacity(targets.len());
                            for y in targets {
                                years.push(crate::get_year(&state, y).await?);
                            }
                            Ok(ViewLoadPayload::YearWindow {
                                center: year_num,
                                years,
                            })
                        }
                        View::BigYear => crate::get_big_year(&state, big_year_num)
                            .await
                            .map(ViewLoadPayload::BigYear),
                    }
                })
                .await;

            let _ = this.update(cx, |store, cx| {
                if store.apply_view_load_result(seq, cp_pending, cp_resp, res) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn apply_view_load_result(
        &mut self,
        seq: u64,
        cp_pending: u64,
        cp_resp: u64,
        res: Result<ViewLoadPayload, String>,
    ) -> bool {
        if self.view_load_seq != seq {
            return false;
        }
        match res {
            Ok(ViewLoadPayload::Week(w)) => {
                self.week = Some(w);
                self.error = None;
                self.pending_queue.reconcile(cp_pending);
                self.pending_responses.reconcile(cp_resp);
            }
            Ok(ViewLoadPayload::Month(m)) => {
                self.month = Some(m);
                self.error = None;
                self.pending_queue.reconcile(cp_pending);
                self.pending_responses.reconcile(cp_resp);
            }
            Ok(ViewLoadPayload::YearWindow { center, years }) => {
                for y in years {
                    self.year_cache.insert(y.year, y);
                }
                self.year_cache.retain(|&y, _| (y - center).abs() <= 3);
                self.year = self.year_cache.get(&center).cloned();
                self.error = None;
            }
            Ok(ViewLoadPayload::BigYear(by)) => {
                self.big_year = Some(by);
                self.error = None;
                self.pending_queue.reconcile(cp_pending);
                self.pending_responses.reconcile(cp_resp);
            }
            Err(e) => {
                self.error = Some(e);
            }
        }
        true
    }

    pub fn refresh_status(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = crate::get_status(&backend).await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(s) => store.status = Some(s),
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn refresh_calendars(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(|state| async move { crate::calendars::get_calendars(&state).await })
                .await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(c) => store.calendars = c,
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn refresh_tasks(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let (tasks_res, lists_res) = backend
                .run(|state| async move {
                    let t = crate::tasks::list_tasks(&state).await;
                    let l = crate::tasks::task_lists(&state).await;
                    (t, l)
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                if let Ok(tasks) = tasks_res {
                    store.tasks = tasks;
                }
                if let Ok(lists) = lists_res {
                    store.task_lists = lists;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn refresh_invites(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let (inv, dec, chg) = backend
                .run(|state| async move {
                    tokio::join!(
                        crate::invites::pending_invites(&state),
                        crate::invites::declined_guests(&state),
                        crate::invites::changed_meetings(&state),
                    )
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                if let Ok(v) = inv {
                    store.invites = v;
                }
                if let Ok(v) = dec {
                    store.declines = v;
                }
                if let Ok(v) = chg {
                    store.changes = v;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn refresh_weather(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(|state| async move { crate::weather::get_weather(&state).await })
                .await;
            let _ = this.update(cx, |store, cx| {
                if let Ok(report) = res {
                    store.weather = Some(report);
                }
                cx.notify();
            });
        })
        .detach();
    }

    #[cfg(feature = "test-support")]
    pub fn set_test_weather_8day(
        &mut self,
        base_date: jiff::civil::Date,
        fetched_at: i64,
        cx: &mut Context<Self>,
    ) {
        use crate::backend::weather::{DayWeather, LocationSource, WeatherReport};
        let days: Vec<DayWeather> = (0..8)
            .map(|i| DayWeather {
                date: base_date
                    .checked_add(jiff::Span::new().days(i))
                    .unwrap()
                    .to_string(),
                bucket: if i % 2 == 0 { "clear" } else { "rain" }.into(),
                tmax: 24.0 + f64::from(i),
                tmin: 14.0 + f64::from(i),
                rain_chance: Some(10),
                wind_max_kmh: Some(12.0),
                sunrise: Some("06:15".into()),
                sunset: Some("20:30".into()),
            })
            .collect();
        self.weather = Some(WeatherReport {
            days,
            place: Some("Sofia".into()),
            current: None,
            source: Some(LocationSource::Settings),
            fetched_at: Some(fetched_at),
        });
        cx.notify();
    }

    pub fn refresh_settings(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(|state| async move { crate::settings::get_settings(&state).await })
                .await;
            let _ = this.update(cx, |store, cx| {
                if let Ok(s) = res {
                    let prev_tz = store.effective_timezone.clone();
                    let prev_ws = store.week_start;
                    let prev_wst = store.week_starts_today;
                    let prev_days = store.week_view_days;
                    store.apply_settings_snapshot(s);
                    if store.effective_timezone != prev_tz
                        || store.week_start != prev_ws
                        || store.week_starts_today != prev_wst
                        || store.week_view_days != prev_days
                    {
                        store.load_active_view(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn refresh_accounts(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(|state| async move { crate::accounts::list_accounts(&state).await })
                .await;
            let _ = this.update(cx, |store, cx| {
                if let Ok(acc) = res {
                    store.accounts = acc;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn refresh_palette(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(|state| async move { crate::get_palette(&state).await })
                .await;
            let _ = this.update(cx, |store, cx| {
                if let Ok(p) = res {
                    store.apply_palette(p);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn refresh_font(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(|state| async move { crate::font::get_omarchy_font(&state).await })
                .await;
            let _ = this.update(cx, |store, cx| {
                if let Ok(font) = res {
                    store.omarchy_font = font;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn refresh_known_guests(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(|state| async move { crate::events::known_guests(&state).await })
                .await;
            let _ = this.update(cx, |store, cx| {
                if let Ok(guests) = res {
                    store.known_guests = guests;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn sync_now(&mut self, calendar_id: Option<i64>, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        self.syncing = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let b = backend.clone();
            let res = backend
                .run(move |_| async move { crate::sync_now(&b, calendar_id).await })
                .await;
            let _ = this.update(cx, |store, cx| {
                store.syncing = false;
                match res {
                    Ok(_) => {
                        store.sync_error = None;
                        store.refresh_after_sync(cx);
                    }
                    Err(e) => {
                        store.sync_error = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn sign_in(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        let attempt = self.sign_in_attempt.clone();
        self.signing_in = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move { crate::sign_in(&attempt, &state).await })
                .await;
            let _ = this.update(cx, |store, cx| {
                store.signing_in = false;
                match res {
                    Ok(email) => {
                        store.push_toast(format!("Signed in as {email}"), None);
                        store.refresh_accounts(cx);
                        store.refresh_calendars(cx);
                        store.sync_now(None, cx);
                    }
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn cancel_sign_in(&self) {
        crate::cancel_sign_in(&self.sign_in_attempt);
    }

    pub fn sign_out(&mut self, account_id: i64, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move { crate::accounts::sign_out(&state, account_id).await })
                .await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(accounts) => {
                        store.accounts = accounts;
                        store.refresh_after_sync(cx);
                    }
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn connect_caldav(
        &mut self,
        kind: String,
        server_url: Option<String>,
        email: String,
        username: Option<String>,
        password: String,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.backend.clone() else { return };
        self.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::caldav_account::connect_caldav(
                        &state, kind, server_url, email, username, password,
                    )
                    .await
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                store.busy = false;
                match res {
                    Ok(email) => {
                        store.push_toast(format!("Connected {email}"), None);
                        store.refresh_accounts(cx);
                        store.refresh_calendars(cx);
                        store.sync_now(None, cx);
                    }
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn subscribe_webcal(
        &mut self,
        url: String,
        name: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.backend.clone() else { return };
        self.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::webcal_subscription::subscribe_webcal(&state, url, name).await
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                store.busy = false;
                match res {
                    Ok(cal_id) => {
                        store.refresh_accounts(cx);
                        store.refresh_calendars(cx);
                        store.sync_now(Some(cal_id), cx);
                    }
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn commit_create_event(
        &mut self,
        result: EventFormResult,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.backend.clone() else { return };
        let tz = self.tz();
        let temp_id = self.pending_queue.next_unsaved_id();
        let change = create_change_in(&result, &self.calendars, temp_id, &tz);
        let token = self.pending_queue.hold(change.clone());
        self.pending_queue.commit(token, change);
        self.write_error = None;
        self.reopen_draft = None;

        let cal_id = result.calendar_id;
        let send_updates = result.notify.as_str().to_string();
        let draft_backup = result.value.clone();
        let wire_res = result.fields.into_wire();

        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = match wire_res {
                Ok(wire) => {
                    backend
                        .run(move |state| async move {
                            crate::events::create_event(&state, cal_id, wire, send_updates).await
                        })
                        .await
                }
                Err(e) => Err(e),
            };
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(_) => {
                        store.pending_queue.mark_saved(token, true);
                        store.load_active_view(cx);
                        store.sync_now(Some(cal_id), cx);
                    }
                    Err(err) if landed_but_not_stored(&err) => {
                        store.pending_queue.mark_saved(token, false);
                        store.healing = Some(err.clone());
                        store.write_error = Some(err);
                        store.sync_now(Some(cal_id), cx);
                    }
                    Err(err) => {
                        store.pending_queue.remove(token);
                        store.reopen_draft = Some(draft_backup);
                        store.write_error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn commit_update_event(
        &mut self,
        id: i64,
        occurrence_start_ms: i64,
        was_all_day: bool,
        is_recurring: bool,
        orig_calendar_id: Option<i64>,
        orig_end_ms: i64,
        result: EventFormResult,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.backend.clone() else { return };
        let tz = self.tz();
        let req = super::logic::eventform::EditRequest {
            id,
            occurrence_start_ms,
            was_all_day,
            is_recurring,
            calendar_id: orig_calendar_id,
        };
        let change = edit_change_in(req, &result, &self.calendars, &tz);
        let token = self.pending_queue.hold(change.clone());
        self.pending_queue.commit(token, change);
        self.write_error = None;

        let scope_str = result.scope.as_str().to_string();
        let send_updates = result.notify.as_str().to_string();
        let target_cal = result.calendar_id;
        let cal_for_sync = orig_calendar_id.unwrap_or(target_cal);
        let wire_res = result.fields.into_wire();

        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = match wire_res {
                Ok(wire) => {
                    backend
                        .run(move |state| async move {
                            crate::events::update_event(
                                &state,
                                id,
                                scope_str,
                                occurrence_start_ms,
                                wire,
                                send_updates,
                                Some(target_cal),
                            )
                            .await
                        })
                        .await
                }
                Err(e) => Err(e),
            };
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(detail) => {
                        let stored = store_holds_shift(
                            occurrence_start_ms,
                            orig_end_ms,
                            detail.start_ms,
                            detail.end_ms,
                        );
                        store.pending_queue.mark_saved(token, stored);
                        if stored {
                            store.load_active_view(cx);
                        }
                        store.sync_now(Some(cal_for_sync), cx);
                    }
                    Err(err) if landed_but_not_stored(&err) => {
                        store.pending_queue.mark_saved(token, false);
                        store.healing = Some(err.clone());
                        store.write_error = Some(err);
                        store.sync_now(Some(cal_for_sync), cx);
                    }
                    Err(err) => {
                        store.pending_queue.remove(token);
                        store.write_error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn commit_delete_event(
        &mut self,
        id: i64,
        occurrence_start_ms: i64,
        scope: Scope,
        calendar_id: i64,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.backend.clone() else { return };
        let change = PendingChange::Delete {
            id,
            occurrence_start_ms,
            scope,
        };
        let token = self.pending_queue.hold(change.clone());
        self.pending_queue.commit(token, change);
        self.write_error = None;
        let scope_str = scope.as_str().to_string();

        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::events::delete_event_cmd(&state, id, scope_str, occurrence_start_ms)
                        .await
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(()) => {
                        store.pending_queue.mark_saved(token, false);
                        store.load_active_view(cx);
                        store.sync_now(Some(calendar_id), cx);
                    }
                    Err(err) => {
                        store.pending_queue.remove(token);
                        store.write_error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn commit_move_event(
        &mut self,
        detail: &EventDetail,
        occurrence_start_ms: i64,
        occurrence_end_ms: i64,
        new_start_ms: i64,
        new_end_ms: i64,
        scope: Scope,
        notify: SendUpdates,
        cx: &mut Context<Self>,
    ) {
        let tz = self.tz();
        let Ok(mut val) =
            super::logic::eventform::value_from_detail_in(detail, occurrence_start_ms, occurrence_end_ms, &tz)
        else {
            return;
        };
        let initial = val.clone();
        if detail.is_all_day {
            val.date = super::logic::eventform::date_of_in(new_start_ms, &tz);
            val.end_date = super::logic::eventform::date_of_in(new_end_ms - 1, &tz);
        } else {
            val.date = super::logic::eventform::date_of_in(new_start_ms, &tz);
            val.end_date = super::logic::eventform::date_of_in(new_end_ms, &tz);
            val.start = super::logic::eventform::time_of_in(new_start_ms, &tz);
            val.end = super::logic::eventform::time_of_in(new_end_ms, &tz);
            val.source_start_ms = Some(new_start_ms);
            val.source_end_ms = Some(new_end_ms);
        }
        let fields = super::logic::eventform::to_event_input_in(&val, &initial, &self.effective_timezone, &tz);
        let result = EventFormResult {
            calendar_id: detail.calendar_id,
            scope,
            fields,
            value: val,
            notify,
        };
        self.commit_update_event(
            detail.id,
            occurrence_start_ms,
            detail.is_all_day,
            detail.is_recurring,
            Some(detail.calendar_id),
            occurrence_end_ms,
            result,
            cx,
        );
    }

    pub fn respond_to_event(
        &mut self,
        id: i64,
        response: RsvpAnswer,
        scope: RsvpScope,
        occurrence_start_ms: i64,
        title: String,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.backend.clone() else { return };
        let Some(seq) = self
            .pending_responses
            .enqueue(id, response, scope, occurrence_start_ms)
        else {
            return;
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::events::respond_to_event(
                        &state,
                        id,
                        response.as_str().to_string(),
                        scope.as_str().to_string(),
                        occurrence_start_ms,
                    )
                    .await
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(_) => {
                        store.pending_responses.mark_saved(seq);
                        store.refresh_invites(cx);
                        store.load_active_view(cx);
                    }
                    Err(e) => {
                        store.pending_responses.mark_failed(seq, &title, &e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn hide_event(&mut self, event_id: i64, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move { crate::hidden::hide_event(&state, event_id).await })
                .await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(Some(key)) => {
                        store.refresh_invites(cx);
                        store.load_active_view(cx);
                        store.push_toast(
                            format!("Event hidden ({})", key.gid),
                            None,
                        );
                    }
                    Ok(None) => {}
                    Err(e) => store.write_error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn unhide_event(&mut self, calendar_id: i64, gid: String, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::hidden::unhide_event(&state, calendar_id, gid).await
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(()) => store.load_active_view(cx),
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn run_search(&mut self, query: String, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        self.search_seq += 1;
        let seq = self.search_seq;
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move { crate::search::search(&state, query).await })
                .await;
            let _ = this.update(cx, |store, cx| {
                if store.search_seq == seq {
                    if let Ok(results) = res {
                        store.last_search_results = Some(results);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn fetch_done_tasks(
        &mut self,
        query: String,
        before_ms: Option<i64>,
        offset: usize,
        limit: usize,
        on_done: impl FnOnce(&mut Self, Result<DonePage, String>, &mut Context<Self>) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::tasks::search_done_tasks(&state, query, before_ms, offset, limit).await
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                on_done(store, res, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn set_task_completed(&mut self, id: i64, on: bool, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::tasks::set_task_completed(&state, id, on).await
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(tasks) => store.tasks = tasks,
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn set_task_status(&mut self, id: i64, status: String, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::tasks::set_task_status(&state, id, status).await
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(tasks) => store.tasks = tasks,
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn create_task(
        &mut self,
        calendar_id: i64,
        summary: String,
        due_ms: Option<i64>,
        due_all_day: Option<bool>,
        priority: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::tasks::create_task(&state, calendar_id, summary, due_ms, due_all_day, priority)
                        .await
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(tasks) => store.tasks = tasks,
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_task(
        &mut self,
        id: i64,
        summary: String,
        due_ms: Option<i64>,
        due_all_day: bool,
        notes: Option<String>,
        calendar_id: Option<i64>,
        priority: i64,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::tasks::update_task(
                        &state,
                        id,
                        summary,
                        due_ms,
                        due_all_day,
                        notes,
                        calendar_id,
                        priority,
                    )
                    .await
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(tasks) => store.tasks = tasks,
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn delete_task(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move { crate::tasks::delete_task_cmd(&state, id).await })
                .await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(tasks) => store.tasks = tasks,
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn create_local_task_list(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(|state| async move { crate::tasks::create_local_task_list(&state).await })
                .await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(lists) => store.task_lists = lists,
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn create_task_list(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move { crate::tasks::create_task_list(&state, name).await })
                .await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(lists) => store.task_lists = lists,
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn rename_task_list(&mut self, id: i64, name: String, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::tasks::rename_task_list(&state, id, name).await
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(lists) => store.task_lists = lists,
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn delete_task_list(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move { crate::tasks::delete_task_list(&state, id).await })
                .await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(lists) => {
                        store.task_lists = lists;
                        store.refresh_tasks(cx);
                    }
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn set_setting(&mut self, setting: Setting, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        let is_font = matches!(setting, Setting::UseOmarchyFont(_));
        cx.spawn(async move |this, cx| {
            let b = backend.clone();
            let res = backend
                .run(move |_| async move { crate::settings::set_setting(&b, setting).await })
                .await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(s) => {
                        store.apply_settings_snapshot(s);
                        if is_font {
                            store.refresh_font(cx);
                        }
                        store.load_active_view(cx);
                    }
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn set_weather_location(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let b = backend.clone();
            let res = backend
                .run(move |_| async move { crate::weather::set_weather_location(&b, name).await })
                .await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(s) => {
                        store.apply_settings_snapshot(s);
                        store.refresh_weather(cx);
                    }
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn set_display_timezone(&mut self, tz: Option<String>, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let b = backend.clone();
            let res = backend
                .run(move |_| async move { crate::settings::set_display_timezone(&b, tz).await })
                .await;
            let _ = this.update(cx, |store, cx| {
                if let Err(e) = res {
                    store.error = Some(e);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn set_calendar_selected(&mut self, id: i64, on: bool, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::calendars::set_calendar_selected(&state, id, on).await
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(()) => {
                        store.refresh_calendars(cx);
                        store.load_active_view(cx);
                    }
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn set_calendars_shown(&mut self, ids: Vec<i64>, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::calendars::set_calendars_shown(&state, ids).await
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(()) => {
                        store.refresh_calendars(cx);
                        store.load_active_view(cx);
                    }
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn set_calendar_color(
        &mut self,
        id: i64,
        hex: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::calendars::set_calendar_color(&state, id, hex).await
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(()) => {
                        store.refresh_calendars(cx);
                        store.load_active_view(cx);
                    }
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn set_calendar_sync(&mut self, id: i64, on: bool, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::calendars::set_calendar_sync(&state, id, on).await
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(_) => {
                        store.refresh_calendars(cx);
                        if on {
                            store.sync_now(Some(id), cx);
                        } else {
                            store.load_active_view(cx);
                        }
                    }
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn set_calendar_label(
        &mut self,
        id: i64,
        label: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = crate::calendars::set_calendar_label(&backend, id, label).await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(()) => store.refresh_calendars(cx),
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn add_google_calendar(
        &mut self,
        account_id: i64,
        address: String,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::calendars::add_google_calendar(&state, account_id, address).await
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(cal_id) => {
                        store.refresh_calendars(cx);
                        store.sync_now(Some(cal_id), cx);
                    }
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_ics(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let p = path.clone();
            let res = backend
                .run(move |state| async move {
                    crate::proposal::read_ics_proposal(&state, p).await
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(Some(prop)) => store.push_overlay(OverlayLayer::ProposalPanel(prop)),
                    Ok(None) => store.push_overlay(OverlayLayer::ImportPanel { path }),
                    Err(e) => store.write_error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    #[allow(dead_code)]
    pub(crate) fn plan_ics_import(
        &mut self,
        calendar_id: i64,
        path: String,
        on_plan: impl FnOnce(&mut Self, Result<Vec<Planned>, String>, &mut Context<Self>) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::import::plan_ics_import(&state, calendar_id, path).await
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                on_plan(store, res, cx);
                cx.notify();
            });
        })
        .detach();
    }

    #[allow(dead_code)]
    pub(crate) fn run_ics_import(
        &mut self,
        calendar_id: i64,
        path: String,
        on_done: impl FnOnce(&mut Self, Result<ImportReport, String>, &mut Context<Self>) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::import::run_ics_import(&state, calendar_id, path).await
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                on_done(store, res, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn export_event(&mut self, id: i64, start_ms: i64, end_ms: i64, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = crate::export::export_event(cx, &backend, id, start_ms, end_ms).await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(Some(path)) => {
                        store.push_toast(format!("Exported to {path}"), None);
                    }
                    Ok(None) => {}
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn search_places(
        &mut self,
        query: String,
        on_done: impl FnOnce(&mut Self, Result<Vec<PlaceHit>, String>, &mut Context<Self>) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move { crate::geocode::search_places(&state, query).await })
                .await;
            let _ = this.update(cx, |store, cx| {
                on_done(store, res, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_conference(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move { crate::commands::open_conference(&state, id).await })
                .await;
            let _ = this.update(cx, |store, cx| {
                if let Err(e) = res {
                    store.error = Some(e);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn open_location(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move { crate::commands::open_location(&state, id).await })
                .await;
            let _ = this.update(cx, |store, cx| {
                if let Err(e) = res {
                    store.error = Some(e);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn open_link(&mut self, url: String) {
        if let Err(e) = crate::commands::open_link(url) {
            self.error = Some(e);
        }
    }

    pub fn open_event_link(&mut self, id: i64, start_ms: i64, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::event_link::open_event_link(&state, id, start_ms).await
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                if let Err(e) = res {
                    store.error = Some(e);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn restart_app(&self) {
        if let Some(ref backend) = self.backend {
            crate::settings::restart_app(backend);
        }
    }

    pub fn check_for_update(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = crate::update::check_for_update(&backend).await;
            let _ = this.update(cx, |store, cx| {
                match res {
                    Ok(notice) => {
                        if let Some(ref mut st) = store.status {
                            st.update = notice;
                        }
                    }
                    Err(e) => store.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn install_update(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else { return };
        cx.spawn(async move |this, cx| {
            let res = crate::update::install_update(&backend).await;
            let _ = this.update(cx, |store, cx| {
                if let Err(e) = res {
                    store.error = Some(e);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

fn day_start_in(ms: i64, tz: &TimeZone) -> i64 {
    super::logic::format::zoned_at(ms, tz)
        .date()
        .at(0, 0, 0, 0)
        .to_zoned(tz.clone())
        .map_or(ms, |z| z.timestamp().as_millisecond())
}

fn parse_ymd_ms_in(ymd: &str, tz: &TimeZone) -> Option<i64> {
    let d = ymd.trim().parse::<jiff::civil::Date>().ok()?;
    Some(
        d.at(0, 0, 0, 0)
            .to_zoned(tz.clone())
            .ok()?
            .timestamp()
            .as_millisecond(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::theme::Appearance;

    fn test_store() -> CalendarStore {
        let p = Palette::named(Appearance::DaylightDark).unwrap();
        let now = jiff::civil::date(2026, 9, 7)
            .at(10, 0, 0, 0)
            .to_zoned(TimeZone::UTC)
            .unwrap()
            .timestamp()
            .as_millisecond();
        CalendarStore::new(p, "UTC".into(), None, now)
    }

    #[test]
    fn modal_escape_stack_pops_strict_highest_priority_layer() {
        let mut s = test_store();
        s.push_overlay(OverlayLayer::HamburgerMenu);
        s.push_overlay(OverlayLayer::SettingsModal(SettingsTab::General));
        s.push_overlay(OverlayLayer::QuickEventModal {
            now_ms: 0,
            anchor_day_ms: 0,
        });
        assert!(matches!(
            s.pop_top_overlay(),
            Some(OverlayLayer::QuickEventModal { .. })
        ));
        assert!(matches!(
            s.pop_top_overlay(),
            Some(OverlayLayer::SettingsModal(_))
        ));
        assert!(matches!(
            s.pop_top_overlay(),
            Some(OverlayLayer::HamburgerMenu)
        ));
        assert!(s.pop_top_overlay().is_none());
    }

    #[test]
    fn view_anchor_year_and_filmstrip_invariants() {
        let mut s = test_store();
        let aug_15 = jiff::civil::date(2025, 8, 15)
            .at(0, 0, 0, 0)
            .to_zoned(TimeZone::UTC)
            .unwrap()
            .timestamp()
            .as_millisecond();
        s.anchor_ms = aug_15;
        s.switch_view(View::Month);
        assert_eq!(s.anchor_ms, aug_15);

        // Entering Year re-seeds year_num from anchor_ms, big_year_num stays independent
        s.switch_view(View::Year);
        assert_eq!(s.year_num, 2025);
        assert_eq!(s.big_year_num, 2026);
        assert!(!s.toggle_filmstrip());

        s.switch_view(View::Day);
        assert!(s.toggle_filmstrip());
        assert!(s.filmstrip_mode);

        // Today resets anchor_ms, week_pan_days, and increments reveal_now_request
        s.week_pan_days = 3;
        let now = jiff::civil::date(2026, 9, 8)
            .at(14, 0, 0, 0)
            .to_zoned(TimeZone::UTC)
            .unwrap()
            .timestamp()
            .as_millisecond();
        s.go_today(now);
        assert_eq!(s.week_pan_days, 0);
        assert_eq!(s.reveal_now_request, 1);
    }

    #[test]
    fn pending_response_queue_deduplicates_and_reconciles() {
        let mut q = PendingResponseQueue::default();
        let s1 = q.enqueue(10, RsvpAnswer::Accepted, RsvpScope::This, 5000);
        assert_eq!(s1, Some(1));
        assert_eq!(q.enqueue(10, RsvpAnswer::Accepted, RsvpScope::This, 5000), None);
        assert_eq!(q.pending_count(), 1);
        assert_eq!(q.pending_response(10, 5000), Some(RsvpAnswer::Accepted));

        let s2 = q.enqueue(10, RsvpAnswer::Declined, RsvpScope::This, 5000).unwrap();
        assert_eq!(s2, 2);
        q.mark_failed(s1.unwrap(), "Standup", "timeout");
        assert_eq!(q.failures().len(), 1);
        q.mark_saved(s2);
        assert!(q.failures().is_empty());
        let cp = q.checkpoint();
        q.reconcile(cp);
        assert_eq!(q.pending_count(), 0);
    }

    #[test]
    fn stale_view_load_responses_are_discarded() {
        let mut s = test_store();
        let day_seq = s.view_load_seq;

        // Superseded by switch_view / go_today / pan_view
        s.switch_view(View::Month);
        assert!(s.view_load_seq > day_seq);
        let month_seq = s.view_load_seq;
        s.go_today(1_700_000_000_000);
        assert!(s.view_load_seq > month_seq);
        let today_seq = s.view_load_seq;
        s.pan_view(7);
        assert!(s.view_load_seq > today_seq);
        s.switch_view(View::Week);
        let week_seq = s.view_load_seq;

        let stale_day_payload = WeekPayload {
            days: Vec::new(),
            all_day: Vec::new(),
            all_day_events: Vec::new(),
            overflow: Vec::new(),
        };
        assert!(!s.apply_view_load_result(
            day_seq,
            0,
            0,
            Ok(ViewLoadPayload::Week(stale_day_payload.clone())),
        ));
        assert!(s.week.is_none());

        assert!(!s.apply_view_load_result(today_seq, 0, 0, Err("stale failure".into())));
        assert!(s.error.is_none());

        assert!(s.apply_view_load_result(
            week_seq,
            0,
            0,
            Ok(ViewLoadPayload::Week(stale_day_payload)),
        ));
        assert!(s.week.is_some());
    }
}

#[cfg(all(test, feature = "test-support"))]
mod gpui_store_tests {
    use super::*;
    use gpui::AppContext;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[gpui::test]
    fn calendar_store_entity_handles_backend_events(cx: &mut gpui::TestAppContext) {
        let dark = Palette::named(crate::theme::Appearance::DaylightDark).unwrap();
        let store = cx.new(|_cx| CalendarStore::new(dark, "UTC".into(), None, 1_700_000_000_000));
        let notifications = Arc::new(AtomicUsize::new(0));
        let n_obs = notifications.clone();
        cx.update(|app| {
            app.observe(&store, move |_, _| {
                n_obs.fetch_add(1, Ordering::SeqCst);
            })
            .detach();
        });

        store.update(cx, |s, cx| {
            let light = Palette::named(crate::theme::Appearance::Daylight).unwrap();
            s.apply_backend_event(&BackendEvent::ThemeChanged(light.clone()), cx);
            assert_eq!(s.palette, light);
            assert!(!s.tokens.is_dark);

            s.apply_backend_event(&BackendEvent::QuickAddRequested, cx);
            assert!(matches!(
                s.topmost_overlay(),
                Some(OverlayLayer::QuickEventModal { .. })
            ));

            s.apply_backend_event(&BackendEvent::OpenTask { id: 42 }, cx);
            assert!(s.tasks_open);
            assert_eq!(s.focus_task_id, Some(42));

            s.apply_backend_event(
                &BackendEvent::SyncFailed {
                    message: "offline".into(),
                },
                cx,
            );
            assert!(!s.syncing);
            assert_eq!(s.sync_error.as_deref(), Some("offline"));
        });
        cx.run_until_parked();
        assert_eq!(notifications.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn backend_handle_executes_store_queries_on_tokio() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let pool = rt.block_on(omacal_store::connect_memory()).unwrap();
        let (backend, _rx) = BackendHandle::for_test(pool, rt.handle().clone());
        let (tasks, lists) = rt.block_on(backend.run(|state| async move {
            let t = crate::tasks::list_tasks(&state).await;
            let l = crate::tasks::task_lists(&state).await;
            (t, l)
        }));
        assert!(tasks.is_ok());
        assert!(lists.is_ok());
    }
}
