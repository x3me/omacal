//! The preferences the settings modal edits, and the two commands behind it.
//!
//! Everything here lives in the same `settings` key/value table `sync_loop`
//! and `status` already use — one table, string values, read with a parse and
//! a fallback. That is deliberate rather than lazy: a typed column per
//! preference means a migration per preference, and these are a handful of
//! scalars that a hand-edited row must never be able to crash the app with.

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::AppState;

const SYNC_INTERVAL_KEY: &str = "sync_interval_ms";
const NOTIFICATIONS_KEY: &str = "notifications_enabled";
const TASK_NOTIFICATIONS_KEY: &str = "task_notifications_enabled";
const KEEP_REMINDERS_KEY: &str = "keep_reminders_on_screen";
const LIST_MODE_KEY: &str = "list_mode";
const SHOW_DATE_KEY: &str = "show_date";
const HOUR_HEIGHT_KEY: &str = "hour_height";
const TASKS_WIDTH_KEY: &str = "tasks_width";
/// Pixels per hour in Day and Week when nobody has zoomed: the grid's own
/// 70 (see `WeekGrid.svelte`'s `.col`), and what an unusable stored value
/// falls back to.
pub const HOUR_HEIGHT_DEFAULT: i64 = 70;
/// The reach of the zoom. 30 puts a whole day in a laptop pane with the
/// hour labels still a line apart; 160 is six hours to a tall pane. Mirrored
/// in `ui/src/lib/zoom.ts`, which clamps the gesture before it ever asks —
/// this pair is the floor and ceiling the row is held to regardless.
/// The tasks sidebar's width in pixels, and the bounds a drag is held to
/// (#130). 288 is what the panel shipped as. The floor is a task's own line
/// — a checkbox, a title worth reading and the date chip — and the ceiling
/// keeps the calendar the larger half on a laptop pane.
pub const TASKS_WIDTH_DEFAULT: i64 = 288;
pub const TASKS_WIDTH_MIN: i64 = 220;
pub const TASKS_WIDTH_MAX: i64 = 560;

pub const HOUR_HEIGHT_MIN: i64 = 48;
pub const HOUR_HEIGHT_MAX: i64 = 160;
const FALLBACK_KEY: &str = "fallback_reminder_minutes";
const DEFAULT_CALENDAR_KEY: &str = omacal_store::DEFAULT_CALENDAR_KEY;
const DEFAULT_EVENT_DURATION_KEY: &str = "default_event_duration_minutes";
const INTERFACE_SCALE_KEY: &str = "interface_scale_percent";
/// The interface scale's range, in percent. Below three quarters the grid's
/// hour labels stop being readable; above double, a laptop screen holds
/// less than a day.
pub const INTERFACE_SCALE_MIN: u32 = 75;
pub const INTERFACE_SCALE_MAX: u32 = 200;
const INACTIVE_BACKGROUND_TRANSPARENCY_KEY: &str = "inactive_background_transparency";
const BACKGROUND_TRANSPARENCY_KEY: &str = "background_transparency";
const EVENT_TRANSPARENCY_KEY: &str = "event_transparency";
const EVENT_CORNER_STYLE_KEY: &str = "event_corner_style";
const APPEARANCE_TRANSPARENCY_SEMANTICS_KEY: &str = "appearance_transparency_semantics";
const ABSOLUTE_TRANSPARENCY_SEMANTICS: &str = "absolute-v1";
/// Omarchy's `default-opacity` rule blends every window a little — 98.5%
/// focused, 96% unfocused — this one included, and did before these controls
/// existed. On Omarchy the ranges start here, so an install that never
/// touched them looks as it always did. The compositor's share stays on top:
/// the app edits nobody's Hyprland rules (running-on-omarchy.md shows the
/// opt-out).
pub const DEFAULT_APPEARANCE_TRANSPARENCY: u8 = 4;

/// The transparency a fresh install starts at: the Omarchy baseline where
/// Omarchy blended the window already, opaque anywhere else.
///
/// No other desktop ever blended the window, so a 4 there would be a change
/// nobody asked for — and on X11 without a compositor a transparent region
/// is not blended at all but drawn black. `omarchy` is the theme directory's
/// existence, the same fact the palette reads (`theme::omarchy_theme_dir`),
/// passed in rather than read here so a test can tell both stories on one
/// host.
pub(crate) fn appearance_baseline(omarchy: bool) -> u8 {
    if omarchy {
        DEFAULT_APPEARANCE_TRANSPARENCY
    } else {
        0
    }
}
const TIME_FORMAT_KEY: &str = "time_format";
const DEFAULT_VIEW_KEY: &str = "default_view";
const TASK_SORT_KEY: &str = "task_sort";
const DEFAULT_VIEW_FOLLOWS_LAST_KEY: &str = "default_view_follows_last";
const LAST_VIEW_KEY: &str = "last_view";
const WEEK_START_KEY: &str = "week_start";
const WEEK_STARTS_TODAY_KEY: &str = "week_starts_today";
const SHOW_WEEK_NUMBERS_KEY: &str = "show_week_numbers";
const WEEK_VIEW_DAYS_KEY: &str = "week_view_days";
const HIDE_WEEKENDS_KEY: &str = "hide_weekends";
const TRAY_ICON_KEY: &str = "tray_icon";
const TRAY_ICON_WHITE_KEY: &str = "tray_icon_white";
const QUIT_ON_CLOSE_KEY: &str = "quit_on_close";
const AUTOSTART_KEY: &str = "autostart";
/// "1" once the user has answered how OmaCal starts at login (migration 0018).
const AUTOSTART_ASKED_KEY: &str = "autostart_asked";
const WEATHER_KEY: &str = "weather_enabled";
const PHOTON_PLACES_KEY: &str = "photon_places";
const UPDATE_CHECK_KEY: &str = "update_check";
const APPEARANCE_KEY: &str = "appearance";
/// The themes `Auto` wears in the system's light and dark mode
/// ([`crate::theme::AutoPair`]); absent is Daylight and Daylight Dark.
const AUTO_LIGHT_THEME_KEY: &str = "appearance_auto_light";
const AUTO_DARK_THEME_KEY: &str = "appearance_auto_dark";
const USE_OMARCHY_FONT_KEY: &str = "use_omarchy_font";
const WINDOW_FRAME_KEY: &str = "window_frame";
const LOCATION_CLICK_KEY: &str = "location_click";
pub(crate) const TEMPERATURE_UNIT_KEY: &str = "temperature_unit";
const DISPLAY_TZ_KEY: &str = "display_timezone";
const SECOND_TZ_KEY: &str = "second_timezone";
pub(crate) const MENUBAR_DATE_FORMAT_KEY: &str = "menubar_date_format";
pub(crate) const MENUBAR_DATE_CUSTOM_KEY: &str = "menubar_date_custom";
pub(crate) const MENUBAR_LABEL_FORMAT_KEY: &str = "menubar_label_format";
pub(crate) const MENUBAR_DAY_VIEW_KEY: &str = "menubar_day_view";
pub(crate) const MENUBAR_LABEL_KEY: &str = "menubar_label";
pub(crate) const MENUBAR_JOIN_MINUTES_KEY: &str = "menubar_join_minutes";
const MENUBAR_LABEL_HOURS_KEY: &str = "menubar_label_hours";
/// How far ahead the bar's label may name the next meeting (#167): a day
/// unless chosen, and only these spans. Two weeks is all the feed carries.
pub(crate) const DEFAULT_LABEL_HOURS: u32 = 24;
const LABEL_HOURS: [u32; 7] = [1, 4, 12, 24, 72, 168, 336];
pub(crate) const MENUBAR_EARLIER_KEY: &str = "menubar_earlier";
pub(crate) const MENUBAR_TOMORROW_KEY: &str = "menubar_tomorrow";
pub(crate) const MENUBAR_DAYS_AHEAD_KEY: &str = "menubar_days_ahead";
/// The quiet titles (#216): a JSON array of the titles as typed. Folded where
/// they are used (`omacal_core::quiet`), never on the way in, so the form
/// shows back exactly what was entered.
const QUIET_TITLES_KEY: &str = "quiet_titles";
const QUIET_MATCH_KEY: &str = "quiet_match";
/// Where the list applies. On unless switched off: a title somebody listed is
/// one they asked to stop hearing about.
const QUIET_MENUBAR_KEY: &str = "quiet_menubar";
const QUIET_REMINDERS_KEY: &str = "quiet_reminders";
/// A list for blocks and holds, not a filter language: past these the form is
/// being used for something it was not made for.
pub(crate) const QUIET_TITLES_MAX: usize = 50;
pub(crate) const QUIET_TITLE_MAX_CHARS: usize = 200;
pub(crate) const QUIET_TOO_MANY: &str = "Keep to 50 quiet titles or fewer.";
pub(crate) const QUIET_BLANK: &str = "A quiet title cannot be blank.";
pub(crate) const QUIET_TOO_LONG: &str = "Keep each quiet title to 200 characters or fewer.";
pub(crate) const DATE_FORMAT_KEY: &str = "date_format";
pub(crate) const VISIBLE_HOURS_KEY: &str = "visible_hours";
const VISIBLE_HOURS_FIT_KEY: &str = "visible_hours_fit";
pub(crate) const COMBINE_IDENTICAL_EVENTS_KEY: &str = "combine_identical_events";
/// Whether meetings the user declined are drawn (struck through) or left out.
const SHOW_DECLINED_EVENTS_KEY: &str = "show_declined_events";
/// The saved calendar groups, one JSON array (see [`CalendarGroup`]).
const CALENDAR_GROUPS_KEY: &str = omacal_store::CALENDAR_GROUPS_KEY;
pub(crate) use omacal_store::history::{
    HISTORY_SPAN_KEY, HISTORY_SPANS, DEFAULT_HISTORY_MONTHS,
};
pub(crate) use omacal_store::history::history_window;
#[cfg(test)]
pub(crate) use omacal_store::history::SPAN_6_MONTHS;

/// The boot fast-path beside the database: `main()` must export `TZ` before
/// GTK and the webview initialise — both capture the zone at process start —
/// and at that moment there is no Tauri handle to resolve the data dir with,
/// let alone an async pool. So the setter writes the zone to this one-line
/// sidecar too, and `apply_display_tz_early` (lib.rs) reads it with plain
/// std::fs. The database row stays the source of truth for the settings UI;
/// `setup` re-syncs the sidecar from it on every launch, so a divergence
/// (a crash between the two writes) heals itself one restart later.
pub(crate) const DISPLAY_TZ_SIDECAR: &str = "display-tz";

/// Writes (or removes, for "system default") the sidecar. Split out and
/// handed a directory so a test can drive it against a tempdir.
pub(crate) fn write_tz_sidecar(dir: &std::path::Path, tz: Option<&str>) -> std::io::Result<()> {
    let path = dir.join(DISPLAY_TZ_SIDECAR);
    match tz {
        Some(tz) => std::fs::write(path, tz),
        None => match std::fs::remove_file(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        },
    }
}

/// Whether a clock is drawn as `13:30` or as `1:30 PM`.
///
/// An enum rather than the `String` the table actually holds, so the only two
/// values that exist are the two the app can draw. That is what lets
/// [`Setting::TimeFormat`] take this type directly and skip a refusal path
/// entirely: a third value cannot be sent, so there is no user-facing error
/// to name, pin with a test and allowlist in `errors.rs` for a case the
/// select element makes unreachable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeFormat {
    #[serde(rename = "24h")]
    H24,
    #[serde(rename = "12h")]
    H12,
}

impl TimeFormat {
    /// The stored spelling. The same strings the wire uses, so a row read by
    /// eye in `sqlite3` says what the settings modal says.
    fn as_str(self) -> &'static str {
        match self {
            TimeFormat::H24 => "24h",
            TimeFormat::H12 => "12h",
        }
    }
}

/// Which of the five view-switcher slots OmaCal opens on.
///
/// An enum for [`TimeFormat`]'s reason: the set is closed and mirrors the
/// switcher's own five buttons exactly, so [`Setting::DefaultView`] needs no
/// refusal path — a sixth value cannot be sent.
/// How the Tasks pane orders the rows *within* a group: by due date (the
/// order the pane has always used) or by priority. Closed set, so
/// [`Setting::TaskSort`] needs no refusal path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskSort {
    #[serde(rename = "date")]
    Date,
    #[serde(rename = "priority")]
    Priority,
}

impl TaskSort {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            TaskSort::Date => "date",
            TaskSort::Priority => "priority",
        }
    }
}

/// Absent, garbage or a future spelling lands on the order every install
/// already has: by date.
fn parse_task_sort(stored: Option<&str>) -> TaskSort {
    match stored {
        Some("priority") => TaskSort::Priority,
        _ => TaskSort::Date,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DefaultView {
    #[serde(rename = "day")]
    Day,
    #[serde(rename = "week")]
    Week,
    #[serde(rename = "month")]
    Month,
    #[serde(rename = "year")]
    Year,
    #[serde(rename = "bigyear")]
    BigYear,
}

impl DefaultView {
    /// The stored spelling, which is also the wire spelling — the switcher's
    /// own `View` union in `views.ts`.
    fn as_str(self) -> &'static str {
        match self {
            DefaultView::Day => "day",
            DefaultView::Week => "week",
            DefaultView::Month => "month",
            DefaultView::Year => "year",
            DefaultView::BigYear => "bigyear",
        }
    }
}

/// [`AppSettings::default_view`] and [`AppSettings::last_view`]'s shared
/// fallback: absent, garbage, or a spelling only a future version writes
/// lands on Week rather than an error.
fn parse_default_view(stored: Option<&str>) -> DefaultView {
    match stored {
        Some("day") => DefaultView::Day,
        Some("month") => DefaultView::Month,
        Some("year") => DefaultView::Year,
        Some("bigyear") => DefaultView::BigYear,
        _ => DefaultView::Week,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DateFormat { Locale, Mdy, Dmy, Iso, LongMdy, LongDmy }
impl DateFormat {
    fn as_str(self) -> &'static str { match self {
        Self::Locale => "locale", Self::Mdy => "mdy", Self::Dmy => "dmy",
        Self::Iso => "iso", Self::LongMdy => "long-mdy", Self::LongDmy => "long-dmy",
    } }
    pub fn display(self, date: jiff::civil::Date) -> String {
        match self {
            Self::Mdy => date.strftime("%m/%d/%Y").to_string(),
            Self::Dmy => date.strftime("%d/%m/%Y").to_string(),
            Self::Iso => date.to_string(),
            Self::LongDmy => format!("{} {} {}", date.day(), date.strftime("%b"), date.year()),
            _ => format!("{} {}, {}", date.strftime("%b"), date.day(), date.year()),
        }
    }
}

/// Whether a temperature is drawn as `22°` or `72°` — Celsius or Fahrenheit.
///
/// [`TimeFormat`]'s reason, twice over: the set is closed, so [`Setting::TemperatureUnit`]
/// needs no refusal path, and `weather::DayWeather` carries unrounded Celsius
/// so this side can round once, in whichever unit this names, rather than
/// rounding at fetch and converting a rounded number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TemperatureUnit {
    #[serde(rename = "celsius")]
    Celsius,
    #[serde(rename = "fahrenheit")]
    Fahrenheit,
}

impl TemperatureUnit {
    /// The stored spelling. The same strings the wire uses, so a row read by
    /// eye in `sqlite3` says what the settings modal says.
    fn as_str(self) -> &'static str {
        match self {
            TemperatureUnit::Celsius => "celsius",
            TemperatureUnit::Fahrenheit => "fahrenheit",
        }
    }
}

/// The corner treatment shared by every event shape in the calendar.
///
/// The UI presents exactly these two values. Keeping the choice typed here
/// also makes a hand-written invoke unable to store a spelling no renderer
/// understands; an unrecognised database row still falls back to `Rounded`
/// in [`read_settings`] for forwards compatibility and safe hand-editing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventCornerStyle {
    #[serde(rename = "rounded")]
    Rounded,
    #[serde(rename = "square")]
    Square,
}

impl EventCornerStyle {
    fn as_str(self) -> &'static str {
        match self {
            EventCornerStyle::Rounded => "rounded",
            EventCornerStyle::Square => "square",
        }
    }
}

/// Whether the window draws a title bar (issue #36).
///
/// Three states for [`StartOnLogin`]'s reason: there are three answers
/// people want. `Auto` is the one every install had before the setting
/// existed, now spelled out — no frame where a tiling compositor already
/// closes and moves the window for you, a frame everywhere else. The two
/// others are for the person whose desktop the rule gets wrong.
///
/// The frame was switched off for Hyprland, where a GTK headerbar only
/// repeats what SUPER+W and SUPER+drag do and costs a bar's height of
/// calendar. That reasoning was then applied, silently, to every Linux
/// desktop — and on GNOME or KDE it left a window with nothing to grab and
/// no close button. The bug behind the issue was not the frameless look but
/// that there was no second answer, which is [`crate::theme::Appearance`]'s
/// story again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowFrame {
    Auto,
    Shown,
    Hidden,
}

impl WindowFrame {
    /// The stored spelling — the wire's, for [`TemperatureUnit::as_str`]'s
    /// reason.
    fn as_str(self) -> &'static str {
        match self {
            WindowFrame::Auto => "auto",
            WindowFrame::Shown => "shown",
            WindowFrame::Hidden => "hidden",
        }
    }
}

/// What clicking an event's location in its popover does (`crate::maps`).
///
/// It used to copy the location, and nothing else, so finding where a meeting
/// was meant copying an address out of the calendar and pasting it into a
/// map. Opening the map is the default now, the way the desktop does it best:
/// a map window of its own on Omarchy, where OmaCal can float one over the
/// calendar, and the desktop's default map everywhere else. Copying is still
/// a choice here; Ctrl+C on the focused location still copies it whatever
/// this says, and the location's right-click menu offers both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LocationClick {
    MapWindow,
    MapApp,
    Copy,
}

impl LocationClick {
    /// The stored spelling — the wire's, for [`TemperatureUnit::as_str`]'s
    /// reason.
    fn as_str(self) -> &'static str {
        match self {
            LocationClick::MapWindow => "map-window",
            LocationClick::MapApp => "map-app",
            LocationClick::Copy => "copy",
        }
    }
}

/// Whether the window should carry a frame, given the choice and whether a
/// tiling compositor is running the desktop. The decision, kept apart from
/// the two things that feed it (the row, the environment) so it can be
/// tested as a table — `tray::hide_instead_of_closing`'s split, and
/// `lib.rs`'s `setup` and [`apply_window_frame`] do the OS half.
pub(crate) fn decorated(choice: WindowFrame, tiled: bool) -> bool {
    match choice {
        WindowFrame::Shown => true,
        WindowFrame::Hidden => false,
        WindowFrame::Auto => !tiled,
    }
}

/// Whether this process is running under Hyprland — the one compositor the
/// frameless default was made for and verified on. Hyprland exports its
/// instance signature to every client it starts, and nothing else sets it.
/// Other tiling compositors are not detected on purpose: an install there
/// keeps a frame by default and has the setting, rather than inheriting a
/// guess made for a different desktop.
pub(crate) fn on_hyprland() -> bool {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|v| !v.is_empty())
}

/// What a login should do about omacal.
///
/// Three states rather than a switch, because there are three answers people
/// actually want and only two of them are the same question. `Open` is the
/// calendar you want on screen at the start of the day; `Background` is the
/// one that should be *available* — reminders firing, the bar widget fed —
/// without a window nobody asked for appearing every session.
///
/// An enum for [`TimeFormat`]'s reason: the set is closed, so the setter
/// needs no refusal path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartOnLogin {
    #[serde(rename = "off")]
    Off,
    #[serde(rename = "open")]
    Open,
    #[serde(rename = "background")]
    Background,
}

impl StartOnLogin {
    /// The stored spelling, which is also the wire spelling.
    fn as_str(self) -> &'static str {
        match self {
            StartOnLogin::Off => "off",
            StartOnLogin::Open => "open",
            StartOnLogin::Background => "background",
        }
    }

    /// Whether a launch entry should exist at all.
    pub(crate) fn registers(self) -> bool {
        !matches!(self, StartOnLogin::Off)
    }

    /// Whether a launch *from that entry* should put a window on screen.
    ///
    /// Only ever asked about a login launch — a manual one opens the window
    /// whatever this says, which is the whole reason the entry carries a flag
    /// rather than this being read as "always start hidden". See
    /// [`crate::tray::opens_window`].
    pub(crate) fn opens_window(self) -> bool {
        !matches!(self, StartOnLogin::Background)
    }
}

/// The day a week begins on.
///
/// Three, not seven, and they are Google Calendar's own three — this is a
/// Google Calendar client, and a week starting on a Wednesday is a preference
/// no calendar this one syncs with can express. An enum for the same reason
/// [`TimeFormat`] is one: the set is closed, so [`Setting::WeekStart`] needs no
/// refusal path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WeekStart {
    #[serde(rename = "monday")]
    Monday,
    #[serde(rename = "sunday")]
    Sunday,
    #[serde(rename = "saturday")]
    Saturday,
}

impl WeekStart {
    /// The stored spelling, which is also the wire spelling.
    fn as_str(self) -> &'static str {
        match self {
            WeekStart::Monday => "monday",
            WeekStart::Sunday => "sunday",
            WeekStart::Saturday => "saturday",
        }
    }

    /// This day as jiff's own weekday, for the grid anchors that walk
    /// backwards to it.
    pub(crate) fn weekday(self) -> jiff::civil::Weekday {
        use jiff::civil::Weekday;
        match self {
            WeekStart::Monday => Weekday::Monday,
            WeekStart::Sunday => Weekday::Sunday,
            WeekStart::Saturday => Weekday::Saturday,
        }
    }

    /// How many blank cells precede a month whose 1st falls on `first` — the
    /// month grid's `lead_blanks`.
    ///
    /// Monday-zero throughout rather than jiff's two offset helpers chosen per
    /// variant: one origin, one subtraction, and the modulo does the wrapping.
    /// Mixing the two origins is how this arithmetic goes wrong.
    pub(crate) fn lead_blanks(self, first: jiff::civil::Weekday) -> usize {
        let day = first.to_monday_zero_offset() as usize;
        let start = self.weekday().to_monday_zero_offset() as usize;
        (day + 7 - start) % 7
    }

    /// Whether the column at `index` in a week-aligned row is a weekend day.
    ///
    /// Read off the *index*, never off the date the column carries — the
    /// property Big Year's 28-day rows exist to guarantee (see
    /// `every_row_puts_its_weekends_in_the_same_columns`). Note that only a
    /// Monday start puts Saturday and Sunday next to each other; the other two
    /// split the pair to the ends of the row, exactly as they do in every
    /// month grid those readers have ever used.
    ///
    /// Used by the Rust suite rather than by the app: the shading itself is
    /// drawn in the browser, from `weekstart.ts`'s own copy of this rule. That
    /// is exactly why this exists — `the_ribbons_weekend_stripes_stay_straight_under_every_start`
    /// asserts the two agree against real dates, so the copy cannot drift.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn is_weekend_column(self, index: usize) -> bool {
        use jiff::civil::Weekday;
        let start = self.weekday().to_monday_zero_offset() as usize;
        let weekday = (start + index) % 7;
        weekday == Weekday::Saturday.to_monday_zero_offset() as usize
            || weekday == Weekday::Sunday.to_monday_zero_offset() as usize
    }
}

/// What the General and Notifications tabs show.
///
/// `sync_interval_ms` is reported as **stored**, not as clamped. The clamp in
/// [`crate::sync_loop::interval_ms`] is a defence against a row somebody
/// edited by hand with `sqlite3` — which the platform guides documented as the
/// only way to change this until now — and reporting the clamped value here
/// would make the form silently disagree with the database it is editing.
/// How finished events show in the agenda popups: folded into one line
/// ("3 earlier today", opened on click) or not at all. Not "expanded": the
/// fold is what keeps what has happened from pushing what is next down, and
/// one click is the cost of the rare "did I miss something".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MenubarEarlier { Folded, Off }

impl MenubarEarlier {
    pub(crate) fn as_str(self) -> &'static str { match self { Self::Folded => "folded", Self::Off => "off" } }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
/// How finished events show in the agenda popups: folded into one line
/// ("3 earlier today", opened on click) or not at all. Not "expanded": the
/// fold is what keeps what has happened from pushing what is next down, and
/// one click is the cost of the rare "did I miss something".
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub sync_interval_ms: i64,
    pub notifications_enabled: bool,
    /// Whether a task with a time announces itself when it comes due (#137).
    /// Its own switch, not the events one: somebody may want meeting
    /// reminders and no task nagging, or the other way round.
    pub task_notifications_enabled: bool,
    /// Whether reminders and task announcements stay on screen until
    /// dismissed (#150). Off by default, `notify::Notification::sticky`'s
    /// reasoning: a reminder is about a moment, and for most people one that
    /// lingers past it is a nag. For the person away from the desk, or on the
    /// other monitor, eight seconds is a missed meeting.
    pub keep_reminders_on_screen: bool,
    /// The floor, published rather than duplicated in the UI. The form has to
    /// say what the minimum is in order to refuse a smaller one with a reason,
    /// and a second copy of the number in TypeScript is one that drifts.
    pub min_sync_interval_ms: i64,
    /// How far back events are kept, in months. One of [`HISTORY_SPANS`]:
    /// 6, 24 (two years), 60 (five years), or 0 for everything back to 1900.
    /// Ahead is a year either way. Absent reads as two years; an install
    /// that already has a calendar keeps six (migration 0020).
    pub history_span: i64,
    /// Whether Day, Week and Month draw as a list rather than a grid — the
    /// filmstrip toggle (filmstrip spec §4).
    ///
    /// Here rather than in a table of its own because it is a preference and
    /// belongs beside the others, and because the alternative — remembering it
    /// only for the session — cannot survive the restart the spec asks it to.
    /// No tab in the settings modal shows it: the control that sets it is the
    /// `▦`/`☰` beside the view switcher, and a second control for the same
    /// value in a modal would be a second place for it to disagree.
    pub list_mode: bool,
    pub combine_identical_events: bool,
    /// Whether a meeting the user declined is drawn, struck through, or left
    /// out of the views. Off until turned on: on Google a guest cannot take
    /// somebody else's meeting off their calendar, only decline it, so
    /// "Remove from my calendar" is a decline, and it removes nothing unless
    /// declined meetings stay out of sight (2026-11-23).
    pub show_declined_events: bool,
    /// Whether the surfaces that can show today's date do (2026-09-04):
    /// the tray icon, which *becomes* the date because a tray host draws
    /// icons and nothing else, and the Omarchy bar widget, which reads it
    /// from the feed. One switch for both, because they are one idea; the
    /// widget can still opt out on its own side. Off by default: the mark
    /// is what says which app it is at a glance.
    pub show_date: bool,
    pub menubar_day_view: bool,
    pub menubar_label: bool,
    pub menubar_join_minutes: u32,
    /// How far ahead the label names the next meeting, in hours (#167). A
    /// meeting you are in, or can already join, is named regardless.
    pub menubar_label_hours: u32,
    /// The three choices the agenda popups (Omarchy widget, macOS menu bar)
    /// leave to the user — see `Timeline.agendaSections`, which both surfaces
    /// share. Today is always shown in full and is not a choice.
    pub menubar_earlier: MenubarEarlier,
    pub menubar_tomorrow: bool,
    /// Further days after tomorrow, 0–6. Zero is the default: a bar glance
    /// is not a planner, and the whole-week horizon the popups showed from
    /// v3.3.0 was the Week view's day count leaking through, not a choice.
    pub menubar_days_ahead: u32,
    /// Event titles to keep out of the menu bar and the reminders (#216): a
    /// block such as "Unavailable" that has to stay on its calendar, busy, so
    /// nobody books the hour, but that should neither be named as the next
    /// meeting nor remind anybody of anything.
    ///
    /// `quiet_menubar` covers the label and the popups together (the Omarchy
    /// widget, the macOS menu bar and the tray all read `upcoming::current`),
    /// because a label and a popup that disagreed would be harder to explain
    /// than they are worth; `quiet_reminders` is the notify loop's. The
    /// calendar views and search never consult the list, and `omacal agenda`
    /// marks matches (`Row::quiet`) rather than dropping them, so an agent
    /// asked "when am I free?" still sees the hour as taken.
    pub quiet_titles: Vec<String>,
    pub quiet_match: omacal_core::quiet::QuietMatch,
    pub quiet_menubar: bool,
    pub quiet_reminders: bool,
    /// Pixels per hour in Day and Week (2026-09-03): what a pinch,
    /// Ctrl+scroll or Ctrl+=/- left the grid at. Here for `list_mode`'s
    /// reason — a zoom that lasted one session would be redone every
    /// morning — and, like it, shown by no tab in the modal: the gesture is
    /// the control. Held to [`HOUR_HEIGHT_MIN`]..=[`HOUR_HEIGHT_MAX`] on
    /// write; a stored value outside it, or not a number, reads as
    /// [`HOUR_HEIGHT_DEFAULT`].
    pub hour_height: i64,
    /// How wide the tasks sidebar is (#130), for `hour_height`'s reason: a
    /// width dragged once should not be dragged again every morning, and the
    /// edge is the control, so no tab in the modal shows it. Held to
    /// [`TASKS_WIDTH_MIN`]..=[`TASKS_WIDTH_MAX`] on write; a stored value
    /// outside it, or not a number, reads as [`TASKS_WIDTH_DEFAULT`].
    pub tasks_width: i64,
    /// Minutes-before for the fallback reminders (fallback spec §3): what
    /// fires for a timed event that follows its calendar's defaults when the
    /// calendar has none. Minutes alone, because the fallback is popup by
    /// construction — omacal never sends email, so a method field here could
    /// only ever hold one value.
    pub fallback_reminder_minutes: Vec<i64>,
    /// The calendar a new event lands on unless the user picks another, or
    /// `None` for "the primary, else the first writable" — the rule that
    /// existed before this setting did. **Stored unvalidated on purpose**: a
    /// valid id goes stale the moment its calendar is removed or loses write
    /// access, so the use-site guard (`offerableCalendarId`, which replaces
    /// an id a create cannot land on) has to exist regardless — and a
    /// write-time check would only duplicate it with a second rule to drift.
    pub default_calendar_id: Option<i64>,
    /// Minutes a new timed event lasts when the user names only its start.
    /// Sixty preserves the existing behavior for installs without this row.
    pub default_event_duration_minutes: u32,
    /// The whole interface's size, in percent (#138): the webview's own zoom,
    /// so text, controls and the grid scale together. For a screen whose
    /// scaling does not reach the app — WSL does not pass Windows' 150% to
    /// Linux programs — and for anyone who wants it larger or smaller. 100
    /// for installs without the row.
    pub interface_scale_percent: u32,
    /// Calendar-canvas transparency in tenths of a percent, capped at 50. Zero is opaque;
    /// the default is [`appearance_baseline`]: Omarchy's former whole-window
    /// blend there, opaque anywhere else.
    pub background_transparency: f64,
    /// Falls back to the active value for existing installations.
    pub inactive_background_transparency: f64,
    /// Event-fill transparency in tenths of a percent, capped at 25. Text,
    /// colour spines, outlines and controls stay fully painted throughout.
    pub event_transparency: f64,
    /// Rounded preserves the shapes omacal shipped with; square removes the
    /// corner radius from every event representation, not from other UI.
    pub event_corner_style: EventCornerStyle,
    /// Whether the window can be seen through at all. The Linux window has a
    /// transparent backing store (`tauri.linux.conf.json`); the macOS one
    /// does not, since that needs Tauri's private-API feature, which this
    /// app does not enable. Where this is false the background slider would
    /// move nothing, so the modal leaves it out — `window_frame`'s `None` is
    /// the precedent: the platform reaches the form as a fact about the
    /// window, never as an OS name.
    pub transparent_window: bool,
    /// Whether the system tray icon is shown. **On by default** — the tray is
    /// where Quit lives, and an app that hides its only quit affordance on a
    /// fresh install has made a decision nobody asked it to. Turning it off
    /// is for setups where something else carries the tray's three actions —
    /// the Omarchy 4 bar widget being the case this was built for, driving
    /// the app over the single-instance flags (`--sync-now`, `--quit`).
    pub tray_icon: bool,
    /// Whether the tray icon is one colour instead of the mark's own (#300):
    /// white on Linux, date included, and on macOS whatever the menu bar's
    /// other icons are. Off by default, for [`Self::show_date`]'s reason.
    pub tray_icon_white: bool,
    /// Which palette the app wears: the desktop's, or one of omacal's own
    /// themes. **`Auto` by default**: the Omarchy theme if there is one, as
    /// omacal has always done, and otherwise the theme chosen for the side
    /// the system's light-or-dark is on (`auto_light_theme`,
    /// `auto_dark_theme`).
    ///
    /// The setting exists because that otherwise used to be a dead end:
    /// omacal had no theme of its own, so every desktop that is not Omarchy
    /// got dark and had no way to ask for anything else (issue #30).
    pub appearance: crate::theme::Appearance,
    /// What `Auto` wears while the system is in light mode, and in dark
    /// mode, on a desktop with no Omarchy theme. Read through
    /// [`auto_pair`], so a stale row comes back as that side's default, a
    /// plain Light or Dark as its successor, and the form never shows a
    /// choice the app is not wearing.
    pub auto_light_theme: crate::theme::Appearance,
    pub auto_dark_theme: crate::theme::Appearance,
    /// Whether the interface is drawn in the Omarchy font, the monospace
    /// family `omarchy font set` chose (#179), which `crate::font` reads.
    /// **Off by default**: Omarchy's fonts are monospace, and those are
    /// wider, so an event title in a narrow block cuts off sooner, which not
    /// everyone will want. The form offers it on Omarchy only, and anywhere
    /// else it changes nothing.
    pub use_omarchy_font: bool,
    /// Whether the window draws a title bar, or `None` where the choice is
    /// not omacal's to make — macOS, whose `titleBarStyle: "Overlay"` puts
    /// the traffic lights over the content, and where hiding them would
    /// leave no way to close the window. The modal shows the row only when
    /// there is an answer, so the platform stays a fact of the backend
    /// rather than something the form has to know (issue #36).
    pub window_frame: Option<WindowFrame>,
    /// What clicking an event's location does. Absent, it is a map window on
    /// Omarchy and the default map elsewhere ([`parse_location_click`]).
    pub location_click: LocationClick,
    /// Whether closing the window quits omacal instead of hiding it.
    ///
    /// **Off by default, and it stays a setting rather than becoming the
    /// behaviour**: reminders only fire while the process runs, so quitting
    /// on close is the user choosing to give them up until the app is opened
    /// again. §2.6 turned that down as a default for exactly that reason and
    /// nothing here reverses it — what changed (issue #26, 2026-08-31) is
    /// that "the window is closed, therefore I am done with it" is a
    /// legitimate way to want a desktop app to behave, and refusing it
    /// outright left people with a process they could only end from a tray
    /// icon they may also have turned off.
    pub quit_on_close: bool,
    /// What a login does about omacal. **`Open` by default**, for §2.6's
    /// reason: a reminder can only fire while the process is running, so an
    /// app that waits to be opened is an app whose notifications silently do
    /// not arrive — and defaulting to `Off` would do that to every existing
    /// install at once, on upgrade.
    ///
    /// The setting exists because until now there was no way *out*. Startup
    /// registered the launch entry unconditionally on every run, so deleting
    /// `~/.config/autostart/omacal.desktop` (or the macOS LaunchAgent) got it
    /// written straight back the next time the app opened — the app
    /// overruling the user's own system configuration, which is the part
    /// issue #22 is really about.
    ///
    /// `Background` is the second half of the same complaint, asked
    /// separately (2026-08-31): what people want at login is the calendar
    /// *available*, not a window in their face. It is a third state rather
    /// than a second switch because "do not start" and "start without a
    /// window" are answers to one question.
    pub start_on_login: StartOnLogin,
    /// Whether the user has answered how OmaCal starts at login, from the
    /// first-run card or from Settings (2026-10-08). Until they have, the app
    /// asks once: users objected to a login entry nobody agreed to.
    pub start_on_login_asked: bool,
    /// Whether the day headers carry the forecast — an icon and the high,
    /// from the same sources the Omarchy bar widget reads (`weather.rs`).
    /// On by default: the data is decoration and the cost is one keyless
    /// Open-Meteo call every three hours — but it *is* the one network
    /// destination beyond the calendar providers, which is why the off
    /// switch exists and the settings hint names where the data comes from.
    pub weather_enabled: bool,
    /// The place set for the forecast in Settings (#117), as the geocoder
    /// named it, or `None` for "the bar's setting, else the connection".
    pub weather_location: Option<String>,
    /// Whether the Location field asks Photon (OpenStreetMap) for place
    /// suggestions. **Off by default**: the query leaves the machine, and
    /// Photon's public server asks for light personal use. History
    /// suggestions stay on regardless — they never leave the machine.
    pub photon_places: bool,
    /// Whether the daily check for a newer release runs (it asks GitHub's
    /// public release listing, which sees the version and the IP address).
    /// See [`update_check_default`] for why it starts off inside Flatpak.
    pub update_check: bool,
    /// Whether the day headers' forecast high is drawn in Celsius or
    /// Fahrenheit — Celsius by default, so no installed copy changes under
    /// its user. Read by the same components as `weather_enabled` guards,
    /// and only meaningful while that toggle is on.
    pub temperature_unit: TemperatureUnit,
    /// Whether times are drawn as `13:30` or `1:30 PM`, everywhere the app
    /// prints one — event blocks, the filmstrip, the popover and the Week and
    /// Day hour gutter, which follows deliberately: a 12-hour reader given a
    /// 24-hour ruler has to convert in their head at exactly the moment the
    /// ruler exists to save them from it.
    pub time_format: TimeFormat,
    pub date_format: DateFormat,
    /// Which desktop this build is running on, so the settings copy can name
    /// it. Read-only: a fact about the host, never a stored preference.
    pub desktop: String,
    /// Which of the five view-switcher slots OmaCal opens on, when
    /// [`Self::default_view_follows_last`] is off. **Week by default** — the
    /// view every existing install already opens to; this setting only
    /// makes the choice visible and changeable rather than changing what a
    /// fresh install does.
    pub default_view: DefaultView,
    /// Whether OmaCal ignores `default_view` and opens on
    /// [`Self::last_view`] instead — `week_starts_today`'s shape for
    /// `week_start`: a flag beside the fixed choice rather than a sixth
    /// `DefaultView` variant, which would let `last_view` itself name "last".
    pub default_view_follows_last: bool,
    /// The view the switcher was most recently on, tracked on every switch
    /// regardless of `default_view_follows_last`, so turning that mode on
    /// opens on a real memory rather than a blank one. Week until anything
    /// has been recorded.
    pub last_view: DefaultView,
    /// How the Tasks pane orders rows within a group. Date until chosen.
    pub task_sort: TaskSort,
    pub menubar_date_format: String,
    pub menubar_date_custom: String,
    pub menubar_label_format: String,
    /// The day a week begins on, honoured by the Week grid's own anchor, the
    /// month grid's leading blanks, the Year view's twelve small grids, and
    /// Big Year's 392-day ribbon. When `week_starts_today` is on, this still
    /// aligns the three calendar-shaped views; it is preserved so switching
    /// back from the rolling Week view restores the user's last fixed day.
    pub week_start: WeekStart,
    /// Whether Week view is a rolling range whose first column is the current
    /// day instead of a calendar-aligned week. This deliberately does not
    /// change Month, Year or Big Year: "today" is not a stable weekday those
    /// grids can align rows to.
    pub week_starts_today: bool,
    /// Show ISO week numbers in Week, Month and Year. Off until selected.
    pub show_week_numbers: bool,
    /// Total columns in the rolling Week view, including today. Only 3, 5 and
    /// 7 are written; an absent or hand-edited value falls back to 7.
    pub week_view_days: u8,
    pub visible_start_hour: u8,
    pub visible_end_hour: u8,
    /// Whether Day and Week draw the whole day and size the visible hours to
    /// fill the window, the rest a scroll away, rather than leaving the rest
    /// out. The menu bar's day view keeps the plain range either way.
    pub visible_hours_fit: bool,
    /// Whether Saturday and Sunday columns are dropped from Week and Day
    /// view. Month, Year and Big Year are unaffected, for `week_starts_today`'s
    /// reason: those grids need every weekday to keep their rows aligned.
    pub hide_weekends: bool,
    /// The IANA zone every time in the app is read in, or `None` for the
    /// system's. Applied by exporting `TZ` before the webview starts — the
    /// one mechanism that keeps the browser, Rust, notifications and the
    /// widget feed coherent without threading a zone through every date
    /// computation — which is also why changing it restarts the app: both
    /// the JS engine and libc capture the zone at process start and offer
    /// no runtime swap.
    pub display_timezone: Option<String>,
    /// The zone the app is **actually** running in — [`Self::display_timezone`]
    /// when one is set, the machine's otherwise — named by jiff rather than
    /// by the webview, and frozen at launch (see
    /// `crate::freeze_effective_timezone`).
    ///
    /// It exists because ICU and the IANA database disagree about aliases:
    /// WebKit resolves `Europe/Kyiv` to `Europe/Kiev`, so a UI that took the
    /// name from `Intl` labelled the grid with a spelling the picker never
    /// offered and stamped it on every event it wrote (#140). The picker,
    /// the validator and this field all answer from the one database.
    pub effective_timezone: String,
    /// A second zone shown *beside* times for convenience, or `None` for off
    /// — Google Calendar's own feature, for the reader who lives in one zone
    /// and meets in another. Display only, and that is the whole contract:
    /// events are stored, laid out, edited and fired in the display zone
    /// above, and this one never touches a write. Which is also why changing
    /// it does **not** restart the app the way `display_timezone` does — no
    /// process-level `TZ` is involved; the webview converts at render time
    /// from the IANA name itself.
    pub second_timezone: Option<String>,
    /// The saved calendar groups, in the order the switcher lists them (and so
    /// the order ⌘1–⌘9 count in). Which one is *active* is not stored: it is
    /// whichever group's calendars are exactly the ones shown right now, worked
    /// out in the UI, so toggling a calendar by hand can never leave a stale
    /// "active" mark behind. Empty for installs without the row.
    pub calendar_groups: Vec<CalendarGroup>,
}

/// A named, saved choice of which calendars are **shown** — the `selected`
/// flag, not `sync_enabled`. Applying one is a display change only; nothing
/// stops syncing and nothing reaches Google. Ids that no longer name a
/// calendar the picker can toggle (`sync_enabled`) are left in place and
/// ignored when a group is applied or compared, rather than pruned on every
/// calendar removal. That keeps a calendar's place in a group across sync off
/// and on, which keeps its id; it does not survive removing an account and
/// connecting it again, which mints new ids — a group left with none of its
/// calendars is refused when applied, and wants updating or deleting.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarGroup {
    pub name: String,
    pub calendar_ids: Vec<i64>,
}

/// More than this and the switcher is a list nobody scans, and ⌘1–⌘9 reach
/// only nine anyway. A bound so a hand-written invoke cannot grow the row
/// without limit, not a number anyone should meet.
const MAX_CALENDAR_GROUPS: usize = 50;
const MAX_CALENDAR_GROUP_NAME: usize = 60;

/// The stored groups, or none when the row is absent or is not what
/// [`validate_calendar_groups`] would have written — a hand-edited row must
/// land on "no groups", not on a broken switcher.
fn parse_calendar_groups(stored: Option<&str>) -> Vec<CalendarGroup> {
    stored
        .and_then(|v| serde_json::from_str(v).ok())
        .unwrap_or_default()
}

/// Trims names, refuses the ones the switcher could not tell apart, and drops
/// repeated ids. Returns what to store, so the row only ever holds the
/// normalised form.
fn validate_calendar_groups(groups: &[CalendarGroup]) -> Result<Vec<CalendarGroup>, String> {
    if groups.len() > MAX_CALENDAR_GROUPS {
        return Err(format!("You can keep up to {MAX_CALENDAR_GROUPS} calendar groups."));
    }
    let mut out: Vec<CalendarGroup> = Vec::with_capacity(groups.len());
    for g in groups {
        let name = g.name.trim();
        if name.is_empty() {
            return Err("A calendar group needs a name.".into());
        }
        if name.chars().count() > MAX_CALENDAR_GROUP_NAME {
            return Err(format!("A group name can be up to {MAX_CALENDAR_GROUP_NAME} characters."));
        }
        if out.iter().any(|o| o.name.to_lowercase() == name.to_lowercase()) {
            return Err("Two calendar groups cannot share a name.".into());
        }
        let mut ids = g.calendar_ids.clone();
        ids.sort_unstable();
        ids.dedup();
        out.push(CalendarGroup { name: name.to_string(), calendar_ids: ids });
    }
    Ok(out)
}

pub(crate) async fn read(pool: &SqlitePool, key: &str) -> Option<String> {
    sqlx::query_scalar("SELECT value FROM settings WHERE key = ?1")
        .bind(key)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
}

pub(crate) async fn write(pool: &SqlitePool, key: &str, value: &str) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
    )
    .bind(key)
    .bind(value)
    .execute(pool)
    .await?;
    Ok(())
}

async fn read_all(pool: &SqlitePool) -> std::collections::HashMap<String, String> {
    use sqlx::Row;
    sqlx::query("SELECT key, value FROM settings")
        .fetch_all(pool)
        .await
        .map(|rows| {
            rows.into_iter()
                .map(|r| (r.get::<String, _>(0), r.get::<String, _>(1)))
                .collect()
        })
        .unwrap_or_default()
}

/// Reads one percentage under either side of the one-time semantics change,
/// against the desktop's `baseline` ([`appearance_baseline`]).
///
/// Legacy values were extra transparency multiplied after the compositor's
/// blend. Preserve their effective alpha with
/// `baseline + round(legacy * (100 - baseline) / 100)`, which off Omarchy is
/// the value itself. New rows are already absolute. Garbage on either side
/// lands on the baseline, never on an extreme.
fn appearance_transparency(stored: Option<&str>, absolute: bool, baseline: u8) -> u8 {
    let fallback = if absolute { baseline } else { 0 };
    let value = stored
        .and_then(|v| v.parse::<u8>().ok())
        .filter(|&percent| percent <= 100)
        .unwrap_or(fallback);
    if absolute {
        value
    } else {
        let remaining = 100_u16 - u16::from(baseline);
        baseline + ((u16::from(value) * remaining + 50) / 100) as u8
    }
}

fn surface_percentage(value: f64, cap: f64) -> f64 {
    (value.min(cap) * 10.0).round() / 10.0
}

fn read_surface(stored: Option<&str>, absolute: bool, baseline: u8, cap: f64) -> f64 {
    if !absolute { return surface_percentage(appearance_transparency(stored, false, baseline) as f64, cap); }
    let value = stored.and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite() && (0.0..=100.0).contains(v))
        .unwrap_or(baseline as f64);
    surface_percentage(value, cap)
}

/// The settings as stored, with defaults for anything absent.
///
/// Absent is the ordinary case on a fresh install and is not an error:
/// nothing writes these until the user opens the modal.
pub async fn read_settings(pool: &SqlitePool) -> AppSettings {
    let baseline = appearance_baseline(crate::theme::omarchy_theme_dir().is_some());
    read_settings_with(pool, baseline).await
}

/// [`read_settings`] with the appearance baseline supplied, so a test can
/// tell the Omarchy story and the other one on whichever host runs it.
pub(crate) async fn read_settings_with(pool: &SqlitePool, baseline: u8) -> AppSettings {
    let stored = read_all(pool).await;
    settings_from_map(&stored, baseline)
}

fn settings_from_map(
    stored: &std::collections::HashMap<String, String>,
    baseline: u8,
) -> AppSettings {
    let get = |key: &str| stored.get(key).map(String::as_str);
    let (visible_start_hour, visible_end_hour) = parse_visible_hours(get(VISIBLE_HOURS_KEY));
    let auto = crate::theme::AutoPair::from_stored(
        get(AUTO_LIGHT_THEME_KEY),
        get(AUTO_DARK_THEME_KEY),
    );
    let absolute_transparency =
        get(APPEARANCE_TRANSPARENCY_SEMANTICS_KEY) == Some(ABSOLUTE_TRANSPARENCY_SEMANTICS);
    let background_transparency = read_surface(
        get(BACKGROUND_TRANSPARENCY_KEY), absolute_transparency, baseline, 50.0,
    );
    AppSettings {
        sync_interval_ms: get(SYNC_INTERVAL_KEY)
            .and_then(|v| v.parse().ok())
            .unwrap_or(crate::sync_loop::DEFAULT_INTERVAL_MS),
        // **Reminders are on unless somebody turned them off.** The opposite
        // default would mean a fresh install silently firing nothing, which
        // looks exactly like the notification transport being broken — and on
        // macOS, where it may genuinely be, the two would be indistinguishable.
        notifications_enabled: get(NOTIFICATIONS_KEY)
            .map(|v| v != "0")
            .unwrap_or(true),
        // On unless turned off, `notifications_enabled`'s polarity and its
        // reasoning: a task that never speaks is indistinguishable from a
        // broken transport.
        task_notifications_enabled: get(TASK_NOTIFICATIONS_KEY)
            .map(|v| v != "0")
            .unwrap_or(true),
        // Off unless turned on: only an exact "1" holds reminders on screen,
        // so a stray value keeps today's behaviour.
        keep_reminders_on_screen: get(KEEP_REMINDERS_KEY) == Some("1"),
        min_sync_interval_ms: crate::sync_loop::MIN_INTERVAL_MS,
        history_span: parse_history_months(get(HISTORY_SPAN_KEY)),
        // **The grid is what a calendar looks like until somebody says
        // otherwise**, so the absent row reads as off — the opposite polarity
        // to `notifications_enabled` above, and for the opposite reason. A
        // reminder nobody sees is indistinguishable from a broken transport; a
        // grid nobody asked for is just the app as it has always looked.
        //
        // `== "1"` rather than `!= "0"`, so a value from a future version or a
        // hand-edited row lands on that same default rather than silently
        // turning the calendar into a list.
        list_mode: get(LIST_MODE_KEY).map(|v| v == "1").unwrap_or(false),
        combine_identical_events: parse_combine_identical_events(get(COMBINE_IDENTICAL_EVENTS_KEY)),
        show_declined_events: parse_show_declined_events(get(SHOW_DECLINED_EVENTS_KEY)),
        calendar_groups: parse_calendar_groups(get(CALENDAR_GROUPS_KEY)),
        // The mark unless the row says otherwise, for `list_mode`'s reason:
        // a hand-edited value must land on what the app has always drawn.
        show_date: get(SHOW_DATE_KEY).map(|v| v == "1").unwrap_or(false),
        menubar_day_view: get(MENUBAR_DAY_VIEW_KEY) == Some("1"),
        menubar_label: get(MENUBAR_LABEL_KEY) != Some("0"),
        menubar_join_minutes: get(MENUBAR_JOIN_MINUTES_KEY)
            .and_then(|v| v.parse().ok()).filter(|v| *v <= 60).unwrap_or(5),
        menubar_label_hours: get(MENUBAR_LABEL_HOURS_KEY)
            .and_then(|v| v.parse().ok()).filter(|v| LABEL_HOURS.contains(v)).unwrap_or(DEFAULT_LABEL_HOURS),
        menubar_earlier: match get(MENUBAR_EARLIER_KEY) {
            Some("off") => MenubarEarlier::Off,
            _ => MenubarEarlier::Folded,
        },
        menubar_tomorrow: get(MENUBAR_TOMORROW_KEY) != Some("0"),
        menubar_days_ahead: get(MENUBAR_DAYS_AHEAD_KEY)
            .and_then(|v| v.parse().ok()).filter(|v| *v <= 6).unwrap_or(0),
        quiet_titles: parse_quiet_titles(get(QUIET_TITLES_KEY)),
        quiet_match: parse_quiet_match(get(QUIET_MATCH_KEY)),
        quiet_menubar: get(QUIET_MENUBAR_KEY) != Some("0"),
        quiet_reminders: get(QUIET_REMINDERS_KEY) != Some("0"),
        // **Clamped, not discarded.** A number outside the range is still an
        // answer to "how tall do you like your hours" — when the floor rose
        // from 30 to 48, discarding sent everyone who had zoomed out past it
        // back to the default 70, which is further from what they chose than
        // the floor is. Only an unparseable or absent value takes the
        // default. (A hand-edited value still lands on something the app
        // draws, which is what the rule above this one is for.)
        hour_height: get(HOUR_HEIGHT_KEY)
            .and_then(|v| v.parse::<i64>().ok())
            .map(|px| px.clamp(HOUR_HEIGHT_MIN, HOUR_HEIGHT_MAX))
            .unwrap_or(HOUR_HEIGHT_DEFAULT),
        // Same rule, same reasons, for the sidebar's width (#130).
        tasks_width: get(TASKS_WIDTH_KEY)
            .and_then(|v| v.parse::<i64>().ok())
            .map(|px| px.clamp(TASKS_WIDTH_MIN, TASKS_WIDTH_MAX))
            .unwrap_or(TASKS_WIDTH_DEFAULT),
        // **Shipped as 60 and 10, not empty** (fallback spec §3): the gap
        // this fills is real meetings going silent on receive-only shared
        // calendars, and an empty default would leave a fresh install with
        // exactly that surprise. `[]` stored is a real choice — the feature
        // off — and survives; only an absent or unparseable row lands here.
        fallback_reminder_minutes: get(FALLBACK_KEY)
            .and_then(|v| serde_json::from_str(v).ok())
            .unwrap_or_else(|| vec![60, 10]),
        // Empty and absent both mean "system": the row is written as "" to
        // clear, and a blank zone name is nothing anyone chose.
        display_timezone: get(DISPLAY_TZ_KEY)
            .filter(|v| !v.trim().is_empty())
            .map(str::to_string),
        // Not read from the row above: "system" is only a name once the
        // process has resolved it, and a display zone that failed to apply
        // would otherwise be reported as the zone on screen when it is not.
        effective_timezone: crate::effective_timezone(),
        // Same convention: "" is the feature off, which is the fresh-install
        // state and not an error.
        second_timezone: get(SECOND_TZ_KEY)
            .filter(|v| !v.trim().is_empty())
            .map(str::to_string),
        // Absent, cleared ("" — see `set_default_calendar`) and garbage all
        // read as `None`: the old rule, never an error.
        default_calendar_id: get(DEFAULT_CALENDAR_KEY)
            .and_then(|v| v.parse().ok()),
        default_event_duration_minutes: get(DEFAULT_EVENT_DURATION_KEY)
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|&minutes| minutes > 0)
            .unwrap_or(60),
        interface_scale_percent: parse_interface_scale(get(INTERFACE_SCALE_KEY)),
        // These are absolute percentages now. Before `absolute-v1`, stored
        // values meant "extra alpha after Omarchy's 4% baseline"; lazily
        // translate those rows so an old 0 opens at 4 instead of changing the
        // user's appearance. The next write stores the marker atomically.
        background_transparency,
        inactive_background_transparency: get(INACTIVE_BACKGROUND_TRANSPARENCY_KEY)
            .and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite() && (0.0..=100.0).contains(v))
            .map(|v| surface_percentage(v, 50.0)).unwrap_or(background_transparency),
        event_transparency: read_surface(
            get(EVENT_TRANSPARENCY_KEY), absolute_transparency, baseline, 25.0,
        ),
        transparent_window: cfg!(target_os = "linux"),
        event_corner_style: match get(EVENT_CORNER_STYLE_KEY) {
            Some("square") => EventCornerStyle::Square,
            _ => EventCornerStyle::Rounded,
        },
        // `== "12h"` rather than `!= "24h"`, the same polarity `list_mode`
        // takes and for the same reason: absent, garbage, and a value written
        // by some future version all land on the format the app has always
        // drawn, rather than on the one nobody asked for.
        menubar_date_format: match get(MENUBAR_DATE_FORMAT_KEY) {
            Some(v) => v.to_string(),
            None => if get(SHOW_DATE_KEY).is_some() { "custom".into() } else { "general".into() },
        },
        menubar_label_format: get(MENUBAR_LABEL_FORMAT_KEY)
            .map(str::to_string)
            .unwrap_or_else(|| DEFAULT_MENU_LABEL.into()),
        menubar_date_custom: get(MENUBAR_DATE_CUSTOM_KEY)
            .map(str::to_string)
            .unwrap_or_else(|| "%-d".into()),
        date_format: get(DATE_FORMAT_KEY)
            .and_then(|v| serde_json::from_value(serde_json::Value::String(v.to_string())).ok())
            .unwrap_or(DateFormat::Locale),
        desktop: if cfg!(target_os = "macos") { "macos" } else if crate::theme::omarchy_theme_dir().is_some() { "omarchy" } else { "linux" }.into(),
        time_format: get(TIME_FORMAT_KEY)
            .map(|v| if v == "12h" { TimeFormat::H12 } else { TimeFormat::H24 })
            .unwrap_or(TimeFormat::H24),
        // Week is the view every existing install already opens on; absent,
        // garbage, or a spelling only a future version writes all land there
        // rather than on a switcher slot nobody chose.
        default_view: parse_default_view(get(DEFAULT_VIEW_KEY)),
        // Opt-in, `week_starts_today`'s reason and polarity: absent, garbage
        // and a future spelling all keep the fixed `default_view` in force.
        default_view_follows_last: get(DEFAULT_VIEW_FOLLOWS_LAST_KEY)
            .map(|v| v == "1")
            .unwrap_or(false),
        // Same fallback as `default_view`, for the same reason: nothing has
        // been recorded yet reads as the view every install already opens
        // on, not as an error.
        last_view: parse_default_view(get(LAST_VIEW_KEY)),
        task_sort: parse_task_sort(get(TASK_SORT_KEY)),
        // Same polarity rule as its two neighbours: only the two spellings
        // this version writes move the setting, and everything else — absent,
        // hand-edited, or written by a version that learned a fourth day —
        // lands on the week omacal has always drawn.
        week_start: match get(WEEK_START_KEY) {
            Some("sunday") => WeekStart::Sunday,
            Some("saturday") => WeekStart::Saturday,
            _ => WeekStart::Monday,
        },
        show_week_numbers: get(SHOW_WEEK_NUMBERS_KEY).map(|v| v == "1").unwrap_or(false),
        // Opt-in, like list mode: absent, garbage and a future spelling keep
        // the calendar-aligned week the app has always drawn.
        week_starts_today: get(WEEK_STARTS_TODAY_KEY)
            .map(|v| v == "1")
            .unwrap_or(false),
        // The select offers exactly these three. A row edited by hand must not
        // become an unbounded query or a zero-column grid, so all other values
        // return to the old seven-day shape.
        visible_start_hour,
        visible_end_hour,
        visible_hours_fit: get(VISIBLE_HOURS_FIT_KEY).map(|v| v == "1").unwrap_or(false),
        hide_weekends: get(HIDE_WEEKENDS_KEY).map(|v| v == "1").unwrap_or(false),
        week_view_days: match get(WEEK_VIEW_DAYS_KEY) {
            Some("3") => 3,
            Some("5") => 5,
            _ => 7,
        },
        // Same polarity as `notifications_enabled`, same reason: absent and
        // garbage both keep the icon — losing the quit affordance must take
        // an explicit "0", never a typo.
        tray_icon: get(TRAY_ICON_KEY).map(|v| v != "0").unwrap_or(true),
        tray_icon_white: get(TRAY_ICON_WHITE_KEY).map(|v| v == "1").unwrap_or(false),
        quit_on_close: parse_quit_on_close(get(QUIT_ON_CLOSE_KEY)),
        appearance: parse_appearance(get(APPEARANCE_KEY)),
        auto_light_theme: auto.light(),
        auto_dark_theme: auto.dark(),
        use_omarchy_font: parse_use_omarchy_font(get(USE_OMARCHY_FONT_KEY)),
        // `None` is an absence, not a default: on macOS the frame is the
        // system's, and a row that does nothing is worse than no row.
        // `cfg!` rather than `#[cfg]` so both arms compile on the
        // Linux-only CI.
        window_frame: if cfg!(target_os = "macos") {
            None
        } else {
            Some(parse_window_frame(get(WINDOW_FRAME_KEY)))
        },
        location_click: parse_location_click(get(LOCATION_CLICK_KEY), crate::theme::omarchy_theme_dir().is_some()),
        // Same "only a spelling this version writes moves the setting" rule
        // as its three neighbours, and here it is load bearing twice over:
        // absent is every install that predates this setting, and those all
        // *have* the launch entry already — landing them anywhere but `Open`
        // would change what their machine does at the next login, which is
        // precisely the silent change this setting exists to stop.
        start_on_login: parse_start_on_login(get(AUTOSTART_KEY)),
        start_on_login_asked: get(AUTOSTART_ASKED_KEY) == Some("1"),
        // `notifications_enabled`'s polarity and reasoning: on unless
        // somebody turned it off.
        weather_enabled: parse_weather_enabled(get(WEATHER_KEY)),
        weather_location: get(crate::weather::LOCATION_KEY)
            .and_then(crate::weather::parse_omarchy_location)
            .map(|(_, name)| name),
        // Off unless this version wrote `"1"`: every install that predates
        // the setting must keep sending only an IP to the weather service,
        // not typed locations to a third party.
        photon_places: parse_photon_places(get(PHOTON_PLACES_KEY)),
        update_check: parse_update_check(get(UPDATE_CHECK_KEY)),
        // Same "only a spelling this version writes moves the setting" rule
        // as `week_start`: absent, garbage and a future spelling all land on
        // Celsius, the unit omacal has always drawn.
        temperature_unit: match get(TEMPERATURE_UNIT_KEY) {
            Some("fahrenheit") => TemperatureUnit::Fahrenheit,
            _ => TemperatureUnit::Celsius,
        },
    }
}

/// What the user is told when a sync interval below the floor is refused.
///
/// Named, like the three below, so the refusal and the test pinning it read
/// one string. Shown as [`SetError::Refused`], so no allowlist entry is needed.
pub const INTERVAL_TOO_SHORT: &str =
    "OmaCal will not sync more often than once a minute — Google's quota is finite and a \
     desktop app has no business polling faster than that";

pub const EVENT_DURATION_TOO_SHORT: &str =
    "the default meeting duration must be at least one minute";

pub const INTERFACE_SCALE_OUT_OF_RANGE: &str =
    "the interface scale must be between 75 and 200 percent";

/// Refusals for a theme offered to the wrong side of `Auto`. The form only
/// offers each side its own themes, so these reach a person only through a
/// stale form or a hand-made call; they say what to pick instead. Shown as
/// [`SetError::Refused`], so no allowlist entry is needed.
pub const NOT_A_LIGHT_THEME: &str = "light mode needs a light theme";
pub const NOT_A_DARK_THEME: &str = "dark mode needs a dark theme";

pub const TRANSPARENCY_OUT_OF_RANGE: &str =
    "background transparency must be between 0 and 50 percent; event transparency between 0 and 25 percent";

#[tauri::command]
pub async fn get_settings(state: tauri::State<'_, AppState>) -> Result<AppSettings, String> {
    Ok(read_settings(&state.pool).await)
}

/// Every zone the picker may offer, straight from jiff's copy of the IANA
/// database — the same authority `TimeZone::get` validates against, so the
/// list and the validator cannot disagree.
#[tauri::command]
pub fn list_timezones() -> Vec<String> {
    let mut zones: Vec<String> =
        jiff::tz::db().available().map(|name| name.to_string()).collect();
    zones.sort();
    zones
}

/// Stores the display zone and restarts the app to apply it — see
/// [`AppSettings::display_timezone`] for why a restart is the mechanism.
/// `None` returns to the system zone.
///
/// The restart is spawned on a short delay so this command's reply reaches
/// the webview first and the form can say "restarting" instead of dying
/// mid-await. Validation refuses rather than stores: a zone jiff does not
/// know would come back at next launch as a `TZ` nothing honours, which is
/// the system zone wearing the wrong label.
#[tauri::command]
pub async fn set_display_timezone(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    tz: Option<String>,
) -> Result<(), String> {
    let tz = tz.map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    if let Some(name) = tz.as_deref() {
        jiff::tz::TimeZone::get(name)
            .map_err(|_| format!("OmaCal does not know the time zone \"{name}\""))?;
    }

    write(&state.pool, DISPLAY_TZ_KEY, tz.as_deref().unwrap_or(""))
        .await
        .map_err(|e| crate::errors::user_facing(&e))?;

    use tauri::Manager;
    if let Ok(dir) = app.path().app_data_dir() {
        if let Err(e) = write_tz_sidecar(&dir, tz.as_deref()) {
            // The DB row is stored; setup's re-sync writes the sidecar on
            // the next launch, so this costs one restart of staleness.
            tracing::warn!(%e, "could not write the display-tz sidecar");
        }
    }

    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        drop(app);
        crate::restart::hard_restart();
    });
    Ok(())
}

/// Blank and `None` collapse to off; a non-blank name must be one jiff knows.
/// Split from the command so the rule is reachable from a test without a
/// `tauri::State`.
fn validate_second_timezone(tz: Option<String>) -> Result<Option<String>, String> {
    let tz = tz.map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    if let Some(name) = tz.as_deref() {
        jiff::tz::TimeZone::get(name)
            .map_err(|_| format!("OmaCal does not know the time zone \"{name}\""))?;
    }
    Ok(tz)
}

/// Restarts the app because the user asked to — the system-tz banner's one
/// action. The same delayed shape as [`set_display_timezone`]'s restart and
/// for the same reason: the reply has to reach the webview before the
/// process re-execs, so the button can say "restarting" instead of dying
/// mid-await. No state to write first: the restart *is* the fix, because the
/// fresh process reads the zone the system already moved to. Through
/// [`crate::restart::hard_restart`], not `app.restart()` — the graceful
/// teardown is the thing that hangs (its module doc has the field story).
#[tauri::command]
pub fn restart_app(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        drop(app);
        crate::restart::hard_restart();
    });
}

/// The one settings read the weather loop repeats every tick, named so the
/// loop and `read_settings` cannot disagree on default or polarity.
fn parse_weather_enabled(stored: Option<&str>) -> bool {
    stored.map(|v| v != "0").unwrap_or(true)
}

pub(crate) async fn weather_enabled(pool: &SqlitePool) -> bool {
    parse_weather_enabled(read(pool, WEATHER_KEY).await.as_deref())
}

/// Photon place suggestions, named for [`weather_enabled`]'s reason:
/// `search_places` and `read_settings` must agree on what an absent row
/// means. Absent is off — `list_mode`'s polarity, for the opposite of
/// weather's reason: a forecast nobody asked to lose is decoration; a
/// typed location sent off-machine is not.
/// Whether the update check may run, named for [`weather_enabled`]'s reason:
/// the update loop and `read_settings` must agree on default and polarity.
fn parse_update_check(stored: Option<&str>) -> bool {
    stored
        .map(|v| v == "1")
        .unwrap_or_else(|| update_check_default(std::env::var_os("FLATPAK_ID").is_some()))
}

pub(crate) async fn update_check(pool: &SqlitePool) -> bool {
    parse_update_check(read(pool, UPDATE_CHECK_KEY).await.as_deref())
}

/// The update check's default before the user has chosen. On, except inside
/// a Flatpak: there the package manager delivers updates, and a notice from
/// GitHub only repeats it late, at the cost of a request to a third party.
/// The other packaged channels (the .deb, the .rpm, the AUR, all the same
/// binary) cannot be told apart from a download at run time, so they keep
/// it on, and anyone can turn it off in Settings.
pub(crate) fn update_check_default(in_flatpak: bool) -> bool {
    !in_flatpak
}

fn parse_photon_places(stored: Option<&str>) -> bool {
    stored.map(|v| v == "1").unwrap_or(false)
}

pub(crate) async fn photon_places(pool: &SqlitePool) -> bool {
    parse_photon_places(read(pool, PHOTON_PLACES_KEY).await.as_deref())
}

/// Which palette to wear (issue #30), named for [`weather_enabled`]'s reason:
/// `get_palette`, `setup`'s GTK hint and the theme watcher all need the
/// answer, and three parses of one row is three chances to disagree about
/// what an absent one means.
///
/// Absent, garbage and a spelling a future version writes all resolve to
/// `Auto` — the behaviour every installed copy already has.
fn parse_appearance(stored: Option<&str>) -> crate::theme::Appearance {
    stored
        .and_then(crate::theme::Appearance::parse)
        .unwrap_or(crate::theme::Appearance::Auto)
}

pub(crate) async fn appearance(pool: &SqlitePool) -> crate::theme::Appearance {
    parse_appearance(read(pool, APPEARANCE_KEY).await.as_deref())
}

/// Rewrites a stored Light or Dark as Daylight or Daylight Dark on a desktop
/// with no Omarchy theme, once, at startup ([`theme::Appearance::
/// on_this_desktop`] has the rule and the reason). `resolve` already wears
/// the new palette either way; this is so the picker, which no longer offers
/// the two off Omarchy, ticks the card that is actually worn. Never on
/// Omarchy, where both stay. A failed write changes nothing that matters:
/// the palette is right regardless, and the next launch tries again.
pub(crate) async fn retire_plain_themes(pool: &SqlitePool, omarchy: bool) {
    let stored = appearance(pool).await;
    let honoured = stored.on_this_desktop(omarchy);
    if honoured != stored {
        if let Err(e) = write(pool, APPEARANCE_KEY, honoured.as_str()).await {
            tracing::warn!(%e, "could not move a retired theme choice to its successor");
        }
    }
}

/// The two themes `Auto` chooses between, for [`appearance`]'s reason: every
/// caller of `theme::resolve` needs them beside it. Each row is checked on
/// its own (`AutoPair::from_stored`), so a theme renamed by a future version,
/// or a light theme stored for dark mode by a hand edit, costs that one side.
pub(crate) async fn auto_pair(pool: &SqlitePool) -> crate::theme::AutoPair {
    crate::theme::AutoPair::from_stored(
        read(pool, AUTO_LIGHT_THEME_KEY).await.as_deref(),
        read(pool, AUTO_DARK_THEME_KEY).await.as_deref(),
    )
}

/// "Use the Omarchy font", named for [`weather_enabled`]'s reason:
/// `font::current` asks it before anything else, and `read_settings` reports
/// it to the form. Off unless this version wrote `"1"` — `list_mode`'s
/// polarity, so a stray row keeps the stack the app has always drawn.
fn parse_use_omarchy_font(stored: Option<&str>) -> bool {
    stored == Some("1")
}

pub(crate) async fn use_omarchy_font(pool: &SqlitePool) -> bool {
    parse_use_omarchy_font(read(pool, USE_OMARCHY_FONT_KEY).await.as_deref())
}

/// The window-frame choice (issue #36), named for [`weather_enabled`]'s
/// reason: `setup` reads it at launch to decorate the window before it is
/// shown, and `read_settings` reports it to the form.
///
/// Absent, garbage and a spelling a future version writes all resolve to
/// `Auto` — what every installed copy already had on Hyprland, and the frame
/// that GNOME and KDE installs were missing.
fn parse_window_frame(stored: Option<&str>) -> WindowFrame {
    match stored {
        Some("shown") => WindowFrame::Shown,
        Some("hidden") => WindowFrame::Hidden,
        _ => WindowFrame::Auto,
    }
}

pub(crate) async fn window_frame(pool: &SqlitePool) -> WindowFrame {
    parse_window_frame(read(pool, WINDOW_FRAME_KEY).await.as_deref())
}

/// The location-click choice. Absent, garbage, or a spelling only a future
/// version writes: the map window on Omarchy, where it can be made, and the
/// default map anywhere else. A stored map window off Omarchy is kept as
/// stored; `crate::maps` opens the default map where the window cannot be
/// made, so a database moved between machines still means what it said.
fn parse_location_click(stored: Option<&str>, omarchy: bool) -> LocationClick {
    match stored {
        Some("map-window") => LocationClick::MapWindow,
        Some("map-app") => LocationClick::MapApp,
        Some("copy") => LocationClick::Copy,
        _ if omarchy => LocationClick::MapWindow,
        _ => LocationClick::MapApp,
    }
}

pub(crate) async fn location_click(pool: &SqlitePool) -> LocationClick {
    parse_location_click(
        read(pool, LOCATION_CLICK_KEY).await.as_deref(),
        crate::theme::omarchy_theme_dir().is_some(),
    )
}

/// Whether closing the window should quit (issue #26), named for
/// [`weather_enabled`]'s reason: `setup` reads it once to seed the flag the
/// window handler consults, and `read_settings` reports it to the form.
///
/// The polarity is the safety. Absent — every install that predates this
/// setting — and anything a hand-edited row could hold both mean "hide", so
/// giving up the reminders takes an explicit `"1"` this version wrote.
fn parse_quit_on_close(stored: Option<&str>) -> bool {
    stored.map(|v| v == "1").unwrap_or(false)
}

pub(crate) async fn quit_on_close(pool: &SqlitePool) -> bool {
    parse_quit_on_close(read(pool, QUIT_ON_CLOSE_KEY).await.as_deref())
}

/// What a login should do, named for the same reason [`weather_enabled`] is:
/// `setup` reads it at launch — twice, once to decide the launch entry and
/// once to decide the window — and `read_settings` reports it to the form.
/// Three call sites, one parse, no chance of them disagreeing about what an
/// absent row means.
///
/// `"1"`/`"0"` are accepted alongside the three names because the switch
/// shipped on `main` as a boolean for a few hours before it became a choice.
/// No tagged release ever wrote them, so this is for people building from
/// `main` — cheap enough that the alternative (their setting silently
/// reverting) is not worth the two lines saved.
fn parse_start_on_login(stored: Option<&str>) -> StartOnLogin {
    match stored {
        Some("open" | "1") => StartOnLogin::Open,
        Some("background") => StartOnLogin::Background,
        // Off when absent, and for anything unrecognised: nothing goes into a
        // login without a yes. Installs from before the question were given
        // an explicit value by migration 0018, so absent is a fresh install.
        _ => StartOnLogin::Off,
    }
}

pub(crate) async fn start_on_login(pool: &SqlitePool) -> StartOnLogin {
    parse_start_on_login(read(pool, AUTOSTART_KEY).await.as_deref())
}

/// The OS half of [`decorated`]: sets the main window's decorations from a
/// choice and the desktop it is on. Called by `setup` before the window is
/// shown, and again from [`Setting::WindowFrame`]. A no-op on macOS, where the
/// overlay title bar is the frame and `read_settings` reports no choice —
/// `cfg!` so the Linux-only CI still compiles the macOS arm.
pub(crate) fn apply_window_frame(app: &tauri::AppHandle, frame: WindowFrame) {
    if cfg!(target_os = "macos") {
        return;
    }
    use tauri::Manager;
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_decorations(decorated(frame, on_hyprland()));
    }
}

/// The stored interface scale, or 100 for none, a garbled row, or one outside
/// the range (a row written by a build with a wider one).
fn parse_interface_scale(stored: Option<&str>) -> u32 {
    stored
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|p| (INTERFACE_SCALE_MIN..=INTERFACE_SCALE_MAX).contains(p))
        .unwrap_or(100)
}

pub(crate) async fn interface_scale(pool: &SqlitePool) -> u32 {
    parse_interface_scale(read(pool, INTERFACE_SCALE_KEY).await.as_deref())
}

/// Sizes the main window's content: at launch, from the stored setting, and
/// again from [`Setting::InterfaceScalePercent`], so a change shows at once rather than
/// at the next start. The webview's zoom, not a CSS transform: layout, hit
/// testing and every pointer coordinate the grid reads stay in one unit.
pub(crate) fn apply_interface_scale(app: &tauri::AppHandle, percent: u32) {
    use tauri::Manager;
    if let Some(w) = app.get_webview_window("main") {
        if let Err(e) = w.set_zoom(f64::from(percent) / 100.0) {
            tracing::warn!(%e, percent, "could not apply the interface scale");
        }
    }
}

pub(crate) const DEFAULT_MENU_LABEL: &str = "{title} @ {time}  {countdown}";
pub(crate) fn format_menu_label(template: &str, values: &[(&str, &str)]) -> Result<String, String> {
    if template.trim().is_empty() || template.len() > 256 || template.chars().any(char::is_control) {
        return Err("Use a meeting format between 1 and 256 characters on one line.".into());
    }
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let tail = &rest[start + 1..];
        let end = tail.find('}').ok_or("Close each placeholder with }." )?;
        let key = &tail[..end];
        let value = values.iter().find(|(name, _)| *name == key).ok_or("Use {title}, {time}, {end_time}, {countdown}, or {calendar}.")?;
        out.extend(value.1.chars().take(256));
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    Ok(out.chars().take(256).collect())
}

/// Custom text is formatted by Jiff, with a bounded writer so padding cannot
/// allocate an oversized bar label. Only civil-date fields are available.
pub(crate) fn custom_menu_date(pattern: &str, date: jiff::civil::Date) -> Result<String, String> {
    if pattern.is_empty() || pattern.len() > 128 || pattern.chars().any(char::is_control) {
        return Err("Use a date format between 1 and 128 characters.".into());
    }
    struct Label(String);
    impl std::fmt::Write for Label {
        fn write_str(&mut self, text: &str) -> std::fmt::Result {
            if self.0.len() + text.len() > 128 { return Err(std::fmt::Error); }
            self.0.push_str(text); Ok(())
        }
    }
    let mut label = Label(String::new());
    jiff::fmt::strtime::BrokenDownTime::from(date).format(pattern, jiff::fmt::StdFmtWrite(&mut label))
        .map_err(|_| "Invalid date format. Check the formatting guide; time fields are not supported.".to_string())?;
    if label.0.trim().is_empty() || label.0.chars().any(|c| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')) {
        return Err("The date must be visible text on one line.".into());
    }
    Ok(label.0)
}

pub(crate) fn menu_date(settings: &AppSettings, date: jiff::civil::Date) -> String {
    match settings.menubar_date_format.as_str() {
        "general" => settings.date_format.display(date),
        "custom" => custom_menu_date(&settings.menubar_date_custom, date).unwrap_or_else(|_| date.day().to_string()),
        value => serde_json::from_value::<DateFormat>(serde_json::Value::String(value.into()))
            .unwrap_or(settings.date_format).display(date),
    }
}

#[tauri::command]
pub fn open_date_format_guide() -> Result<(), String> {
    crate::browser::open_external("https://docs.rs/jiff/latest/jiff/fmt/strtime/index.html#conversion-specifications")
        .map_err(|e| crate::errors::user_facing(&e.into()))
}

#[tauri::command]
pub fn open_notification_settings() -> Result<(), String> {
    crate::browser::open_macos_notification_settings()
        .map_err(|e| crate::errors::user_facing(&e.into()))
}

#[tauri::command]
pub fn toggle_fullscreen(app: tauri::AppHandle) -> Result<bool, String> {
    use tauri::Manager;
    let Some(w) = app.get_webview_window("main") else {
        return Ok(false);
    };
    let next = !w
        .is_fullscreen()
        .map_err(|e| crate::errors::user_facing(&e.into()))?;
    w.set_fullscreen(next)
        .map_err(|e| crate::errors::user_facing(&e.into()))?;
    Ok(next)
}

/// The two addresses the About pane offers, resolved here rather than in the
/// webview.
///
/// `open_conference`'s rule, and `open_latest_release`'s before it: the UI
/// sends a *name*, never a URL, so a link the page could be tricked into
/// building is not a link this can open. The pair is exhaustive and the
/// refusal is deliberately not in `errors.rs`'s allowlist, because a name the
/// shipped UI cannot send is a bug rather than something to explain.
#[tauri::command]
pub fn open_project_link(link: String) -> Result<(), String> {
    let url = match link.as_str() {
        "repository" => "https://github.com/x3me/omacal",
        "site" => "https://omacal.app",
        _ => return Err("that link is not available".into()),
    };
    crate::browser::open_external(url).map_err(|e| crate::errors::user_facing(&e.into()))
}

/// Persist the snapshot before notifying either popup; neither waits for a poll.
pub(crate) async fn refresh_menu_surfaces(app: &tauri::AppHandle, state: &AppState) {
    use tauri::Emitter;
    crate::upcoming::refresh(&state.pool, state.demo).await;
    crate::tray::refresh(app);
    let _ = app.emit("menubar-changed", ());
    #[cfg(target_os = "linux")]
    if !state.demo && std::path::Path::new("/usr/share/omarchy/shell/shell.qml").is_file() {
        // Fixed IPC arguments, no output retained, and no orphaned process
        // if the shell is unavailable. The widget keeps its polling fallback.
        if let Ok(mut child) = tokio::process::Command::new("/usr/bin/qs")
            .args(["ipc", "-n", "-p", "/usr/share/omarchy/shell", "call", "--", "omacal.upcoming", "refresh"])
            .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null()).kill_on_drop(true).spawn() {
            if tokio::time::timeout(std::time::Duration::from_secs(2), child.wait()).await.is_err() {
                let _ = child.kill().await;
            }
        }
    }
}

fn parse_visible_hours(stored: Option<&str>) -> (u8, u8) {
    stored.and_then(|value| {
        let (start, end) = value.split_once(',')?;
        let (start, end) = (start.parse::<u8>().ok()?, end.parse::<u8>().ok()?);
        (start < end && end <= 24).then_some((start, end))
    }).unwrap_or((0, 24))
}

#[cfg(test)]
async fn visible_hours(pool: &SqlitePool) -> (u8, u8) {
    parse_visible_hours(read(pool, VISIBLE_HOURS_KEY).await.as_deref())
}

/// The stored span, or [`DEFAULT_HISTORY_MONTHS`] when the row is absent or
/// not one of [`HISTORY_SPANS`]. A stray value must not widen anyone's sync.
fn parse_history_months(stored: Option<&str>) -> i64 {
    stored
        .and_then(|v| v.parse().ok())
        .filter(|v| HISTORY_SPANS.contains(v))
        .unwrap_or(DEFAULT_HISTORY_MONTHS)
}

pub(crate) async fn history_months(pool: &SqlitePool) -> i64 {
    parse_history_months(read(pool, HISTORY_SPAN_KEY).await.as_deref())
}

/// What the user is told when a history span is not one of the four.
pub(crate) const HISTORY_SPAN_UNOFFERED: &str =
    "Choose 6 months, 2 years, 5 years, or everything.";

/// Display grouping is opt-in and never changes the stored calendar events.
fn parse_combine_identical_events(stored: Option<&str>) -> bool {
    stored == Some("1")
}

pub(crate) async fn combine_identical_events(pool: &SqlitePool) -> bool {
    parse_combine_identical_events(read(pool, COMBINE_IDENTICAL_EVENTS_KEY).await.as_deref())
}

/// Whether declined meetings are drawn. Off unless the row says `1`.
fn parse_show_declined_events(stored: Option<&str>) -> bool {
    stored == Some("1")
}

pub(crate) async fn show_declined_events(pool: &SqlitePool) -> bool {
    parse_show_declined_events(read(pool, SHOW_DECLINED_EVENTS_KEY).await.as_deref())
}

/// `events` as the views draw them: without the meetings the user declined,
/// unless "Show meetings I've declined" is on. See
/// [`crate::commands::without_declined`].
pub(crate) async fn shown_events(
    pool: &SqlitePool,
    events: Vec<omacal_store::StoredEvent>,
) -> Vec<omacal_store::StoredEvent> {
    if show_declined_events(pool).await { events } else { crate::commands::without_declined(events) }
}

/// The quiet titles as stored (#216). A row that does not parse is no list,
/// not an error: the menu bar and the reminders carry on as they were.
fn parse_quiet_titles(stored: Option<&str>) -> Vec<String> {
    stored
        .and_then(|v| serde_json::from_str(v).ok())
        .unwrap_or_default()
}

async fn quiet_titles_stored(pool: &SqlitePool) -> Vec<String> {
    parse_quiet_titles(read(pool, QUIET_TITLES_KEY).await.as_deref())
}

fn parse_quiet_match(stored: Option<&str>) -> omacal_core::quiet::QuietMatch {
    use omacal_core::quiet::QuietMatch;
    match stored {
        Some("contains") => QuietMatch::Contains,
        _ => QuietMatch::Exact,
    }
}

async fn quiet_match_stored(pool: &SqlitePool) -> omacal_core::quiet::QuietMatch {
    parse_quiet_match(read(pool, QUIET_MATCH_KEY).await.as_deref())
}

/// The list `omacal agenda` marks rows with, whichever switches are on: the
/// mark says what the list holds, and where it is applied is the app's
/// business, not the reader's.
pub(crate) async fn quiet_titles(pool: &SqlitePool) -> omacal_core::quiet::QuietTitles {
    omacal_core::quiet::QuietTitles::new(&quiet_titles_stored(pool).await, quiet_match_stored(pool).await)
}

impl AppSettings {
    /// What the menu-bar surfaces leave out: nothing while their switch is off.
    pub(crate) fn quiet_for_menubar(&self) -> omacal_core::quiet::QuietTitles {
        if self.quiet_menubar { self.quiet_list() } else { Default::default() }
    }

    /// What the notify loop skips: nothing while its switch is off.
    pub(crate) fn quiet_for_reminders(&self) -> omacal_core::quiet::QuietTitles {
        if self.quiet_reminders { self.quiet_list() } else { Default::default() }
    }

    fn quiet_list(&self) -> omacal_core::quiet::QuietTitles {
        omacal_core::quiet::QuietTitles::new(&self.quiet_titles, self.quiet_match)
    }
}

/// One stored choice, as the settings form sends it: `{ key, value }`, with
/// the key spelled as the [`AppSettings`] field it lands in wherever there is
/// one. The four that store several fields as one decision carry an object.
///
/// **One command, one match.** Before this every key was its own command, its
/// own TypeScript wrapper and its own harness case: thirty-five of each, and
/// a new setting cost all three plus a registration. The reasons each key is
/// shaped as it is live on its variant; what storing it involves is in
/// [`store`], and what else it changes in the running app is in [`apply`].
///
/// Refused rather than clamped throughout, except where a value comes off a
/// gesture ([`Setting::HourHeight`], [`Setting::TasksWidth`]): a value
/// accepted and then quietly changed is worse than one turned down.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(tag = "key", content = "value", rename_all = "camelCase")]
pub enum Setting {
    /// Refused below the floor. `sync_loop::interval_ms` still clamps on the
    /// way *out*, because a row edited by hand never passed through here.
    SyncIntervalMs(i64),
    /// One of [`HISTORY_SPANS`]. Anything else is refused, and a row that is
    /// not one of them reads back as two years.
    HistorySpan(i64),
    /// The convenience clock beside the real one; `None`/blank turns it off.
    /// Validated against jiff, as the display zone is. **No restart**, unlike
    /// the display zone (which keeps its own command for that reason):
    /// nothing process-level captures this zone.
    SecondTimezone(Option<String>),
    /// On a turn-on, fetches now rather than at the loop's next three-hour
    /// tick: a toggle that answers with an unchanged header reads as broken.
    WeatherEnabled(bool),
    /// Whether Photon may be queried from the Location field. History
    /// suggestions ignore this — they are a local SELECT.
    PhotonPlaces(bool),
    /// Whether the daily update check runs.
    UpdateCheck(bool),
    NotificationsEnabled(bool),
    /// The task half of the switch above (#137), stored separately so either
    /// can be off while the other speaks.
    TaskNotificationsEnabled(bool),
    /// Reminders and task announcements stay until dismissed (#150). Read by
    /// the notify loop at each pass, so it needs no restart.
    KeepRemindersOnScreen(bool),
    /// Applied to the running tray in the same breath — a visibility toggle
    /// that only took effect next launch would read as broken every time.
    TrayIcon(bool),
    /// The tray is redressed on the spot.
    TrayIconWhite(bool),
    /// Repaints on the spot through the same `theme-changed` event the
    /// Omarchy watcher emits, and moves GTK's dark hint with it: WebKitGTK
    /// draws `<select>` popups from the GTK theme, not the page.
    Appearance(crate::theme::Appearance),
    /// The theme `Auto` wears in the system's light mode, and in its dark
    /// mode. A plain Light or Dark is stored as its successor, and anything
    /// else is refused unless it is a theme of that side, so the stored row
    /// always means what the picker showed. Each write re-sends the palette
    /// as `Appearance` does, which changes what is on screen only when it is
    /// the side the app is wearing.
    AutoLightTheme(crate::theme::Appearance),
    AutoDarkTheme(crate::theme::Appearance),
    /// Nothing for [`apply`] to do: the font is the webview's to draw, so the
    /// UI asks `get_omarchy_font` again once this is stored, and that answer
    /// is what changes the screen.
    UseOmarchyFont(bool),
    /// Applied live; the frame is the compositor's or GTK's to draw.
    WindowFrame(WindowFrame),
    /// Nothing for [`apply`] to do: the popover reads it at the click, and the
    /// backend reads the row again in `open_location`.
    LocationClick(LocationClick),
    /// Also stored in [`AppState::quit_on_close`], a mirror of the row:
    /// `CloseRequested` is synchronous and cannot await a query. Seeded from
    /// the row at startup, so a crash between the two writes heals.
    QuitOnClose(bool),
    /// Registers or unregisters the launch entry now. Whether that entry
    /// opens a window is read at the next launch — the whole preference is
    /// about what the *next* login does.
    StartOnLogin(StartOnLogin),
    /// Held to the event form's own bounds (`write::validate_reminders`), so
    /// the two cannot drift. `[]` is the feature turned off.
    FallbackReminderMinutes(Vec<i64>),
    /// `None` clears the choice — written as an empty value rather than a
    /// deleted row, so `write`'s upsert is the only statement made about the
    /// table.
    DefaultCalendarId(Option<i64>),
    /// Zero is refused: a zero-length event cannot be created.
    DefaultEventDurationMinutes(u32),
    /// Applied to the window at once (#138), through the webview's zoom.
    InterfaceScalePercent(u32),
    /// The sliders and the corner picker share one preview, so they are one
    /// write: a failure must not leave half a preview for the next launch.
    #[serde(rename_all = "camelCase")]
    AppearancePreferences {
        background_transparency: f64,
        event_transparency: f64,
        event_corner_style: EventCornerStyle,
        /// Absent means "the same as the active background".
        inactive_background_transparency: Option<f64>,
    },
    ListMode(bool),
    /// The tray is redressed and the widget's feed rewritten on the spot.
    ShowDate(bool),
    /// Refused unless every placeholder is one `format_menu_label` knows.
    MenubarLabelFormat(String),
    /// The format and its custom pattern are one choice, stored together.
    MenubarDateFormat { format: String, custom: String },
    /// The widget's and popup's shared choices, stored as one.
    #[serde(rename_all = "camelCase")]
    MenubarPreferences { day_view: bool, label: bool, join_minutes: u32, label_hours: u32 },
    /// The popup's own switch, alone, so it cannot write label/Join settings
    /// from an old feed.
    MenubarDayView(bool),
    /// The agenda popups' three section choices, stored as one and refused
    /// outside their ranges — picked values, not a gesture's endpoints.
    #[serde(rename_all = "camelCase")]
    MenubarSections { earlier: String, tomorrow: bool, days_ahead: u32 },
    /// The quiet titles, how they match, and both switches (#216), stored as
    /// one choice. Refused past [`QUIET_TITLES_MAX`] titles or
    /// [`QUIET_TITLE_MAX_CHARS`] characters, and refused when a title is
    /// blank: the form trims and drops empty lines before it sends, so a
    /// blank one is a caller to correct, not a value to tidy quietly.
    QuietEvents {
        titles: Vec<String>,
        #[serde(rename = "match")]
        matching: omacal_core::quiet::QuietMatch,
        menubar: bool,
        reminders: bool,
    },
    /// Clamped: the value comes off a pinch, and the honest answer to "a
    /// little past the end" is the end, not an error under somebody's fingers.
    HourHeight(i64),
    /// Clamped, for `HourHeight`'s reason: the value comes off a drag.
    TasksWidth(i64),
    DateFormat(DateFormat),
    /// Nothing to refuse: [`TimeFormat`] has no third variant to send.
    TimeFormat(TimeFormat),
    /// No refetch: the cache holds unrounded Celsius whatever this says.
    TemperatureUnit(TemperatureUnit),
    /// Also leaves rolling mode, in the same write — one user choice.
    WeekStart(WeekStart),
    /// Turning it on sets `week_start` aside rather than discarding it.
    WeekStartsToday(bool),
    ShowWeekNumbers(bool),
    /// 3, 5 or 7: the form offers only these, and this keeps a hand-written
    /// invoke from asking for an arbitrary number of day columns.
    WeekViewDays(u8),
    VisibleHours { start: u8, end: u8 },
    /// Not a menu surface's: the menu bar's day view draws the plain range.
    VisibleHoursFit(bool),
    HideWeekends(bool),
    CombineIdenticalEvents(bool),
    ShowDeclinedEvents(bool),
    /// The whole list, replaced in one write: the UI edits it as a list
    /// (add, rename, reorder, delete, "update to current"), and one value is
    /// one decision, never a half-applied edit.
    CalendarGroups(Vec<CalendarGroup>),
    /// Also leaves "Last view" mode, in the same write — `WeekStart`'s shape.
    DefaultView(DefaultView),
    /// The Tasks pane's within-group order. View-only, so it needs no reboot
    /// and shows on no menu surface.
    TaskSort(TaskSort),
    /// `default_view` is set aside, not discarded — `WeekStartsToday`'s shape.
    DefaultViewFollowsLast(bool),
    /// Sent on every view switch regardless of mode.
    LastView(DefaultView),
}

impl Setting {
    /// Whether the tray's menu and the widget's feed show this setting, and
    /// so must be rebuilt now rather than at their next tick.
    fn shows_on_menu_surfaces(&self) -> bool {
        matches!(
            self,
            Setting::TrayIcon(_)
                | Setting::TrayIconWhite(_)
                | Setting::ShowDate(_)
                | Setting::MenubarLabelFormat(_)
                | Setting::MenubarDateFormat { .. }
                | Setting::MenubarPreferences { .. }
                | Setting::MenubarDayView(_)
                | Setting::MenubarSections { .. }
                | Setting::QuietEvents { .. }
                | Setting::DateFormat(_)
                | Setting::TimeFormat(_)
                | Setting::WeekViewDays(_)
                | Setting::VisibleHours { .. }
                | Setting::CombineIdenticalEvents(_)
                | Setting::ShowDeclinedEvents(_)
        )
    }
}

/// Why a setting was not stored.
#[derive(Debug)]
pub(crate) enum SetError {
    /// A value this setting does not take, in a sentence we wrote — shown as
    /// is, since it names what to change.
    Refused(String),
    /// The write itself failed; shown through `errors::user_facing`, like any
    /// other failure, so nothing internal reaches the form.
    Failed(anyhow::Error),
}

impl SetError {
    pub(crate) fn shown(self) -> String {
        match self {
            SetError::Refused(message) => message,
            SetError::Failed(e) => crate::errors::user_facing(&e),
        }
    }
}

impl From<anyhow::Error> for SetError {
    fn from(e: anyhow::Error) -> Self {
        SetError::Failed(e)
    }
}

impl From<sqlx::Error> for SetError {
    fn from(e: sqlx::Error) -> Self {
        SetError::Failed(e.into())
    }
}

fn refused(message: impl Into<String>) -> SetError {
    SetError::Refused(message.into())
}

fn flag(on: bool) -> &'static str {
    if on { "1" } else { "0" }
}

/// Several rows as one write: all of them, or — on any failure — none.
async fn write_all(pool: &SqlitePool, rows: &[(&str, &str)]) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    for (key, value) in rows {
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        )
        .bind(key)
        .bind(value)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}

/// Validates and stores one setting. The database half of [`set_setting`],
/// apart from the running app so a test needs no `tauri::State`.
pub(crate) async fn store(pool: &SqlitePool, setting: &Setting) -> Result<(), SetError> {
    use Setting as S;
    match setting {
        S::SyncIntervalMs(ms) => {
            if *ms < crate::sync_loop::MIN_INTERVAL_MS {
                return Err(refused(INTERVAL_TOO_SHORT));
            }
            write(pool, SYNC_INTERVAL_KEY, &ms.to_string()).await?;
        }
        S::HistorySpan(months) => {
            if !HISTORY_SPANS.contains(months) {
                return Err(refused(HISTORY_SPAN_UNOFFERED));
            }
            omacal_store::history::set_span(pool, *months, crate::now_ms()).await?;
        }
        S::SecondTimezone(tz) => {
            let tz = validate_second_timezone(tz.clone()).map_err(SetError::Refused)?;
            write(pool, SECOND_TZ_KEY, tz.as_deref().unwrap_or("")).await?;
        }
        S::WeatherEnabled(on) => write(pool, WEATHER_KEY, flag(*on)).await?,
        S::PhotonPlaces(on) => write(pool, PHOTON_PLACES_KEY, flag(*on)).await?,
        S::UpdateCheck(on) => write(pool, UPDATE_CHECK_KEY, flag(*on)).await?,
        S::NotificationsEnabled(on) => write(pool, NOTIFICATIONS_KEY, flag(*on)).await?,
        S::TaskNotificationsEnabled(on) => write(pool, TASK_NOTIFICATIONS_KEY, flag(*on)).await?,
        S::KeepRemindersOnScreen(on) => write(pool, KEEP_REMINDERS_KEY, flag(*on)).await?,
        S::TrayIcon(on) => write(pool, TRAY_ICON_KEY, flag(*on)).await?,
        S::TrayIconWhite(on) => write(pool, TRAY_ICON_WHITE_KEY, flag(*on)).await?,
        S::Appearance(a) => write(pool, APPEARANCE_KEY, a.as_str()).await?,
        // The pair is only worn off Omarchy, where a plain Light or Dark is
        // its successor: stored as that, as `AutoPair::from_stored` reads it.
        S::AutoLightTheme(a) => {
            let a = a.on_this_desktop(false);
            if !a.suits(false) {
                return Err(refused(NOT_A_LIGHT_THEME));
            }
            write(pool, AUTO_LIGHT_THEME_KEY, a.as_str()).await?;
        }
        S::AutoDarkTheme(a) => {
            let a = a.on_this_desktop(false);
            if !a.suits(true) {
                return Err(refused(NOT_A_DARK_THEME));
            }
            write(pool, AUTO_DARK_THEME_KEY, a.as_str()).await?;
        }
        S::UseOmarchyFont(on) => write(pool, USE_OMARCHY_FONT_KEY, flag(*on)).await?,
        S::WindowFrame(frame) => write(pool, WINDOW_FRAME_KEY, frame.as_str()).await?,
        S::LocationClick(choice) => write(pool, LOCATION_CLICK_KEY, choice.as_str()).await?,
        S::QuitOnClose(on) => write(pool, QUIT_ON_CLOSE_KEY, flag(*on)).await?,
        // The answer and the fact of having answered, in one write: whatever
        // the mode, the first-run card has been answered.
        S::StartOnLogin(mode) => {
            write_all(pool, &[(AUTOSTART_KEY, mode.as_str()), (AUTOSTART_ASKED_KEY, "1")]).await?
        }
        S::FallbackReminderMinutes(minutes) => {
            let as_input = crate::write::RemindersInput {
                use_default: false,
                overrides: minutes
                    .iter()
                    .map(|&m| crate::write::ReminderInput { method: "popup".into(), minutes: m })
                    .collect(),
            };
            crate::write::validate_reminders(&as_input).map_err(SetError::Refused)?;
            write(pool, FALLBACK_KEY, &serde_json::to_string(minutes).map_err(anyhow::Error::from)?)
                .await?;
        }
        S::DefaultCalendarId(id) => {
            write(pool, DEFAULT_CALENDAR_KEY, &id.map(|v| v.to_string()).unwrap_or_default()).await?;
        }
        S::DefaultEventDurationMinutes(minutes) => {
            if *minutes == 0 {
                return Err(refused(EVENT_DURATION_TOO_SHORT));
            }
            write(pool, DEFAULT_EVENT_DURATION_KEY, &minutes.to_string()).await?;
        }
        S::InterfaceScalePercent(percent) => {
            if !(INTERFACE_SCALE_MIN..=INTERFACE_SCALE_MAX).contains(percent) {
                return Err(refused(INTERFACE_SCALE_OUT_OF_RANGE));
            }
            write(pool, INTERFACE_SCALE_KEY, &percent.to_string()).await?;
        }
        S::AppearancePreferences {
            background_transparency: background,
            event_transparency: events,
            event_corner_style: corners,
            inactive_background_transparency: inactive,
        } => {
            let inactive = inactive.unwrap_or(*background);
            let within = |v: f64, max: f64| v.is_finite() && (0.0..=max).contains(&v);
            if !within(*background, 50.0) || !within(inactive, 50.0) || !within(*events, 25.0) {
                return Err(refused(TRANSPARENCY_OUT_OF_RANGE));
            }
            let background = surface_percentage(*background, 50.0).to_string();
            let inactive = surface_percentage(inactive, 50.0).to_string();
            let events = surface_percentage(*events, 25.0).to_string();
            write_all(
                pool,
                &[
                    (BACKGROUND_TRANSPARENCY_KEY, &background),
                    (INACTIVE_BACKGROUND_TRANSPARENCY_KEY, &inactive),
                    (EVENT_TRANSPARENCY_KEY, &events),
                    (EVENT_CORNER_STYLE_KEY, corners.as_str()),
                    (APPEARANCE_TRANSPARENCY_SEMANTICS_KEY, ABSOLUTE_TRANSPARENCY_SEMANTICS),
                ],
            )
            .await?;
        }
        S::ListMode(on) => write(pool, LIST_MODE_KEY, flag(*on)).await?,
        S::ShowDate(on) => {
            // An install that never chose a menu-bar date format has been
            // showing the one `read_settings` derives; pin it before the date
            // appears, so what shows is what was already on offer.
            if read(pool, MENUBAR_DATE_FORMAT_KEY).await.is_none() {
                let derived = read_settings(pool).await.menubar_date_format;
                write(pool, MENUBAR_DATE_FORMAT_KEY, &derived).await?;
            }
            write(pool, SHOW_DATE_KEY, flag(*on)).await?;
        }
        S::MenubarLabelFormat(template) => {
            let blanks = [("title", ""), ("time", ""), ("end_time", ""), ("countdown", ""), ("calendar", "")];
            format_menu_label(template, &blanks).map_err(SetError::Refused)?;
            write(pool, MENUBAR_LABEL_FORMAT_KEY, template).await?;
        }
        S::MenubarDateFormat { format, custom } => {
            let known = matches!(format.as_str(), "general" | "custom")
                || serde_json::from_value::<DateFormat>(serde_json::Value::String(format.clone())).is_ok();
            if !known {
                return Err(refused("Choose a menu-bar date format."));
            }
            custom_menu_date(custom, jiff::civil::date(2026, 9, 7)).map_err(SetError::Refused)?;
            write_all(pool, &[(MENUBAR_DATE_FORMAT_KEY, format), (MENUBAR_DATE_CUSTOM_KEY, custom)])
                .await?;
        }
        S::MenubarPreferences { day_view, label, join_minutes, label_hours } => {
            if *join_minutes > 60 {
                return Err(refused("Choose a Join window from 0 to 60 minutes."));
            }
            if !LABEL_HOURS.contains(label_hours) {
                return Err(refused("Choose one of the offered spans for the next meeting."));
            }
            write_all(
                pool,
                &[
                    (MENUBAR_DAY_VIEW_KEY, flag(*day_view)),
                    (MENUBAR_LABEL_KEY, flag(*label)),
                    (MENUBAR_JOIN_MINUTES_KEY, &join_minutes.to_string()),
                    (MENUBAR_LABEL_HOURS_KEY, &label_hours.to_string()),
                ],
            )
            .await?;
        }
        S::MenubarDayView(on) => write(pool, MENUBAR_DAY_VIEW_KEY, flag(*on)).await?,
        S::MenubarSections { earlier, tomorrow, days_ahead } => {
            if !matches!(earlier.as_str(), "folded" | "off") {
                return Err(refused("Earlier today is either folded or off."));
            }
            if *days_ahead > 6 {
                return Err(refused("Show up to six further days."));
            }
            write_all(
                pool,
                &[
                    (MENUBAR_EARLIER_KEY, earlier),
                    (MENUBAR_TOMORROW_KEY, flag(*tomorrow)),
                    (MENUBAR_DAYS_AHEAD_KEY, &days_ahead.to_string()),
                ],
            )
            .await?;
        }
        S::QuietEvents { titles, matching, menubar, reminders } => {
            if titles.len() > QUIET_TITLES_MAX {
                return Err(refused(QUIET_TOO_MANY));
            }
            if titles.iter().any(|t| t.trim().is_empty()) {
                return Err(refused(QUIET_BLANK));
            }
            if titles.iter().any(|t| t.chars().count() > QUIET_TITLE_MAX_CHARS) {
                return Err(refused(QUIET_TOO_LONG));
            }
            let list = serde_json::to_string(titles).map_err(anyhow::Error::from)?;
            write_all(
                pool,
                &[
                    (QUIET_TITLES_KEY, &list),
                    (QUIET_MATCH_KEY, matching.as_str()),
                    (QUIET_MENUBAR_KEY, flag(*menubar)),
                    (QUIET_REMINDERS_KEY, flag(*reminders)),
                ],
            )
            .await?;
        }
        S::HourHeight(px) => {
            write(pool, HOUR_HEIGHT_KEY, &px.clamp(&HOUR_HEIGHT_MIN, &HOUR_HEIGHT_MAX).to_string()).await?;
        }
        S::TasksWidth(px) => {
            write(pool, TASKS_WIDTH_KEY, &px.clamp(&TASKS_WIDTH_MIN, &TASKS_WIDTH_MAX).to_string()).await?;
        }
        S::DateFormat(format) => write(pool, DATE_FORMAT_KEY, format.as_str()).await?,
        S::TimeFormat(format) => write(pool, TIME_FORMAT_KEY, format.as_str()).await?,
        S::TemperatureUnit(unit) => write(pool, TEMPERATURE_UNIT_KEY, unit.as_str()).await?,
        S::WeekStart(start) => {
            write_all(pool, &[(WEEK_START_KEY, start.as_str()), (WEEK_STARTS_TODAY_KEY, "0")]).await?;
        }
        S::WeekStartsToday(on) => write(pool, WEEK_STARTS_TODAY_KEY, flag(*on)).await?,
        S::ShowWeekNumbers(on) => write(pool, SHOW_WEEK_NUMBERS_KEY, flag(*on)).await?,
        S::WeekViewDays(days) => {
            if !matches!(days, 3 | 5 | 7) {
                return Err(refused("the rolling week can show 3, 5, or 7 days"));
            }
            write(pool, WEEK_VIEW_DAYS_KEY, &days.to_string()).await?;
        }
        S::VisibleHours { start, end } => {
            if start >= end || *end > 24 {
                return Err(refused("Start time must be before end time."));
            }
            write(pool, VISIBLE_HOURS_KEY, &format!("{start},{end}")).await?;
        }
        S::VisibleHoursFit(on) => write(pool, VISIBLE_HOURS_FIT_KEY, flag(*on)).await?,
        S::HideWeekends(on) => write(pool, HIDE_WEEKENDS_KEY, flag(*on)).await?,
        S::CombineIdenticalEvents(on) => write(pool, COMBINE_IDENTICAL_EVENTS_KEY, flag(*on)).await?,
        S::ShowDeclinedEvents(on) => write(pool, SHOW_DECLINED_EVENTS_KEY, flag(*on)).await?,
        S::CalendarGroups(groups) => {
            let groups = validate_calendar_groups(groups).map_err(SetError::Refused)?;
            let json = serde_json::to_string(&groups).map_err(|e| SetError::Failed(e.into()))?;
            write(pool, CALENDAR_GROUPS_KEY, &json).await?;
        }
        S::DefaultView(view) => {
            write_all(pool, &[(DEFAULT_VIEW_KEY, view.as_str()), (DEFAULT_VIEW_FOLLOWS_LAST_KEY, "0")])
                .await?;
        }
        S::DefaultViewFollowsLast(on) => write(pool, DEFAULT_VIEW_FOLLOWS_LAST_KEY, flag(*on)).await?,
        S::LastView(view) => write(pool, LAST_VIEW_KEY, view.as_str()).await?,
        S::TaskSort(sort) => write(pool, TASK_SORT_KEY, sort.as_str()).await?,
    }
    Ok(())
}

/// What a stored setting changes in the running app, in the same breath as
/// the write: a control whose effect waits for the next launch cannot be told
/// from one that does nothing.
async fn apply(app: &tauri::AppHandle, state: &AppState, setting: &Setting) {
    use Setting as S;
    match setting {
        S::WeatherEnabled(true) => {
            crate::weather::refresh_soon(app.clone(), state.pool.clone(), state.demo, true);
        }
        S::TrayIcon(on) => crate::tray::set_visible(app, *on),
        // Re-read rather than taken from the setting: the palette depends on
        // all three rows, and the one just written is already among them.
        S::Appearance(_) | S::AutoLightTheme(_) | S::AutoDarkTheme(_) => {
            let palette = crate::theme::resolve(
                crate::theme::omarchy_theme_dir().as_deref(),
                appearance(&state.pool).await,
                auto_pair(&state.pool).await,
            );
            let dark = palette.is_dark;
            // GTK settings must not be touched from a command's thread.
            let _ = app.run_on_main_thread(move || crate::apply_gtk_dark_hint(dark));
            use tauri::Emitter;
            let _ = app.emit("theme-changed", palette);
        }
        S::WindowFrame(frame) => apply_window_frame(app, *frame),
        S::QuitOnClose(on) => state.quit_on_close.store(*on, std::sync::atomic::Ordering::Relaxed),
        S::StartOnLogin(mode) => crate::tray::apply_autostart(app, state.demo, mode.registers()),
        S::InterfaceScalePercent(percent) => apply_interface_scale(app, *percent),
        _ => {}
    }
    if setting.shows_on_menu_surfaces() {
        refresh_menu_surfaces(app, state).await;
    }
}

/// Stores one setting, applies it, and answers with the settings now in force.
#[tauri::command]
pub async fn set_setting(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    setting: Setting,
) -> Result<AppSettings, String> {
    if let Setting::HistorySpan(months) = setting {
        // Serialize the database commit and its runtime update. Two windows
        // saving at once must leave both using the same span.
        let mut current = state.history_months.lock().await;
        store(&state.pool, &setting).await.map_err(SetError::shown)?;
        let previous = std::mem::replace(&mut *current, months);
        drop(current);
        let now = crate::now_ms();
        if history_window(now, months).0 < history_window(now, previous).0 {
            crate::sync_loop::SyncRequest::WiderHistory.request(&app);
        }
    } else {
        store(&state.pool, &setting).await.map_err(SetError::shown)?;
        apply(&app, &state, &setting).await;
    }
    Ok(read_settings(&state.pool).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn pool() -> SqlitePool {
        omacal_store::connect_memory().await.unwrap()
    }

    /// **The wire shape is the contract with `settings.ts`**, so every key it
    /// sends is read here as the UI spells it: camelCase keys, a bare value
    /// for a single field, an object with camelCase fields for a grouped one,
    /// and an absent optional field meaning `None`.
    #[test]
    fn every_key_the_form_sends_reads_as_its_setting() {
        use serde_json::json;
        let read = |v: serde_json::Value| -> Setting {
            serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("{v}: {e}"))
        };
        assert!(matches!(read(json!({"key": "syncIntervalMs", "value": 120000})), Setting::SyncIntervalMs(120_000)));
        assert!(matches!(read(json!({"key": "historySpan", "value": 60})), Setting::HistorySpan(60)));
        assert!(matches!(read(json!({"key": "showDeclinedEvents", "value": true})), Setting::ShowDeclinedEvents(true)));
        assert!(matches!(read(json!({"key": "secondTimezone", "value": null})), Setting::SecondTimezone(None)));
        assert!(matches!(read(json!({"key": "defaultCalendarId", "value": 4})), Setting::DefaultCalendarId(Some(4))));
        assert!(matches!(read(json!({"key": "fallbackReminderMinutes", "value": [10]})), Setting::FallbackReminderMinutes(ref m) if m == &[10]));
        assert!(matches!(read(json!({"key": "startOnLogin", "value": "background"})), Setting::StartOnLogin(StartOnLogin::Background)));
        assert!(matches!(read(json!({"key": "lastView", "value": "bigyear"})), Setting::LastView(_)));
        assert!(matches!(
            read(json!({"key": "appearancePreferences", "value": {
                "backgroundTransparency": 10.0, "eventTransparency": 5.0, "eventCornerStyle": "square"}})),
            Setting::AppearancePreferences { inactive_background_transparency: None, .. }
        ));
        assert!(matches!(
            read(json!({"key": "menubarPreferences", "value": {"dayView": true, "label": false, "joinMinutes": 5, "labelHours": 12}})),
            Setting::MenubarPreferences { day_view: true, label: false, join_minutes: 5, label_hours: 12 }
        ));
        assert!(matches!(
            read(json!({"key": "menubarSections", "value": {"earlier": "off", "tomorrow": true, "daysAhead": 2}})),
            Setting::MenubarSections { tomorrow: true, days_ahead: 2, .. }
        ));
        // `match` on the wire, `matching` in Rust: a keyword cannot be a field.
        assert!(matches!(
            read(json!({"key": "quietEvents", "value": {"titles": ["Unavailable"], "match": "contains", "menubar": true, "reminders": false}})),
            Setting::QuietEvents { ref titles, matching: omacal_core::quiet::QuietMatch::Contains, menubar: true, reminders: false } if titles == &["Unavailable"]
        ));
        assert!(matches!(read(json!({"key": "visibleHours", "value": {"start": 6, "end": 22}})), Setting::VisibleHours { start: 6, end: 22 }));
        assert!(matches!(read(json!({"key": "visibleHoursFit", "value": true})), Setting::VisibleHoursFit(true)));
        assert!(matches!(read(json!({"key": "showWeekNumbers", "value": true})), Setting::ShowWeekNumbers(true)));
        assert!(matches!(read(json!({"key": "keepRemindersOnScreen", "value": true})), Setting::KeepRemindersOnScreen(true)));
        assert!(matches!(read(json!({"key": "hideWeekends", "value": true})), Setting::HideWeekends(true)));
        assert!(matches!(read(json!({"key": "trayIconWhite", "value": true})), Setting::TrayIconWhite(true)));
        assert!(matches!(
            read(json!({"key": "calendarGroups", "value": [{"name": "Work", "calendarIds": [1, 2]}]})),
            Setting::CalendarGroups(ref g) if g == &[CalendarGroup { name: "Work".into(), calendar_ids: vec![1, 2] }]
        ));
        assert!(matches!(
            read(json!({"key": "menubarDateFormat", "value": {"format": "custom", "custom": "%-d"}})),
            Setting::MenubarDateFormat { .. }
        ));
        assert!(matches!(read(json!({"key": "autoLightTheme", "value": "rose-pine-dawn"})), Setting::AutoLightTheme(crate::theme::Appearance::RosePineDawn)));
        assert!(matches!(read(json!({"key": "autoDarkTheme", "value": "tokyo-night"})), Setting::AutoDarkTheme(crate::theme::Appearance::TokyoNight)));
        assert!(matches!(read(json!({"key": "useOmarchyFont", "value": true})), Setting::UseOmarchyFont(true)));
        // A key this build does not know is an error, not a silent no-op.
        assert!(serde_json::from_value::<Setting>(json!({"key": "noSuchSetting", "value": 1})).is_err());
    }

    /// A refusal is shown as written; a failed write is not. The refusal is
    /// ours and names what to change; the failure's text is the database's.
    #[test]
    fn a_refusal_is_shown_and_a_failure_goes_through_the_allowlist() {
        assert_eq!(SetError::Refused("Pick one.".into()).shown(), "Pick one.");
        let failed = SetError::Failed(anyhow::anyhow!("disk I/O error at /home/someone/.local/share"));
        let shown = failed.shown();
        assert!(!shown.contains("/home"), "the path reached the form: {shown}");
        assert_eq!(shown, crate::errors::user_facing(&anyhow::anyhow!("anything unlisted")));
    }

    /// `set_setting` without the running app: store, then read back what
    /// the form would be answered with.
    async fn set(p: &SqlitePool, setting: Setting) -> Result<AppSettings, String> {
        store(p, &setting).await.map_err(SetError::shown)?;
        Ok(read_settings(p).await)
    }

    #[tokio::test]
    async fn visible_hours_default_and_reject_invalid_stored_ranges() {
        let p = pool().await;
        assert_eq!(visible_hours(&p).await, (0, 24));
        write(&p, "visible_hours", "5,23").await.unwrap();
        let settings = read_settings(&p).await;
        assert_eq!((settings.visible_start_hour, settings.visible_end_hour), (5, 23));
        for value in ["5,5", "23,5", "0,25", "-1,23", "oops"] {
            write(&p, "visible_hours", value).await.unwrap();
            assert_eq!(visible_hours(&p).await, (0, 24));
        }
    }

    /// #216: a change to the quiet list rewrites the widget's feed and the
    /// tray on the spot, as every other choice those surfaces show does.
    #[test]
    fn a_quiet_list_change_rebuilds_the_menu_surfaces() {
        let change = Setting::QuietEvents {
            titles: vec!["Unavailable".into()],
            matching: omacal_core::quiet::QuietMatch::Exact,
            menubar: true,
            reminders: true,
        };
        assert!(change.shows_on_menu_surfaces());
    }

    /// #216. Nothing listed by default, and both switches on: a title somebody
    /// lists is one they asked to stop hearing about. Kept as typed (folded
    /// where it is used), and the agenda's mark ignores the switches.
    #[tokio::test]
    async fn quiet_titles_default_to_none_with_both_switches_on_and_store_as_one_choice() {
        use omacal_core::quiet::QuietMatch;
        let p = pool().await;
        let d = read_settings(&p).await;
        assert!(d.quiet_titles.is_empty());
        assert_eq!(d.quiet_match, QuietMatch::Exact);
        assert!(d.quiet_menubar, "menu bar on by default");
        assert!(d.quiet_reminders, "reminders on by default");

        store(&p, &Setting::QuietEvents {
            titles: vec!["Unavailable".into(), " Focus time ".into()],
            matching: QuietMatch::Contains,
            menubar: true,
            reminders: false,
        }).await.unwrap();
        let s = read_settings(&p).await;
        assert_eq!(s.quiet_titles, ["Unavailable", " Focus time "], "stored as typed");
        assert_eq!(s.quiet_match, QuietMatch::Contains);
        assert!(s.quiet_menubar);
        assert!(!s.quiet_reminders);
        assert!(s.quiet_for_menubar().matches(Some("Focus time (AM)")));
        assert!(!s.quiet_for_reminders().matches(Some("Unavailable")), "its switch is off");
        assert!(quiet_titles(&p).await.matches(Some("Unavailable")), "the agenda's mark follows the list alone");

        // Hand-edited rows that do not parse are no list and Exact, not errors.
        write(&p, QUIET_TITLES_KEY, "not json").await.unwrap();
        write(&p, QUIET_MATCH_KEY, "regex").await.unwrap();
        let s = read_settings(&p).await;
        assert!(s.quiet_titles.is_empty());
        assert_eq!(s.quiet_match, QuietMatch::Exact);
    }

    #[tokio::test]
    async fn quiet_titles_refuse_a_blank_an_overlong_or_one_too_many_and_land_nothing() {
        use omacal_core::quiet::QuietMatch;
        let p = pool().await;
        let with = |titles: Vec<String>, on: bool| Setting::QuietEvents { titles, matching: QuietMatch::Exact, menubar: on, reminders: on };
        store(&p, &with(vec!["Unavailable".into()], true)).await.unwrap();
        for (titles, why) in [
            (vec!["Lunch".to_string(), "   ".to_string()], QUIET_BLANK),
            (vec!["x".repeat(QUIET_TITLE_MAX_CHARS + 1)], QUIET_TOO_LONG),
            (vec!["t".to_string(); QUIET_TITLES_MAX + 1], QUIET_TOO_MANY),
        ] {
            match store(&p, &with(titles, false)).await {
                Err(SetError::Refused(m)) => assert_eq!(m, why),
                other => panic!("expected {why:?}, got {other:?}"),
            }
        }
        let s = read_settings(&p).await;
        assert_eq!(s.quiet_titles, ["Unavailable"], "a refused write lands nothing");
        assert!(s.quiet_menubar && s.quiet_reminders, "not even its switches");
        // The limits themselves are allowed.
        let full = vec!["x".repeat(QUIET_TITLE_MAX_CHARS); QUIET_TITLES_MAX];
        store(&p, &with(full.clone(), true)).await.unwrap();
        assert_eq!(read_settings(&p).await.quiet_titles, full);
    }

    #[tokio::test]
    async fn menubar_sections_default_to_a_glance_and_refuse_out_of_range_values() {
        let p = pool().await;
        let d = read_settings(&p).await;
        assert_eq!(d.menubar_earlier, MenubarEarlier::Folded);
        assert!(d.menubar_tomorrow);
        assert_eq!(d.menubar_days_ahead, 0, "a glance is not a planner");
        store(&p, &Setting::MenubarSections { earlier: "off".into(), tomorrow: false, days_ahead: 3 }).await.unwrap();
        let s = read_settings(&p).await;
        assert_eq!((s.menubar_earlier, s.menubar_tomorrow, s.menubar_days_ahead), (MenubarEarlier::Off, false, 3));
        // Refused, and atomically: nothing of a bad write lands.
        assert!(store(&p, &Setting::MenubarSections { earlier: "expanded".into(), tomorrow: true, days_ahead: 1 }).await.is_err());
        assert!(store(&p, &Setting::MenubarSections { earlier: "folded".into(), tomorrow: true, days_ahead: 7 }).await.is_err());
        let s = read_settings(&p).await;
        assert_eq!((s.menubar_earlier, s.menubar_tomorrow, s.menubar_days_ahead), (MenubarEarlier::Off, false, 3));
        // A hand-edited row out of range reads as the default, like the Join window.
        write(&p, "menubar_days_ahead", "40").await.unwrap();
        assert_eq!(read_settings(&p).await.menubar_days_ahead, 0);
    }

    /// The About pane's links, as a pair rather than as a URL the page sends.
    /// A name that is not one of the two is refused rather than opened, which
    /// is the whole point of resolving them here.
    #[test]
    fn only_the_two_project_links_can_be_opened() {
        assert!(open_project_link("https://example.com".into()).is_err());
        assert!(open_project_link("Repository".into()).is_err());
        assert!(open_project_link(String::new()).is_err());
    }

    #[tokio::test]
    async fn popup_view_changes_preserve_label_and_join_preferences() {
        let p = pool().await;
        store(&p, &Setting::MenubarPreferences { day_view: false, label: false, join_minutes: 15, label_hours: 24 }).await.unwrap();
        for day_view in [true, false] {
            store(&p, &Setting::MenubarDayView(day_view)).await.unwrap();
            let stored = read_settings(&p).await;
            assert_eq!(stored.menubar_day_view, day_view);
            assert!(!stored.menubar_label);
            assert_eq!(stored.menubar_join_minutes, 15);
        }
    }

    #[tokio::test]
    async fn menubar_preferences_persist_and_refuse_invalid_windows_atomically() {
        let p = pool().await;
        let initial = read_settings(&p).await;
        assert!(!initial.menubar_day_view);
        assert!(initial.menubar_label);
        assert_eq!(initial.menubar_join_minutes, 5);
        store(&p, &Setting::MenubarPreferences { day_view: true, label: false, join_minutes: 0, label_hours: 24 }).await.unwrap();
        let stored = read_settings(&p).await;
        assert!(stored.menubar_day_view);
        assert!(!stored.menubar_label);
        assert_eq!(stored.menubar_join_minutes, 0);
        assert!(store(&p, &Setting::MenubarPreferences { day_view: false, label: true, join_minutes: 61, label_hours: 24 }).await.is_err());
        assert!(read_settings(&p).await.menubar_day_view);
        store(&p, &Setting::MenubarPreferences { day_view: false, label: true, join_minutes: 60, label_hours: 24 }).await.unwrap();
        assert_eq!(read_settings(&p).await.menubar_join_minutes, 60);
    }

    /// #167: how far ahead the bar's label reaches for the next meeting. A
    /// day unless chosen, one of the offered spans only, and a stray row
    /// lands on the day.
    #[tokio::test]
    async fn the_label_horizon_is_a_day_unless_chosen_and_only_an_offered_span() {
        let p = pool().await;
        assert_eq!(read_settings(&p).await.menubar_label_hours, 24);
        store(&p, &Setting::MenubarPreferences { day_view: false, label: true, join_minutes: 5, label_hours: 4 }).await.unwrap();
        assert_eq!(read_settings(&p).await.menubar_label_hours, 4);
        assert!(store(&p, &Setting::MenubarPreferences { day_view: false, label: true, join_minutes: 5, label_hours: 5 }).await.is_err());
        assert_eq!(read_settings(&p).await.menubar_label_hours, 4, "a refusal stores nothing");
        write(&p, MENUBAR_LABEL_HOURS_KEY, "999").await.unwrap();
        assert_eq!(read_settings(&p).await.menubar_label_hours, 24);
    }

    /// "Show meetings I've declined" decides what the views get: off, a
    /// declined meeting is left out ([`crate::commands::without_declined`]);
    /// on, it comes back to be drawn struck through.
    #[tokio::test]
    async fn the_views_leave_out_declined_meetings_until_asked_for_them() {
        let p = pool().await;
        let mut declined = omacal_store::StoredEvent {
            id: 1, calendar_id: 1, google_id: "lunch".into(), summary: None, location: None,
            start_utc: 0, end_utc: 3_600_000, start_tz: "UTC".into(), end_tz: "UTC".into(),
            is_all_day: false, recurrence: None, recurring_event_id: None, original_start_utc: None,
            status: "confirmed".into(), self_response: Some("declined".into()), conference_uri: None,
            color_hex: None, calendar_timezone: "UTC".into(), description: None, etag: None,
            sequence: 0, organizer_email: None, guests_can_modify: false,
            transparency: "opaque".into(), visibility: "default".into(), attendees: Vec::new(),
            reminders: Default::default(), calendar_default_reminders: Vec::new(),
        };
        let mut accepted = declined.clone();
        accepted.google_id = "standup".into();
        accepted.self_response = Some("accepted".into());
        declined.id = 2;
        let ids = |v: Vec<omacal_store::StoredEvent>| v.into_iter().map(|e| e.google_id).collect::<Vec<_>>();

        assert_eq!(ids(shown_events(&p, vec![declined.clone(), accepted.clone()]).await), ["standup"]);
        let s = set(&p, Setting::ShowDeclinedEvents(true)).await.unwrap();
        assert!(s.show_declined_events);
        assert_eq!(ids(shown_events(&p, vec![declined.clone(), accepted.clone()]).await), ["lunch", "standup"]);
        set(&p, Setting::ShowDeclinedEvents(false)).await.unwrap();
        assert_eq!(ids(shown_events(&p, vec![declined, accepted]).await), ["standup"]);
    }

    /// A fresh install has written none of these, and that is the ordinary
    /// case rather than an error.
    #[tokio::test]
    async fn absent_settings_read_as_their_defaults() {
        let s = read_settings(&pool().await).await;
        assert!(!s.show_declined_events, "declined meetings stay out of sight until asked for");
        assert_eq!(s.sync_interval_ms, crate::sync_loop::DEFAULT_INTERVAL_MS);
        assert_eq!(s.history_span, DEFAULT_HISTORY_MONTHS, "a fresh install keeps two years");
        assert!(s.notifications_enabled, "reminders must be on until turned off");
        assert!(s.task_notifications_enabled, "and so must a task's own announcement (#137)");
        assert_eq!(s.min_sync_interval_ms, crate::sync_loop::MIN_INTERVAL_MS);
        assert!(!s.list_mode, "a fresh install draws the grid, not a list");
        assert!(!s.show_date, "a fresh install wears the mark, not the date");
        assert_eq!(s.hour_height, HOUR_HEIGHT_DEFAULT, "a fresh install draws 70px hours");
        assert_eq!(
            s.fallback_reminder_minutes,
            vec![60, 10],
            "shipped as 60 and 10, not empty — an empty default is today's silence again"
        );
        assert_eq!(s.default_calendar_id, None, "no choice made is the old rule, not an id");
        assert_eq!(
            s.default_event_duration_minutes,
            60,
            "new events remain one hour long until somebody chooses otherwise",
        );
        let baseline = appearance_baseline(crate::theme::omarchy_theme_dir().is_some());
        assert_eq!(
            s.background_transparency,
            baseline as f64,
            "a fresh install starts at this desktop's baseline: 4 where Omarchy blended the window, 0 elsewhere",
        );
        assert_eq!(
            s.event_transparency,
            baseline as f64,
            "event alpha starts at the same baseline",
        );
        assert_eq!(
            s.event_corner_style,
            EventCornerStyle::Rounded,
            "existing event shapes stay rounded",
        );
        assert_eq!(
            s.time_format,
            TimeFormat::H24,
            "the clock the app has always drawn, so no installed copy changes under its user"
        );
        assert_eq!(
            s.default_view,
            DefaultView::Week,
            "the view every existing install already opens on"
        );
        assert!(!s.default_view_follows_last, "fixed by default, not \"last\"");
        assert_eq!(s.last_view, DefaultView::Week, "nothing recorded yet");
        assert_eq!(
            s.week_start,
            WeekStart::Monday,
            "the week omacal has always drawn"
        );
        assert!(!s.week_starts_today, "a fresh install keeps the calendar-aligned week");
        assert_eq!(s.week_view_days, 7, "the old Week view has seven columns");
        assert_eq!(
            s.start_on_login,
            StartOnLogin::Off,
            "nothing goes into a login without a yes; installs that predate the question were \
             given an explicit answer by migration 0018, so absent is a fresh install"
        );
        assert!(!s.start_on_login_asked, "and the question has not been put yet");
        assert_eq!(
            s.temperature_unit,
            TemperatureUnit::Celsius,
            "the unit omacal has always drawn, so no installed copy changes under its user"
        );
        assert_eq!(
            s.window_frame,
            if cfg!(target_os = "macos") { None } else { Some(WindowFrame::Auto) },
            "no frame under Hyprland and one everywhere else — what every install already \
             had, plus the frame the other desktops were missing; and on macOS no row at all"
        );
    }

    /// Every spelling round-trips, and an unrecognised row reads as `Auto` —
    /// the same polarity rule its neighbours take. Read through the parse
    /// rather than `read_settings`, which on macOS reports no row at all
    /// (pinned by [`absent_settings_read_as_their_defaults`]).
    #[tokio::test]
    async fn the_window_frame_round_trips_and_falls_back_to_auto() {
        let p = pool().await;
        for frame in [WindowFrame::Shown, WindowFrame::Hidden, WindowFrame::Auto] {
            write(&p, WINDOW_FRAME_KEY, frame.as_str()).await.unwrap();
            assert_eq!(window_frame(&p).await, frame);
        }
        for stored in ["", "Shown", "on", "1", "🪟"] {
            write(&p, WINDOW_FRAME_KEY, stored).await.unwrap();
            assert_eq!(
                window_frame(&p).await,
                WindowFrame::Auto,
                "{stored:?} is not a spelling this version writes",
            );
        }
    }

    /// Every spelling this version writes comes back, from the wire's own
    /// shape; anything else is the desktop's default, which is the map window
    /// only on Omarchy.
    #[tokio::test]
    async fn the_location_click_round_trips_and_defaults_by_desktop() {
        let p = pool().await;
        for (wire, choice) in [
            ("map-window", LocationClick::MapWindow),
            ("map-app", LocationClick::MapApp),
            ("copy", LocationClick::Copy),
        ] {
            let setting: Setting = serde_json::from_value(serde_json::json!({"key": "locationClick", "value": wire})).unwrap();
            store(&p, &setting).await.unwrap();
            assert_eq!(read(&p, LOCATION_CLICK_KEY).await.as_deref(), Some(wire));
            assert_eq!(location_click(&p).await, choice);
            for omarchy in [true, false] {
                assert_eq!(parse_location_click(Some(wire), omarchy), choice, "a stored choice ignores the desktop");
            }
        }
        assert!(serde_json::from_value::<Setting>(serde_json::json!({"key": "locationClick", "value": "browser"})).is_err());
        for stored in [None, Some(""), Some("Copy"), Some("map"), Some("🗺")] {
            assert_eq!(parse_location_click(stored, true), LocationClick::MapWindow, "{stored:?} on Omarchy");
            assert_eq!(parse_location_click(stored, false), LocationClick::MapApp, "{stored:?} elsewhere");
        }
    }

    /// The whole rule as a table: a pinned choice ignores the desktop, and
    /// `Auto` is the frame's absence exactly where a compositor tiles.
    #[test]
    fn the_frame_follows_the_desktop_only_when_asked_to() {
        for tiled in [true, false] {
            assert!(decorated(WindowFrame::Shown, tiled), "shown means shown, tiled or not");
            assert!(!decorated(WindowFrame::Hidden, tiled), "hidden means hidden, tiled or not");
        }
        assert!(!decorated(WindowFrame::Auto, true), "Hyprland closes and moves the window itself");
        assert!(decorated(WindowFrame::Auto, false), "anywhere else the frame is what you grab");
    }

    /// Every spelling the row can hold, and where each one lands.
    #[tokio::test]
    async fn the_login_choice_round_trips_and_defaults_forgivingly() {
        let p = pool().await;
        assert_eq!(start_on_login(&p).await, StartOnLogin::Off, "before anybody writes anything");

        for mode in [StartOnLogin::Off, StartOnLogin::Background, StartOnLogin::Open] {
            write(&p, AUTOSTART_KEY, mode.as_str()).await.unwrap();
            assert_eq!(start_on_login(&p).await, mode);
            assert_eq!(read_settings(&p).await.start_on_login, mode, "and the form is told");
        }

        // The boolean spelling `main` carried for a few hours, still read
        // rather than silently reverting somebody's choice.
        write(&p, AUTOSTART_KEY, "0").await.unwrap();
        assert_eq!(start_on_login(&p).await, StartOnLogin::Off);

        // Garbage, and a spelling some future version might write, both land
        // on the default rather than on the state that changes the machine.
        write(&p, AUTOSTART_KEY, "yes-please").await.unwrap();
        assert_eq!(start_on_login(&p).await, StartOnLogin::Off);
    }

    /// An answer, from the first-run card or from Settings, is the consent
    /// the login entry waits for: the mode and "asked" land together.
    #[tokio::test]
    async fn answering_how_to_start_on_login_counts_as_asked() {
        let p = pool().await;
        let s = set(&p, Setting::StartOnLogin(StartOnLogin::Background)).await.unwrap();
        assert_eq!(s.start_on_login, StartOnLogin::Background);
        assert!(s.start_on_login_asked);

        // "Don't start it" is an answer too, not a reason to ask again.
        let s = set(&p, Setting::StartOnLogin(StartOnLogin::Off)).await.unwrap();
        assert_eq!(s.start_on_login, StartOnLogin::Off);
        assert!(s.start_on_login_asked);
    }

    /// Migration 0018, replayed against the three kinds of database it meets
    /// at the first launch of the version that asks.
    #[tokio::test]
    async fn migration_0018_turns_assumed_consent_into_a_question() {
        const SQL: &str =
            include_str!("../../crates/omacal-store/migrations/0018_start_on_login_is_asked.sql");
        async fn replay(p: SqlitePool) -> SqlitePool {
            sqlx::raw_sql(SQL).execute(&p).await.unwrap();
            p
        }

        // Chose in Settings before: that was an answer, so nobody is asked again.
        let p = pool().await;
        write(&p, AUTOSTART_KEY, "open").await.unwrap();
        let p = replay(p).await;
        assert_eq!(start_on_login(&p).await, StartOnLogin::Open, "their choice stands");
        assert!(read_settings(&p).await.start_on_login_asked);

        // In use, never chose: still starts at login, so reminders survive the
        // update, but in the background, and the question is still to come.
        let p = pool().await;
        sqlx::query("INSERT INTO accounts (google_sub, email, created_at) VALUES ('s','e@x',0)")
            .execute(&p).await.unwrap();
        sqlx::query(
            "INSERT INTO calendars (account_id, google_id, summary, timezone, access_role)
             VALUES (1, 'primary', 'Work', 'UTC', 'owner')",
        )
        .execute(&p).await.unwrap();
        let p = replay(p).await;
        assert_eq!(start_on_login(&p).await, StartOnLogin::Background);
        assert!(!read_settings(&p).await.start_on_login_asked);

        // Fresh: nothing written, so nothing registered until they say yes.
        let p = replay(pool().await).await;
        assert_eq!(read(&p, AUTOSTART_KEY).await, None);
        assert_eq!(start_on_login(&p).await, StartOnLogin::Off);
        assert!(!read_settings(&p).await.start_on_login_asked);
    }

    /// The four spans the form offers, and nothing else. A stray row reads as
    /// two years, the fresh-install default — a value this version did not
    /// write lands on the default rather than on a wider sync.
    #[tokio::test]
    async fn history_span_is_one_of_the_offered_values_and_a_stray_reads_as_two_years() {
        let p = pool().await;
        assert_eq!(HISTORY_SPANS, [6, 24, 60, 0]);
        assert_eq!(read_settings(&p).await.history_span, 24, "absent is two years");

        for months in HISTORY_SPANS {
            let s = set(&p, Setting::HistorySpan(months)).await.unwrap();
            assert_eq!(s.history_span, months);
            assert_eq!(read(&p, HISTORY_SPAN_KEY).await, Some(months.to_string()));
        }

        let err = set(&p, Setting::HistorySpan(12)).await.unwrap_err();
        assert_eq!(err, HISTORY_SPAN_UNOFFERED);
        assert_eq!(read_settings(&p).await.history_span, 0, "a refusal stores nothing");

        write(&p, HISTORY_SPAN_KEY, "999").await.unwrap();
        assert_eq!(read_settings(&p).await.history_span, 24, "a stray row is the default");
        write(&p, HISTORY_SPAN_KEY, "forever").await.unwrap();
        assert_eq!(read_settings(&p).await.history_span, 24);
    }

    /// Each span's window. Ahead is a year for all of them. Six months stays
    /// 180 days, which is the window sync already kept; everything starts at
    /// 1900 and does not slide, while its end still does.
    #[test]
    fn each_history_span_has_one_window() {
        const DAY: i64 = 24 * 3_600_000;
        let now = 1_786_341_600_000_i64; // Mon 10 Aug 2026 09:00 Europe/Sofia
        assert_eq!(history_window(now, 6), (now - 180 * DAY, now + 365 * DAY));
        assert_eq!(history_window(now, 24), (now - 2 * 365 * DAY, now + 365 * DAY));
        assert_eq!(history_window(now, 60), (now - 5 * 365 * DAY, now + 365 * DAY));
        let (from, to) = history_window(now, 0);
        assert_eq!(to, now + 365 * DAY, "ahead stays a year");
        assert_eq!(omacal_sync::to_rfc3339(from), "1900-01-01T00:00:00Z");
        assert_eq!(history_window(now, 0).0, history_window(now + 400 * DAY, 0).0, "the start does not slide");
        assert_ne!(history_window(now, 0).1, history_window(now + 2 * DAY, 0).1, "the end still does");
        assert_eq!(history_window(now, 999), history_window(now, 24), "a stray span is two years");
        assert!(history_window(now, 6).0 < now && now < history_window(now, 6).1);
    }

    async fn shrink_calendar_and_feed() -> (SqlitePool, i64) {
        const DAY: i64 = 86_400_000;
        let p = pool().await;
        sqlx::query("INSERT INTO accounts (google_sub, email, created_at, provider)
                     VALUES ('s','a',0,'google'), ('feed','b',0,'webcal')")
            .execute(&p).await.unwrap();
        sqlx::query("INSERT INTO calendars (account_id, google_id, summary, timezone, access_role)
                     VALUES (1,'primary','Work','UTC','owner'), (2,'feed','Feed','UTC','reader')")
            .execute(&p).await.unwrap();
        let edge = history_window(crate::now_ms(), 6).0.div_euclid(DAY) * DAY;
        sqlx::query("INSERT INTO events (calendar_id, google_id, start_utc, end_utc,
                                         recurrence, recurring_event_id, original_start_utc,
                                         status, start_tz, end_tz, updated_at) VALUES
            (1,'old',?1,?1,NULL,NULL,NULL,'confirmed','UTC','UTC',0),
            (2,'old',?1,?1,NULL,NULL,NULL,'confirmed','UTC','UTC',0),
            (1,'series',?1,?2,'RRULE:FREQ=WEEKLY',NULL,NULL,'confirmed','UTC','UTC',0),
            (1,'cancelled',?3,?3,NULL,'series',?3,'cancelled','UTC','UTC',0),
            (1,'expired',?1,?1,NULL,'series',?1,'cancelled','UTC','UTC',0)")
            .bind(edge - 8 * DAY).bind(edge - 5 * DAY).bind(edge - DAY)
            .execute(&p).await.unwrap();

        set(&p, Setting::HistorySpan(6)).await.unwrap();
        (p, edge)
    }

    #[tokio::test]
    async fn history_shrink_preserves_webcal_history() {
        let (p, _) = shrink_calendar_and_feed().await;
        set(&p, Setting::HistorySpan(24)).await.unwrap();
        let calendars: Vec<i64> = sqlx::query_scalar("SELECT calendar_id FROM events WHERE google_id = 'old'")
            .fetch_all(&p).await.unwrap();
        assert_eq!(calendars, [2], "only the windowed calendar should lose its old event");
    }

    #[tokio::test]
    async fn history_shrink_does_not_report_local_removals_as_meeting_changes() {
        let (p, _) = shrink_calendar_and_feed().await;
        let changes: Vec<String> = sqlx::query_scalar("SELECT gid FROM event_changes")
            .fetch_all(&p).await.unwrap();
        assert_eq!(changes, ["cancelled"], "only the real, retained cancellation is news");
    }

    #[tokio::test]
    async fn history_shrink_keeps_a_cancelled_multiday_slot_off_the_grid() {
        const DAY: i64 = 86_400_000;
        let (p, edge) = shrink_calendar_and_feed().await;
        let cancellations: Vec<String> = sqlx::query_scalar("SELECT google_id FROM events WHERE status = 'cancelled'")
            .fetch_all(&p).await.unwrap();
        assert_eq!(cancellations, ["cancelled"], "only the overlapping slot still matters");
        let rows = omacal_store::events_in_window(&p, edge, edge + DAY).await.unwrap();
        let day = |events: &[omacal_store::StoredEvent]| crate::commands::assemble_days(events, edge, 1, "UTC");
        assert!(day(&rows).days[0].events.is_empty(), "the cancelled occurrence stays off the grid");
        let master = rows.iter().find(|row| row.google_id == "series").unwrap();
        assert_eq!(day(std::slice::from_ref(master)).days[0].events.len(), 1, "the slot would otherwise appear");

    }

    #[tokio::test]
    async fn a_cancelled_all_day_slot_survives_until_its_own_local_midnight() {
        let p = pool().await;
        let instant = |s: &str| s.parse::<jiff::Timestamp>().unwrap().as_millisecond();
        let master = instant("2026-03-28T23:00:00Z"); // Berlin spring-forward Sunday
        let end = instant("2026-03-29T22:00:00Z");
        let autumn = instant("2026-10-24T22:00:00Z");
        let midnight = instant("2026-10-25T23:00:00Z");
        let edge = midnight - 30 * 60_000;
        sqlx::query("INSERT INTO accounts (google_sub,email,created_at) VALUES ('s','e',0);
                     INSERT INTO calendars (account_id,google_id,summary,timezone,access_role)
                     VALUES (1,'p','P','Europe/Berlin','owner')").execute(&p).await.unwrap();
        sqlx::query("INSERT INTO events (calendar_id,google_id,start_utc,end_utc,start_tz,end_tz,
                     is_all_day,updated_at,recurrence,recurring_event_id,original_start_utc,status) VALUES
                     (1,'master',?1,?2,'Europe/Berlin','Europe/Berlin',1,0,'RRULE:FREQ=WEEKLY',NULL,NULL,'confirmed'),
                     (1,'cancel',?3,?3,'Europe/Berlin','Europe/Berlin',1,0,NULL,'master',?3,'cancelled')")
            .bind(master).bind(end).bind(autumn).execute(&p).await.unwrap();
        for (cutoff, expected) in [(edge, true), (midnight, false)] {
            let mut tx = p.begin().await.unwrap();
            omacal_store::history::forget_events_ending_before(&mut tx, None, cutoff).await.unwrap();
            tx.commit().await.unwrap();
            let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM events WHERE google_id='cancel'")
                .fetch_one(&p).await.unwrap();
            assert_eq!(count == 1, expected, "storage at {cutoff}");
            let rows = omacal_store::events_in_window(&p, cutoff, midnight + 1).await.unwrap();
            assert_eq!(crate::commands::suppressed_slots(&rows).contains(&(1, "master", autumn)), expected,
                       "the view suppresses the occurrence through its whole civil day");
            if expected {
                let grid = |events: &[omacal_store::StoredEvent]| {
                    crate::commands::assemble_days(events, autumn, 1, "Europe/Berlin")
                };
                let master = rows.iter().find(|row| row.google_id == "master").unwrap();
                assert_eq!(grid(std::slice::from_ref(master)).all_day_events.len(), 1);
                assert!(grid(&rows).all_day_events.is_empty(), "the cancelled Sunday stays off the grid");
            }
        }
    }

    /// Shortening the span drops one-off rows that end before the new window,
    /// and leaves series masters and exceptions whose occurrence is still
    /// inside it. A longer span deletes nothing: those rows are what the next
    /// fetch is for.
    #[tokio::test]
    async fn a_shorter_span_drops_what_now_falls_outside_it() {
        let p = pool().await;
        sqlx::query("INSERT INTO accounts (google_sub, email, created_at) VALUES ('s','e@x',0)")
            .execute(&p).await.unwrap();
        sqlx::query(
            "INSERT INTO calendars (account_id, google_id, summary, timezone, access_role)
             VALUES (1, 'primary', 'Work', 'UTC', 'owner')",
        )
        .execute(&p).await.unwrap();

        let now = crate::now_ms();
        let edge = history_window(now, SPAN_6_MONTHS).0;
        let day = 24 * 3_600_000;
        let insert = |id: &str, start: i64, end: i64, recurrence: Option<&str>, master: Option<&str>, original: Option<i64>| {
            let id = id.to_string();
            let recurrence = recurrence.map(str::to_string);
            let master = master.map(str::to_string);
            let p = p.clone();
            async move {
                sqlx::query(
                    "INSERT INTO events (calendar_id, google_id, start_utc, end_utc, start_tz, end_tz,
                                         updated_at, recurrence, recurring_event_id, original_start_utc)
                     VALUES (1, ?1, ?2, ?3, 'UTC', 'UTC', 0, ?4, ?5, ?6)",
                )
                .bind(&id)
                .bind(start)
                .bind(end)
                .bind(recurrence)
                .bind(master)
                .bind(original)
                .execute(&p)
                .await
                .unwrap();
            }
        };
        insert("old", edge - 3 * day, edge - day, None, None, None).await;
        insert("recent", edge + day, edge + 2 * day, None, None, None).await;
        insert("series", edge - 10 * day, edge - 9 * day, Some("RRULE:FREQ=DAILY"), None, None).await;
        // Moved out of the window, but its original slot is still inside:
        // dropping it would let the master paint a ghost there.
        insert("kept-exception", edge - 3 * day, edge - day, None, Some("series"), Some(edge + day)).await;
        insert("old-exception", edge - 4 * day, edge - 2 * day, None, Some("series"), Some(edge - 3 * day)).await;
        insert("shown-exception", edge + day, edge + 2 * day, None, Some("series"), Some(edge - 5 * day)).await;

        let ancient = history_window(now, 0).0;
        sqlx::query(
            "INSERT INTO sync_state (calendar_id, sync_token, window_start, window_end)
             VALUES (1, 'ctag', ?1, ?2)",
        )
        .bind(ancient)
        .bind(now + 365 * day)
        .execute(&p)
        .await
        .unwrap();

        // Wider than the fresh default: nothing to drop.
        set(&p, Setting::HistorySpan(0)).await.unwrap();
        let ids = || async {
            sqlx::query_scalar::<_, String>("SELECT google_id FROM events ORDER BY google_id")
                .fetch_all(&p)
                .await
                .unwrap()
        };
        assert_eq!(
            ids().await,
            ["kept-exception", "old", "old-exception", "recent", "series", "shown-exception"],
            "lengthening the span deletes nothing"
        );

        set(&p, Setting::HistorySpan(SPAN_6_MONTHS)).await.unwrap();
        assert_eq!(
            ids().await,
            ["kept-exception", "recent", "series", "shown-exception"],
            "one-offs and exceptions that fall entirely outside go; masters and in-window exceptions stay"
        );
        let recorded: i64 = sqlx::query_scalar("SELECT window_start FROM sync_state WHERE calendar_id = 1")
            .fetch_one(&p)
            .await
            .unwrap();
        let edge_now = history_window(crate::now_ms(), SPAN_6_MONTHS).0;
        assert!(recorded >= edge - day && recorded <= edge_now + day, "the recorded start moved forward: {recorded}");
    }

    /// The two questions the mode answers, which are deliberately not the
    /// same question: `Background` still registers the entry.
    #[test]
    fn background_starts_on_login_it_just_does_not_open_a_window() {
        assert!(!StartOnLogin::Off.registers());
        assert!(StartOnLogin::Open.registers());
        assert!(
            StartOnLogin::Background.registers(),
            "background is a way of starting, not a way of not starting — reading it as \
             'no entry' would take the reminders away, which is the opposite of the ask"
        );

        assert!(StartOnLogin::Open.opens_window());
        assert!(!StartOnLogin::Background.opens_window());
    }

    /// `None` must clear a previously stored id back to the old rule — a
    /// choice that could only ever be changed, never unmade, is a trap.
    #[tokio::test]
    async fn the_default_calendar_round_trips_and_clears() {
        let p = pool().await;

        // Through the command's own body: the Tauri wrapper only adds State.
        write(&p, DEFAULT_CALENDAR_KEY, "8").await.unwrap();
        assert_eq!(read_settings(&p).await.default_calendar_id, Some(8));

        write(&p, DEFAULT_CALENDAR_KEY, "").await.unwrap();
        assert_eq!(read_settings(&p).await.default_calendar_id, None);
    }

    /// #138: the interface scale is stored as chosen, a value outside the
    /// range is refused and leaves the stored one alone, and a row nobody
    /// can use reads as 100.
    #[tokio::test]
    async fn the_interface_scale_round_trips_and_refuses_what_is_out_of_range() {
        let p = pool().await;
        assert_eq!(read_settings(&p).await.interface_scale_percent, 100, "a fresh install is at 100");

        let s = set(&p, Setting::InterfaceScalePercent(150)).await.unwrap();
        assert_eq!(s.interface_scale_percent, 150);
        for refused in [0, 74, 201, 1_000] {
            let e = set(&p, Setting::InterfaceScalePercent(refused)).await.unwrap_err();
            assert_eq!(e.to_string(), INTERFACE_SCALE_OUT_OF_RANGE, "{refused}");
        }
        assert_eq!(read_settings(&p).await.interface_scale_percent, 150, "a refusal keeps the choice");

        for stored in ["", "big", "50", "400"] {
            write(&p, INTERFACE_SCALE_KEY, stored).await.unwrap();
            assert_eq!(read_settings(&p).await.interface_scale_percent, 100, "{stored:?}");
        }
    }

    #[tokio::test]
    async fn the_default_event_duration_round_trips_and_refuses_zero() {
        let p = pool().await;

        let s = set(&p, Setting::DefaultEventDurationMinutes(45)).await.unwrap();
        assert_eq!(s.default_event_duration_minutes, 45);
        assert_eq!(read_settings(&p).await.default_event_duration_minutes, 45);

        assert!(set(&p, Setting::DefaultEventDurationMinutes(0)).await.is_err());
        assert_eq!(
            read_settings(&p).await.default_event_duration_minutes,
            45,
            "a refused duration must leave the stored choice alone",
        );

        for stored in ["", "0", "-1", "half an hour"] {
            write(&p, DEFAULT_EVENT_DURATION_KEY, stored).await.unwrap();
            assert_eq!(
                read_settings(&p).await.default_event_duration_minutes,
                60,
                "{stored:?} is not a usable duration and must fall back",
            );
        }
    }

    /// Off Omarchy a stored Light or Dark becomes its successor once, at
    /// startup, so the picker (which no longer offers either there) ticks
    /// what is worn; on Omarchy the row is left exactly as it was.
    #[tokio::test]
    async fn a_retired_theme_choice_moves_to_its_successor_off_omarchy_only() {
        use crate::theme::Appearance;
        let pool = omacal_store::connect_memory().await.unwrap();
        for (stored, omarchy, after) in [
            ("light", false, "daylight"),
            ("dark", false, "daylight-dark"),
            ("light", true, "light"),
            ("dark", true, "dark"),
            ("catppuccin-latte", false, "catppuccin-latte"),
            ("auto", false, "auto"),
        ] {
            write(&pool, APPEARANCE_KEY, stored).await.unwrap();
            retire_plain_themes(&pool, omarchy).await;
            assert_eq!(read(&pool, APPEARANCE_KEY).await.as_deref(), Some(after), "{stored} omarchy={omarchy}");
        }
        assert_eq!(appearance(&pool).await, Appearance::Auto);
    }

    #[tokio::test]
    async fn appearance_round_trips_as_one_choice_and_rejects_bad_percentages() {
        let p = pool().await;

        let s = set(&p, Setting::AppearancePreferences { background_transparency: 35.0, event_transparency: 20.0, event_corner_style: EventCornerStyle::Square, inactive_background_transparency: None })
            .await
            .unwrap();
        assert_eq!(s.background_transparency, 35.0);
        assert_eq!(s.event_transparency, 20.0);
        assert_eq!(s.event_corner_style, EventCornerStyle::Square);

        for (background, events) in [(50.1, 20.0), (35.0, 25.1)] {
            let err = set(&p, Setting::AppearancePreferences { background_transparency: background, event_transparency: events, event_corner_style: EventCornerStyle::Rounded, inactive_background_transparency: None })
                .await
                .unwrap_err();
            assert_eq!(err.to_string(), TRANSPARENCY_OUT_OF_RANGE);
            let unchanged = read_settings(&p).await;
            assert_eq!(unchanged.background_transparency, 35.0);
            assert_eq!(unchanged.event_transparency, 20.0);
            assert_eq!(unchanged.event_corner_style, EventCornerStyle::Square);
        }
    }

    #[tokio::test]
    async fn inactive_transparency_falls_back_then_persists_independently() {
        let p = omacal_store::connect_memory().await.unwrap();
        write(&p, BACKGROUND_TRANSPARENCY_KEY, "35").await.unwrap();
        let legacy = read_settings(&p).await;
        assert_eq!(legacy.inactive_background_transparency, legacy.background_transparency);
        write(&p, APPEARANCE_TRANSPARENCY_SEMANTICS_KEY, ABSOLUTE_TRANSPARENCY_SEMANTICS).await.unwrap();
        write(&p, BACKGROUND_TRANSPARENCY_KEY, "80").await.unwrap();
        write(&p, INACTIVE_BACKGROUND_TRANSPARENCY_KEY, "90").await.unwrap();
        let capped = read_settings(&p).await;
        assert_eq!((capped.background_transparency, capped.inactive_background_transparency), (50.0, 50.0));
        write(&p, EVENT_TRANSPARENCY_KEY, "90").await.unwrap();
        assert_eq!(read_settings(&p).await.event_transparency, 25.0);
        let saved = set(&p, Setting::AppearancePreferences { background_transparency: 1.5, event_transparency: 20.5, event_corner_style: EventCornerStyle::Rounded, inactive_background_transparency: Some(4.1) }).await.unwrap();
        assert_eq!((saved.background_transparency, saved.inactive_background_transparency), (1.5, 4.1));
        assert_eq!(read_settings(&p).await.inactive_background_transparency, 4.1);
        assert!(set(&p, Setting::AppearancePreferences { background_transparency: 10.0, event_transparency: 20.0, event_corner_style: EventCornerStyle::Square, inactive_background_transparency: Some(50.1) }).await.is_err());
        let unchanged = read_settings(&p).await;
        assert_eq!((unchanged.background_transparency, unchanged.inactive_background_transparency, unchanged.event_transparency), (1.5, 4.1, 20.5));
    }

    #[tokio::test]
    async fn legacy_extra_transparency_is_migrated_to_the_same_absolute_alpha() {
        let p = pool().await;

        // No semantics row is the additive version. On Omarchy its 0 was
        // really the compositor's 4%; 50 was 50% alpha multiplied by 96%, or
        // 52% total, now capped at 25%.
        write(&p, BACKGROUND_TRANSPARENCY_KEY, "0").await.unwrap();
        write(&p, EVENT_TRANSPARENCY_KEY, "50").await.unwrap();
        let legacy = read_settings_with(&p, DEFAULT_APPEARANCE_TRANSPARENCY).await;
        assert_eq!(legacy.background_transparency, 4.0);
        assert_eq!(legacy.event_transparency, 25.0);
        // Off Omarchy nothing multiplied the window, so a legacy value was
        // already the whole alpha, still subject to the 25% event cap.
        let plain = read_settings_with(&p, 0).await;
        assert_eq!(plain.background_transparency, 0.0);
        assert_eq!(plain.event_transparency, 25.0);

        // Any new write marks the whole tuple absolute, including a real 0.
        let absolute = set(&p, Setting::AppearancePreferences { background_transparency: 0.0, event_transparency: 25.0, event_corner_style: EventCornerStyle::Rounded, inactive_background_transparency: None })
            .await
            .unwrap();
        assert_eq!(absolute.background_transparency, 0.0);
        assert_eq!(absolute.event_transparency, 25.0);
        assert_eq!(
            read(&p, APPEARANCE_TRANSPARENCY_SEMANTICS_KEY).await.as_deref(),
            Some(ABSOLUTE_TRANSPARENCY_SEMANTICS),
        );
    }

    /// Each side of `Auto` stores its own theme, refuses one of the other
    /// side (or `auto` itself) without touching what was stored, reads a
    /// stale row back as that side's default rather than as the row, and
    /// reads, and stores, the retired Light or Dark as its successor.
    #[tokio::test]
    async fn the_auto_pair_round_trips_and_refuses_the_wrong_side() {
        use crate::theme::Appearance as A;
        let p = pool().await;
        let fresh = read_settings(&p).await;
        assert_eq!((fresh.auto_light_theme, fresh.auto_dark_theme), (A::Daylight, A::DaylightDark));

        let s = set(&p, Setting::AutoLightTheme(A::RosePineDawn)).await.unwrap();
        assert_eq!((s.auto_light_theme, s.auto_dark_theme), (A::RosePineDawn, A::DaylightDark));
        let s = set(&p, Setting::AutoDarkTheme(A::TokyoNight)).await.unwrap();
        assert_eq!((s.auto_light_theme, s.auto_dark_theme), (A::RosePineDawn, A::TokyoNight));
        // As `settings.ts` reads them.
        let wire = serde_json::to_value(&s).unwrap();
        assert_eq!((&wire["autoLightTheme"], &wire["autoDarkTheme"]), (&"rose-pine-dawn".into(), &"tokyo-night".into()));
        assert_eq!(auto_pair(&p).await.for_scheme(crate::theme::SystemScheme::Dark), A::TokyoNight);

        for (setting, refusal) in [
            (Setting::AutoLightTheme(A::CatppuccinMocha), NOT_A_LIGHT_THEME),
            (Setting::AutoLightTheme(A::Auto), NOT_A_LIGHT_THEME),
            (Setting::AutoDarkTheme(A::Light), NOT_A_DARK_THEME),
            (Setting::AutoDarkTheme(A::Auto), NOT_A_DARK_THEME),
        ] {
            assert_eq!(set(&p, setting).await.unwrap_err(), refusal);
        }
        let kept = read_settings(&p).await;
        assert_eq!((kept.auto_light_theme, kept.auto_dark_theme), (A::RosePineDawn, A::TokyoNight));

        // A row no form wrote: a renamed theme, and a dark one in the light slot.
        write(&p, AUTO_LIGHT_THEME_KEY, "catppuccin-mocha").await.unwrap();
        write(&p, AUTO_DARK_THEME_KEY, "solarized").await.unwrap();
        let stale = read_settings(&p).await;
        assert_eq!((stale.auto_light_theme, stale.auto_dark_theme), (A::Daylight, A::DaylightDark));
        // And the appearance itself is untouched by either side.
        assert_eq!(stale.appearance, A::Auto);

        // The plain two, which each pass their side's check, are read as the
        // themes that replaced them rather than worn as themselves.
        write(&p, AUTO_LIGHT_THEME_KEY, "light").await.unwrap();
        write(&p, AUTO_DARK_THEME_KEY, "dark").await.unwrap();
        let retired = read_settings(&p).await;
        assert_eq!((retired.auto_light_theme, retired.auto_dark_theme), (A::Daylight, A::DaylightDark));
        // And sent as a setting, they are stored as those themes, so the row
        // says what is worn.
        set(&p, Setting::AutoLightTheme(A::Light)).await.unwrap();
        set(&p, Setting::AutoDarkTheme(A::Dark)).await.unwrap();
        assert_eq!(read(&p, AUTO_LIGHT_THEME_KEY).await.as_deref(), Some("daylight"));
        assert_eq!(read(&p, AUTO_DARK_THEME_KEY).await.as_deref(), Some("daylight-dark"));
    }

    #[tokio::test]
    async fn malformed_appearance_rows_fall_back_to_the_existing_look() {
        let p = pool().await;

        for stored in ["", "101", "-1", "half", "255"] {
            write(&p, BACKGROUND_TRANSPARENCY_KEY, stored).await.unwrap();
            write(&p, EVENT_TRANSPARENCY_KEY, stored).await.unwrap();
            for baseline in [0, DEFAULT_APPEARANCE_TRANSPARENCY] {
                let s = read_settings_with(&p, baseline).await;
                assert_eq!(
                    s.background_transparency,
                    baseline as f64,
                    "{stored:?} changed the canvas at baseline {baseline}",
                );
                assert_eq!(
                    s.event_transparency,
                    baseline as f64,
                    "{stored:?} changed event fills at baseline {baseline}",
                );
            }
        }

        write(&p, EVENT_CORNER_STYLE_KEY, "square").await.unwrap();
        assert_eq!(read_settings(&p).await.event_corner_style, EventCornerStyle::Square);
        for stored in ["", "Square", "round", "future-style"] {
            write(&p, EVENT_CORNER_STYLE_KEY, stored).await.unwrap();
            assert_eq!(
                read_settings(&p).await.event_corner_style,
                EventCornerStyle::Rounded,
                "{stored:?} is not a style this version writes",
            );
        }
    }

    #[tokio::test]
    async fn a_fresh_install_starts_opaque_unless_omarchy_blended_the_window_already() {
        let p = pool().await;
        let plain = read_settings_with(&p, appearance_baseline(false)).await;
        assert_eq!((plain.background_transparency, plain.event_transparency), (0.0, 0.0));
        let omarchy = read_settings_with(&p, appearance_baseline(true)).await;
        assert_eq!(
            (omarchy.background_transparency, omarchy.event_transparency),
            (DEFAULT_APPEARANCE_TRANSPARENCY as f64, DEFAULT_APPEARANCE_TRANSPARENCY as f64),
        );
        // The real read passes the host's own answer, whichever it is.
        let detected = appearance_baseline(crate::theme::omarchy_theme_dir().is_some());
        assert_eq!(read_settings(&p).await.background_transparency, detected as f64);
    }

    #[test]
    fn the_corner_styles_stored_spelling_is_its_wire_spelling() {
        for style in [EventCornerStyle::Rounded, EventCornerStyle::Square] {
            assert_eq!(
                serde_json::to_string(&style).unwrap(),
                format!("\"{}\"", style.as_str()),
            );
        }
    }

    /// `[]` stored is a real choice — the feature off — and must read back as
    /// itself, never as the shipped default (fallback spec §3).
    #[tokio::test]
    async fn fallback_reminders_round_trip_including_none() {
        let p = pool().await;

        let s = set(&p, Setting::FallbackReminderMinutes(vec![15])).await.unwrap();
        assert_eq!(s.fallback_reminder_minutes, vec![15]);
        assert_eq!(read_settings(&p).await.fallback_reminder_minutes, vec![15]);

        let s = set(&p, Setting::FallbackReminderMinutes(vec![])).await.unwrap();
        assert!(s.fallback_reminder_minutes.is_empty());
        assert!(read_settings(&p).await.fallback_reminder_minutes.is_empty());
    }

    /// The event form's own bounds, through the same function, refused with
    /// the limit named — and the stored value untouched by a refused write.
    #[tokio::test]
    async fn fallback_reminders_are_held_to_googles_bounds() {
        let p = pool().await;
        assert!(set(&p, Setting::FallbackReminderMinutes(vec![40_321])).await.is_err());
        assert!(set(&p, Setting::FallbackReminderMinutes((0..6).collect())).await.is_err());
        assert!(set(&p, Setting::FallbackReminderMinutes(vec![-1])).await.is_err());
        assert_eq!(
            read_settings(&p).await.fallback_reminder_minutes,
            vec![60, 10],
            "a refused write must leave the stored value alone"
        );
    }

    #[tokio::test]
    async fn an_interval_at_or_above_the_floor_is_stored_and_read_back() {
        let p = pool().await;
        let got = set(&p, Setting::SyncIntervalMs(120_000)).await.unwrap();
        assert_eq!(got.sync_interval_ms, 120_000);
        assert_eq!(read_settings(&p).await.sync_interval_ms, 120_000);

        // Exactly the floor is allowed, so the refusal below cannot be
        // satisfied by a rule that refuses the boundary too.
        let at = set(&p, Setting::SyncIntervalMs(crate::sync_loop::MIN_INTERVAL_MS)).await.unwrap();
        assert_eq!(at.sync_interval_ms, crate::sync_loop::MIN_INTERVAL_MS);
    }

    /// **Refused, not clamped.** A value accepted and then quietly changed is
    /// worse than one turned down: the user believes they are polling every ten
    /// seconds and the app is not.
    #[tokio::test]
    async fn an_interval_below_the_floor_is_refused_and_nothing_is_stored() {
        let p = pool().await;
        set(&p, Setting::SyncIntervalMs(120_000)).await.unwrap();

        let err = set(&p, Setting::SyncIntervalMs(10_000)).await.unwrap_err();
        assert_eq!(err.to_string(), INTERVAL_TOO_SHORT);
        assert_eq!(
            read_settings(&p).await.sync_interval_ms,
            120_000,
            "a refused value must not half-land",
        );
    }

    /// Fresh install: no second zone, which is the feature off — and `""`
    /// stored (how a clear is written) reads back as off too, not as a zone
    /// named nothing.
    #[tokio::test]
    async fn the_second_zone_is_absent_until_chosen_and_blank_reads_as_off() {
        let p = pool().await;
        assert_eq!(read_settings(&p).await.second_timezone, None);

        write(&p, SECOND_TZ_KEY, "").await.unwrap();
        assert_eq!(read_settings(&p).await.second_timezone, None);

        write(&p, SECOND_TZ_KEY, "Asia/Kolkata").await.unwrap();
        assert_eq!(read_settings(&p).await.second_timezone.as_deref(), Some("Asia/Kolkata"));
    }

    /// The validator is the command's whole opinion: a known zone passes
    /// trimmed, blank and `None` collapse to off, and an unknown name is
    /// refused with the name in the message — the same contract
    /// `set_display_timezone` gives its own input.
    #[test]
    fn a_second_zone_is_validated_against_jiffs_database() {
        assert_eq!(
            validate_second_timezone(Some("  Asia/Kolkata ".into())).unwrap().as_deref(),
            Some("Asia/Kolkata"),
        );
        assert_eq!(validate_second_timezone(Some("   ".into())).unwrap(), None);
        assert_eq!(validate_second_timezone(None).unwrap(), None);
        assert_eq!(
            validate_second_timezone(Some("Mars/Olympus_Mons".into())).unwrap_err(),
            "OmaCal does not know the time zone \"Mars/Olympus_Mons\"",
        );
    }

    /// The three grids' shared arithmetic, as a table.
    ///
    /// August 2026 opens on a Saturday, which is the month that separates all
    /// three starts: five blanks under Monday, six under Sunday, none at all
    /// under Saturday. A month opening mid-week would agree under two of them
    /// and hide a wrong subtraction.
    #[test]
    fn lead_blanks_are_counted_from_the_chosen_first_day() {
        use jiff::civil::Weekday;
        assert_eq!(WeekStart::Monday.lead_blanks(Weekday::Saturday), 5);
        assert_eq!(WeekStart::Sunday.lead_blanks(Weekday::Saturday), 6);
        assert_eq!(WeekStart::Saturday.lead_blanks(Weekday::Saturday), 0);

        // The first day of the week is always zero blanks, and the day before
        // it is always six. Anything else means the modulo wrapped wrong.
        for (start, day_before) in [
            (WeekStart::Monday, Weekday::Sunday),
            (WeekStart::Sunday, Weekday::Saturday),
            (WeekStart::Saturday, Weekday::Friday),
        ] {
            assert_eq!(start.lead_blanks(start.weekday()), 0, "{start:?}");
            assert_eq!(start.lead_blanks(day_before), 6, "{start:?}");
        }
    }

    /// Weekends land where the reader expects, and — the load-bearing half —
    /// **exactly two columns of every seven** are weekend under all three.
    /// A formula that drifted would still satisfy a single hand-written row.
    #[test]
    fn weekend_columns_follow_the_first_day() {
        // Monday start: the pair sits together, columns 5 and 6.
        assert_eq!(
            (0..7).filter(|&c| WeekStart::Monday.is_weekend_column(c)).collect::<Vec<_>>(),
            vec![5, 6],
        );
        // Sunday start splits the pair to the ends — as every Sunday-start
        // month grid in the world does.
        assert_eq!(
            (0..7).filter(|&c| WeekStart::Sunday.is_weekend_column(c)).collect::<Vec<_>>(),
            vec![0, 6],
        );
        // Saturday start puts it back together, at the front.
        assert_eq!(
            (0..7).filter(|&c| WeekStart::Saturday.is_weekend_column(c)).collect::<Vec<_>>(),
            vec![0, 1],
        );

        // Across a full 28-day Big Year row, every start marks eight columns —
        // and marks them in the same place in each of the four blocks, which
        // is the property the 28-day row exists for.
        for start in [WeekStart::Monday, WeekStart::Sunday, WeekStart::Saturday] {
            let marked: Vec<usize> = (0..28).filter(|&c| start.is_weekend_column(c)).collect();
            assert_eq!(marked.len(), 8, "{start:?} marked the wrong number of days");
            for block in 1..4 {
                for i in 0..2 {
                    assert_eq!(
                        marked[block * 2 + i],
                        marked[i] + block * 7,
                        "{start:?} drifted in block {block}",
                    );
                }
            }
        }
    }

    /// Both directions, because a format that could be turned on and not off
    /// is half a setting.
    #[tokio::test]
    async fn the_time_format_round_trips_both_ways() {
        let p = pool().await;

        write(&p, TIME_FORMAT_KEY, TimeFormat::H12.as_str()).await.unwrap();
        assert_eq!(read_settings(&p).await.time_format, TimeFormat::H12);

        write(&p, TIME_FORMAT_KEY, TimeFormat::H24.as_str()).await.unwrap();
        assert_eq!(read_settings(&p).await.time_format, TimeFormat::H24);
    }

    #[tokio::test]
    async fn menu_date_formats_preserve_legacy_and_follow_general_or_custom() {
        let p = omacal_store::connect_memory().await.unwrap();
        let date = jiff::civil::date(2026, 9, 7);
        assert_eq!(read_settings(&p).await.menubar_date_format, "general");
        write(&p, SHOW_DATE_KEY, "1").await.unwrap();
        let legacy = read_settings(&p).await;
        assert_eq!(legacy.menubar_date_format, "custom");
        assert_eq!(menu_date(&legacy, date), "7");
        store(&p, &Setting::MenubarDateFormat { format: "general".into(), custom: "%-d".into() }).await.unwrap();
        write(&p, "date_format", "dmy").await.unwrap();
        assert_eq!(menu_date(&read_settings(&p).await, date), "07/09/2026");
        store(&p, &Setting::MenubarDateFormat { format: "iso".into(), custom: "%-d".into() }).await.unwrap();
        assert_eq!(menu_date(&read_settings(&p).await, date), "2026-09-07");
        store(&p, &Setting::MenubarDateFormat { format: "custom".into(), custom: "%a %b %-d".into() }).await.unwrap();
        assert_eq!(menu_date(&read_settings(&p).await, date), "Mon Sep 7");
        assert_eq!(custom_menu_date("%d", date).unwrap(), "07");
        for invalid in ["", "%", "%Q", "%H", "%n", "%1000000000d"] {
            assert!(store(&p, &Setting::MenubarDateFormat { format: "custom".into(), custom: invalid.into() }).await.is_err(), "{invalid}");
        }
        assert_eq!(menu_date(&read_settings(&p).await, date), "Mon Sep 7");
        assert_eq!(crate::upcoming::current(&p, 1_788_804_000_000).await.unwrap().today.unwrap().label,
            menu_date(&read_settings(&p).await, jiff::Timestamp::from_millisecond(1_788_804_000_000).unwrap().to_zoned(jiff::tz::TimeZone::system()).date()));
    }

    #[test]
    fn meeting_templates_reorder_omit_and_do_not_expand_event_text() {
        let values = [("title", "Design {time}"), ("time", "13:30"), ("end_time", "14:00"), ("countdown", "in 5m"), ("calendar", "Work")];
        assert_eq!(format_menu_label("{countdown} · {title} ({calendar})", &values).unwrap(), "in 5m · Design {time} (Work)");
        assert_eq!(format_menu_label("{time}–{end_time}", &values).unwrap(), "13:30–14:00");
        for invalid in ["", "{bad}", "{title", "a\nb"] { assert!(format_menu_label(invalid, &values).is_err()); }
    }

    #[tokio::test]
    async fn date_formats_round_trip_and_render_unambiguous_dates() {
        let p = pool().await;
        let date: jiff::civil::Date = "2026-09-07".parse().unwrap();
        for (format, expected) in [(DateFormat::Mdy, "09/07/2026"), (DateFormat::Dmy, "07/09/2026"),
            (DateFormat::Iso, "2026-09-07"), (DateFormat::LongMdy, "Sep 7, 2026"), (DateFormat::LongDmy, "7 Sep 2026")] {
            write(&p, "date_format", format.as_str()).await.unwrap();
            assert_eq!(read_settings(&p).await.date_format, format);
            assert_eq!(format.display(date), expected);
        }
        write(&p, "date_format", "garbage").await.unwrap();
        assert_eq!(read_settings(&p).await.date_format, DateFormat::Locale);
    }

    /// All five round-trip, and an unrecognised row reads as Week — the same
    /// polarity rule [`the_week_start_round_trips_and_falls_back_to_monday`]
    /// takes, and the same view every install already opened on before this
    /// setting existed.
    #[tokio::test]
    async fn the_default_view_round_trips_and_falls_back_to_week() {
        let p = pool().await;
        for view in [
            DefaultView::Day, DefaultView::Month, DefaultView::Year,
            DefaultView::BigYear, DefaultView::Week,
        ] {
            write(&p, DEFAULT_VIEW_KEY, view.as_str()).await.unwrap();
            assert_eq!(read_settings(&p).await.default_view, view);
        }
        for stored in ["", "Week", "WEEK", "quarter", "🗓"] {
            write(&p, DEFAULT_VIEW_KEY, stored).await.unwrap();
            assert_eq!(
                read_settings(&p).await.default_view,
                DefaultView::Week,
                "{stored:?} is not a spelling this version writes",
            );
        }
    }

    /// `last_view` takes the same five spellings and the same fallback as
    /// `default_view` — proven separately because the two rows are read by
    /// the same helper and a copy-paste could point one at the other's key
    /// without either test noticing.
    #[tokio::test]
    async fn the_last_view_round_trips_and_falls_back_to_week() {
        let p = pool().await;
        for view in [DefaultView::Month, DefaultView::BigYear, DefaultView::Day] {
            let s = set(&p, Setting::LastView(view)).await.unwrap();
            assert_eq!(s.last_view, view);
            assert_eq!(read_settings(&p).await.last_view, view);
        }
        for stored in ["", "Week", "garbage"] {
            write(&p, LAST_VIEW_KEY, stored).await.unwrap();
            assert_eq!(
                read_settings(&p).await.last_view,
                DefaultView::Week,
                "{stored:?} is not a spelling this version writes",
            );
        }
    }

    /// [`choosing_a_fixed_week_start_leaves_rolling_mode_atomically`]'s exact
    /// shape: picking a fixed default view while "Last view" mode is on
    /// turns that mode off in the same write, and turning it back on
    /// restores the `last_view` recorded independently of either.
    #[tokio::test]
    async fn choosing_a_fixed_default_view_leaves_last_view_mode_atomically() {
        let p = pool().await;
        write(&p, DEFAULT_VIEW_FOLLOWS_LAST_KEY, "1").await.unwrap();
        set(&p, Setting::LastView(DefaultView::Year)).await.unwrap();

        let s = set(&p, Setting::DefaultView(DefaultView::Month)).await.unwrap();
        assert_eq!(s.default_view, DefaultView::Month);
        assert!(!s.default_view_follows_last);
        assert_eq!(read(&p, DEFAULT_VIEW_KEY).await.as_deref(), Some("month"));
        assert_eq!(read(&p, DEFAULT_VIEW_FOLLOWS_LAST_KEY).await.as_deref(), Some("0"));

        // Turning the mode back on does not disturb the fixed choice or the
        // memory of what "last" meant.
        write(&p, DEFAULT_VIEW_FOLLOWS_LAST_KEY, "1").await.unwrap();
        let s = read_settings(&p).await;
        assert!(s.default_view_follows_last);
        assert_eq!(s.default_view, DefaultView::Month);
        assert_eq!(s.last_view, DefaultView::Year);
    }

    /// The Tasks sort round-trips, and an absent or garbage value lands on
    /// date — the order every install already has — rather than an error.
    #[tokio::test]
    async fn task_sort_round_trips_and_defaults_to_date() {
        let p = pool().await;
        assert_eq!(read_settings(&p).await.task_sort, TaskSort::Date, "date until chosen");

        let s = set(&p, Setting::TaskSort(TaskSort::Priority)).await.unwrap();
        assert_eq!(s.task_sort, TaskSort::Priority);
        assert_eq!(read(&p, TASK_SORT_KEY).await.as_deref(), Some("priority"));

        write(&p, TASK_SORT_KEY, "sideways").await.unwrap();
        assert_eq!(read_settings(&p).await.task_sort, TaskSort::Date, "garbage lands on date");
    }

    /// Both directions, `the_time_format_round_trips_both_ways`'s reason.
    #[tokio::test]
    async fn default_view_follows_last_round_trips_both_ways() {
        let p = pool().await;
        assert!(!read_settings(&p).await.default_view_follows_last, "off until chosen");

        write(&p, DEFAULT_VIEW_FOLLOWS_LAST_KEY, "1").await.unwrap();
        assert!(read_settings(&p).await.default_view_follows_last);

        write(&p, DEFAULT_VIEW_FOLLOWS_LAST_KEY, "0").await.unwrap();
        assert!(!read_settings(&p).await.default_view_follows_last);
    }

    /// All three round-trip, and an unrecognised row reads as Monday — the
    /// same polarity rule the two settings beside this one take.
    #[tokio::test]
    async fn the_week_start_round_trips_and_falls_back_to_monday() {
        let p = pool().await;
        for start in [WeekStart::Sunday, WeekStart::Saturday, WeekStart::Monday] {
            write(&p, WEEK_START_KEY, start.as_str()).await.unwrap();
            assert_eq!(read_settings(&p).await.week_start, start);
        }
        for stored in ["", "Sunday", "sun", "wednesday", "🗓"] {
            write(&p, WEEK_START_KEY, stored).await.unwrap();
            assert_eq!(
                read_settings(&p).await.week_start,
                WeekStart::Monday,
                "{stored:?} is not a day this version writes",
            );
        }
    }

    /// Both spellings round-trip, and an unrecognised row reads as Celsius —
    /// the same polarity rule [`the_week_start_round_trips_and_falls_back_to_monday`]
    /// takes.
    #[tokio::test]
    async fn the_temperature_unit_round_trips_and_falls_back_to_celsius() {
        let p = pool().await;
        for unit in [TemperatureUnit::Fahrenheit, TemperatureUnit::Celsius] {
            write(&p, TEMPERATURE_UNIT_KEY, unit.as_str()).await.unwrap();
            assert_eq!(read_settings(&p).await.temperature_unit, unit);
        }
        for stored in ["", "Fahrenheit", "F", "kelvin", "🌡"] {
            write(&p, TEMPERATURE_UNIT_KEY, stored).await.unwrap();
            assert_eq!(
                read_settings(&p).await.temperature_unit,
                TemperatureUnit::Celsius,
                "{stored:?} is not a spelling this version writes",
            );
        }
    }

    #[tokio::test]
    async fn the_rolling_week_settings_round_trip_and_reject_other_day_counts() {
        let p = pool().await;

        write(&p, WEEK_STARTS_TODAY_KEY, "1").await.unwrap();
        for days in [3, 5, 7] {
            let s = set(&p, Setting::WeekViewDays(days)).await.unwrap();
            assert!(s.week_starts_today);
            assert_eq!(s.week_view_days, days);
        }

        let before = read(&p, WEEK_VIEW_DAYS_KEY).await;
        for days in [0, 1, 4, 6, 8, u8::MAX] {
            assert!(set(&p, Setting::WeekViewDays(days)).await.is_err());
            assert_eq!(read(&p, WEEK_VIEW_DAYS_KEY).await, before, "{days} changed the row");
        }

        for stored in ["", "0", "4", "8", "three", "255"] {
            write(&p, WEEK_VIEW_DAYS_KEY, stored).await.unwrap();
            assert_eq!(read_settings(&p).await.week_view_days, 7, "{stored:?} must fall back");
        }
    }

    #[tokio::test]
    async fn choosing_a_fixed_week_start_leaves_rolling_mode_atomically() {
        let p = pool().await;
        write(&p, WEEK_STARTS_TODAY_KEY, "1").await.unwrap();

        let s = set(&p, Setting::WeekStart(WeekStart::Sunday)).await.unwrap();
        assert_eq!(s.week_start, WeekStart::Sunday);
        assert!(!s.week_starts_today);
        assert_eq!(read(&p, WEEK_START_KEY).await.as_deref(), Some("sunday"));
        assert_eq!(read(&p, WEEK_STARTS_TODAY_KEY).await.as_deref(), Some("0"));
    }

    /// The polarity rule, witnessed by a value the app never writes. A row
    /// edited by hand — or written by a future version that learned a third
    /// format — must land on the clock the app has always drawn, not on the
    /// other one and not on a panic.
    #[tokio::test]
    async fn an_unrecognised_stored_format_reads_as_24h() {
        let p = pool().await;
        for stored in ["", "12", "H12", "twelve", "24h ", "🕐"] {
            write(&p, TIME_FORMAT_KEY, stored).await.unwrap();
            assert_eq!(
                read_settings(&p).await.time_format,
                TimeFormat::H24,
                "{stored:?} is not 12h and must not be read as it"
            );
        }
    }

    /// The stored spelling is what the wire uses, so the row reads in
    /// `sqlite3` as the modal says. Pinned because the two are written in
    /// different places — `as_str` and a serde rename — and nothing else
    /// would notice them drifting apart.
    #[test]
    fn the_week_starts_stored_spelling_is_its_wire_spelling() {
        for w in [WeekStart::Monday, WeekStart::Sunday, WeekStart::Saturday] {
            assert_eq!(serde_json::to_string(&w).unwrap(), format!("\"{}\"", w.as_str()));
        }
    }

    #[test]
    fn the_stored_spelling_is_the_wire_spelling() {
        for f in [TimeFormat::H24, TimeFormat::H12] {
            assert_eq!(
                serde_json::to_string(&f).unwrap(),
                format!("\"{}\"", f.as_str()),
            );
        }
    }

    /// The interval the *loop* uses still clamps, because a row edited by hand
    /// with `sqlite3` never passed through the command that refuses.
    #[tokio::test]
    async fn a_hand_edited_row_below_the_floor_is_still_clamped_on_the_way_out() {
        let p = pool().await;
        write(&p, SYNC_INTERVAL_KEY, "100").await.unwrap();

        assert_eq!(read_settings(&p).await.sync_interval_ms, 100, "reported as stored");
        assert_eq!(
            crate::sync_loop::interval_ms(&p).await,
            crate::sync_loop::MIN_INTERVAL_MS,
            "and clamped where it is actually used",
        );
    }

    #[tokio::test]
    async fn notifications_can_be_turned_off_and_back_on() {
        let p = pool().await;
        write(&p, NOTIFICATIONS_KEY, "0").await.unwrap();
        assert!(!read_settings(&p).await.notifications_enabled);
        write(&p, NOTIFICATIONS_KEY, "1").await.unwrap();
        assert!(read_settings(&p).await.notifications_enabled);
    }

    /// #137: the two switches are separate rows, so either can be off while
    /// the other speaks.
    #[tokio::test]
    async fn task_announcements_are_switched_apart_from_event_reminders() {
        let p = pool().await;
        write(&p, TASK_NOTIFICATIONS_KEY, "0").await.unwrap();
        let s = read_settings(&p).await;
        assert!(!s.task_notifications_enabled, "tasks are quiet");
        assert!(s.notifications_enabled, "and events still speak");

        write(&p, NOTIFICATIONS_KEY, "0").await.unwrap();
        write(&p, TASK_NOTIFICATIONS_KEY, "1").await.unwrap();
        let s = read_settings(&p).await;
        assert!(s.task_notifications_enabled);
        assert!(!s.notifications_enabled);
    }

    /// #150: off on a fresh install, on through `Setting`, and a stray value
    /// keeps reminders expiring as they always have.
    #[tokio::test]
    async fn keeping_reminders_on_screen_is_opt_in() {
        let p = pool().await;
        assert!(!read_settings(&p).await.keep_reminders_on_screen, "off until asked for");
        let s = set(&p, Setting::KeepRemindersOnScreen(true)).await.unwrap();
        assert!(s.keep_reminders_on_screen);
        assert_eq!(read(&p, KEEP_REMINDERS_KEY).await.as_deref(), Some("1"));
        let s = set(&p, Setting::KeepRemindersOnScreen(false)).await.unwrap();
        assert!(!s.keep_reminders_on_screen);
        write(&p, KEEP_REMINDERS_KEY, "yes").await.unwrap();
        assert!(!read_settings(&p).await.keep_reminders_on_screen, "a stray value changes nothing");
    }

    /// A value nobody here wrote — hand-edited, or from a future version —
    /// reads as *on* rather than crashing or silently disabling reminders.
    #[tokio::test]
    async fn an_unrecognised_notifications_value_leaves_reminders_on() {
        let p = pool().await;
        write(&p, NOTIFICATIONS_KEY, "yes").await.unwrap();
        assert!(read_settings(&p).await.notifications_enabled);
    }

    /// **The half a UI spec cannot witness.** Flipping the toggle in one
    /// session proves a variable changed; only reading the row back out of a
    /// pool that was never told anything proves it was *stored*.
    #[tokio::test]
    async fn list_mode_is_stored_and_read_back() {
        let p = pool().await;
        write(&p, LIST_MODE_KEY, "1").await.unwrap();
        assert!(read_settings(&p).await.list_mode);
        write(&p, LIST_MODE_KEY, "0").await.unwrap();
        assert!(!read_settings(&p).await.list_mode);
    }

    /// Turning it on must not disturb the preferences stored beside it — one
    /// `settings` table, and a write that replaced the row rather than
    /// upserting its own key would take the sync interval with it.
    #[tokio::test]
    async fn storing_list_mode_leaves_its_neighbours_alone() {
        let p = pool().await;
        set(&p, Setting::SyncIntervalMs(120_000)).await.unwrap();
        write(&p, NOTIFICATIONS_KEY, "0").await.unwrap();

        write(&p, LIST_MODE_KEY, "1").await.unwrap();

        let s = read_settings(&p).await;
        assert!(s.list_mode);
        assert_eq!(s.sync_interval_ms, 120_000);
        assert!(!s.notifications_enabled);
    }

    /// A value nobody here wrote reads as **off** — the grid, which is what a
    /// calendar looks like until somebody says otherwise. The opposite
    /// polarity to reminders above, and deliberately: a hand-edited row must
    /// not be able to turn the whole calendar into a list.
    #[tokio::test]
    async fn an_unrecognised_list_mode_value_leaves_the_grid() {
        let p = pool().await;
        write(&p, LIST_MODE_KEY, "yes").await.unwrap();
        assert!(!read_settings(&p).await.list_mode);
    }

    /// The show-date switch round-trips, and an unrecognised value leaves
    /// the mark — the same polarity as `list_mode`, and for the same
    /// reason: a hand-edited row must not change the app's face.
    #[tokio::test]
    async fn the_show_date_switch_is_stored_and_read_back() {
        let p = pool().await;
        write(&p, SHOW_DATE_KEY, "1").await.unwrap();
        assert!(read_settings(&p).await.show_date);
        write(&p, SHOW_DATE_KEY, "0").await.unwrap();
        assert!(!read_settings(&p).await.show_date);
        write(&p, SHOW_DATE_KEY, "yes").await.unwrap();
        assert!(!read_settings(&p).await.show_date);
    }

    /// #300. A fresh install keeps the mark's colours, the switch round-trips,
    /// and the running tray is told, since a switch that waits for the next
    /// minute looks like one that does nothing.
    #[tokio::test]
    async fn the_white_tray_icon_is_off_until_asked_for_and_applies_at_once() {
        let p = pool().await;
        assert!(!read_settings(&p).await.tray_icon_white);
        assert!(set(&p, Setting::TrayIconWhite(true)).await.unwrap().tray_icon_white);
        assert!(!set(&p, Setting::TrayIconWhite(false)).await.unwrap().tray_icon_white);
        write(&p, TRAY_ICON_WHITE_KEY, "yes").await.unwrap();
        assert!(!read_settings(&p).await.tray_icon_white);
        assert!(Setting::TrayIconWhite(true).shows_on_menu_surfaces());
    }

    /// The hide-weekends switch round-trips through `Setting`, and a fresh
    /// install keeps Saturday and Sunday — the same polarity as `list_mode`,
    /// for the same reason: a hand-edited row must not change the app's face.
    #[tokio::test]
    async fn the_hide_weekends_switch_is_stored_and_read_back() {
        let p = pool().await;
        assert!(!read_settings(&p).await.hide_weekends, "a fresh install keeps weekends visible");
        let s = set(&p, Setting::HideWeekends(true)).await.unwrap();
        assert!(s.hide_weekends);
        assert_eq!(read(&p, HIDE_WEEKENDS_KEY).await.as_deref(), Some("1"));
        let s = set(&p, Setting::HideWeekends(false)).await.unwrap();
        assert!(!s.hide_weekends);
        write(&p, HIDE_WEEKENDS_KEY, "yes").await.unwrap();
        assert!(!read_settings(&p).await.hide_weekends, "a stray value must not change the app's face");
    }

    #[tokio::test]
    async fn show_week_numbers_defaults_off_and_round_trips() {
        let p = pool().await;
        assert!(!read_settings(&p).await.show_week_numbers);
        assert!(set(&p, Setting::ShowWeekNumbers(true)).await.unwrap().show_week_numbers);
        assert_eq!(read(&p, SHOW_WEEK_NUMBERS_KEY).await.as_deref(), Some("1"));
        assert!(!set(&p, Setting::ShowWeekNumbers(false)).await.unwrap().show_week_numbers);
        write(&p, SHOW_WEEK_NUMBERS_KEY, "yes").await.unwrap();
        assert!(!read_settings(&p).await.show_week_numbers);
    }

    /// #179: off on a fresh install, as promised on the issue — Omarchy's
    /// fonts are monospace and cut narrow titles short — on through
    /// `Setting`, and a stray value keeps the stack the app has always drawn.
    /// `use_omarchy_font` is asked too, because it is what `font::current`
    /// reads, and it must not disagree with the form.
    #[tokio::test]
    async fn the_omarchy_font_is_opt_in() {
        let p = pool().await;
        assert!(!read_settings(&p).await.use_omarchy_font, "off until asked for");
        assert!(!use_omarchy_font(&p).await);
        let s = set(&p, Setting::UseOmarchyFont(true)).await.unwrap();
        assert!(s.use_omarchy_font);
        assert!(use_omarchy_font(&p).await);
        assert_eq!(read(&p, USE_OMARCHY_FONT_KEY).await.as_deref(), Some("1"));
        let s = set(&p, Setting::UseOmarchyFont(false)).await.unwrap();
        assert!(!s.use_omarchy_font);
        write(&p, USE_OMARCHY_FONT_KEY, "yes").await.unwrap();
        assert!(!use_omarchy_font(&p).await, "a stray value changes nothing");
    }

    /// The fit switch round-trips through `Setting`, and a fresh install
    /// leaves the hours out as before, for `hide_weekends`' reason.
    #[tokio::test]
    async fn the_visible_hours_fit_switch_is_stored_and_read_back() {
        let p = pool().await;
        assert!(!read_settings(&p).await.visible_hours_fit, "a fresh install crops to the visible hours");
        let s = set(&p, Setting::VisibleHoursFit(true)).await.unwrap();
        assert!(s.visible_hours_fit);
        assert_eq!(read(&p, VISIBLE_HOURS_FIT_KEY).await.as_deref(), Some("1"));
        let s = set(&p, Setting::VisibleHoursFit(false)).await.unwrap();
        assert!(!s.visible_hours_fit);
        write(&p, VISIBLE_HOURS_FIT_KEY, "yes").await.unwrap();
        assert!(!read_settings(&p).await.visible_hours_fit, "a stray value must not change the app's face");
    }

    /// Calendar groups round-trip as one JSON row in the order given, the
    /// stored form is trimmed and de-duplicated, what the switcher could not
    /// tell apart or name is refused, and a hand-edited row reads as no groups.
    #[tokio::test]
    async fn calendar_groups_are_stored_validated_and_read_back() {
        let p = pool().await;
        assert!(read_settings(&p).await.calendar_groups.is_empty(), "a fresh install has none");
        let g = |name: &str, ids: &[i64]| CalendarGroup { name: name.into(), calendar_ids: ids.to_vec() };
        let s = set(&p, Setting::CalendarGroups(vec![g("  Work ", &[3, 1, 3]), g("Home", &[])])).await.unwrap();
        assert_eq!(s.calendar_groups, vec![g("Work", &[1, 3]), g("Home", &[])]);
        assert_eq!(read_settings(&p).await.calendar_groups, s.calendar_groups);
        for bad in [
            vec![g("   ", &[1])],
            vec![g("Work", &[1]), g("work", &[2])],
            vec![g(&"x".repeat(MAX_CALENDAR_GROUP_NAME + 1), &[1])],
            (0..=MAX_CALENDAR_GROUPS).map(|i| g(&format!("g{i}"), &[])).collect(),
        ] {
            assert!(matches!(store(&p, &Setting::CalendarGroups(bad)).await, Err(SetError::Refused(_))));
        }
        assert_eq!(read_settings(&p).await.calendar_groups, s.calendar_groups, "a refusal stores nothing");
        write(&p, CALENDAR_GROUPS_KEY, "not json").await.unwrap();
        assert!(read_settings(&p).await.calendar_groups.is_empty());
    }

    /// The hour height round-trips, and a stored value the gesture could
    /// never have produced — a hand-edited row, a future build's wider
    /// range — reads as the default rather than as a 2px or 2000px hour.
    #[tokio::test]
    async fn the_hour_height_is_stored_and_read_back_within_its_range() {
        let p = pool().await;
        write(&p, HOUR_HEIGHT_KEY, "112").await.unwrap();
        assert_eq!(read_settings(&p).await.hour_height, 112);

        // **A number out of range is clamped, not thrown away.** It is still
        // an answer to "how tall do you like your hours", and the nearest
        // height the app will draw is closer to it than the default is.
        for (stored, want) in [("2000", HOUR_HEIGHT_MAX), ("12", HOUR_HEIGHT_MIN)] {
            write(&p, HOUR_HEIGHT_KEY, stored).await.unwrap();
            assert_eq!(read_settings(&p).await.hour_height, want, "stored {stored:?}");
        }

        // The case this rule exists for: the floor rose from 30 to 48 when
        // half-hour events turned out to be unreadable below it. Anyone who
        // had zoomed out past the new floor lands **on** it rather than
        // snapping back to a default they never chose.
        write(&p, HOUR_HEIGHT_KEY, "30").await.unwrap();
        assert_eq!(read_settings(&p).await.hour_height, HOUR_HEIGHT_MIN);
        assert_ne!(read_settings(&p).await.hour_height, HOUR_HEIGHT_DEFAULT);

        // Only something that is not a height at all takes the default.
        for bad in ["tall", ""] {
            write(&p, HOUR_HEIGHT_KEY, bad).await.unwrap();
            assert_eq!(read_settings(&p).await.hour_height, HOUR_HEIGHT_DEFAULT, "stored {bad:?}");
        }
    }

    /// Absent and empty both read as "system" — "" is how the setter clears
    /// the row, and a blank zone name is nothing anyone chose.
    #[tokio::test]
    async fn the_display_zone_defaults_to_system_and_round_trips() {
        let p = pool().await;
        assert_eq!(read_settings(&p).await.display_timezone, None);

        write(&p, DISPLAY_TZ_KEY, "Europe/Sofia").await.unwrap();
        assert_eq!(read_settings(&p).await.display_timezone.as_deref(), Some("Europe/Sofia"));

        write(&p, DISPLAY_TZ_KEY, "").await.unwrap();
        assert_eq!(read_settings(&p).await.display_timezone, None);
    }

    /// The effective zone is not the preference: it is reported whether or
    /// not one is stored, and it is always a name the picker could have
    /// offered and `set_display_timezone` would accept.
    ///
    /// It does **not** pin the spelling, and cannot: jiff answers to
    /// `Europe/Kiev` as readily as to `Europe/Kyiv`, so both would pass
    /// here. Which of the two reaches the screen is the webview's disagreement
    /// with the database, and `ui/tests/timezone-label.spec.ts` is where that
    /// is held (#140). What this holds is the seam underneath it: one
    /// database answering the picker, the validator and this field.
    #[tokio::test]
    async fn the_effective_zone_is_always_a_name_the_validator_accepts() {
        let p = pool().await;

        let reported = read_settings(&p).await.effective_timezone;
        assert!(!reported.is_empty(), "a zone is always named, even as UTC");
        assert!(
            jiff::tz::TimeZone::get(&reported).is_ok(),
            "{reported} is not a zone jiff knows, so the picker never offered it",
        );
        assert!(list_timezones().contains(&reported), "{reported} is missing from the picker");

        // A stored display zone does not change the answer — the process is
        // in the zone it launched in, whatever the row now says.
        write(&p, DISPLAY_TZ_KEY, "Europe/Sofia").await.unwrap();
        assert_eq!(read_settings(&p).await.effective_timezone, reported);
    }

    /// The sidecar is what `main()` reads before Tauri exists; writing Some
    /// creates it, None removes it, and removing what is absent is not an
    /// error (a fresh install clears to system).
    #[test]
    fn the_tz_sidecar_writes_and_clears() {
        let dir = std::env::temp_dir().join(format!("omacal-tz-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        write_tz_sidecar(&dir, None).unwrap(); // absent: still fine
        write_tz_sidecar(&dir, Some("Europe/Sofia")).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join(DISPLAY_TZ_SIDECAR)).unwrap(),
            "Europe/Sofia"
        );
        write_tz_sidecar(&dir, None).unwrap();
        assert!(!dir.join(DISPLAY_TZ_SIDECAR).exists());

        std::fs::remove_dir_all(&dir).ok();
    }

    /// The picker's list comes from the same database the validator asks, so
    /// everything offered is acceptable — spot-checked on the two zones this
    /// project lives between.
    #[test]
    fn the_zone_list_is_sorted_and_knows_the_real_world() {
        let zones = list_timezones();
        assert!(zones.iter().any(|z| z == "Europe/Sofia"));
        assert!(zones.iter().any(|z| z == "Asia/Kolkata"));
        let mut sorted = zones.clone();
        sorted.sort();
        assert_eq!(zones, sorted);
        for z in ["Europe/Sofia", "Asia/Kolkata"] {
            assert!(jiff::tz::TimeZone::get(z).is_ok(), "the validator must accept {z}");
        }
    }

    #[tokio::test]
    async fn read_settings_fetches_every_row_in_one_query() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let acquires = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&acquires);
        let p = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .before_acquire(move |_conn, _meta| {
                let counter = Arc::clone(&counter);
                Box::pin(async move {
                    counter.fetch_add(1, Ordering::Relaxed);
                    Ok(true)
                })
            })
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::query("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL)")
            .execute(&p)
            .await
            .unwrap();

        for (k, v) in [
            (SYNC_INTERVAL_KEY, "180000"),
            (NOTIFICATIONS_KEY, "0"),
            (TASK_NOTIFICATIONS_KEY, "0"),
            (KEEP_REMINDERS_KEY, "1"),
            (HISTORY_SPAN_KEY, "60"),
            (LIST_MODE_KEY, "1"),
            (COMBINE_IDENTICAL_EVENTS_KEY, "1"),
            (SHOW_DECLINED_EVENTS_KEY, "1"),
            (SHOW_DATE_KEY, "1"),
            (TIME_FORMAT_KEY, "12h"),
            (WEEK_START_KEY, "sunday"),
            (VISIBLE_HOURS_KEY, "7,19"),
            (APPEARANCE_KEY, "tokyo-night"),
            (AUTO_LIGHT_THEME_KEY, "rose-pine-dawn"),
            (AUTO_DARK_THEME_KEY, "tokyo-night"),
            (QUIT_ON_CLOSE_KEY, "1"),
            (AUTOSTART_KEY, "background"),
            (WEATHER_KEY, "0"),
            (PHOTON_PLACES_KEY, "1"),
            (TEMPERATURE_UNIT_KEY, "fahrenheit"),
        ] {
            write(&p, k, v).await.unwrap();
        }

        acquires.store(0, Ordering::Relaxed);
        let got = read_settings_with(&p, 4).await;
        assert_eq!(
            acquires.load(Ordering::Relaxed),
            1,
            "read_settings_with must load the settings table in a single query",
        );
        assert_eq!(got.sync_interval_ms, 180_000);
        assert!(!got.notifications_enabled);
        assert!(!got.task_notifications_enabled);
        assert!(got.keep_reminders_on_screen);
        assert_eq!(got.history_span, 60);
        assert!(got.list_mode);
        assert!(got.combine_identical_events);
        assert!(got.show_declined_events);
        assert!(got.show_date);
        assert_eq!(got.menubar_date_format, "custom");
        assert_eq!(got.time_format, TimeFormat::H12);
        assert_eq!(got.week_start, WeekStart::Sunday);
        assert_eq!((got.visible_start_hour, got.visible_end_hour), (7, 19));
        assert_eq!(got.appearance, crate::theme::Appearance::TokyoNight);
        assert_eq!(got.auto_light_theme, crate::theme::Appearance::RosePineDawn);
        assert_eq!(got.auto_dark_theme, crate::theme::Appearance::TokyoNight);
        assert!(got.quit_on_close);
        assert_eq!(got.start_on_login, StartOnLogin::Background);
        assert!(!got.weather_enabled);
        assert!(got.photon_places);
        assert_eq!(got.temperature_unit, TemperatureUnit::Fahrenheit);
    }
}
