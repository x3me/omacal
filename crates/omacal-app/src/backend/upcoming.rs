//! The upcoming-events feed: a small JSON file other desktop surfaces read.
//!
//! Written for the Omarchy shell's `omacal.upcoming` bar widget
//! (`packaging/omarchy-plugin/`), but deliberately app-agnostic: anything that
//! can watch a file — a waybar module, a script — gets the same answer the
//! app's own grid would give, because the rows come from the same
//! `events_in_window` query and the same expansion the grid and the reminder
//! scheduler use. A second, parallel notion of "what is coming up" is how a
//! widget and its app come to disagree.
//!
//! The selection rules are the scheduler's (see `notify_loop`): selected
//! calendars only, cancelled occurrences suppressed, declined invitations
//! skipped. One deliberate difference — **running events are kept**. A meeting
//! you are twenty minutes into is the thing a glance at the bar most needs to
//! confirm; the widget separates "now" from "later" by comparing times, which
//! is why every entry carries both instants and the feed does not pre-sort
//! into buckets that go stale the moment they are written.
//!
//! The file is rewritten wholesale on startup, after every successful sync,
//! and after every local mutation — and written atomically (temp file +
//! rename), so a reader never sees half a feed.

use omacal_core::quiet::QuietTitles;
use omacal_store::StoredEvent;
use serde::Serialize;
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// How far ahead the feed looks. The widget shows only today — or, when
/// today is spent, the nearest day that has anything — so the horizon's job
/// is to make that search survive an empty stretch. Two weeks rides out a
/// holiday week without expanding every series in the database.
const HORIZON_MS: i64 = 14 * 24 * 3_600_000;

/// Entries beyond this are dropped (earliest first survive). A bar popup that
/// could scroll through hundreds of rows is a calendar app, and there already
/// is one.
const CAP: usize = 40;

/// Bumped only when a field changes meaning or disappears. Additions are not
/// a version bump; readers must tolerate unknown fields.
const VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Feed {
    pub combine_identical_events: bool,
    pub version: u32,
    pub tray_icon: bool,
    /// When this snapshot was computed — the reader's staleness check.
    pub generated_ms: i64,
    pub events: Vec<FeedEvent>,
    /// Open tasks worth a glance: overdue, or due within the next two days.
    /// An added field, not a version bump — readers ignore what they do not
    /// know, and a pre-tasks reader keeps working untouched.
    #[serde(default)]
    pub tasks: Vec<FeedTask>,
    /// Today, for a reader that wants to draw it: the day of the month in
    /// the *display* zone, and whether the user asked for it to be shown.
    ///
    /// The number is published rather than left to the reader's own clock
    /// because the zone is the app's setting, not the desktop's — a widget
    /// computing its own date would disagree with the grid beside it for
    /// hours at a time. Another added field, so a reader that predates it
    /// keeps working (2026-09-04).
    #[serde(default)]
    pub today: Option<FeedToday>,
    pub panel: Option<FeedPanel>,
}

/// A complete display-zone day, separate from the forward-looking feed so
/// older readers never announce a completed meeting as the next one.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FeedPanel {
    pub agenda_days: Vec<FeedAgendaDay>,
    pub truncated: bool,
    pub visible_start_ms: i64,
    pub visible_end_ms: i64,
    pub day_start_ms: i64,
    pub day_end_ms: i64,
    pub date: String,
    pub date_label: String,
    pub utc_offset_seconds: i32,
    pub date_format: crate::settings::DateFormat,
    pub clocks: HashMap<i64, String>,
    pub hours: Vec<i64>,
    pub timezone: String,
    pub time_format: crate::settings::TimeFormat,
    pub day_view: bool,
    pub label: bool,
    pub label_format: String,
    pub join_minutes: u32,
    /// How far ahead the label names the next meeting (#167); both
    /// renderers read it, so the bar and the menu-bar title agree.
    pub label_hours: u32,
    /// The three section choices (`settings::AppSettings`), and the fixed
    /// per-day cap for days other than today — carried in the feed so both
    /// renderers cut at the same row and say "+N more" about the same N.
    pub earlier: String,
    pub tomorrow: bool,
    pub days_ahead: u32,
    pub per_day: u32,
    pub events: Vec<FeedEvent>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FeedAgendaDay {
    pub date_label: String,
    pub events: Vec<FeedEvent>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FeedToday {
    pub label: String,
    /// `1..=31` in the display zone at generation time.
    pub day: u32,
    /// The user's `show_date` setting. The reader draws the day only when
    /// this is true; the tray obeys the same switch.
    pub show: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FeedTask {
    pub title: String,
    pub due_ms: i64,
    pub all_day: bool,
    /// Already past due at generation time. The reader re-derives against
    /// its own clock too; this is just the honest state at write time.
    pub overdue: bool,
    pub list: Option<String>,
    pub color: Option<String>,
    pub priority: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FeedEvent {
    /// `None` for an event Google holds with no title; the reader words it.
    pub title: Option<String>,
    pub start_ms: i64,
    /// Exclusive, as everywhere else in this codebase.
    pub end_ms: i64,
    pub all_day: bool,
    /// The owning calendar's IANA zone — what an all-day entry's midnight was
    /// resolved against, and the zone a reader should bucket days in.
    pub tz: String,
    pub location: Option<String>,
    /// Invitees on the event, the organizer's row included. `0` means a solo
    /// event, not an unknown count.
    pub attendees: u32,
    /// The user's own RSVP: `accepted` | `tentative` | `needsAction`, or
    /// `None` on an event without invitees. Never `declined` — those rows are
    /// not in the feed at all.
    pub response: Option<String>,
    /// The conferencing link, when the occurrence has one.
    pub conference: Option<String>,
    /// Calendar colors for a combined display entry; sources stay separate.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<String>,
    /// The colour the app itself would draw this event in.
    pub color: Option<String>,
    /// The owning calendar's display name.
    pub calendar: Option<String>,
}

/// Zoom is not in this list: its domains live in `browser::ZOOM_HOSTS`, one
/// place for the join rewrite and this scan both (#119).
/// Teams is every cloud Microsoft publishes an endpoint list for: worldwide
/// (`teams.microsoft.com`, the newer `teams.cloud.microsoft`), consumer
/// (`teams.live.com`), GCC High and DoD (`gov.`/`dod.teams.microsoft.us`) and
/// 21Vianet China (`teams.microsoftonline.cn`). `webexgov.us` is Webex for
/// Government's own domain. The JS twin is `TEAMS_HOSTS` in
/// `MeetingPresence.mjs`; keep the two in step.
const MEETING_PROVIDERS: &[&str] = &[
    "meet.google.com",
    "teams.microsoft.com", "teams.cloud.microsoft", "teams.live.com",
    "teams.microsoft.us", "teams.microsoftonline.cn",
    "webex.com", "webexgov.us", "meet.jit.si",
];

/// Walks every URL in `text`, in order, and returns the first one whose host
/// is a recognised meeting provider — the shared scan behind
/// [`location_meeting_url`] and [`conference_join_url`]'s description half,
/// and the Rust twin of `ui/src/lib/location.ts`'s `meetingUrl`.
///
/// The URL character class excludes whitespace, `,`, `;`, and — this is the
/// part that matters over HTML — `<`, `>`, `"` and `'`. `description` is raw
/// HTML from Google, sanitised later by `descriptionSegments`/`sanitize.ts`,
/// and an ordinary invite anchor is `<a href="https://…/j/123?pwd=x">Join
/// Zoom Meeting</a>`: without excluding the quote the scan runs straight
/// through it into the tag's own text and returns `…pwd=x">Join`, a URL that
/// looks plausible and 404s. `location` is plain text, where none of those
/// characters occur anyway, so the same class serves both without a
/// second implementation to keep in step.
///
/// Every match is tried, not just the first: a description that opens with
/// an agenda link or a shared doc before the meeting link would otherwise
/// scan that first, unrecognised URL and give up.
///
/// The scheme search is case-insensitive — matching the `i` flag on the TS
/// twin's regex — and takes whichever scheme's match sits earlier in the
/// text. `rest.find("https://").or_else(|| rest.find("http://"))` looks
/// equivalent but is not: `.find` searches the whole remainder for each
/// scheme independently, so a *later* `https://` still wins over an
/// *earlier* `http://` whenever both are present, and the loop then advances
/// past that later match — silently dropping the earlier URL for good
/// rather than revisiting it next iteration.
fn first_recognised_url(text: &str) -> Option<String> {
    let mut rest = text;
    loop {
        let lower = rest.to_ascii_lowercase();
        let at = match (lower.find("https://"), lower.find("http://")) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => return None,
        };
        let tail = &rest[at..];
        let end = tail
            .find(|c: char| {
                c.is_whitespace() || matches!(c, ',' | ';' | '<' | '>' | '"' | '\'')
            })
            .unwrap_or(tail.len());
        let url = tail[..end].trim_end_matches([')', ',', '.', ';', ':', '!', '?', ']']);

        // The hostname: after the scheme, before any path/query/fragment,
        // with userinfo and port stripped — enough of a parse for an
        // allow-list.
        let host = url
            .split_once("://")
            .and_then(|(_, after_scheme)| after_scheme.split(['/', '?', '#']).next())
            .map(|authority| {
                authority
                    .rsplit('@')
                    .next()
                    .unwrap_or("")
                    .split(':')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase()
            })
            .unwrap_or_default();

        if !host.is_empty()
            && (crate::browser::is_zoom_host(&host)
                || MEETING_PROVIDERS.iter().any(|p| host == *p || host.ends_with(&format!(".{p}"))))
        {
            return Some(url.to_string());
        }

        // Not a recognised link (or not parseable) — keep scanning past it.
        let consumed = at + end.max(1);
        if consumed >= rest.len() {
            return None;
        }
        rest = &rest[consumed..];
    }
}

/// The joinable meeting URL a location field holds, or `None`.
///
/// **Recognised providers only**, which is the whole of the restraint: a
/// location is as likely to hold a map pin or a venue's homepage as a
/// meeting, and a Join button that opens a restaurant is worse than none.
/// The trailing-punctuation trim matters more than it looks — a link
/// written into a sentence ("dial in at https://…/j/123.") otherwise
/// carries the full stop into the URL and 404s.
pub(crate) fn location_meeting_url(raw: Option<&str>) -> Option<String> {
    first_recognised_url(raw.unwrap_or("").trim())
}

/// The meeting to join, if any: a recognised link in `location`, and failing
/// that, one in `description`.
///
/// Plenty of invites put their join link only in the description ("Join Zoom
/// Meeting: https://…"), never in `location` — and this is the one place
/// that answer is decided. `open_conference`, this feed, and the two
/// `list`/`show` call sites in `cli.rs` all resolve through it, so the app,
/// the widget and the CLI never disagree about whether an event has a
/// meeting.
pub(crate) fn conference_join_url(location: Option<&str>, description: Option<&str>) -> Option<String> {
    location_meeting_url(location).or_else(|| first_recognised_url(description.unwrap_or("").trim()))
}

/// The pure assembly: stored rows in, feed out, no clock or filesystem.
///
/// Mirrors `notify_loop::scheduled_events` row-for-row — cancelled exceptions
/// counted into the suppression set and skipped, declined rows skipped,
/// occurrences expanded against the same window. The window starts at
/// `now_ms`, and `occurrences` keeps anything whose end is still ahead, which
/// is exactly how a meeting in progress stays in the feed until it is over.
///
/// The tests' entry since #216: `current` calls [`assemble_window_combining`]
/// itself, because it passes the quiet titles and the combine switch.
#[cfg(test)]
pub(crate) fn assemble(
    stored: &[StoredEvent],
    calendar_names: &HashMap<i64, String>,
    now_ms: i64,
) -> Feed {
    assemble_window(stored, calendar_names, now_ms, now_ms.saturating_add(HORIZON_MS), CAP)
}

#[cfg(test)]
fn assemble_window(stored: &[StoredEvent], calendar_names: &HashMap<i64, String>, now_ms: i64, to_ms: i64, cap: usize) -> Feed {
    assemble_window_combining(stored, calendar_names, now_ms, to_ms, cap, false, &QuietTitles::default())
}

/// `quiet` is the menu bar's quiet-title list (#216), empty while its switch
/// is off. A quiet row is skipped **here, after `suppressed_slots` has seen
/// every row**, not filtered out before: one occurrence of a series renamed
/// "Unavailable" is an exception row, and it is that row that hides the
/// series' own occurrence in its slot. Dropped beforehand, the slot would
/// come back as the original meeting, a ghost the user moved away.
fn assemble_window_combining(stored: &[StoredEvent], calendar_names: &HashMap<i64, String>, now_ms: i64, to_ms: i64, cap: usize, combine: bool, quiet: &QuietTitles) -> Feed {
    let suppressed = crate::commands::suppressed_slots(stored);

    let mut events = Vec::new();
    let mut display_events = Vec::new();
    for src in stored {
        if src.status == "cancelled" {
            continue;
        }
        if src.self_response.as_deref() == Some("declined") {
            continue;
        }
        if quiet.matches(src.summary.as_deref()) {
            continue;
        }
        for iv in crate::commands::occurrences(src, now_ms, to_ms) {
            if suppressed.contains(&(src.calendar_id, src.google_id.as_str(), iv.start_ms)) {
                continue;
            }
            if combine { display_events.push(crate::commands::to_ui(src, iv.start_ms, iv.end_ms)); }
            events.push(FeedEvent {
                colors: Vec::new(),
                title: src.summary.clone(),
                start_ms: iv.start_ms,
                end_ms: iv.end_ms,
                all_day: src.is_all_day,
                tz: src.calendar_timezone.clone(),
                location: src.location.clone(),
                attendees: src.attendees.len() as u32,
                response: src.self_response.clone(),
                // Structured conference data first; failing that, a joinable
                // link in `location` or `description` — see
                // `conference_join_url`. Without the fallback the widget's
                // Join button only ever lit for Google Meet: Google is the
                // one host that files the link as conference data, while a
                // Zoom or Teams invitation minted anywhere else arrives with
                // its URL in `location` or the invite text and nowhere
                // structured (reported 2026-08-20 — the button existed and
                // nobody had ever seen it).
                conference: src.conference_uri.clone().or_else(|| {
                    conference_join_url(src.location.as_deref(), src.description.as_deref())
                }),
                color: src.color_hex.clone(),
                calendar: calendar_names.get(&src.calendar_id).cloned(),
            });
        }
    }

    if combine {
        // Use the grid's grouping, including calendar-zone all-day dates and
        // copied conference locations. Group before applying the display cap.
        let mapping = crate::combined::combine(&mut display_events);
        let mut seen = std::collections::HashSet::new();
        events = events.into_iter().enumerate().filter_map(|(i, mut event)| {
            let group = mapping[i];
            if !seen.insert(group) { return None; }
            let copies = &display_events[group].copies;
            if !copies.is_empty() {
                event.colors = copies.iter().take(200).map(|c| c.color.clone()).collect();
                event.calendar = Some(copies.iter().filter_map(|c| calendar_names.get(&c.calendar_id))
                    .cloned().collect::<Vec<_>>().join(" · "));
            }
            Some(event)
        }).collect();
    }

    events.sort_by(|a, b| {
        (a.start_ms, a.end_ms, &a.title).cmp(&(b.start_ms, b.end_ms, &b.title))
    });
    events.truncate(cap);

    // `assemble` stays pure over its events — the tasks and today's date are
    // both filled in by `current`, which has the pool the settings live in.
    Feed { combine_identical_events: combine, tray_icon: true, version: VERSION, generated_ms: now_ms, events, tasks: Vec::new(), today: None, panel: None }
}

/// How far ahead a due date still counts as "worth a glance in the bar".
const TASK_HORIZON_MS: i64 = 2 * 24 * 3_600_000;
/// A bar section, not a task manager: the app has the full list.
const TASK_CAP: usize = 10;

/// The bar-worthy slice of the task list: open, dated, and either overdue or
/// due soon. Undated tasks are deliberately absent — "someday" is not a
/// status-bar concern.
///
/// `due_ms` is the window's reading (`tasks::display_due_ms`): an all-day
/// due is its date's midnight in the display zone, not the list's.
pub(crate) fn assemble_tasks(rows: &[omacal_store::TaskRow], now_ms: i64, tz: &jiff::tz::TimeZone) -> Vec<FeedTask> {
    let mut out: Vec<FeedTask> = rows
        .iter()
        .filter(|r| r.task.status != "completed" && r.task.status != "cancelled")
        .filter_map(|r| {
            let due_ms = crate::tasks::display_due_ms(&r.task, tz)?;
            // An all-day due is "the whole day": overdue only once its day
            // is over, not at one millisecond past midnight — and "over" is
            // the next midnight, not 24 hours on, which a clock change moves.
            let deadline = if r.task.due_all_day {
                jiff::Timestamp::from_millisecond(due_ms)
                    .ok()
                    .and_then(|ts| ts.to_zoned(tz.clone()).date().tomorrow().ok())
                    .and_then(|d| d.to_zoned(tz.clone()).ok())
                    .map_or(due_ms + 24 * 3_600_000, |z| z.timestamp().as_millisecond())
            } else {
                due_ms
            };
            if due_ms > now_ms.saturating_add(TASK_HORIZON_MS) {
                return None;
            }
            Some(FeedTask {
                title: r.task.summary.clone().unwrap_or_else(|| "(untitled)".into()),
                due_ms,
                all_day: r.task.due_all_day,
                overdue: deadline <= now_ms,
                list: Some(r.calendar_summary.clone()),
                color: r.color_hex.clone(),
                priority: r.task.priority,
            })
        })
        .collect();
    out.sort_by_key(|t| (t.due_ms, t.priority));
    out.truncate(TASK_CAP);
    out
}

/// Where the feed lives: `$XDG_STATE_HOME/omacal/upcoming.json`, defaulting to
/// `~/.local/state`. State, not config or data — it is derived, disposable,
/// and rewritten constantly, which is exactly what the XDG state dir is for
/// (and where Omarchy 4 keeps its own equivalents).
pub fn feed_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/state"))
        })?;
    Some(base.join("omacal/upcoming.json"))
}

/// Recomputes and rewrites the feed. Never fails the caller and never panics:
/// a widget that is briefly stale is nothing, a mutation that errors because
/// a side-file could not be written would be absurd.
///
/// **Demo mode writes nothing** — demo seeds synthetic meetings into the
/// present so the views look alive, and a desktop widget announcing those as
/// real appointments is precisely the kind of leak the demo guards elsewhere
/// (`may_sync`, `may_notify`) exist to stop.
pub async fn refresh(pool: &SqlitePool, demo: bool) {
    if demo {
        return;
    }
    if let Err(e) = refresh_impl(pool, crate::now_ms()).await {
        tracing::warn!(%e, "could not write the upcoming feed");
    }
}

/// [`refresh`] for callers holding only clones — the mutation commands, which
/// must not keep the borrow across an await they do not own.
pub fn refresh_soon(pool: SqlitePool, demo: bool) {
    if demo {
        return;
    }
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(async move { refresh(&pool, demo).await });
    } else {
        tracing::warn!("upcoming::refresh_soon called outside a Tokio runtime");
    }
}

/// The snapshot itself, before anyone decides what to do with it.
///
/// Factored out of [`refresh_impl`] when the macOS menu bar became a second
/// reader (spec 2026-08-29): the tray needs this in-process rather than
/// parsed back out of the JSON it would otherwise race, and two call sites
/// assembling their own "upcoming" would be two definitions of it.
/// Days after today the agenda carries. See the loop in [`current`].
pub(crate) const AGENDA_LOOKAHEAD_DAYS: usize = 7;
/// Rows a day other than today shows before "+N more". Today is never cut:
/// missing a meeting is worse than a long list.
pub(crate) const PER_DAY_CAP: u32 = 6;

pub(crate) async fn current(pool: &SqlitePool, now_ms: i64) -> anyhow::Result<Feed> {
    let stored = crate::settings::shown_events(
        pool,
        omacal_store::events_in_window(pool, now_ms, now_ms.saturating_add(HORIZON_MS)).await?,
    )
    .await;
    let names: HashMap<i64, String> = omacal_store::list_calendars(pool)
        .await?
        .into_iter()
        .map(|c| (c.id, c.summary))
        .collect();
    let settings = crate::settings::read_settings(pool).await;
    let combine = settings.combine_identical_events;
    // Every window below leaves out the same quiet titles, so the label, the
    // day view and the agenda cannot disagree about what is coming up.
    let quiet = settings.quiet_for_menubar();
    let mut feed = assemble_window_combining(&stored, &names, now_ms, now_ms.saturating_add(HORIZON_MS), CAP, combine, &quiet);
    // Tasks ride the same snapshot: overdue-or-imminent only, and a store
    // without a single CalDAV account contributes an empty list for free.
    let task_rows = omacal_store::tasks_for_ui(pool, now_ms).await?;
    feed.tasks = assemble_tasks(&task_rows, now_ms, &jiff::tz::TimeZone::system());
    let tz = jiff::tz::TimeZone::system();
    let today = jiff::Timestamp::from_millisecond(now_ms)?.to_zoned(tz.clone()).date();
    let start = today.to_zoned(tz.clone())?.timestamp().as_millisecond();
    let end = today.tomorrow()?.to_zoned(tz.clone())?.timestamp().as_millisecond();
    let day_stored = crate::settings::shown_events(pool, omacal_store::events_in_window(pool, start, end).await?).await;
    // A day view needs completed events too, and a larger bound than the
    // glance-sized upcoming slice. Report truncation instead of hiding it.
    let mut day = assemble_window_combining(&day_stored, &names, start, end, 201, combine, &quiet);
    let truncated = day.events.len() > 200;
    day.events.truncate(200);
    let mut agenda_days = Vec::new();
    let mut agenda_date = today;
    let mut remaining = 200usize;
    let mut agenda_truncated = false;
    // Today plus a fixed week ahead, whatever the Week view shows. The
    // renderers decide how much of it to draw (`Timeline.agendaSections`):
    // the "next day with anything" rule needs the lookahead even when the
    // user asked for no further days. Tying this to `week_view_days` was
    // how the popups came to list seven days nobody chose (v3.3.0–v3.5.1).
    for _ in 0..=AGENDA_LOOKAHEAD_DAYS {
        let from = agenda_date.to_zoned(tz.clone())?.timestamp().as_millisecond();
        let next = agenda_date.tomorrow()?;
        let to = next.to_zoned(tz.clone())?.timestamp().as_millisecond();
        let stored = crate::settings::shown_events(pool, omacal_store::events_in_window(pool, from, to).await?).await;
        let mut slice = assemble_window_combining(&stored, &names, from, to, remaining + 1, combine, &quiet);
        agenda_truncated |= slice.events.len() > remaining;
        slice.events.truncate(remaining);
        remaining -= slice.events.len();
        agenda_days.push(FeedAgendaDay { date_label: settings.date_format.display(agenda_date), events: slice.events });
        agenda_date = next;
    }
    let (visible_start_ms, visible_end_ms) = visible_day_bounds(today, &tz, settings.visible_start_hour, settings.visible_end_hour)?;
    let hours: Vec<_> = (start..end).step_by(3_600_000).collect();
    let clocks = day.events.iter().chain(feed.events.iter()).chain(agenda_days.iter().flat_map(|d| d.events.iter()))
        .flat_map(|e| [e.start_ms, e.end_ms]).chain(hours.iter().copied())
        .map(|ms| (ms, crate::tray::clock(ms, &tz, settings.time_format))).collect();
    feed.panel = Some(FeedPanel {
        visible_start_ms, visible_end_ms,
        agenda_days, truncated: truncated || agenda_truncated, day_start_ms: start, day_end_ms: end, date: today.to_string(), clocks, hours, timezone: tz.iana_name().unwrap_or("UTC").into(),
        date_label: settings.date_format.display(today), utc_offset_seconds: jiff::Timestamp::from_millisecond(now_ms)?.to_zoned(tz.clone()).offset().seconds(), date_format: settings.date_format,
        time_format: settings.time_format, day_view: settings.menubar_day_view,
        label_format: settings.menubar_label_format.clone(),
        label: settings.menubar_label, join_minutes: settings.menubar_join_minutes,
        label_hours: settings.menubar_label_hours,
        earlier: settings.menubar_earlier.as_str().into(), tomorrow: settings.menubar_tomorrow,
        days_ahead: settings.menubar_days_ahead, per_day: PER_DAY_CAP,
        events: day.events,
    });
    feed.tray_icon = settings.tray_icon;
    feed.today = Some(FeedToday {
        label: crate::settings::menu_date(&settings, today),
        day: crate::today_of_month(now_ms, &jiff::tz::TimeZone::system()),
        show: settings.show_date,
    });
    Ok(feed)
}

async fn refresh_impl(pool: &SqlitePool, now_ms: i64) -> anyhow::Result<()> {
    let Some(path) = feed_path() else {
        return Ok(()); // No HOME: nowhere agreed to put it, nothing to do.
    };
    let feed = current(pool, now_ms).await?;
    write_atomic(&path, &serde_json::to_vec_pretty(&feed)?)
}

/// Temp file in the same directory, then rename — the rename is atomic on the
/// same filesystem, so a reader sees the old feed or the new one, never a
/// truncated one.
fn write_atomic(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let dir = path.parent().ok_or_else(|| anyhow::anyhow!("feed path has no parent"))?;
    std::fs::create_dir_all(dir)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn visible_day_bounds(today: jiff::civil::Date, tz: &jiff::tz::TimeZone, start_hour: u8, end_hour: u8) -> anyhow::Result<(i64, i64)> {
    let start = today.at(start_hour as i8, 0, 0, 0).to_zoned(tz.clone())?.timestamp().as_millisecond();
    let end = if end_hour == 24 { today.tomorrow()?.to_zoned(tz.clone())? } else {
        today.at(end_hour as i8, 0, 0, 0).to_zoned(tz.clone())?
    }.timestamp().as_millisecond();
    // A skipped DST hour can collapse a one-hour range. Keep the day usable.
    if end > start { Ok((start, end)) } else {
        Ok((today.to_zoned(tz.clone())?.timestamp().as_millisecond(), today.tomorrow()?.to_zoned(tz.clone())?.timestamp().as_millisecond()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omacal_store::{Attendee, Reminders};

    const HOUR: i64 = 3_600_000;
    const DAY: i64 = 24 * HOUR;
    /// 2026-08-10T09:00:00Z, borrowed from the scheduler's tests.
    const T0900Z: i64 = 1_786_352_400_000;

    #[test]
    fn a_day_snapshot_keeps_completed_events_without_leaking_the_next_day() {
        let start = T0900Z - 9 * HOUR;
        let stored = vec![event("morning", start + HOUR, start + 2 * HOUR),
            event("tomorrow", start + DAY + HOUR, start + DAY + 2 * HOUR)];
        let day = assemble_window(&stored, &names(), start, start + DAY, 200);
        assert_eq!(day.events.len(), 1);
        assert_eq!(day.events[0].start_ms, start + HOUR);
        assert_eq!(assemble(&stored, &names(), T0900Z).events[0].start_ms, start + DAY + HOUR);
    }

    fn event(google_id: &str, start: i64, end: i64) -> StoredEvent {
        StoredEvent {
            id: 0,
            calendar_id: 1,
            google_id: google_id.into(),
            summary: Some("Standup".into()),
            location: None,
            start_utc: start,
            end_utc: end,
            start_tz: "UTC".into(),
            end_tz: "UTC".into(),
            is_all_day: false,
            recurrence: None,
            recurring_event_id: None,
            original_start_utc: None,
            status: "confirmed".into(),
            self_response: None,
            conference_uri: None,
            color_hex: None,
            calendar_timezone: "UTC".into(),
            description: None,
            etag: None,
            sequence: 0,
            organizer_email: None,
            guests_can_modify: false,
            transparency: "opaque".into(), visibility: "default".into(),
            attendees: Vec::new(),
            reminders: Reminders { use_default: true, overrides: Vec::new() },
            calendar_default_reminders: Vec::new(),
        }
    }

    fn names() -> HashMap<i64, String> {
        HashMap::from([(1, "Work".to_string())])
    }

    #[test]
    fn a_running_event_is_in_the_feed() {
        // Started an hour ago, ends in an hour: mid-meeting is exactly when
        // the widget is glanced at.
        let stored = vec![event("running", T0900Z - HOUR, T0900Z + HOUR)];
        let feed = assemble(&stored, &names(), T0900Z);
        assert_eq!(feed.events.len(), 1);
        assert!(feed.events[0].start_ms < T0900Z && feed.events[0].end_ms > T0900Z);
    }

    #[test]
    fn a_finished_event_is_not() {
        let stored = vec![event("done", T0900Z - 2 * HOUR, T0900Z - HOUR)];
        assert!(assemble(&stored, &names(), T0900Z).events.is_empty());
    }

    #[test]
    fn declined_and_cancelled_rows_are_skipped() {
        let mut declined = event("declined", T0900Z + HOUR, T0900Z + 2 * HOUR);
        declined.self_response = Some("declined".into());
        let mut cancelled = event("cancelled", T0900Z + HOUR, T0900Z + 2 * HOUR);
        cancelled.status = "cancelled".into();
        assert!(assemble(&[declined, cancelled], &names(), T0900Z).events.is_empty());
    }

    #[test]
    fn beyond_the_horizon_is_not_upcoming() {
        let stored = vec![event("far", T0900Z + 15 * DAY, T0900Z + 15 * DAY + HOUR)];
        assert!(assemble(&stored, &names(), T0900Z).events.is_empty());
    }

    /// A weekly series contributes each occurrence inside the window — the
    /// expansion is the app's own, not a raw read of the master row.
    #[test]
    fn a_series_expands_into_the_window() {
        let mut weekly = event("weekly", T0900Z + HOUR, T0900Z + 2 * HOUR);
        weekly.recurrence = Some("RRULE:FREQ=DAILY".into());
        let feed = assemble(&[weekly], &names(), T0900Z);
        assert_eq!(feed.events.len(), 14, "one per day across the two-week window");
        assert!(feed.events.windows(2).all(|w| w[0].start_ms < w[1].start_ms));
    }

    /// The Join button's reach (2026-08-20): Google files its link as
    /// conference data, everybody else's invitation carries it in
    /// `location` — the feed answers with one `conference` either way.
    #[test]
    fn a_meeting_link_in_the_location_feeds_the_join_button() {
        let mut zoom = event("z", T0900Z + HOUR, T0900Z + 2 * HOUR);
        zoom.location = Some("Zoom: https://us02web.zoom.us/j/123?pwd=x, dial-in below.".into());
        let feed = assemble(&[zoom], &names(), T0900Z);
        assert_eq!(
            feed.events[0].conference.as_deref(),
            Some("https://us02web.zoom.us/j/123?pwd=x"),
            "the provider link, separators and trailing punctuation shed",
        );

        // Structured conference data still wins when both are present.
        let mut both = event("b", T0900Z + HOUR, T0900Z + 2 * HOUR);
        both.location = Some("https://us02web.zoom.us/j/999".into());
        both.conference_uri = Some("https://meet.google.com/abc".into());
        let feed = assemble(&[both], &names(), T0900Z);
        assert_eq!(feed.events[0].conference.as_deref(), Some("https://meet.google.com/abc"));
    }

    /// The restraint half: an unrecognised link stays unclickable — a
    /// location is as likely to hold a venue's homepage as a meeting.
    #[test]
    fn only_recognised_providers_are_joinable() {
        assert_eq!(
            location_meeting_url(Some("https://maps.example.com/pin/44.43,26.10")),
            None,
        );
        assert_eq!(location_meeting_url(Some("Room 4, 3rd floor")), None);
        assert_eq!(location_meeting_url(None), None);
        // Sentence-embedded, trailing full stop shed.
        assert_eq!(
            location_meeting_url(Some("dial in at https://teams.microsoft.com/l/m/9.")),
            Some("https://teams.microsoft.com/l/m/9".into()),
        );
        // A lookalike host does not ride the suffix check.
        assert_eq!(location_meeting_url(Some("https://notzoom.us/j/1")), None);
    }

    /// A description-only invite — the case the fallback exists for.
    #[test]
    fn a_description_only_link_is_joinable() {
        let mut e = event("standalone", T0900Z, T0900Z + HOUR);
        e.description = Some("Join Zoom Meeting: https://us02web.zoom.us/j/123?pwd=x".into());
        let feed = assemble(&[e], &names(), T0900Z);
        assert_eq!(
            feed.events[0].conference.as_deref(),
            Some("https://us02web.zoom.us/j/123?pwd=x"),
        );
    }

    /// The bug the description fallback shipped with the first time: a real
    /// Google description is HTML, and a naive scan across an anchor's
    /// `href` swallows the closing quote and runs into the link text —
    /// `…pwd=x">Join`, a URL that looks plausible and 404s. Excluding `<`,
    /// `>`, `"` and `'` from the URL's character class stops the scan at the
    /// attribute boundary instead.
    #[test]
    fn an_html_description_does_not_swallow_the_closing_quote() {
        let mut e = event("html-invite", T0900Z, T0900Z + HOUR);
        e.description = Some(
            r#"<p>Hi team,</p><p><a href="https://us02web.zoom.us/j/123?pwd=x">Join Zoom Meeting</a></p>"#
                .into(),
        );
        let feed = assemble(&[e], &names(), T0900Z);
        assert_eq!(
            feed.events[0].conference.as_deref(),
            Some("https://us02web.zoom.us/j/123?pwd=x"),
        );
    }

    /// A link earlier in the text that isn't a recognised provider (an
    /// agenda doc, say) must not stop the scan before it reaches the real
    /// meeting link further down.
    #[test]
    fn a_leading_unrecognised_link_does_not_shadow_a_later_one() {
        assert_eq!(
            first_recognised_url(
                "Agenda: https://docs.example.com/agenda then join at https://us02web.zoom.us/j/123"
            ),
            Some("https://us02web.zoom.us/j/123".into()),
        );
    }

    /// Issue #119, as the reporter reproduced it from the CLI: an event whose
    /// location is a Zoom X link came back with `"conference": null`, so the
    /// feed, the tray and the bar never offered Join. Same walk, every Zoom
    /// domain.
    #[test]
    fn a_regional_zoom_link_is_a_conference() {
        for host in ["uni-kassel.zoom-x.de", "zoomgov.com", "zoom.com.cn"] {
            let url = format!("https://{host}/j/123456789?pwd=x");
            assert_eq!(conference_join_url(Some(&url), None), Some(url.clone()), "{host}");
        }
        assert_eq!(conference_join_url(Some("https://zoom-x.de.evil.example/j/1"), None), None);
    }

    /// Proactively, the same for every other provider's regional cloud, each
    /// taken from the vendor's own endpoint list rather than guessed.
    #[test]
    fn every_providers_regional_domains_are_conferences() {
        for (host, path) in [
            ("us05web.zoom.com", "/j/123456789"),
            ("teams.cloud.microsoft", "/meet/9876"),
            ("gov.teams.microsoft.us", "/l/meetup-join/x"),
            ("dod.teams.microsoft.us", "/l/meetup-join/x"),
            ("teams.microsoftonline.cn", "/l/meetup-join/x"),
            ("gov.webexgov.us", "/meet/room"),
        ] {
            let url = format!("https://{host}{path}");
            assert_eq!(conference_join_url(Some(&url), None), Some(url.clone()), "{host}");
        }
        assert_eq!(conference_join_url(Some("https://teams.microsoft.us.evil.example/l/x"), None), None);
    }

    /// `location` still wins over `description` when both carry a link.
    #[test]
    fn conference_join_url_prefers_location_over_description() {
        assert_eq!(
            conference_join_url(
                Some("https://us02web.zoom.us/j/111"),
                Some("https://us02web.zoom.us/j/222"),
            ),
            Some("https://us02web.zoom.us/j/111".into()),
        );
    }

    /// A regression on the walk itself: `rest.find("https://")
    /// .or_else(|| rest.find("http://"))` looks like "whichever comes
    /// first" but is not — `.find` runs against the whole remainder for
    /// each scheme, so a *later* `https://` link still wins over an
    /// *earlier* `http://` one whenever a description mixes schemes, and the
    /// earlier link is then skipped for good rather than picked up on a
    /// later pass. `meet.jit.si` here is a real allow-listed provider, not a
    /// contrived host.
    #[test]
    fn an_earlier_http_link_is_not_shadowed_by_a_later_https_one() {
        assert_eq!(
            first_recognised_url(
                "Dial in http://meet.jit.si/xyz backup https://docs.example.com/doc"
            ),
            Some("http://meet.jit.si/xyz".into()),
        );
    }

    /// The scheme match is case-insensitive, matching the `i` flag on the TS
    /// twin's regex (`location.ts`) — a real invite would not do this, but
    /// the two implementations disagreeing on identical input is its own bug.
    #[test]
    fn the_scheme_match_is_case_insensitive() {
        assert_eq!(
            first_recognised_url("Join at HTTPS://us02web.ZOOM.US/j/123"),
            Some("HTTPS://us02web.ZOOM.US/j/123".into()),
        );
    }

    /// And a cancelled exception silently removes exactly its slot.
    #[test]
    fn a_cancelled_occurrence_is_suppressed() {
        let mut daily = event("daily", T0900Z + HOUR, T0900Z + 2 * HOUR);
        daily.recurrence = Some("RRULE:FREQ=DAILY".into());
        let mut tombstone = event("daily-x", T0900Z + DAY + HOUR, T0900Z + DAY + 2 * HOUR);
        tombstone.status = "cancelled".into();
        tombstone.recurring_event_id = Some("daily".into());
        tombstone.original_start_utc = Some(T0900Z + DAY + HOUR);
        let feed = assemble(&[daily, tombstone], &names(), T0900Z);
        assert_eq!(feed.events.len(), 13, "fourteen days minus the deleted one");
        assert!(feed.events.iter().all(|e| e.start_ms != T0900Z + DAY + HOUR));
    }

    fn titled(google_id: &str, title: &str, start: i64, end: i64) -> StoredEvent {
        let mut e = event(google_id, start, end);
        e.summary = Some(title.into());
        e
    }

    fn quiet(titles: &[&str]) -> QuietTitles {
        QuietTitles::new(titles, omacal_core::quiet::QuietMatch::Exact)
    }

    fn titles_of(events: &[FeedEvent]) -> Vec<&str> {
        events.iter().map(|e| e.title.as_deref().unwrap_or("")).collect()
    }

    /// #216: a block kept on the calendar so nobody books the hour stays out
    /// of the menu bar, and while it runs the bar names the next real meeting
    /// rather than the block it is sitting in.
    #[test]
    fn a_quiet_title_is_left_out_and_the_next_real_meeting_comes_first() {
        let stored = [
            titled("block", "Unavailable", T0900Z, T0900Z + 2 * HOUR),
            titled("standup", "Standup", T0900Z + HOUR, T0900Z + HOUR + HOUR / 2),
        ];
        let now = T0900Z + HOUR / 6; // ten minutes into the block
        let to = now + HORIZON_MS;
        let loud = assemble_window_combining(&stored, &names(), now, to, CAP, false, &QuietTitles::default());
        assert_eq!(titles_of(&loud.events), ["Unavailable", "Standup"], "fixture check: no list, both show");
        let feed = assemble_window_combining(&stored, &names(), now, to, CAP, false, &quiet(&["unavailable"]));
        assert_eq!(titles_of(&feed.events), ["Standup"]);
    }

    /// Why the skip sits after `suppressed_slots`: one occurrence of a series
    /// renamed "Unavailable" is an exception row, and that row is what hides
    /// the series' own occurrence in its slot. Filtered out first, the slot
    /// would come back as the meeting the user moved away.
    #[test]
    fn a_quiet_renamed_occurrence_does_not_bring_its_series_slot_back() {
        let mut daily = event("daily", T0900Z + HOUR, T0900Z + 2 * HOUR);
        daily.recurrence = Some("RRULE:FREQ=DAILY".into());
        let mut renamed = titled("daily-x", "Unavailable", T0900Z + DAY + HOUR, T0900Z + DAY + 2 * HOUR);
        renamed.recurring_event_id = Some("daily".into());
        renamed.original_start_utc = Some(T0900Z + DAY + HOUR);
        let feed = assemble_window_combining(&[daily, renamed], &names(), T0900Z, T0900Z + HORIZON_MS, CAP, false, &quiet(&["Unavailable"]));
        assert_eq!(feed.events.len(), 13, "fourteen days, the renamed one left out");
        assert!(feed.events.iter().all(|e| e.start_ms != T0900Z + DAY + HOUR), "and no Standup back in its slot");
    }

    /// A hidden event (2026-12-22) is in none of the menu bar's three
    /// surfaces: the label's window, today's day view and the agenda.
    #[tokio::test]
    async fn the_menu_bar_leaves_a_hidden_event_out() {
        let pool = omacal_store::connect_memory().await.unwrap();
        sqlx::query("INSERT INTO accounts (google_sub, email, created_at) VALUES ('s','e@x',0)")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO calendars (account_id, google_id, summary, timezone, access_role, default_reminders_json) VALUES (1, 'primary', 'Work', 'UTC', 'owner', '[]')")
            .execute(&pool).await.unwrap();
        let spam = omacal_store::upsert_event(&pool, &titled("spam", "Masterclass", T0900Z, T0900Z + 2 * HOUR)).await.unwrap();
        omacal_store::upsert_event(&pool, &titled("standup", "Standup", T0900Z + HOUR, T0900Z + HOUR + HOUR / 2)).await.unwrap();
        omacal_store::hide_event(&pool, spam, T0900Z).await.unwrap();

        let feed = current(&pool, T0900Z + HOUR / 6).await.unwrap();
        let panel = feed.panel.as_ref().unwrap();
        assert_eq!(titles_of(&feed.events), ["Standup"], "the label's window");
        assert_eq!(titles_of(&panel.events), ["Standup"], "today's day view");
        let agenda: Vec<&str> = panel.agenda_days.iter().flat_map(|d| titles_of(&d.events)).collect();
        assert_eq!(agenda, ["Standup"], "the agenda");
    }

    /// The switch, through `current`: on (the default), the label's window,
    /// today's day view and the agenda all leave the quiet title out, so the
    /// popups cannot disagree with the label; off, it is back everywhere.
    #[tokio::test]
    async fn the_menu_bar_leaves_quiet_titles_out_while_its_switch_is_on() {
        use crate::settings::{read_settings, store, Setting};
        let pool = omacal_store::connect_memory().await.unwrap();
        sqlx::query("INSERT INTO accounts (google_sub, email, created_at) VALUES ('s','e@x',0)")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO calendars (account_id, google_id, summary, timezone, access_role, default_reminders_json) VALUES (1, 'primary', 'Work', 'UTC', 'owner', '[]')")
            .execute(&pool).await.unwrap();
        omacal_store::upsert_event(&pool, &titled("block", "Unavailable", T0900Z, T0900Z + 2 * HOUR)).await.unwrap();
        omacal_store::upsert_event(&pool, &titled("standup", "Standup", T0900Z + HOUR, T0900Z + HOUR + HOUR / 2)).await.unwrap();
        let now = T0900Z + HOUR / 6;
        let set = |menubar: bool| Setting::QuietEvents {
            titles: vec!["Unavailable".into()],
            matching: omacal_core::quiet::QuietMatch::Exact,
            menubar,
            reminders: true,
        };

        store(&pool, &set(true)).await.unwrap();
        assert!(read_settings(&pool).await.quiet_menubar);
        let feed = current(&pool, now).await.unwrap();
        let panel = feed.panel.as_ref().unwrap();
        assert_eq!(titles_of(&feed.events), ["Standup"], "the label's window");
        assert_eq!(titles_of(&panel.events), ["Standup"], "today's day view");
        let agenda = |p: &FeedPanel| -> Vec<String> {
            p.agenda_days.iter().flat_map(|d| titles_of(&d.events)).map(str::to_string).collect()
        };
        assert_eq!(agenda(panel), ["Standup"], "the agenda: exactly the meeting, not merely no block");

        store(&pool, &set(false)).await.unwrap();
        let feed = current(&pool, now).await.unwrap();
        let panel = feed.panel.as_ref().unwrap();
        assert_eq!(titles_of(&feed.events), ["Unavailable", "Standup"]);
        assert_eq!(titles_of(&panel.events), ["Unavailable", "Standup"]);
        assert_eq!(agenda(panel), ["Unavailable", "Standup"]);
    }

    #[test]
    fn metadata_rides_along() {
        let mut ev = event("meet", T0900Z + HOUR, T0900Z + 2 * HOUR);
        ev.location = Some("Room 4".into());
        ev.conference_uri = Some("https://meet.example/abc".into());
        ev.color_hex = Some("#7aa2f7".into());
        ev.self_response = Some("accepted".into());
        ev.attendees = vec![
            Attendee {
                email: "a@x".into(),
                display_name: None,
                response_status: "accepted".into(),
                optional: false,
                is_self: true,
                comment: None,
                additional_guests: 0,
            },
            Attendee {
                email: "b@x".into(),
                display_name: None,
                response_status: "needsAction".into(),
                optional: false,
                is_self: false,
                comment: None,
                additional_guests: 0,
            },
        ];
        let feed = assemble(&[ev], &names(), T0900Z);
        let e = &feed.events[0];
        assert_eq!(e.attendees, 2);
        assert_eq!(e.location.as_deref(), Some("Room 4"));
        assert_eq!(e.conference.as_deref(), Some("https://meet.example/abc"));
        assert_eq!(e.color.as_deref(), Some("#7aa2f7"));
        assert_eq!(e.response.as_deref(), Some("accepted"));
        assert_eq!(e.calendar.as_deref(), Some("Work"));
    }

    fn task_row(uid: &str, due: Option<i64>, all_day: bool, status: &str) -> omacal_store::TaskRow {
        omacal_store::TaskRow {
            task: omacal_store::StoredTask {
                id: 0,
                calendar_id: 1,
                uid: uid.into(),
                etag: None,
                caldav_href: None,
                summary: Some(uid.to_string()),
                description: None,
                due_utc: due,
                due_tz: Some("UTC".into()),
                due_all_day: all_day,
                status: status.into(),
                completed_utc: None,
                priority: 0,
                updated_at: 0,
                raw_ics: None,
            },
            calendar_summary: "Chores".into(),
            color_hex: Some("#7aa2f7".into()),
            access_role: "owner".into(),
        }
    }

    #[test]
    fn the_feed_carries_only_glanceable_tasks() {
        let rows = vec![
            task_row("overdue", Some(T0900Z - DAY), false, "needs-action"),
            task_row("soon", Some(T0900Z + DAY), false, "needs-action"),
            task_row("far", Some(T0900Z + 5 * DAY), false, "needs-action"),
            task_row("undated", None, false, "needs-action"),
            task_row("done", Some(T0900Z), false, "completed"),
        ];
        let tasks = assemble_tasks(&rows, T0900Z, &jiff::tz::TimeZone::UTC);
        let titles: Vec<&str> = tasks.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, vec!["overdue", "soon"], "far, undated and done stay out");
        assert!(tasks[0].overdue);
        assert!(!tasks[1].overdue);
        assert_eq!(tasks[0].list.as_deref(), Some("Chores"));
    }

    /// An all-day due is the whole day: at 09:00 on its due date it is
    /// "today", not "overdue".
    #[test]
    fn an_all_day_due_is_not_overdue_during_its_day() {
        let midnight = T0900Z - 9 * HOUR;
        let rows = vec![task_row("today", Some(midnight), true, "needs-action")];
        let tasks = assemble_tasks(&rows, T0900Z, &jiff::tz::TimeZone::UTC);
        assert_eq!(tasks.len(), 1);
        assert!(!tasks[0].overdue);
        // And once its day has ended, it is.
        let after = assemble_tasks(&rows, midnight + 25 * HOUR, &jiff::tz::TimeZone::UTC);
        assert!(after[0].overdue);
    }

    /// A New York list's Thursday is Thursday in the bar in Sofia: its due is
    /// Sofia's midnight, and it is late only after Sofia's Thursday ends —
    /// including the day the clocks go back, which is 25 hours long.
    #[test]
    fn an_all_day_due_is_its_date_in_the_display_zone() {
        let sofia = jiff::tz::TimeZone::get("Europe/Sofia").unwrap();
        let ms = |s: &str| s.parse::<jiff::Timestamp>().unwrap().as_millisecond();
        let mut row = task_row("thursday", Some(ms("2026-09-17T04:00:00Z")), true, "needs-action");
        row.task.due_tz = Some("America/New_York".into());
        let tasks = assemble_tasks(&[row], ms("2026-09-17T10:00:00Z"), &sofia);
        assert_eq!(tasks[0].due_ms, ms("2026-09-16T21:00:00Z"), "Thursday's midnight in Sofia");
        assert!(!tasks[0].overdue);

        // Sun 25 Oct 2026 in Sofia runs 00:00+03:00 to 00:00+02:00 the next day.
        let row = task_row("clocks", Some(ms("2026-10-24T21:00:00Z")), true, "needs-action");
        let mut row = row;
        row.task.due_tz = Some("Europe/Sofia".into());
        let late_evening = ms("2026-10-25T21:30:00Z"); // 23:30 local, still Sunday
        assert!(!assemble_tasks(std::slice::from_ref(&row), late_evening, &sofia)[0].overdue);
        let monday = ms("2026-10-25T22:00:00Z"); // 00:00 Monday local
        assert!(assemble_tasks(&[row], monday, &sofia)[0].overdue);
    }

    #[test]
    fn the_cap_keeps_the_earliest() {
        let stored: Vec<StoredEvent> = (0..60)
            .map(|i| event(&format!("e{i}"), T0900Z + i * HOUR, T0900Z + (i + 1) * HOUR))
            .collect();
        let feed = assemble(&stored, &names(), T0900Z);
        assert_eq!(feed.events.len(), CAP);
        assert_eq!(feed.events[0].start_ms, T0900Z, "earliest survive the cut");
    }

    #[test]
    fn the_feed_path_honours_xdg_state_home_shape() {
        // Pure shape check — no env mutation, which would race other tests.
        if let Some(p) = feed_path() {
            assert!(p.ends_with("omacal/upcoming.json"));
            assert!(p.is_absolute());
        }
    }
}

#[cfg(test)]
mod today_field_tests {
    use super::*;

    #[test]
    fn skipped_visible_hour_falls_back_to_the_whole_day() {
        let tz = jiff::tz::TimeZone::get("America/New_York").unwrap();
        let day: jiff::civil::Date = "2026-03-08".parse().unwrap();
        // 02:00 is skipped to 03:00, collapsing this selected hour to zero.
        let (start, end) = visible_day_bounds(day, &tz, 2, 3).unwrap();
        assert_eq!(start, day.to_zoned(tz.clone()).unwrap().timestamp().as_millisecond());
        assert_eq!(end, day.tomorrow().unwrap().to_zoned(tz).unwrap().timestamp().as_millisecond());
        assert_eq!(end - start, 23 * 3_600_000);
    }

    #[test]
    fn repeated_visible_hour_includes_both_occurrences() {
        let tz = jiff::tz::TimeZone::get("America/New_York").unwrap();
        let day: jiff::civil::Date = "2026-11-01".parse().unwrap();
        let (start, end) = visible_day_bounds(day, &tz, 1, 2).unwrap();
        assert_eq!(jiff::Timestamp::from_millisecond(start).unwrap().to_string(), "2026-11-01T05:00:00Z");
        assert_eq!(jiff::Timestamp::from_millisecond(end).unwrap().to_string(), "2026-11-01T07:00:00Z");
        assert_eq!(end - start, 2 * 3_600_000);
    }

    #[tokio::test]
    async fn visible_hours_use_wall_clock_boundaries_across_dst() {
        let pool = omacal_store::connect_memory().await.unwrap();
        crate::settings::write(&pool, "visible_hours", "5,23").await.unwrap();
        // Check the feed's bounds, then civil-time conversion explicitly
        // on both New York DST dates.
        let panel = current(&pool, 1_788_564_600_000).await.unwrap().panel.unwrap();
        assert!(panel.day_start_ms <= panel.visible_start_ms);
        assert!(panel.visible_start_ms < panel.visible_end_ms);
        assert!(panel.visible_end_ms <= panel.day_end_ms);
        for date in ["2026-03-08", "2026-11-01"] {
            let day: jiff::civil::Date = date.parse().unwrap();
            let tz = jiff::tz::TimeZone::get("America/New_York").unwrap();
            let (start, end) = visible_day_bounds(day, &tz, 5, 23).unwrap();
            assert_eq!(jiff::Timestamp::from_millisecond(start).unwrap().to_zoned(tz.clone()).hour(), 5);
            assert_eq!(jiff::Timestamp::from_millisecond(end).unwrap().to_zoned(tz).hour(), 23);
            assert_eq!(end - start, 18 * 3_600_000);
        }
    }

    /// The agenda carries today plus a week whatever the Week view shows:
    /// what the popups draw is the user's section choice, and the next day
    /// with anything rule needs the lookahead regardless.
    #[tokio::test]
    async fn the_agenda_carries_a_week_whatever_the_week_view_shows() {
        let pool = omacal_store::connect_memory().await.unwrap();
        for count in [3, 5, 7] {
            sqlx::query("INSERT OR REPLACE INTO settings (key, value) VALUES ('week_view_days', ?1)")
                .bind(count.to_string()).execute(&pool).await.unwrap();
            let panel = current(&pool, 1_786_352_400_000).await.unwrap().panel.unwrap();
            assert_eq!(panel.agenda_days.len(), 1 + AGENDA_LOOKAHEAD_DAYS);
            assert!(panel.agenda_days.windows(2).all(|d| d[0].date_label != d[1].date_label));
            assert_eq!((panel.earlier.as_str(), panel.tomorrow, panel.days_ahead, panel.per_day), ("folded", true, 0, PER_DAY_CAP));
        }
        for (key, value) in [("menubar_earlier", "off"), ("menubar_tomorrow", "0"), ("menubar_days_ahead", "2")] {
            crate::settings::write(&pool, key, value).await.unwrap();
        }
        let panel = current(&pool, 1_786_352_400_000).await.unwrap().panel.unwrap();
        assert_eq!((panel.earlier.as_str(), panel.tomorrow, panel.days_ahead), ("off", false, 2));
    }

    #[tokio::test]
    async fn the_feed_publishes_live_menu_preferences() {
        let pool = omacal_store::connect_memory().await.unwrap();
        let now = 1_788_564_600_000;
        assert!(current(&pool, now).await.unwrap().tray_icon);
        for (key, value) in [("tray_icon", "0"), ("show_date", "1"), ("menubar_day_view", "1"), ("menubar_label", "0")] {
            crate::settings::write(&pool, key, value).await.unwrap();
        }
        let feed = current(&pool, now).await.unwrap();
        assert!(!feed.tray_icon);
        assert!(feed.today.unwrap().show);
        let panel = feed.panel.unwrap();
        assert!(panel.day_view);
        assert!(!panel.label);
    }

    /// The widget's copy of today comes from the same switch the tray obeys,
    /// and carries the day rather than leaving the reader to compute one: the
    /// zone is the app's setting, and a widget reading the desktop's clock
    /// would disagree with the grid beside it for hours at a time.
    #[tokio::test]
    async fn the_feed_publishes_today_and_the_switch() {
        let pool = omacal_store::connect_memory().await.unwrap();
        let now = 1_788_564_600_000; // 2026-09-04T23:30:00Z
        let expected = crate::today_of_month(now, &jiff::tz::TimeZone::system());

        let off = current(&pool, now).await.unwrap().today.unwrap();
        assert_eq!(off.day, expected, "the day is published either way");
        assert!(!off.show, "a fresh install shows the mark, not the date");

        crate::settings::write(&pool, "show_date", "1").await.unwrap();
        let on = current(&pool, now).await.unwrap().today.unwrap();
        assert!(on.show, "the switch reaches the widget through the feed");
        assert_eq!(on.day, expected);
    }
}
