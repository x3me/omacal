<!-- ui/src/App.svelte -->
<script lang="ts">
  import { responsesIdle, responseCheckpoint, reconcileResponses } from './lib/responses.svelte';
  import {
    pendingChanges, pendingCheckpoint, reconcilePending, holdChange, releaseHold, commitChange,
    queueChange, isPending, resyncPending, closeWhenEditClears, unsavedId,
  } from './lib/pending.svelte';
  import { overlayWeek, overlayMonth, overlayBigYear, overlayDetail, isUnsaved, type PendingChange } from './lib/pendingview';
  import { landedButNotStored, storeHoldsShift } from './lib/pendingqueue';
  import { createChange, editChange } from './lib/pendingedit';
  import { applyVisibleHours, visibleHours } from './lib/visiblehours.svelte';
  import { applyHideWeekends, hideWeekends } from './lib/hideweekends.svelte';
  import type { EventCopy } from './lib/api';
  import { formatDate } from './lib/datefmt';
  import { dateFormat } from './lib/date.svelte';
  import { setDateFormat } from './lib/date.svelte';
  import { listen } from '@tauri-apps/api/event';
  import { tick, untrack } from 'svelte';
  import { applyPalette, setPalette, type Palette } from './lib/theme';
  import { applyAppearance, observeAppearanceFocus } from './lib/appearance';
  import { applyOmarchyFont } from './lib/font';
  import {
    getWeek, getDay, getRange, getMonth, getYear, getBigYear, weekStart,
    type WeekPayload, type MonthPayload, type YearPayload, type BigYearPayload, type UiEvent,
  } from './lib/api';
  import { cancelSignIn, getStatus, installUpdate, openLatestRelease, restartApp, signIn, syncNow, takeOpenDate, takeQuickAdd, takePreferences, type AppStatus } from './lib/status';
  import { dateKey, freshness, getWeather, weatherByDate, type DayWeather, type WeatherReport } from './lib/weather';
  import WeatherPopover from './lib/WeatherPopover.svelte';
  import ImportPanel from './lib/ImportPanel.svelte';
  import ProposalPanel from './lib/ProposalPanel.svelte';
  import { readIcsProposal, type Proposal } from './lib/proposal';
  import Toast, { type ToastNews } from './lib/Toast.svelte';
  import { pickIcsFile } from './lib/importics';
  import TasksSidebar from './lib/TasksSidebar.svelte';
  import { taskChips } from './lib/taskchips';
  import { setTaskCompleted, updateTask } from './lib/tasks';
  import { refreshTasks, setTaskRows, taskListRows, taskRows } from './lib/taskstore.svelte';
  import { isIcs, type ImportReport } from './lib/importics';
  import { changedMeetings, declinedGuests, pendingInvites, type TrayJump } from './lib/invites';
  import { hideEvent, unhideEvent, type HiddenKey } from './lib/hidden';
  import {
    addGoogleCalendar, calendarColor, getCalendars, offerableCalendarId, setCalendarSelected, type Calendar,
  } from './lib/calendars';
  import { applyCalendarGroup, groupIndexForCode, saveCalendarGroups, type CalendarGroup } from './lib/calendargroups';
  import {
    createEvent, deleteEvent, getEventDetail, refreshEvent, updateEvent,
    type EventDetail, type Occurrence, type SendUpdates,
  } from './lib/eventdetail';
  import {
    blankValue, blankValueAt, dateOf, duplicatedValue, pastedValue, previewGhost, timeOf, toEventInput,
    type FormGhost,
    blankAllDayValue,
    valueFromDetail, type EventFormResult, type EventFormValue, type Scope,
  } from './lib/eventform';
  import type { Rect } from './lib/position';
  import {
    allDaysFromMonth, allDaysFromWeek, daysFromMonth, daysFromWeek, listable,
    MONTH_GRID_TIMED_LIMIT, type ListDay,
  } from './lib/filmstrip';
  import {
    dayCursor, eventAtCursor, moveDay, moveEvent, type KeyboardCursor,
  } from './lib/keyboardnav';
  import { setSetting, getSettings, toggleFullscreen, type AppSettings, type WeekViewDays } from './lib/settings';
  import LoginPrompt from './lib/LoginPrompt.svelte';
  import { TASKS_WIDTH_DEFAULT } from './lib/taskwidth';
  import { HOUR_PX_DEFAULT, hourPxStepped } from './lib/zoom';
  import { padFor, sliceWeek, stepDay, stepDays, visibleIndex, weekdayOnOrAfter, weekdaysBetween, windowHeld } from './lib/weekwindow';
  import { attachPeriodPaging } from './lib/periodpaging';
  import { PAGE_EASE, PAGE_SLIDE_MS, prefersReducedMotion } from './lib/periodscroll';
  import { setClockFormat } from './lib/clock.svelte';
  import { setLocationClick } from './lib/locationclick.svelte';
  import { setSecondZone } from './lib/secondzone.svelte';
  import { setTaskSort } from './lib/tasksort.svelte';
  import { setZoneName, zoneName } from './lib/zonename.svelte';
  import { setWeekStartDay } from './lib/weekstartstore.svelte';
  import { setTemperatureUnit } from './lib/tempunit.svelte';
  import ShortcutSheet from './lib/ShortcutSheet.svelte';
  import CommandPalette from './lib/CommandPalette.svelte';
  import { buildPaletteRows, type PaletteAction, type PaletteRow } from './lib/palette';
  import { SHORTCUT_LIST, shortcutKeyFor, type ShortcutId } from './lib/shortcuts';
  import Filmstrip from './lib/Filmstrip.svelte';
  import WeekGrid from './lib/WeekGrid.svelte';
  import MonthGrid from './lib/MonthGrid.svelte';
  import YearGrid from './lib/YearGrid.svelte';
  import BigYearRibbon from './lib/BigYearRibbon.svelte';
  import Header from './lib/Header.svelte';
  import EventPopover from './lib/EventPopover.svelte';
  import EventForm from './lib/EventForm.svelte';
  import SearchOverlay from './lib/SearchOverlay.svelte';
  import type { Pick } from './lib/search';
  import QuickEventModal from './lib/QuickEventModal.svelte';
  import DeleteConfirm from './lib/DeleteConfirm.svelte';
  import MoveConfirm from './lib/MoveConfirm.svelte';
  import ViewSwitcher, { type View } from './lib/ViewSwitcher.svelte';

  /** Midnight local on the day `ms` falls in — `T`'s target, and Day view's
   *  own boundary. */
  function dayStart(ms: number): number {
    const d = new Date(ms);
    d.setHours(0, 0, 0, 0);
    return d.getTime();
  }

  /** Midnight local on an ISO `YYYY-MM-DD` — the shape the backend's date
   *  parser guarantees (`tray::parse_date`), which is why this needs no
   *  validation of its own: nothing else ever sends one. Split by hand
   *  rather than `new Date(ymd)`, because the string form parses as UTC
   *  midnight and lands on the previous day for every zone east of nowhere. */
  function ymdMs(ymd: string): number {
    const [y, m, d] = ymd.split('-').map(Number);
    return new Date(y, m - 1, d).getTime();
  }

  // The single date every view reads against. Switching views never touches
  // it — that's the whole point (spec §5): Month -> Day has to land on the
  // day you were looking at, not on today. Only `T`, the header's Today
  // button, and Month's own `ondaypick` ever assign it.
  let anchorMs = $state(dayStart(Date.now()));
  let view = $state<View>('week');
  /** Monotonic request carried to whichever time-oriented view is mounted.
   *  A counter rather than a boolean makes a second `T` while already on
   *  today observable—the anchor does not change in that case, but the user
   *  still explicitly asked to reveal the current time again. */
  let revealNowRequest = $state(0);
  /** Week view can either align to the stored concrete weekday or begin on
   *  the current/anchored day and show a rolling 3/5/7-day range. The fixed
   *  weekday remains in `weekstartstore` for Month, Year and Big Year. */
  let weekStartsToday = $state(false);
  let showWeekNumbers = $state(false);
  let weekViewDays = $state<WeekViewDays>(7);

  // Year and Big Year read a bare calendar year rather than a millisecond
  // anchor — there is no single day inside them for `anchorMs` to name — so
  // each gets its own counter instead of borrowing `anchorMs`'s year.
  // Keeping them off `anchorMs` also protects the invariant above: opening
  // Big Year must never drag a past `anchorMs` forward to satisfy its own
  // bound (spec §4). Both start on the real current year, same reasoning as
  // `anchorMs` starting on today.
  //
  // `yearNum` is re-seeded from `anchorMs` on the way into Year view (see
  // `pick`) — a separate counter is how Year *steps*, not licence for it to
  // open somewhere other than where you were looking. `bigYearNum` is not,
  // for the bound above.
  let yearNum = $state(new Date().getFullYear());
  let bigYearNum = $state(new Date().getFullYear());

  // `jiff` rejects a civil date outside -9999..=9999, and `yearNum` feeds
  // `get_year`, which asks for `year + 1` (`commands::year_start_ms` at
  // `src-tauri/src/lib.rs:131`), so `year_start_ms(10000, ..)` panics rather
  // than erroring — a stuck `L` key is enough to reach it. The lower bound is
  // the epoch: nothing below it is reachable through any other view, and
  // negative millisecond boundaries are untested the whole way down. Year
  // view is freely navigable in both directions (spec §4), so this is a
  // guard against a crash, not a policy about which years are interesting —
  // no year anyone can have data for is on the far side of it.
  const YEAR_MIN = 1970;
  const YEAR_MAX = 9998;

  // Week's actual first column, for both its fetch and Header title. A fixed
  // week floors the anchor to its configured weekday; a rolling one preserves
  // the anchor itself, which is always a day boundary.
  const weekStartMs = $derived(
    weekStartsToday ? anchorMs : weekStart(new Date(anchorMs))
  );

  /** Days the Week window is slid off its configured alignment by the
   *  horizontal-pan gesture (spec 2026-08-28 §3). `h`/`l` step with the
   *  offset kept — a window shifted two days stays shifted while stepping
   *  weeks — and Today zeroes it: the gesture peeks ahead, Today restores
   *  the settings-standard view. Day arithmetic, never ±86400000. */
  let weekPanDays = $state(0);
  const pannedWeekStartMs = $derived(
    weekPanDays === 0 ? weekStartMs : shiftKeyboardDay(weekStartMs, weekPanDays)
  );

  /** The wheel gesture, from WeekGrid. In Day view there is no alignment to
   *  preserve — the day itself moves; anywhere else the offset absorbs it. */
  function panView(days: number) {
    if (view === 'day') {
      // `stepDays`, not `shiftKeyboardDay`: a swipe across a weekend skips
      // it the same way the ‹/› buttons do, rather than taking three
      // gestures to move past two days nothing draws.
      anchorMs = stepDays(anchorMs, days, hideWeekends());
      return;
    }
    if (hideWeekends()) {
      // With weekends hidden a column is a weekday, so a swipe moves the
      // window by weekdays, from the first one it draws. Counted as calendar
      // days, a week's five columns from a Monday made Saturday, drawn as
      // the next Monday, and the next five made Thursday.
      const to = new Date(stepDays(weekdayOnOrAfter(pannedWeekStartMs), days, true));
      const from = new Date(weekStartMs);
      // Calendar days between the two dates, read off their dates: exact
      // across a change of clock, as `weekPanDays` must be.
      weekPanDays = (Date.UTC(to.getFullYear(), to.getMonth(), to.getDate())
        - Date.UTC(from.getFullYear(), from.getMonth(), from.getDate())) / 86_400_000;
      return;
    }
    weekPanDays += days;
  }
  /** The window's slide off its week, in the columns `WeekGrid` counts:
   *  weekdays when weekends are hidden, days otherwise. */
  const panAlignColumns = $derived(
    hideWeekends() ? weekdaysBetween(weekStartMs, weekdayOnOrAfter(pannedWeekStartMs)) : weekPanDays
  );

  let week = $state<WeekPayload | null>(null);
  let month = $state<MonthPayload | null>(null);
  let year = $state<YearPayload | null>(null);
  let bigYear = $state<BigYearPayload | null>(null);

  /** The day/event named by the vim-style navigation keys. It lives in App
   * rather than a grid so switching between grid and list preserves the same
   * selection, and `o`/Enter always reaches the shared detail popover. */
  let keyboardCursor = $state<KeyboardCursor>(dayCursor(dayStart(Date.now())));
  /** Visual selection is opt-in. The cursor still tracks payload and view
   * changes before then, but ordinary mouse users never inherit a permanent
   * accent ring merely because keyboard navigation exists. And it is put away
   * again by the mouse — a press in the grid, or the header's ‹ › and Today —
   * since one stray key otherwise left it up for the session, and paging a
   * month then carried it onto the same date, where it read as a second today
   * (2026-10-14, live). Hidden, not moved: the next key resumes from it. */
  let keyboardActive = $state(false);
  const visibleKeyboardCursor = $derived(keyboardActive ? keyboardCursor : null);
  /** A `j`/`k` that crossed the loaded payload. The adjacent period is fetched
   * by moving `anchorMs`; once it lands, this finishes the move at its first or
   * last event. One hop is deliberate: an empty Day view remains selected and
   * another press advances again instead of silently paging without bound. */
  let pendingEventMove = $state<-1 | 1 | null>(null);
  let pendingKeyboardDay = $state<number | null>(null);
  /** An exact occurrence waiting for its day to load, rather than a direction
   *  to move in — what a clicked reminder parks. Cleared with the other two. */
  let pendingKeyboardEvent = $state<{ id: number; startMs: number } | null>(null);

  let status = $state<AppStatus | null>(null);
  let calendars = $state<Calendar[]>([]);
  /** The saved calendar groups, in switcher order (⌘1–⌘9 count along it). */
  let calendarGroups = $state<CalendarGroup[]>([]);
  let busy = $state(false);
  let syncing = $state(false);
  let syncInFlight: Promise<unknown> | null = null;
  // A read-only request can join an existing sync. A completed write needs
  // a pass that starts after it, even when the older pass fails. Concurrent
  // writers waiting for that pass share it rather than starting sync_all twice.
  async function syncCalendar(afterWrite = false): Promise<unknown> {
    if (syncInFlight) {
      if (!afterWrite) return syncInFlight;
      await syncInFlight.catch(() => {});
      return syncCalendar();
    }
    syncing = true;
    syncInFlight = syncNow().finally(() => { syncing = false; syncInFlight = null; });
    return syncInFlight;
  }
  let signingIn = $state(false);
  let error = $state<string | null>(null);
  // A partial sync can commit fresh rows and still fail on another account.
  // Reloading those rows must leave the sync error visible.
  let syncError = $state<string | null>(null);
  /** A write the server refused, or took but could not be recorded: news
   *  about something the user did. Apart from `error` because a load clears
   *  `error` (a stale "could not load" has no business outliving the next
   *  load), and that clearing is what used to erase the only record that a
   *  change was lost, on the first week step after it. This stays until the
   *  user dismisses it or makes another write. */
  let writeError = $state<string | null>(null);
  /** A `writeError` that is not a loss: the server took the write and only
   *  the local half failed (`keptIfLanded`). The follow-up sync brings the
   *  change in, and the reload after it is the report, so it clears this
   *  one; a standing "do not create it again" beside the visible event would
   *  only confuse. */
  let healing: string | null = null;
  // Opened right after every sign-in (Task 7) — see `handleSignIn` — so a
  // freshly imported set of calendars, all switched on by default, is never
  // left silently syncing without the user having seen the list.
  let pickerOpen = $state(false);

  $effect(() => { applyPalette(); });
  $effect(() => observeAppearanceFocus());

  // Keep a rolling view literally anchored on today across midnight and a
  // laptop wake. A range the user has navigated away from today is left where
  // they put it: only an anchor that matched the previously-current day moves
  // with the clock.
  let trackedTodayMs = dayStart(Date.now());
  /** Today, as state: what an overdue task is filed under changes at
   *  midnight, and a window left open overnight must move it. */
  let today = $state(dayStart(Date.now()));
  $effect(() => {
    const snap = () => {
      const next = dayStart(Date.now());
      today = next;
      if (weekStartsToday && anchorMs === trackedTodayMs && next !== trackedTodayMs) {
        anchorMs = next;
      }
      trackedTodayMs = next;
    };
    const id = setInterval(snap, 60_000);
    window.addEventListener('focus', snap);
    return () => { clearInterval(id); window.removeEventListener('focus', snap); };
  });

  // Live theme reload (spec §10): repaint when the Rust watcher notices
  // `omarchy-theme-set` replaced the theme symlink. A no-op off Linux, since
  // the watcher itself never emits there.
  $effect(() => {
    const un = listen<Palette>('theme-changed', (e) => setPalette(e.payload));
    return () => { un.then((f) => f()); };
  });

  // The same watcher, for the font (#179): said on every change to the theme
  // or to fontconfig, whatever the palette did, since `omarchy font set`
  // moves no theme file. Asked rather than carried, so the backend's one
  // answer decides, and with the setting off it answers at once.
  $effect(() => {
    const un = listen('font-changed', () => { void applyOmarchyFont(); });
    return () => { un.then((f) => f()); };
  });

  // The system zone moved out from under the process (tz_watch). The fact
  // itself rides on `get_status`, so a refetch is the whole reaction — the
  // header grows its banner from the same field a fresh mount would read.
  $effect(() => {
    const un = listen('system-tz-changed', () => { void refreshStatus(); });
    return () => { un.then((f) => f()); };
  });

  // A newer release was just noticed (update::check_once) — the focus-driven
  // check exists so the banner can appear while the window sits open, and
  // this refetch is the half that actually draws it.
  $effect(() => {
    const un = listen('update-notice', () => { void refreshStatus(); });
    return () => { un.then((f) => f()); };
  });

  // `tray::open_plain`'s own reason: closing the window only hides it, and
  // hiding never remounts this component, so without this signal a default
  // chosen in Settings would apply once at cold start and never again.
  // Through `pick`, not a bare assignment, for its Year reseed and its
  // `viewChoices` stamp. Deliberately not wired to `open-date` or a clicked
  // reminder — both name an actual destination, unlike a plain reopen.
  // Fitted hours open fitted for the same reason: a zoom made over them is
  // for the while the window is open.
  $effect(() => {
    const un = listen('app-opened', () => {
      if (visibleHours().fit) weekGrid?.fitAgain();
      void getSettings().then((s) => pick(effectiveDefaultView(s))).catch(() => {});
    });
    return () => { un.then((f) => f()); };
  });

  // The two external entrances (`omacal 2026-09-01`, a clicked reminder).
  // Anchor-only for a date: the view the user last used is the view they
  // get, exactly as `T` behaves. A clicked reminder also opens the popover
  // on its occurrence — the same landing a chosen search hit gets, down to
  // the keyboard rect, because a notification click has no pointer position
  // either.
  $effect(() => {
    const un = listen<string>('open-date', (e) => { anchorMs = ymdMs(e.payload); });
    return () => { un.then((f) => f()); };
  });
  /** A clicked reminder lands on its meeting and **selects** it, opening
   *  nothing.
   *
   *  `notify::Action::OpenEvent` already says the click "means 'show me',
   *  never anything with side effects" — but it used to open the popover,
   *  which is a panel with Yes/Maybe/No, Edit and Delete in it. Showing
   *  somebody where a meeting is and putting its destructive controls under
   *  their cursor are different favours (Plamen, 2026-09-08).
   *
   *  Selection rather than a highlight of its own: the keyboard cursor
   *  already means "this is the event in question", already scrolls itself
   *  into view, and is already the thing every other surface here defers to.
   *  A second visual language for the same idea would be one to keep in
   *  step forever.
   *
   *  Year and Big Year cannot draw a cursor, and anchoring them alone would
   *  leave the click showing a grid of months with nothing marked — strictly
   *  less than the popover it replaces. Those two land on the week instead,
   *  which is the view that can answer "where is it". */
  $effect(() => {
    const un = listen<{ id: number; startMs: number; endMs: number }>('open-event', (e) => {
      const dayStartMs = dayStart(e.payload.startMs);
      anchorMs = dayStartMs;
      if (!listable(view)) view = 'week';
      keyboardActive = true;
      // The day may not be loaded yet — the anchor above may have just moved
      // the period. Park the occurrence the same way `loadKeyboardDay` parks
      // a direction, and let the payload effect place the cursor once the
      // day it belongs to actually arrives.
      pendingKeyboardDay = dayStartMs;
      pendingEventMove = null;
      pendingKeyboardEvent = { id: e.payload.id, startMs: e.payload.startMs };
      selectKeyboard(dayCursor(dayStartMs));
    });
    return () => { un.then((f) => f()); };
  });

  /** A clicked task announcement (#137): show the Tasks pane, which is where
   *  the task is. Deliberately no more than that — the click means "show me",
   *  and a task is ticked off by hand, in sight. */
  $effect(() => {
    const un = listen<{ id: number }>('open-task', () => {
      tasksOpen = true;
    });
    return () => { un.then((f) => f()); };
  });

  // A dated *fresh* launch parks its date on the backend (the webview did
  // not exist to hear an event); collect it once on mount. `take` semantics
  // backend-side, so a hot-reload remount cannot replay it.
  $effect(() => {
    void takeOpenDate().then((ymd) => {
      if (ymd) anchorMs = ymdMs(ymd);
    });
  });

  async function refreshStatus() {
    try { status = await getStatus(); } catch (e) { error = String(e); }
  }

  /** The forecast for the day headers, by ISO date. Null until the first
   *  answer; empty when the setting is off or nothing is cached — the
   *  headers treat all three the same, as no sky. A failed fetch keeps the
   *  last map for the tray's reason: weather is a convenience surface. */
  let weather = $state<Map<string, DayWeather> | null>(null);
  /** The whole report behind the map — the place, how it was decided, and
   *  now — which is what the card opens over. */
  let weatherReport = $state<WeatherReport | null>(null);
  async function refreshWeather() {
    try {
      const report = await getWeather();
      weatherReport = report;
      weather = weatherByDate(report);
      weatherStale = report.days.length > 0 && freshness(report.fetched_at, Date.now()).stale;
    } catch { /* keep the last sky */ }
  }
  /** The day whose sky was clicked and the glyph to anchor the card to,
   *  or null for no card. */
  let weatherCard = $state<{ dayStartMs: number; anchor: import('./lib/position').Rect } | null>(null);
  /** Whether the headers should show their sky as possibly out of date.
   *  Recomputed with the report and on each hourly poll, which is often
   *  enough for a six-hour threshold. */
  let weatherStale = $state(false);

  /** Whether the tasks list is open beside the calendar. Opened from the
   *  menu, closed from its own corner; the calendar keeps working either
   *  way, which is why this is a layout row and not a modal. */
  let tasksOpen = $state(false);
  /** The task a search result landed on: the pane opens to it,
   *  scrolled to and flashed. Cleared by the pane once it has handled it, so
   *  choosing the same task twice re-lands rather than staying a no-op. */
  let focusTaskId = $state<number | null>(null);

  /** The tasks the grid draws, whether or not the sidebar is open: a task
   *  due Thursday belongs on Thursday either way, and a row that appeared
   *  only while a panel was open would be a panel's decoration rather than
   *  part of the week. */
  /** Read from `taskstore`, which the sidebar writes to as well: one copy,
   *  so a task ticked off in either place is ticked off in both. */
  const weekTasks = $derived.by(() => {
    void today; // re-filed at midnight: yesterday's due becomes overdue on today
    return taskChips(taskRows() ?? [], Date.now(), taskListRows());
  });
  /** Tasks are a side panel: a failure leaves the last set on the grid. */
  const reloadTasks = () => refreshTasks().catch(() => {});
  $effect(() => { void reloadTasks(); });

  /** A chip dragged to another column. The grid says which day; what a due
   *  date *becomes* is decided here, because only this side knows whether
   *  the task had an hour worth keeping. */
  async function moveTask(id: number, dayStartMs: number) {
    const task = taskRows()?.find((t) => t.id === id);
    if (!task) return;
    const at = new Date(dayStartMs);
    let dueMs = at.getTime();
    if (!task.dueAllDay && task.dueMs !== null) {
      // A task due at 18:00 stays due at 18:00 on its new day: the drag
      // moved the day, and nothing about it said anything about the hour.
      const was = new Date(task.dueMs);
      at.setHours(was.getHours(), was.getMinutes(), 0, 0);
      dueMs = at.getTime();
    }
    try {
      setTaskRows(await updateTask(id, task.summary, dueMs, task.dueAllDay, task.notes, null, task.priority));
    } catch (e) {
      error = String(e);
    }
  }

  /** A task drawn at its hour, dragged to another time. The grid has
   *  already snapped the instant; a task that had an hour still has one. */
  async function retimeTask(id: number, dueMs: number) {
    const task = taskRows()?.find((t) => t.id === id);
    if (!task) return;
    try {
      setTaskRows(await updateTask(id, task.summary, dueMs, false, task.notes, null, task.priority));
    } catch (e) {
      error = String(e);
    }
  }

  async function completeTask(id: number, done: boolean) {
    try {
      setTaskRows(await setTaskCompleted(id, done));
    } catch (e) {
      error = String(e);
    }
  }

  /** The `.ics` a user dropped on the window, or null for no import in
   *  progress (#67). Tauri delivers the drop as paths rather than as HTML5
   *  drag events, which is why this listens for the runtime's own event and
   *  not for `ondrop`. */
  let importPath = $state<string | null>(null);
  /** A guest's proposed new time, out of such a file; null for none. */
  let proposal = $state<Proposal | null>(null);
  /** Every calendar file the app is given, however it came: the one a guest's
   *  "Proposed new time" email carries is a question about a meeting already
   *  here, and any other is an import. */
  async function openIcs(path: string) {
    try {
      proposal = await readIcsProposal(path);
      importPath = proposal ? null : path;
    } catch (e) {
      writeError = String(e);
    }
  }
  // The desktop opened us with a calendar file — being its default calendar
  // app (#76). The same panel a drop opens, from the same state: a
  // double-click is a request to *look* at a file, and an import writes many
  // events at once, so the preview shows every time and nothing is written
  // until it is confirmed.
  $effect(() => {
    const un = listen<string>('open-file', (e) => { void openIcs(e.payload); });
    return () => { un.then((f) => f()); };
  });
  $effect(() => {
    const un = listen<{ paths?: string[] }>('tauri://drag-drop', (e) => {
      // One file, and one this can read. A folder or a screenshot dropped on
      // a calendar is not an import attempt, so it is ignored rather than
      // refused: a dialog nobody asked for is worse than nothing happening.
      const paths = e.payload?.paths ?? [];
      const ics = paths.filter(isIcs);
      if (paths.length === 1 && ics.length === 1) void openIcs(ics[0]);
    });
    return () => { un.then((f) => f()); };
  });
  /** Word that something is done, for `Toast`; null when there is none. */
  let toast = $state<ToastNews | null>(null);
  let toastCount = 0;
  const showToast = (text: string, action?: ToastNews['action']) => {
    toast = { id: ++toastCount, text, action };
  };

  /** An import has run. The panel closes, and what it did is news rather
   *  than a second dialog to dismiss (2026-12-22): what landed is a toast,
   *  and what the server turned down is a `writeError`, named one by one,
   *  which stays until dismissed, because a loss should not fade on a timer. */
  function importDone(report: ImportReport, calendarId: number) {
    importPath = null;
    const n = report.imported;
    if (n > 0) {
      void refreshAfterWrite();
      const into = calendars.find((c) => c.id === calendarId)?.summary;
      showToast(`${n} event${n === 1 ? '' : 's'} imported${into ? ` into ${into}` : ''}`);
    }
    const lost = report.failed.length;
    if (lost > 0) {
      writeError = `${lost} event${lost === 1 ? '' : 's'} could not be imported: `
        + report.failed.map((f) => f.summary).join(', ');
    }
  }

  /** The new-event form's "Import .ics…" (#180): the platform's chooser,
   *  then the same panel a dropped file opens. Choosing a file means bringing
   *  events in rather than writing this one, so the form closes; dismissing
   *  the chooser leaves it as it was, typed fields and all. */
  async function importFromForm() {
    try {
      const path = await pickIcsFile();
      if (path === null) return;
      form = null;
      await openIcs(path);
    } catch (e) {
      error = String(e);
    }
  }
  const openWeather = (dayStartMs: number, anchor: import('./lib/position').Rect) => {
    weatherCard = { dayStartMs, anchor };
  };
  // Hourly, between the backend's own three-hour fetches — this only reads
  // the cache, so the cost is a local IPC round trip. Refetched immediately
  // when settings change (the toggle lives there) and at startup below.
  $effect(() => {
    const id = setInterval(() => { void refreshWeather(); }, 3_600_000);
    return () => clearInterval(id);
  });
  // A forecast just landed backend-side (weather::refresh). The launch
  // fetch — wttr.in can take most of a minute — finishes *after* the mount
  // read above, and without this the headers stayed empty until the hourly
  // tick. The update notice's exact race, and its exact fix.
  $effect(() => {
    const un = listen('weather-changed', () => { void refreshWeather(); });
    return () => { un.then((f) => f()); };
  });

  async function refreshCalendars() {
    try { calendars = await getCalendars(); } catch (e) { error = String(e); }
  }

  /** Unanswered invitations, for the header's tray. Refetched wherever the
   *  world may have changed under it: startup, every finished sync, and an
   *  answer given from the tray itself. A failed fetch keeps the last list
   *  rather than raising a banner — the tray is a convenience surface, and
   *  the next sync retries it anyway. */
  let invites = $state<import('./lib/invites').PendingInvite[]>([]);
  /** The tray's other section: guests who declined the user's own meetings.
   *  Same lifecycle, same failure policy. */
  let declines = $state<import('./lib/invites').DeclineNotice[]>([]);
  /** And the attendee's: meetings that moved or were cancelled under them. */
  let changes = $state<import('./lib/invites').ChangeNotice[]>([]);
  async function refreshInvites() {
    await Promise.all([
      pendingInvites().then((v) => { invites = v; }, () => { /* keep the last list */ }),
      declinedGuests().then((v) => { declines = v; }, () => { /* keep the last list */ }),
      changedMeetings().then((v) => { changes = v; }, () => { /* keep the last list */ }),
    ]);
  }

  // Calendars ride along with status on startup: both describe what's
  // connected, and neither is meaningful before an account exists.
  $effect(() => { refreshStatus(); refreshCalendars(); refreshInvites(); refreshWeather(); });

  /**
   * Whether Day, Week and Month draw as a list rather than a grid.
   *
   * **The stored preference, not a session variable** (filmstrip spec §4). It
   * is seeded from the settings table on startup, which is the whole of what
   * makes it survive a restart — and the only thing a test that flips it in one
   * session cannot tell apart from a variable.
   *
   * Seeded rather than `$derived` from a settings object: this is written from
   * two places (the header's control and `F`) and read on every render, and a
   * round trip to SQLite between the keystroke and the repaint would be visible.
   *
   * A failure to *read* it leaves the grid, silently: an app that will not draw
   * a calendar because it could not recall a display preference is worse than
   * one that draws the default. A failure to *write* it is reported, because
   * the user asked for something and it will not survive the restart.
   */
  let listMode = $state(false);

  /** How tall an hour is in Day and Week. Bound into `WeekGrid`, which
   *  changes it from a pinch or Ctrl+scroll over itself; the keys change it
   *  here; the stored preference seeds it below. Persisted a beat after it
   *  settles rather than per change — a pinch is dozens of updates, and
   *  each would be a row write. */
  let hourPx = $state(HOUR_PX_DEFAULT);
  let persistedHourPx = HOUR_PX_DEFAULT;
  /** The tasks sidebar's width (#130), stored for `hourPx`'s reason and on
   *  the same terms: the edge is the control, the drag is dozens of updates,
   *  and only where it came to rest is worth a row. */
  let tasksWidth = $state(TASKS_WIDTH_DEFAULT);
  let persistedTasksWidth = TASKS_WIDTH_DEFAULT;
  let tasksWidthTimer: ReturnType<typeof setTimeout> | undefined;
  $effect(() => {
    const px = tasksWidth;
    if (px === persistedTasksWidth) return;
    clearTimeout(tasksWidthTimer);
    tasksWidthTimer = setTimeout(() => {
      persistedTasksWidth = px;
      setSetting('tasksWidth', px).catch((err) => {
        // The panel keeps the width on screen either way; only the next
        // launch is affected.
        error = `Tasks width not saved · ${String(err)}`;
      });
    }, 400);
    return () => clearTimeout(tasksWidthTimer);
  });
  let hourPxTimer: ReturnType<typeof setTimeout> | undefined;
  $effect(() => {
    const px = hourPx;
    if (px === persistedHourPx) return;
    clearTimeout(hourPxTimer);
    hourPxTimer = setTimeout(() => {
      persistedHourPx = px;
      // Whole pixels on the wire — the row is an integer, and so is what
      // the grid draws (`zoom.ts` says why the state itself is not).
      setSetting('hourHeight', Math.round(px)).catch((err) => {
        // The zoom on screen stands either way; only the next launch is
        // affected, and that is worth a line.
        error = `Hour height not saved · ${String(err)}`;
      });
    }, 400);
    return () => clearTimeout(hourPxTimer);
  });

  const keyboardDays = $derived.by<ListDay[]>(() => {
    if (view === 'month' && shownMonth) {
      const days = allDaysFromMonth(shownMonth);
      if (listMode) return days;
      // Month folds timed rows after three. Keyboard navigation follows what
      // is actually visible rather than selecting a hidden row behind +N.
      return days.map((day) => ({
        ...day,
        events: [
          ...day.events.filter((event) => event.is_all_day),
          ...day.events.filter((event) => !event.is_all_day).slice(0, MONTH_GRID_TIMED_LIMIT),
        ],
      }));
    }
    if ((view === 'day' || view === 'week') && visibleWeek) {
      return allDaysFromWeek(visibleWeek);
    }
    return [];
  });

  const keyboardStatus = $derived.by(() => {
    if (!keyboardActive || !listable(view) || keyboardDays.length === 0) return '';
    const day = formatDate(new Date(keyboardCursor.dayStartMs).getTime(), dateFormat(), {
      weekday: 'long', month: 'long', day: 'numeric',
    });
    const event = eventAtCursor(keyboardDays, keyboardCursor);
    return event ? `Selected ${event.title} on ${day}` : `Selected ${day}`;
  });

  function shiftKeyboardDay(startMs: number, days: number): number {
    const d = new Date(startMs);
    d.setDate(d.getDate() + days);
    d.setHours(0, 0, 0, 0);
    return d.getTime();
  }

  /** Keep the visual cursor in the nearest scrollport without moving DOM
   * focus away from wherever the user is typing or, after opening, away from
   * the detail dialog. Week columns already fit horizontally, so scrolling a
   * 1680px-tall column as a day marker is explicitly avoided. */
  function revealKeyboardCursor() {
    void tick().then(() => {
      const event = document.querySelector<HTMLElement>('[data-kbd-selected-event]');
      if (event) {
        event.scrollIntoView({ block: 'nearest', inline: 'nearest' });

        // An all-day chip sits above, not inside, WeekGrid's hour scrollport.
        // Revealing the chip therefore cannot move the hours on its own, and
        // the pane otherwise remains parked wherever the previous timed event
        // left it until traversal finally reaches a timed block. Entering a
        // day through its first row should also reveal the day ahead: place
        // its first timed event one hour below the band. Later all-day rows
        // leave the hour pane alone.
        if (!listMode && (view === 'day' || view === 'week')) {
          const day = keyboardDays.find((d) => d.startMs === keyboardCursor.dayStartMs);
          const selected = eventAtCursor(keyboardDays, keyboardCursor);
          const first = day?.events[0];
          if (selected?.is_all_day && first
              && first.id === selected.id && first.start_ms === selected.start_ms) {
            const firstTimed = day.events.find((candidate) => !candidate.is_all_day);
            const hours = document.querySelector<HTMLElement>('[data-testid="week-body"]');
            if (hours) {
              if (!firstTimed) {
                hours.scrollTop = 0;
              } else {
                const column = hours.querySelector<HTMLElement>(
                  `.col[data-start-ms="${day.startMs}"]`,
                );
                const firstTimedBlock = column?.querySelector<HTMLElement>(
                  `[data-event-id="${firstTimed.id}"][data-event-start-ms="${firstTimed.start_ms}"]`,
                );
                if (firstTimedBlock) {
                  // Measure the rendered block rather than deriving its position
                  // from scrollHeight. The scrollport owns top padding while the
                  // 24-hour column does not, and conflating the two leaves this
                  // target several pixels adrift (and changes with its padding).
                  const targetTop = hours.scrollHeight / 24;
                  const delta = firstTimedBlock.getBoundingClientRect().top
                    - hours.getBoundingClientRect().top - targetTop;
                  hours.scrollTop = Math.max(0, Math.min(
                    hours.scrollHeight - hours.clientHeight,
                    hours.scrollTop + delta,
                  ));
                }
              }
            }
          }
        }
        return;
      }
      const day = document.querySelector<HTMLElement>('[data-kbd-selected-day]');
      if (day && !day.classList.contains('col')) {
        day.scrollIntoView({ block: 'nearest', inline: 'nearest' });
      }
    });
  }

  function selectKeyboard(cursor: KeyboardCursor) {
    keyboardCursor = cursor;
    if (keyboardActive) revealKeyboardCursor();
  }

  function loadKeyboardDay(startMs: number, eventDir: -1 | 1 | null) {
    pendingKeyboardDay = startMs;
    pendingEventMove = eventDir;
    selectKeyboard(dayCursor(startMs));
    anchorMs = startMs;
  }

  /** Whether a keyboard step off the loaded days skips Saturday and Sunday:
   *  only where they are hidden. Month draws every weekday whatever the
   *  setting says, so its cursor walks onto a weekend like any other day. */
  const keyboardSkipsWeekends = () => hideWeekends() && view !== 'month';

  function navigateSelectedDay(dir: -1 | 1) {
    if (!listable(view)) return;
    keyboardActive = true;
    const moved = moveDay(keyboardDays, keyboardCursor, dir);
    if (moved.overflow) {
      loadKeyboardDay(stepDay(keyboardCursor.dayStartMs, dir, keyboardSkipsWeekends()), null);
      return;
    }
    pendingKeyboardDay = null;
    pendingEventMove = null;
    pendingKeyboardEvent = null;
    selectKeyboard(moved.cursor);
  }

  function navigateSelectedEvent(dir: -1 | 1) {
    if (!listable(view)) return;
    keyboardActive = true;
    const now = Date.now();
    const moved = moveEvent(
      keyboardDays, keyboardCursor, dir, { nowMs: now },
    );
    if (moved.overflow) {
      // `moveEvent` has already scanned every remaining day in this payload,
      // including empty ones. Continue after that edge, not merely after the
      // selected event's day, or an empty tail would fetch the same week again.
      const edge = keyboardDays[dir === 1 ? keyboardDays.length - 1 : 0];
      loadKeyboardDay(stepDay(edge?.startMs ?? keyboardCursor.dayStartMs, dir, keyboardSkipsWeekends()), dir);
      return;
    }
    pendingKeyboardDay = null;
    pendingEventMove = null;
    selectKeyboard(moved.cursor);
  }

  /** The event under the vim-style cursor, or null when the mouse has hidden
   *  the selection or the view has no cursor. One gate for `o`, Backspace and
   *  the palette's event rows, so the palette never offers what they refuse. */
  function selectedEvent() {
    if (!keyboardActive || !listable(view)) return null;
    return eventAtCursor(keyboardDays, keyboardCursor);
  }

  function openSelectedEvent() {
    const event = selectedEvent();
    if (!event) return;
    const el = document.querySelector<HTMLElement>('[data-kbd-selected-event]');
    const r = el?.getBoundingClientRect();
    void openOccurrence(
      event.id,
      event.start_ms,
      event.end_ms,
      r ? { top: r.top, left: r.left, width: r.width, height: r.height } : keyboardAnchor(),
      // A combined event's copies, as a click passes them: without them the
      // card has no copy chooser.
      event.copies ?? [],
    );
  }

  /** Backspace on the vim-style event cursor takes the same guarded route as
   * the popover's Delete button: fetch the current detail for permissions,
   * preserve the selected occurrence's identity, then open `DeleteConfirm`.
   * Nothing is deleted by the key itself, and nothing is asked about a
   * selection the mouse has hidden — the same gate as `openSelectedEvent`. */
  async function deleteSelectedEvent() {
    const event = selectedEvent();
    if (!event) return;
    // Not on Google yet: nothing to delete until it saves (part 3 spec §5).
    if (isUnsaved(event)) return;
    const el = document.querySelector<HTMLElement>('[data-kbd-selected-event]');
    const r = el?.getBoundingClientRect();
    const rect = r
      ? { top: r.top, left: r.left, width: r.width, height: r.height }
      : keyboardAnchor();

    busy = true;
    error = null;
    try {
      const detail = await getEventDetail(event.id);
      const stillSelected = eventAtCursor(keyboardDays, keyboardCursor);
      if (!stillSelected || stillSelected.id !== event.id
          || stillSelected.start_ms !== event.start_ms) return;
      if (!detail.can_edit) {
        error = 'This calendar is read-only, so this event cannot be deleted.';
        return;
      }
      askDelete({ detail, startMs: event.start_ms, endMs: event.end_ms }, rect);
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  // A boundary key moves the anchor first, then finishes against the payload
  // that contains the destination. Ordinary header navigation is normalized
  // here too: once a new period arrives, selection follows its anchor rather
  // than remaining invisibly parked in the old payload.
  $effect(() => {
    const days = keyboardDays;
    if (!listable(view) || days.length === 0) return;

    if (pendingKeyboardDay !== null) {
      if (!days.some((day) => day.startMs === pendingKeyboardDay)) return;
      const pendingDay = pendingKeyboardDay;
      const eventDir = pendingEventMove;
      const exact = pendingKeyboardEvent;
      pendingKeyboardDay = null;
      pendingEventMove = null;
      pendingKeyboardEvent = null;
      // A parked occurrence names its own destination, so it neither moves
      // nor searches: place the cursor on it and let `selectKeyboard` reveal
      // it. Taken before the direction arm because the two never coexist.
      if (exact !== null) {
        selectKeyboard({
          dayStartMs: pendingDay, eventId: exact.id, eventStartMs: exact.startMs,
        });
      } else if (eventDir !== null) {
        const now = Date.now();
        const moved = moveEvent(
          days, keyboardCursor, eventDir, { nowMs: now },
        );
        if (!moved.overflow) selectKeyboard(moved.cursor);
      } else {
        revealKeyboardCursor();
      }
      return;
    }

    if (days.some((day) => day.startMs === keyboardCursor.dayStartMs)) return;
    const target = days.find((day) => day.startMs === anchorMs) ?? days[0];
    selectKeyboard(dayCursor(target.startMs));
  });

  /**
   * How many times the user has decided this, so a slow read cannot undo a fast
   * hand.
   *
   * The same stamp `loadWeek` and its three neighbours use, for the same shape
   * of race one layer over: `get_settings` is a round trip, and `F` is a bare
   * key that works the instant the window is listening. Press it while the read
   * is still in flight and the answer — which describes the world *before* the
   * keystroke — lands afterwards and puts the calendar back, having also
   * silently disagreed with the row `listMode` has by then written. Small
   * window, wrong outcome, and no way for the user to tell it from the key not
   * working.
   */
  let listModeChoices = 0;
  /** Settings-modal writes supersede the startup read for the rolling Week
   *  controls, just as `listModeChoices` does for the filmstrip toggle. */
  let weekViewChoices = 0;
  /** Live range previews supersede the asynchronous startup settings read in
   *  the same way the filmstrip and rolling-week controls do. */
  let appearanceChoices = 0;
  /** `listModeChoices`'s reason, for `view` itself: a switcher click or number
   *  key made while the startup `get_settings` read is still in flight must
   *  not be undone once that slow read lands — bumped by `pick`, the one
   *  chokepoint every way of changing `view` already goes through. */
  let viewChoices = 0;
  /** Whether the stored settings have been read once (or failed to be), so
   *  the view they name is known. The first fetch waits for it: the app
   *  started on Week, fetched that week, and then switched to the stored
   *  default when the settings arrived, a flash of the wrong view and a
   *  fetch thrown away. */
  let settingsSeeded = $state(false);
  // Not a wait without end: a view or list chosen before the settings land
  // is the user's own answer to "what to show" (see `viewChoices`), and a
  // read that never lands must not leave the grid empty.
  setTimeout(() => { settingsSeeded = true; }, 1500);

  /** The stored default for new events, or `null` for the old rule. Seeded
   *  below and kept fresh by `SettingsModal`'s `onsettingschange` — without
   *  that call this copy is stale until a restart, and the form would keep
   *  landing creates on a calendar the user has stopped choosing. */
  let defaultCalendarId = $state<number | null>(null);
  /** Length for a new event whose opener names only its start. Sixty is the
   *  backend's fresh-install default while the initial settings read is in
   *  flight. */
  let defaultEventDurationMinutes = $state(60);

  /** Bound into Header so the application-wide preferences chord (and F1 →
   *  About) opens the same SettingsModal as the menu item. */
  let settingsOpen = $state(false);
  let settingsTab = $state<'General' | 'Accounts' | 'About'>('General');
  let combineIdenticalEvents = false;
  /** Months of history the year views hatch against. Two years until the
   *  settings arrive, which is what a fresh install keeps. */
  let historySpan = 24;
  /** Whether declined meetings are drawn; the backend leaves them out of the
   *  payloads otherwise, so a change is a reload. */
  let showDeclinedEvents = false;
  /** Whether the start-on-login question has been answered. `true` until the
   *  settings arrive, so the card never flashes for someone who answered. */
  let loginAsked = $state(true);
  let desktop = $state<AppSettings['desktop']>('linux');
  /** Whether "Use the Omarchy font" was on at the last settings read, so a
   *  settings change asks for the font only when that switch moved: asking
   *  runs `fc-match`, and most changes are to something else. Off at
   *  startup asks nothing at all. What is worn is still the backend's
   *  answer (`applyOmarchyFont`), whatever this says. */
  let omarchyFontOn = false;
  function followOmarchyFont(on: boolean) {
    if (on === omarchyFontOn) return;
    omarchyFontOn = on;
    void applyOmarchyFont();
  }

  /** Whether the keyboard-shortcut sheet is up. A session flag and not a
   *  setting: it is a thing you look at, not a thing you configure. */
  let helpOpen = $state(false);
  let paletteOpen = $state(false);
  let paletteReturnFocus: HTMLElement | null = null;

  function openPalette() {
    paletteReturnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    paletteOpen = true;
  }

  async function closePalette() {
    if (!paletteOpen) return;
    const prev = paletteReturnFocus;
    paletteReturnFocus = null;
    paletteOpen = false;
    await tick();
    if (prev && prev.isConnected) prev.focus();
  }

  function runPaletteAction(action: PaletteAction) {
    if (action.kind === 'shortcut') {
      SHORTCUT_ACTIONS[action.id]();
    } else if (action.kind === 'settings') {
      settingsTab = 'General';
      settingsOpen = true;
    } else if (action.kind === 'calendar') {
      // The row was drawn from this same list, so the calendar is here unless
      // a sync removed it in the instant between; then there is nothing to do.
      const c = calendars.find((c) => c.id === action.id);
      if (c) void toggleCalendarShown(c);
    } else if (action.kind === 'addCalendar') {
      void addCalendarByAddress(action.accountId, action.address);
    } else if (action.kind === 'calendarGroup') {
      void applyGroup(action.index);
    }
    // `calendars` is not here: it opens the palette's own second list, and
    // the palette keeps it.
  }

  async function runFromPalette(row: PaletteRow) {
    // Unmount the palette before running the command so the new panel's focus
    // and any `aria-modal` / `isTypingTarget` checks never see the palette.
    paletteReturnFocus = null;
    paletteOpen = false;
    await tick();
    runPaletteAction(row.action);
  }

  /** The view a fresh seed of `view` should land on — `lastView` under
   *  "Last view" mode, `defaultView` otherwise. One place for the question,
   *  since the mount effect and the `app-opened` listener both ask it. */
  function effectiveDefaultView(s: AppSettings): View {
    return s.defaultViewFollowsLast ? s.lastView : s.defaultView;
  }

  function applyWeekSettings(s: AppSettings, jumpOnEntry: boolean) {
    const enteringRolling = !weekStartsToday && s.weekStartsToday;
    setWeekStartDay(s.weekStart);
    weekStartsToday = s.weekStartsToday;
    showWeekNumbers = s.showWeekNumbers;
    weekViewDays = s.weekViewDays;
    if (jumpOnEntry && enteringRolling) anchorMs = dayStart(Date.now());
  }

  $effect(() => {
    const before = listModeChoices;
    const weekBefore = weekViewChoices;
    const appearanceBefore = appearanceChoices;
    // Untracked: `pick` runs on every view switch, including the number
    // keys, and this effect must not refetch settings on each one — the
    // guard only needs `viewChoices`' *value* at the moment of this snapshot,
    // not a subscription to it.
    const viewBefore = untrack(() => viewChoices);
    getSettings()
      .then((s) => {
        loginAsked = s.startOnLoginAsked;
        desktop = s.desktop;
        followOmarchyFont(s.useOmarchyFont);
        combineIdenticalEvents = s.combineIdenticalEvents;
        showDeclinedEvents = s.showDeclinedEvents;
        calendarGroups = s.calendarGroups;
        historySpan = s.historySpan;
        defaultCalendarId = s.defaultCalendarId;
        defaultEventDurationMinutes = s.defaultEventDurationMinutes;
        setClockFormat(s.timeFormat);
        setLocationClick(s.locationClick);
        applyVisibleHours(s.visibleStartHour, s.visibleEndHour, s.visibleHoursFit);
        applyHideWeekends(s.hideWeekends);
        setDateFormat(s.dateFormat);
        setSecondZone(s.secondTimezone);
        setTaskSort(s.taskSort);
        setZoneName(s.effectiveTimezone);
        setTemperatureUnit(s.temperatureUnit);
        if (appearanceChoices === appearanceBefore) applyAppearance(s);
        if (weekViewChoices === weekBefore) applyWeekSettings(s, false);
        // Plain assignment, not `pick`: this is the silent startup seed, and
        // `pick`'s job — bumping `viewChoices` itself — would make this read
        // permanently "since superseded" for every later rerun of this effect.
        if (viewChoices === viewBefore) view = effectiveDefaultView(s);
        // Only if nobody has zoomed in the meantime: a pinch made while the
        // read was in flight is the newer fact, and it is about to be stored.
        if (hourPx === persistedHourPx) { hourPx = s.hourHeight; persistedHourPx = s.hourHeight; }
        // Same rule for the sidebar: a width dragged while the read was in
        // flight is the newer fact, and it is about to be stored.
        if (tasksWidth === persistedTasksWidth) {
          tasksWidth = s.tasksWidth;
          persistedTasksWidth = s.tasksWidth;
        }
        if (listModeChoices !== before) return; // superseded by the user's own choice
        listMode = s.listMode;
      })
      .catch(() => {})
      .finally(() => { settingsSeeded = true; });
  });

  async function toggleList() {
    // Same guard the header's control is rendered behind (spec §2). Without it
    // `F` in Big Year would store a preference in the one place that offers no
    // way to see or undo it.
    if (!listable(view)) return;
    listModeChoices += 1;
    settingsSeeded = true;
    listMode = !listMode;
    try {
      await setSetting('listMode', listMode);
    } catch (e) {
      error = `The list setting could not be saved: ${e}`;
    }
  }

  // The popover's own reload trigger — a show/hide takes effect the moment
  // the grid re-fetches, since `get_week` filters on `selected` server-side.
  /** The ribbon's legend flips a calendar's show/hide switch — the same
   *  `selected` the sidebar's checkbox writes, so the two can never disagree
   *  about what is on screen. Reloaded even when the write is refused: the
   *  legend redraws from the calendar list, and after a failed write the
   *  one honest picture is whatever is actually stored. */
  async function toggleCalendarShown(c: Calendar) {
    try {
      await setCalendarSelected(c.id, !c.selected);
    } catch (err) {
      error = `${c.summary} · ${String(err)}`;
    }
    await handleCalendarChange();
  }

  /** Set while a calendar is being added by its address, so the status light
   *  says so: the request to Google and the calendar's first sync take a few
   *  seconds, and until its events arrive nothing else on screen moves. Its
   *  own flag and not `syncing`, which `syncCalendar` clears when *its* sync
   *  ends. */
  let addingCalendar = $state(false);

  /** Adds the calendar at `address` to a Google account, shown: the palette's
   *  "Add calendar" row. A colleague's calendar, which is in no list here
   *  until it is added once. Not local: the backend adds it to the Google
   *  account's own calendar list when it is not there (`add_by_address`).
   *
   *  Its events come with a sync of that one calendar, which the backend
   *  queues behind any sync already running (`sync_one_calendar` takes the
   *  same turn). A sync that fails is the sync's failure and is reported as
   *  one: the calendar was added, and the reload shows it either way. */
  async function addCalendarByAddress(accountId: number, address: string) {
    addingCalendar = true;
    try {
      let id: number;
      try {
        id = await addGoogleCalendar(accountId, address);
      } catch (err) {
        // No refresh after a refusal, as with a group: a reload clears
        // `error`, and nothing was added for it to show.
        error = `${address} · ${String(err)}`;
        return;
      }
      await syncNow(id).catch((e) => { syncError = String(e); });
    } finally {
      addingCalendar = false;
    }
    await handleCalendarChange();
  }

  /** Shows exactly group `i`'s calendars and hides the rest — the header
   *  switcher's click, a row in Menu → Calendars, and ⌘1–⌘9 alike. The refresh is the one a single toggle
   *  already runs: the server filters on `selected`, so nothing else moves. */
  async function applyGroup(i: number) {
    const group = calendarGroups[i];
    if (!group) return;
    try {
      await applyCalendarGroup(group, calendars);
    } catch (err) {
      // No refresh after a refusal or a failure: the reload clears `error`, and
      // nothing changed (the apply is one transaction) for it to show.
      error = `${group.name} · ${String(err)}`;
      return;
    }
    await handleCalendarChange();
  }

  /** Stores the new list and keeps what came back — the stored form, with
   *  names trimmed. A refusal propagates to the group panel — the header
   *  switcher's or Menu → Calendars' — which shows it. */
  async function saveGroups(next: CalendarGroup[]) {
    calendarGroups = await saveCalendarGroups(next);
  }

  async function handleCalendarChange() {
    // Status rides along because the Accounts list is drawn from it: a
    // freshly connected account must appear in the modal the moment its
    // calendars do, not at the next status poll — "did it work?" deserves
    // an answer the user can see.
    //
    // Tasks ride along because they are filtered on `selected` too
    // (`tasks_for_ui` joins on it): the TASKS row, the sidebar and Month's
    // cells all draw from the one task list, which nothing else re-reads when
    // a calendar is shown or hidden — only a sync, or the sidebar being
    // opened afresh.
    await Promise.all([refreshCalendars(), reload(), refreshStatus(), reloadTasks()]);
  }

  // What to fetch for the view currently on screen, at the date currently
  // anchored — the "$derived picks which loader to call" half of this task.
  type FetchPlan =
    | { kind: 'day' | 'week'; target: number; pad: number }
    | { kind: 'range'; target: number; days: WeekViewDays; pad: number }
    | { kind: 'month'; year: number; monthNum: number }
    | { kind: 'year'; year: number }
    | { kind: 'bigyear'; year: number };

  const fetchPlan = $derived<FetchPlan>((() => {
    // Day view fetches `anchorMs` itself, not `dayStart(anchorMs)`: `anchorMs`
    // is already maintained at day granularity by every writer (the initial
    // value, `goToday`, `step`, and Month's `handleDayPick`, which hands it
    // Month's own cell boundary verbatim). Re-flooring it here would use the
    // *browser's* local midnight, which can disagree with the boundary the
    // day actually started on — exactly the case for a Month cell whose own
    // start isn't the browser's local midnight (spec §5's anchor-survival
    // guarantee depends on this value reaching Day view unmodified).
    // Padded either side (`padFor`) so a sideways swipe has columns to slide
    // into before the fetch for the new window lands; `visibleWeek` below is
    // the window itself, and what everything but the grid's track reads.
    if (view === 'day') return { kind: 'day', target: anchorMs, pad: padFor(1) };
    if (view === 'week') {
      // A panned week is by definition unaligned, so it fetches through the
      // same arbitrary-start range the rolling week uses — a fixed week that
      // slides shows its full 7 days, just starting where the pan left it.
      const days = weekStartsToday ? weekViewDays : 7;
      return weekStartsToday || weekPanDays !== 0
        ? { kind: 'range', target: pannedWeekStartMs, days, pad: padFor(days) }
        : { kind: 'week', target: pannedWeekStartMs, pad: padFor(7) };
    }
    if (view === 'month') {
      const d = new Date(anchorMs);
      return { kind: 'month', year: d.getFullYear(), monthNum: d.getMonth() + 1 };
    }
    if (view === 'year') return { kind: 'year', year: yearNum };
    return { kind: 'bigyear', year: bigYearNum };
  })());

  /** The days on screen, cut from the padded payload: what the list, the
   *  keyboard and the grid's own sense of "today" read. The grid gets the
   *  whole payload as well, for its track. */
  const visibleStartMs = $derived(view === 'day' ? anchorMs : pannedWeekStartMs);
  const visibleCount = $derived(view === 'day' ? 1 : weekStartsToday ? weekViewDays : 7);
  // The payloads as the user's pending changes have left them (spec
  // 2026-10-09): what every view draws. `week`/`month`/`bigYear` stay exactly
  // what the backend sent.
  const shownWeek = $derived(week ? overlayWeek(week, pendingChanges()) : null);
  const shownMonth = $derived(month ? overlayMonth(month, pendingChanges()) : null);
  const shownBigYear = $derived(bigYear ? overlayBigYear(bigYear, pendingChanges()) : null);

  const visibleWeek = $derived.by(() => {
    if (!shownWeek) return null;
    const i = visibleIndex(shownWeek.days, visibleStartMs);
    // Not there yet — the window jumped and its payload is still in flight —
    // so the whole of what is on screen stands in, as it did before padding.
    return i < 0 ? shownWeek : sliceWeek(shownWeek, i, visibleCount);
  });

  // Every `week` assignment goes through `loadWeek`, and every `loadWeek`
  // call is stamped — same reasoning as before this task, just widened to
  // cover Day alongside Week, since both render through the same `WeekGrid`
  // and the same `week` state. Three callers can have a fetch in flight at
  // once — the navigation effect, `handleSync`, and the `sync-finished`
  // listener — and they do not resolve in the order they were issued. Only
  // the newest request for `week` wins; `month` gets its own independent
  // stamp for the same reason.
  let weekReq = 0;
  let monthReq = 0;
  let yearReq = 0;
  let bigYearReq = 0;

  // The one-period prefetch (spec 2026-10-06, ticket 04): the snap slides *to*
  // the next period, so App keeps it fetched before the gesture needs it.
  // Cleared whenever the view is switched, so a payload fetched for one
  // surface is never drawn on another.
  const monthCache = new Map<string, MonthPayload>();
  const yearCache = new Map<number, YearPayload>();

  /** Drop the prefetches. Used when the data under them may have changed (a
   *  sync, a write) and when the view or the anchor moves to another period, so
   *  a period fetched before the change is never drawn after it. */
  function clearPeriodCaches() { monthCache.clear(); yearCache.clear(); }

  async function loadWeek(kind: 'day' | 'week' | 'range', target: number, pad: number, days?: WeekViewDays) {
    const req = ++weekReq;
    // Snapshot once: queue changes must not drive the view's fetch effect.
    const responseVersion = untrack(responseCheckpoint);
    const pendingVersion = untrack(pendingCheckpoint);
    try {
      const w = kind === 'day'
        ? await getDay(target, pad)
        : kind === 'range'
          ? await getRange(target, days ?? 7, pad)
          : await getWeek(target, pad);
      if (req !== weekReq) return; // superseded while we were awaiting
      week = w;
      error = null;
      reconcileResponses(responseVersion);
      reconcilePending(pendingVersion);
    } catch (e) {
      if (req !== weekReq) return;
      error = String(e);
    }
  }

  async function loadMonth(year: number, monthNum: number) {
    const req = ++monthReq;
    // A prefetched period draws with no IPC at all — the whole point of the
    // cache (ticket 04). It serves the page *once* and is dropped: a later
    // fetch for the same month (a sync, a write) must fall through to the
    // store, or the month would stop updating after the page it landed on
    // (review 2026-10-08). Still stamped, so a fetch in flight for an older
    // period cannot land on top of it.
    const key = `${year}-${monthNum}`;
    const cached = monthCache.get(key);
    if (cached) { monthCache.delete(key); month = cached; error = null; return; }
    const responseVersion = untrack(responseCheckpoint);
    const pendingVersion = untrack(pendingCheckpoint);
    try {
      const m = await getMonth(year, monthNum);
      if (req !== monthReq) return;
      month = m;
      error = null;
      reconcileResponses(responseVersion);
      reconcilePending(pendingVersion);
    } catch (e) {
      if (req !== monthReq) return;
      error = String(e);
    }
  }

  async function loadYear(y: number) {
    const req = ++yearReq;
    const cached = yearCache.get(y);
    if (cached) { yearCache.delete(y); year = cached; error = null; return; }
    const responseVersion = untrack(responseCheckpoint);
    const pendingVersion = untrack(pendingCheckpoint);
    try {
      const p = await getYear(y);
      if (req !== yearReq) return;
      year = p;
      error = null;
      reconcileResponses(responseVersion);
      reconcilePending(pendingVersion);
    } catch (e) {
      if (req !== yearReq) return;
      error = String(e);
    }
  }

  async function loadBigYear(y: number) {
    const req = ++bigYearReq;
    const responseVersion = untrack(responseCheckpoint);
    const pendingVersion = untrack(pendingCheckpoint);
    try {
      const p = await getBigYear(y);
      if (req !== bigYearReq) return;
      bigYear = p;
      error = null;
      reconcileResponses(responseVersion);
      reconcilePending(pendingVersion);
    } catch (e) {
      if (req !== bigYearReq) return;
      error = String(e);
    }
  }

  function runFetchPlan(plan: FetchPlan): Promise<void> {
    if (plan.kind === 'month') return loadMonth(plan.year, plan.monthNum);
    if (plan.kind === 'year') return loadYear(plan.year);
    if (plan.kind === 'bigyear') return loadBigYear(plan.year);
    if (plan.kind === 'range') return loadWeek(plan.kind, plan.target, plan.pad, plan.days);
    return loadWeek(plan.kind, plan.target, plan.pad);
  }

  /** How many days of padding must remain beyond the window for a fetch
   *  to wait — `windowHeld`'s margin. Two: a column to slide into, and one
   *  more so the fetch lands before it is reached at a swipe's pace. */
  const HELD_MARGIN_DAYS = 2;
  let deferredFetch: ReturnType<typeof setTimeout> | undefined;
  $effect(() => {
    // Reading it here, synchronously, is what makes this effect depend on
    // `fetchPlan` — and, transitively, on `view` and `anchorMs`.
    const plan = fetchPlan;
    if (!settingsSeeded) return;
    // A new view or a new date is a new attempt: a stale failure must not
    // outlive the switch.
    error = null;
    // A window still inside the padded payload needs no fetch to draw — the
    // days are already here — so the refetch that recentres the padding
    // waits for the gesture, or the run of `h`/`l`, to settle. Fetching per
    // day crossed re-rendered three weeks of blocks under every wheel
    // event (2026-09-03). `week` is read untracked: this must not re-run,
    // and refetch, on the very payload the deferred fetch brings back.
    const held = (plan.kind === 'day' || plan.kind === 'week' || plan.kind === 'range')
      && untrack(() => {
        const w = week;
        return w !== null && windowHeld(w.days, visibleStartMs, visibleCount, HELD_MARGIN_DAYS);
      });
    clearTimeout(deferredFetch);
    if (!held) {
      runFetchPlan(plan);
      return;
    }
    deferredFetch = setTimeout(() => runFetchPlan(plan), 250);
    return () => clearTimeout(deferredFetch);
  });

  // The other half of that story: a sync that *fails* has to say so. Nothing
  // else on screen can — the "Synced N ago" label is computed from the last
  // successful sync, so it cannot report its own staleness.
  // The webview is a browser and zooms like one: Ctrl+scroll scales the
  // whole page. Brushing Ctrl while scrolling the grid did exactly that,
  // and "why is everything suddenly huge" is not a question a calendar
  // should pose. The wheel default is cancelable, so cancelling it when
  // Ctrl is down keeps scroll as scroll; `passive: false` is what makes the
  // preventDefault count. (This used to claim a touchpad pinch arrives as
  // the same gesture. It does not, in WebKit on either platform — see
  // `pinch.ts`; the pinch has its own path, and `WeekGrid` gives Ctrl+wheel
  // its meaning after this has taken the browser's away.)
  $effect(() => {
    const blockZoomWheel = (e: WheelEvent) => {
      if (e.ctrlKey) e.preventDefault();
    };
    window.addEventListener('wheel', blockZoomWheel, { passive: false, capture: true });
    return () => window.removeEventListener('wheel', blockZoomWheel, { capture: true });
  });

  $effect(() => {
    const un = listen<{ message?: string }>('sync-failed', (e) => {
      syncError = e.payload?.message ?? 'Sync failed.';
      if (document.hidden) pendingSyncRefresh ??= 'grid';
      else void reload();
      // The same cycle may also have marked an account as needing re-consent,
      // and that state rides on `status` (`needs_reauth`), not on the event —
      // without this refetch the reconnect prompt waits for the next
      // successful sync to say so, which for a single dead account is never.
      void refreshStatus();
    });
    return () => { un.then((f) => f()); };
  });

  // Background syncs (Task 4's ticker, focus, wake-from-sleep) land silently;
  // refresh the header and grid so the user sees them without clicking Sync.
  // `reload()` re-runs whatever `fetchPlan` currently says, so it follows the
  // view actually on screen rather than assuming Week.
  async function reload(): Promise<void> {
    // `sync-finished` and every write path land here (through `refreshAfterWrite`
    // / `refreshAfterResponse`), so a prefetch made before them is dropped here
    // rather than drawn stale (review 2026-10-08).
    clearPeriodCaches();
    await runFetchPlan(fetchPlan);
  }

  /** A sync finished while the window was hidden, and its reload is owed for
   *  when it is shown. Closing the window only hides it, so every background
   *  sync reloaded the week, the calendars, the invitations and the tasks
   *  into a window nobody could see. */
  let pendingSyncRefresh: 'grid' | 'all' | null = null;
  $effect(() => {
    const shown = () => {
      if (document.hidden || !pendingSyncRefresh) return;
      const refresh = pendingSyncRefresh;
      pendingSyncRefresh = null;
      if (refresh === 'all') void afterSync();
      else void reload();
    };
    document.addEventListener('visibilitychange', shown);
    return () => document.removeEventListener('visibilitychange', shown);
  });

  $effect(() => {
    const un = listen('sync-finished', async () => {
      syncError = null;
      if (document.hidden) { pendingSyncRefresh = 'all'; return; }
      await afterSync();
    });
    return () => { un.then((f) => f()); };
  });

  /** What a finished sync owes the window: everything it may have changed. */
  async function afterSync() {
    // A sync can also change *which* calendars exist: a CalDAV account
    // lists its collections again on every pass (#174), so a calendar or
    // task list made or deleted on another device lands here, not at the
    // next launch. Both status and the calendar list settle before the
    // reload, so the grid draws with the fresh calendars and `reload`'s
    // `error` reset stays ordered after `refreshStatus`.
    const refreshGrid = async () => {
      await Promise.all([
        refreshStatus(),
        getCalendars().then((c) => { calendars = c; }, () => { /* keep the last list */ }),
      ]);
      await reload();
      // A change whose own follow-up sync failed is retried now that a sync
      // has got through (spec 2026-10-09); nothing happens otherwise.
      void resyncPending(queuedRefresh);
    };
    // Invitations and tasks write only their own state and keep their last
    // rows on error, so they run alongside the grid refresh rather than
    // holding it up.
    await Promise.all([
      refreshGrid(),
      refreshInvites(),
      reloadTasks(),
    ]);
  }

  async function handleSignIn() {
    if (busy || signingIn) return;
    signingIn = true;
    busy = true; error = null;
    try {
      await signIn();
      signingIn = false;
      await refreshStatus();
      // A second account's calendars exist in the store the moment sign_in
      // returns, but nothing else here fetches them: handleSync refreshes
      // status and the events, not the calendar list. Without this, the
      // newly connected account is invisible in the popover until the app
      // is relaunched.
      await refreshCalendars();
      // Open the picker now — calendars are loaded and durable (sign_in wrote
      // them to SQLite before it resolved), even though events are still
      // syncing. Every account imports switched on by default, holidays and
      // room calendars included; this is where the user first gets a say.
      pickerOpen = true;
      await syncCalendar(true);
      await refreshStatus();
      await reload();
    }
    catch (e) { if (String(e) !== 'Sign-in cancelled.') error = String(e); }
    finally { signingIn = false; busy = false; }
  }

  async function handleCancelSignIn() {
    try { await cancelSignIn(); }
    catch (e) { error = String(e); }
  }

  async function handleSync() {
    if (busy || syncing) return;
    busy = true; error = null; syncError = null;
    try {
      await syncCalendar().catch((e) => { syncError = String(e); });
      await refreshStatus();
      await reload();
    } finally { busy = false; }
  }

  function goToday() {
    // The prefetch is keyed to the month we were showing; a jump to today
    // leaves it pointing at the wrong one (ticket 04's eviction rule).
    clearPeriodCaches();
    const today = dayStart(Date.now());
    // The pan is a peek; Today is the contract that ends it (spec §3).
    weekPanDays = 0;
    pendingKeyboardDay = null;
    pendingEventMove = null;
    selectKeyboard(dayCursor(today));
    anchorMs = today;
    revealNowRequest += 1;
  }

  // The chokepoint both the switcher's buttons and the number keys go
  // through, so neither path can diverge from the other. All five slots are
  // live (spec §10) — nothing left to turn away here.
  function pick(v: View) {
    // A prefetched period belongs to the view that fetched it; carrying it into
    // another surface would draw the wrong calendar there (ticket 04's eviction
    // rule).
    clearPeriodCaches();
    // `listModeChoices`'s reason: a settings read still in flight when this
    // runs must not later overwrite whatever the switcher just chose.
    viewChoices += 1;
    settingsSeeded = true;
    // Spec §5 and the DoD: the anchor survives every switch, and Year is a
    // switch like any other. `yearNum` starts on the real current year, so
    // without this an anchor on 28 Dec 2022 opened Year on the current year
    // instead — a jump of however long the app had been running against that
    // anchor. Re-seeded on every entry rather than only the first, so Year
    // agrees with the Month view the user just came from; Year's own `‹`/`›`
    // move `yearNum` alone, and that navigation is not meant to outlive a
    // trip through another view.
    //
    // Deliberately not `bigYearNum`: Big Year is bounded to the current year
    // and the next, so seeding it from a past anchor would have to either
    // break that bound or drag the anchor forward past it — see its
    // declaration, and `step` below.
    if (v === 'year') yearNum = new Date(anchorMs).getFullYear();
    view = v;
    // Recorded on every switch, not only under "Last view" mode, so turning
    // that mode on later opens on a real memory rather than a blank one.
    void setSetting('lastView', v);
  }

  // `H`/`L` — and the header's own `‹`/`›`, which are the same motion by
  // mouse — step by the current view's unit (spec §7.6): a day, a week, a
  // calendar month, or a calendar year.
  //
  // `setDate`-based throughout (Fix round 1, finding 5): the raw-millisecond
  // arithmetic this replaced (`anchorMs -= WEEK`) shifts the *wall-clock
  // hour* across a real DST transition rather than the calendar day, which
  // can walk `anchorMs` off a day boundary for good — every later step
  // compounds the drift.
  function step(dir: 1 | -1) {
    // Year and Big Year step `yearNum`/`bigYearNum`, not `anchorMs` — see
    // their declaration above for why the two are kept apart.
    if (view === 'year') {
      yearNum = Math.min(Math.max(yearNum + dir, YEAR_MIN), YEAR_MAX);
      return;
    }
    if (view === 'bigyear') {
      // Spec §4: Big Year is a planning surface — what is coming, not what
      // happened — so it is bounded to the real current year and next, and
      // `‹` does nothing once it is already on the earlier bound. Read off
      // the real clock rather than `bigYearNum` itself, so the bound holds
      // even after the tab has sat open across a year rollover.
      const currentYear = new Date().getFullYear();
      bigYearNum = Math.min(Math.max(bigYearNum + dir, currentYear), currentYear + 1);
      return;
    }
    // Day view steps through `stepDay`, the one definition of a day "step"
    // shared with the swipe and the keyboard's day cursor — see its own doc.
    if (view === 'day') {
      anchorMs = stepDay(anchorMs, dir, hideWeekends());
      return;
    }
    const d = new Date(anchorMs);
    if (view === 'week') {
      d.setDate(d.getDate() + dir * (weekStartsToday ? weekViewDays : 7));
    }
    else if (view === 'month') {
      // A bare `setMonth` overflows for a day-of-month the target month
      // doesn't have — Jan 31 `+1` rolls past February into Mar 3, not Feb
      // 28/29, and repeating it walks the 3rd of every month forever
      // (Fix round 1, finding 1). Stepping from the 1st avoids the overflow
      // during the month change itself, then clamping to the target month's
      // real last day is the standard fix — it isn't perfectly invertible
      // (Jan 31 `+1``-1` lands on Jan 28/29, not back on 31), but no month
      // is ever skipped or duplicated, which is the actual bug.
      const dom = d.getDate();
      d.setDate(1);
      d.setMonth(d.getMonth() + dir);
      const lastDayOfTarget = new Date(d.getFullYear(), d.getMonth() + 1, 0).getDate();
      d.setDate(Math.min(dom, lastDayOfTarget));
    }
    else return;
    anchorMs = d.getTime();
  }

  // ---- Month/Year period paging (spec 2026-10-06) -------------------------
  // `periodpaging.ts` owns the listeners and `periodscroll.ts` the accumulator;
  // this is the small part that has to know App: the overlay guard, the step a
  // page becomes, and the snap. `step` above stays the one navigation
  // chokepoint — the wheel and a swipe enter it exactly as `‹`/`›` and `h`/`l`
  // do.
  let pagerEl = $state<HTMLElement | null>(null);
  let slideDir = 0;       // set by a page, consumed when its payload lands
  let pagerSeen = false;  // the first key is the initial draw, not a page

  /** The Month grid and the Year grid page. Month's list mode is a Filmstrip
   *  that scrolls; Day/Week pan under their own handler; Big Year is its own
   *  bounded surface. */
  function pagingActive(): boolean {
    return (view === 'month' && !listMode) || view === 'year';
  }

  /** Nothing pages while an overlay owns the screen — the keyboard guard's own
   *  predicate widened with the header's overlays (the header's picker and the
   *  event popover are the two not in that list). */
  function pagingBlocked(): boolean {
    return form !== null || pendingDelete !== null || searchOpen || quickAdd !== null
      || helpOpen || paletteOpen || settingsOpen || pickerOpen || gridDetail !== null
      || pendingEventMove !== null || importPath !== null || proposal !== null;
  }

  /** The action for the view container: one set of listeners, live for Month
   *  and Year only. */
  function periodPaging(node: HTMLElement) {
    const detach = attachPeriodPaging(node, {
      active: pagingActive,
      blocked: pagingBlocked,
      onPage: (dir) => pagePeriod(dir),
    });
    return { destroy: detach };
  }

  /** The anchor's month, for the snap key and the prefetch. (Named apart
   *  from `shownMonth`, the month payload with pending changes drawn over it.) */
  const anchorMonth = $derived.by(() => {
    const d = new Date(anchorMs);
    return { year: d.getFullYear(), month: d.getMonth() + 1 };
  });

  /** One page: the buttons' own `step`, with the new period animating in from
   *  the direction of travel. Reduced motion keeps the step and drops the
   *  travel. */
  function pagePeriod(dir: 1 | -1) {
    slideDir = dir;
    step(dir);
    // A clamped step (Year at its bound) lands no payload and so never consumes
    // this; drop it, or a later unrelated key change would animate for a page
    // that never happened.
    setTimeout(() => { if (slideDir === dir) slideDir = 0; }, 700);
  }

  // Keyed on the *payload*, not the target, so the snap plays when the new
  // period is on screen rather than over the old one still loading.
  const pagerKey = $derived(
    view === 'month' && month ? `${month.year}-${month.month}`
      : view === 'year' && year ? `y${year.year}` : '',
  );
  $effect(() => {
    void pagerKey; // the dependency
    const dir = slideDir;
    slideDir = 0;
    if (!pagerSeen) { pagerSeen = true; return; }
    // Prefetch the period the *next* page will want, once this one has settled
    // (ticket 04). Untracked: it reads state but must not re-run this effect.
    untrack(() => { void prefetchNext(); });
    if (!dir || !pagerEl || prefersReducedMotion() || typeof pagerEl.animate !== 'function') return;
    const dy = (dir > 0 ? 1 : -1) * 40;
    pagerEl.animate(
      [{ transform: `translateY(${dy}px)`, opacity: 0 }, { transform: 'translateY(0)', opacity: 1 }],
      { duration: PAGE_SLIDE_MS, easing: PAGE_EASE },
    );
  });

  /** Fetch the next period into the cache, so the snap after a page has its
   *  target ready (ticket 04). A failed prefetch is not a failure — the page
   *  that needs it just fetches as it always did. */
  async function prefetchNext() {
    if (!pagingActive()) return;
    if (view === 'month') {
      const { year: y, month: m } = anchorMonth;
      const ny = m === 12 ? y + 1 : y, nm = m === 12 ? 1 : m + 1;
      const key = `${ny}-${nm}`;
      if (monthCache.has(key)) return;
      try { monthCache.set(key, await getMonth(ny, nm)); } catch { /* ignore */ }
    } else {
      const ny = yearNum + 1;
      if (yearCache.has(ny)) return;
      try { yearCache.set(ny, await getYear(ny)); } catch { /* ignore */ }
    }
  }

  // Asked by Month's `+N more` and its day-number click alike (`MonthGrid`
  // makes no distinction between the two — see its own `pickDay`), and by a
  // `YearGrid` date the same way. Setting `anchorMs` here is the entire
  // point of this task (spec §5): without it, Day view opens on today
  // instead of the day that was actually clicked.
  function handleDayPick(startMs: number) {
    clearPeriodCaches();
    pendingKeyboardDay = null;
    pendingEventMove = null;
    selectKeyboard(dayCursor(startMs));
    anchorMs = startMs;
    view = 'day';
  }

  // Month's and Big Year's shared popover. `WeekGrid` owns this end-to-end
  // for Day/Week, but `MonthGrid` and `BigYearRibbon` only ever hand an
  // `{ event, rect }` pair up through `onopen` (see each one's own doc
  // comment) — the same contract `EventBlock`/`AllDayBand` chips use with
  // WeekGrid, one layer further out. `onresponded` below refreshes, and used
  // to be a no-op on the claim that nothing on screen needs catching up —
  // true of the pixels (neither grid colours its chip by response status) and
  // wrong about identity: an occurrence-scoped RSVP writes an *exception
  // row*, the chip keeps carrying the master's id until the payload reloads,
  // and reopening it read the master's own answer — eternally the old one
  // (seen live, 2026-08-11: decline, reopen, "Yes", decline again).
  //
  // Primitives, not the `UiEvent` object, mirroring `WeekGrid`'s own
  // `selectedId`/`selectedStartMs` — see that component's comment for why
  // (proxy identity of an object reassigned into `$state` is not reliable
  // for a later `===`).
  /** The search overlay, open. Spec §1: it sits *over* the calendar, and
   *  closing without choosing changes nothing behind it. */
  let searchOpen = $state(false);
  /** Captured when quick-add opens so “tomorrow” and the default slot cannot
   * move underneath a line left open across midnight. */
  let quickAdd = $state<{ nowMs: number; anchorDayMs: number } | null>(null);

  function openQuickAdd(fromBar = false) {
    if (quickAdd) return;
    const nowMs = Date.now();
    quickAdd = { nowMs, anchorDayMs: fromBar === true ? dayStart(nowMs) : createDayMs() };
  }

  $effect(() => {
    let active = true;
    async function receive() {
      try {
        if (await takeQuickAdd() && active) openQuickAdd(true);
      } catch (e) { if (active) error = String(e); }
    }
    // Listen first, then drain the parked launch request. Requests arriving
    // during startup are consumed by exactly one of these two entrances.
    const un = listen('quick-add-requested', () => { void receive(); });
    void un.then(receive).catch((e) => { if (active) error = String(e); });
    return () => { active = false; void un.then(f => f()); };
  });

  $effect(() => {
    let active = true;
    async function receive() {
      try { if (await takePreferences() && active) { settingsTab = 'General'; settingsOpen = true; } }
      catch (e) { if (active) error = String(e); }
    }
    const un = listen('preferences-requested', () => { void receive(); });
    void un.then(receive).catch(e => { if (active) error = String(e); });
    return () => { active = false; void un.then(f => f()); };
  });

  /**
   * A result was chosen (spec §6): move the calendar to that date **in the
   * view the user is already in**, close search, and open the popover on it.
   *
   * The order matters. Search closes first so it does not linger behind the
   * popover; the anchor moves before the popover opens so the block the
   * popover is about is the one on screen.
   */
  async function goToHit(hit: { eventId: number; startMs: number; endMs: number; allDayDate?: string | null }) {
    searchOpen = false;
    goToDate(hit.startMs, hit.allDayDate);
    await openOccurrence(hit.eventId, hit.startMs, hit.endMs, keyboardAnchor());
  }

  /** Moves every view to the day of `startMs`, in the view the user is
   *  already in — search's jump, shared with the invitation tray's. */
  function goToDate(startMs: number, allDayDate?: string | null) {
    // An all-day hit lands on its own date (its calendar's, from the
    // backend), not on whichever day its instant falls in this zone.
    const civil = allDayDate?.split('-').map(Number);
    anchorMs = civil ? new Date(civil[0], civil[1] - 1, civil[2]).getTime() : dayStart(startMs);
    // The jump lands on the hit itself: a week panned off its alignment, or
    // a Year view on another year, kept its old offset and could show a
    // window without the hit's day in it.
    weekPanDays = 0;
    // The year of the day the jump lands on: an all-day hit on a calendar
    // east of here is stored the evening before, a year early on 1 January.
    const hitYear = new Date(anchorMs).getFullYear();
    yearNum = Math.min(Math.max(hitYear, YEAR_MIN), YEAR_MAX);
    const thisYear = new Date().getFullYear();
    if (hitYear >= thisYear && hitYear <= thisYear + 1) bigYearNum = hitYear;
  }

  /** An invitation-tray row was clicked: the calendar goes to its day so
   *  the user can see what else is on it, and the event's popover opens
   *  when there is an event to open — a decline names a guest, not a local
   *  row, and a cancelled meeting is gone, so those land on the day alone. */
  async function goToTrayRow(to: TrayJump) {
    if (to.eventId === null) { goToDate(to.startMs, to.allDayDate); return; }
    await goToHit({ eventId: to.eventId, startMs: to.startMs, endMs: to.endMs, allDayDate: to.allDayDate });
  }

  /** A search result, of whichever kind. An event moves the calendar and opens
   *  its popover; a task has no date to move to, so it opens the Tasks pane and
   *  lands on the row — the two read surfaces, chosen by the kind the overlay
   *  handed up. */
  function pickHit(pick: Pick) {
    if (pick.kind === 'event') {
      void goToHit(pick.hit);
    } else {
      goToTaskHit(pick.hit.id);
    }
  }

  /** A task result: search closes, the pane opens, and the row is
   *  scrolled to and flashed by `TasksSidebar`. Landing on the row *is* the
   *  task's read surface, exactly as the popover is the event's — clicking the
   *  row still opens the editor. */
  function goToTaskHit(id: number) {
    searchOpen = false;
    tasksOpen = true;
    focusTaskId = id;
  }

  let gridSelId = $state<number | null>(null);
  let gridSelStart = $state<number | null>(null);
  // Carried for the same reason `WeekGrid`'s own `selectedEndMs` is: the event
  // form needs the clicked occurrence's whole span, and the master's duration
  // is not it. Not part of `isGridSelected` — `id` + `start_ms` already name an
  // occurrence uniquely.
  let gridSelEnd = $state<number | null>(null);
  let gridAnchor = $state<Rect | null>(null);
  let gridDetail = $state<EventDetail | null>(null);
  let gridCopies = $state<EventCopy[]>([]);

  function isGridSelected(event: UiEvent): boolean {
    return gridSelId === event.id && gridSelStart === event.start_ms;
  }

  async function openGridEvent(event: UiEvent, rect: Rect) {
    await openOccurrence(event.id, event.start_ms, event.end_ms, rect, event.copies);
  }

  /** The same, for a right-click (#109): open the editor, not the card. */
  async function editGridEvent(event: UiEvent, rect: Rect) {
    await openOccurrence(event.id, event.start_ms, event.end_ms, rect, event.copies, true);
  }

  /**
   * Opens the event popover on one occurrence.
   *
   * **The one way to reach an event's detail**, which is search spec §7's
   * constraint rather than tidiness: a second path would be a second set of
   * guards to keep in step, and the popover already owns every one it has.
   * `openGridEvent` is this with a `UiEvent` unpacked; search calls it with a
   * hit's three numbers.
   */
  async function openOccurrence(id: number, startMs: number, endMs: number, rect: Rect, copies: EventCopy[] = [], thenEdit = false) {
    // Not on Google yet: nothing to open until it saves (part 3 spec §5).
    if (isUnsaved({ id })) return;
    gridCopies = copies;
    gridSelId = id;
    gridSelStart = startMs;
    gridSelEnd = endMs;
    gridAnchor = rect;
    gridDetail = null;
    // Captured, never re-read: `getEventDetail` is async and another block may
    // be clicked while it is in flight, exactly as `openGridEvent` always
    // guarded.
    const mine = () => gridSelId === id && gridSelStart === startMs;
    try {
      const d = await getEventDetail(id);
      if (!mine()) return;
      // Right-click's whole point: the card never appears (#109). Through
      // this function rather than around it — the guard above, and the
      // "say so on failure" rule below, are why openOccurrence exists as
      // the single way to an event's detail. `can_edit` gates it as it
      // gates the card's own Edit button; without that a right-click on a
      // subscribed holiday calendar would open a form only a refusal could
      // close. Falling through to the card beats answering nothing.
      if (thenEdit && d.can_edit) {
        openEdit({ detail: d, startMs, endMs }, rect);
        return;
      }
      gridDetail = d;
      // Then the fresh copy, as a click on the grid asks for one: an answer
      // or a move made elsewhere since the last sync. The keyboard's and
      // search's opens used to keep the store's copy. A failure leaves the
      // card as drawn, which is still true.
      void refreshEvent(id).then((fresh) => { if (mine() && gridDetail?.id === id) gridDetail = fresh; }).catch(() => {});
    } catch (e) {
      // Same rule as `WeekGrid.openPopover`: close, but never in silence.
      // A click that opens nothing and says nothing reads as a dead
      // control (reported 2026-09-04).
      if (mine()) {
        closeGridEvent();
        error = `Could not open that event · ${String(e)}`;
      }
    }
  }

  function closeGridEvent() {
    gridCopies = [];
    gridSelId = null;
    gridSelStart = null;
    gridSelEnd = null;
    gridAnchor = null;
    gridDetail = null;
  }
  closeWhenEditClears(() => (gridDetail && gridSelStart !== null ? { detail: gridDetail, startMs: gridSelStart } : null), closeGridEvent);

  // --- Creating, editing and deleting --------------------------------------
  //
  // Every write lives here rather than in the component that offers the
  // control, for one reason: each of the three needs something the component
  // does not have. A create needs a calendar to land on, which is App's
  // `calendars`. An edit and a delete need the *clicked block's* own
  // `start_ms` — never `detail.start_ms` (see `eventdetail.ts`) — which the
  // grid has and the popover does not. And all three need the grid refreshed
  // afterwards, which only App can do.

  /**
   * The calendar a new event lands on unless the user picks another: the
   * signed-in user's own primary, when a create can actually land on it.
   *
   * `offerableCalendarId` is what makes that "when" true. There may be no
   * primary at all — before the first sign-in, or for an account whose own
   * calendar is not synced — and the list can lead with calendars this app
   * cannot write to, a subscribed holiday calendar being the ordinary case.
   * Seeding the form with one of those renders a *blank* select, because no
   * option matches the value, and then saves that id anyway; see
   * `offerableCalendarId`'s own comment for the whole shape of it.
   */
  const createCalendarId = $derived(
    offerableCalendarId(
      // The stored choice first (settings spec: "New events land on"), the
      // primary as the rule when none is stored — and `offerableCalendarId`
      // repairs either one the moment it stops being a calendar a create can
      // land on.
      defaultCalendarId ?? calendars.find((c) => c.is_primary)?.id ?? null,
      calendars,
    ),
  );

  /** The colour a new event would be drawn in, for the grid's sweep — the
   *  calendar the form opens pre-set to, so the gesture is already the colour
   *  of the draft it becomes (2026-08-31, by request). */
  const createColor = $derived(calendarColor(createCalendarId, calendars));

  /** What the open form is for. `id` and `occurrenceStartMs` are captured when
   *  the form opens, never re-read from the popover state afterwards: the
   *  popover is already closed by then, and `occurrenceStartMs` is the one
   *  value an edit cannot be allowed to guess. */
  type FormRequest =
    | { mode: 'create'; anchor: Rect; initial: EventFormValue; chooseCalendar?: boolean }
    | {
        mode: 'edit'; anchor: Rect; initial: EventFormValue; id: number; occurrenceStartMs: number;
        /** For the pending edit (part 2 spec §3): whether all-day switched on
         *  a series can be drawn, or waits for the save. */
        isRecurring: boolean;
        /** The row's own times as the form opened (the master's, for a
         *  series), to tell from the write's answer whether the store already
         *  took the change (`storeHoldsShift`). */
        rowTimes: { start_ms: number; end_ms: number };
      };

  let form = $state<FormRequest | null>(null);
  /** The span the open form currently describes, for the grid's live ghost —
   *  the block that appears where the event will land and follows the times
   *  as they are typed (2026-08-20, by request). Null when no form is open,
   *  or when its value describes nothing timed. */
  let formPreview = $state<FormGhost | null>(null);
  /** The open form, for the one thing the grid has to say *to* it: a draft
   *  that was dragged or resized on the grid. A method call rather than a
   *  prop, because the form's `value` deliberately stops tracking its props
   *  the moment the user types — see `applySpan`. */
  let formEl = $state<{ applySpan: (s: { startMs: number; endMs: number }) => void } | null>(null);
  /** The grid, for the keys' zoom over fitted hours: that height is the
   *  grid's own, since only the grid knows the pane it fits them to. */
  let weekGrid = $state<{ fitAgain: () => void; zoomFitted: (dir: 1 | -1) => void } | null>(null);
  $effect(() => {
    if (!form) formPreview = null;
  });
  let pendingDelete = $state<{ occurrence: Occurrence; anchor: Rect } | null>(null);

  /**
   * What Ctrl+V pastes: the last event Ctrl+C copied, held as the form value
   * `valueFromDetail` read off its occurrence (2026-08-20, by request). A
   * value rather than the occurrence, because the detail behind an occurrence
   * can be edited or deleted after the copy — the buffer must keep saying
   * what was copied, not what became of it. Survives popover closes and view
   * changes, replaced by the next copy, and deliberately not the OS
   * clipboard: what lands *there* is a text summary for other apps
   * (`EventPopover` writes it), and paste inside omacal reads this.
   */
  let copiedEvent = $state<EventFormValue | null>(null);

  function copyOccurrence(occurrence: Occurrence) {
    copiedEvent = valueFromDetail(
      occurrence.detail, occurrence.startMs, occurrence.endMs,
    );
  }

  function duplicateOccurrence(occurrence: Occurrence, anchor: Rect) {
    const copied = valueFromDetail(occurrence.detail, occurrence.startMs, occurrence.endMs);
    const calendarId = offerableCalendarId(copied.calendarId, calendars);
    closeGridEvent();
    form = {
      mode: 'create', anchor, chooseCalendar: true,
      initial: duplicatedValue(copied, blankValue(Date.now(), calendarId)),
    };
  }

  // Where the mouse last was, for paste: Ctrl+V lands the copy on the day
  // under the pointer, the way a click creates where the mouse is
  // (2026-08-20, by request). Plain variables, never `$state` — nothing
  // renders from these, and a reactive assignment per mousemove would be a
  // per-pixel invalidation the whole app pays for.
  let pointerX = 0;
  let pointerY = 0;
  function trackPointer(e: MouseEvent) {
    pointerX = e.clientX;
    pointerY = e.clientY;
  }

  /**
   * Ctrl+V: the copied event as a **new** event on the day under the mouse —
   * every view marks its day elements with `data-start-ms`, so one hit-test
   * answers for Week columns, Month cells, Year days and Big Year rows alike.
   * The form opens beside the pointer, exactly as a click's would, and the
   * grid's ghost appears on the target day the same way. When the pointer is
   * over no day at all — the header, empty chrome — the paste falls back to
   * the day being looked at (`createDayMs`, the `n` answer) and the keyboard
   * anchor, so the chord still works with the mouse parked anywhere.
   *
   * Opened in the form rather than created outright, so guests, notes and
   * the exact times are fine-tuned before anything is written or anybody is
   * mailed. `pastedValue` decides what crosses over and what a create keeps;
   * the calendar is the copied event's own when a create can land on it,
   * repaired exactly as `createCalendarId` repairs the stored choice.
   */
  function pasteCopied() {
    if (!copiedEvent) return;
    const calendarId = offerableCalendarId(
      copiedEvent.calendarId ?? defaultCalendarId ?? null, calendars,
    );
    const host = document
      .elementFromPoint(pointerX, pointerY)
      ?.closest?.('[data-start-ms]') as HTMLElement | null;
    const pointedDayMs = host ? Number(host.dataset.startMs) : NaN;
    const onPointedDay = Number.isFinite(pointedDayMs);
    form = {
      mode: 'create',
      anchor: onPointedDay
        ? { top: pointerY, left: pointerX, width: 0, height: 0 }
        : keyboardAnchor(),
      initial: pastedValue(
        copiedEvent,
        blankValue(
          Date.now(), calendarId, onPointedDay ? pointedDayMs : createDayMs(),
          defaultEventDurationMinutes,
        ),
      ),
    };
  }

  /** A rect for a form nothing was clicked to open — `n`. Zero-sized, a quarter
   *  of the way down and half the panel's width left of centre, which is where
   *  `placePopover`'s prefer-the-right rule then lands the panel: roughly
   *  centred, rather than against an edge. */
  function keyboardAnchor(): Rect {
    return { top: window.innerHeight / 4, left: window.innerWidth / 2 - 170, width: 0, height: 0 };
  }

  /**
   * The day a new event opens on: `anchorMs`, except in Year and Big Year.
   *
   * Those two navigate their own counters and deliberately leave `anchorMs`
   * alone — see their declarations for why — so the anchor is simply not what
   * is on screen there. `n` in Year after two `l`s would otherwise open a form
   * two years behind the grid being read, and `n` is the *only* way to create
   * from Year, which has no empty grid space left to click.
   *
   * The anchor's month and day are kept and moved into the displayed year,
   * which is the inverse of `pick`'s own re-seeding of `yearNum` from
   * `anchorMs`. Clamped to the target month's last day for exactly the reason
   * `step` clamps: 29 February moved into a non-leap year overflows into March
   * rather than failing.
   */
  function createDayMs(): number {
    // The day the keyboard has selected, when it has one showing: `n` after
    // `l` means "a new event on the day I moved to", not on the anchor.
    if (keyboardActive && listable(view)) return keyboardCursor.dayStartMs;
    const shownYear = view === 'year' ? yearNum : view === 'bigyear' ? bigYearNum : null;
    if (shownYear === null) return anchorMs;
    const d = new Date(anchorMs);
    const dom = d.getDate();
    d.setDate(1);
    d.setFullYear(shownYear);
    const lastDayOfTarget = new Date(d.getFullYear(), d.getMonth() + 1, 0).getDate();
    d.setDate(Math.min(dom, lastDayOfTarget));
    return d.getTime();
  }

  /** `n`: a new event on the date the user is looking at, at the next half
   *  hour. Not on *today* — the anchor is the whole point (spec §5), and the
   *  two differ the moment anybody navigates. */
  function newEventOnAnchor() {
    form = {
      mode: 'create',
      anchor: keyboardAnchor(),
      initial: blankValue(
        Date.now(), createCalendarId, createDayMs(), defaultEventDurationMinutes,
      ),
    };
  }

  /**
   * Day and Week: the grid names a real time, so the form opens at it.
   *
   * `endMs` arrives only from a **sweep** — a drag across empty grid, which
   * names both ends. A click names only the moment it landed on, and leaves the
   * duration to the stored preference; passing one there would replace the
   * preference with a value invented by the grid.
   *
   * Nothing is created here either way. The form does the creating, through the
   * path it has always used, which is why a sweep needs no command of its own —
   * a second way to make an event is a second thing to keep correct, and the
   * less-used one rots.
   */
  /** A sweep that crossed day columns: the form opens as an all-day event
   *  over those days, last day **inclusive** — the same reading the form's
   *  own "Last day" field has, so what was drawn is what is saved. */
  function newAllDayEventOver(firstDayMs: number, lastDayMs: number, rect: Rect) {
    form = {
      mode: 'create',
      anchor: rect,
      initial: blankAllDayValue(firstDayMs, lastDayMs, createCalendarId),
    };
  }

  function newEventAt(startMs: number, rect: Rect, endMs?: number) {
    form = {
      mode: 'create',
      anchor: rect,
      initial: blankValueAt(
        startMs, createCalendarId, endMs, defaultEventDurationMinutes,
      ),
    };
  }

  /** Month and Big Year: the grid names a date and no time, so the form takes
   *  the same start and duration `n` would have used — the next half hour,
   *  moved to the day that was clicked. */
  function newEventOnDay(dayStartMs: number, rect: Rect) {
    form = {
      mode: 'create',
      anchor: rect,
      initial: blankValue(
        Date.now(), createCalendarId, dayStartMs, defaultEventDurationMinutes,
      ),
    };
  }

  /**
   * Edit, from either popover.
   *
   * `occurrence.startMs`/`endMs` are the clicked block's own, and they are what
   * `valueFromDetail` is given as well as what `updateEvent` will be handed
   * below. Both from the same pair is the invariant `updateEvent`'s doc comment
   * rests on: the Rust side reads a time change as the difference between
   * `fields.startMs` and `occurrenceStartMs`, so two values from different
   * sources make an untouched time look like a move of weeks.
   */
  function openEdit(occurrence: Occurrence, rect: Rect) {
    // Still being written (spec 2026-10-09, §2.6): no second change on top.
    if (isPending(occurrence.detail.id, occurrence.startMs)) return;
    closeGridEvent();
    form = {
      mode: 'edit',
      anchor: rect,
      id: occurrence.detail.id,
      occurrenceStartMs: occurrence.startMs,
      isRecurring: occurrence.detail.is_recurring,
      rowTimes: { start_ms: occurrence.detail.start_ms, end_ms: occurrence.detail.end_ms },
      initial: valueFromDetail(occurrence.detail, occurrence.startMs, occurrence.endMs),
    };
  }

  /** Delete, from either popover. Nothing is deleted here — this opens the
   *  confirmation, which is where the three scopes, the guest count and the
   *  "no undo" live. */
  function askDelete(occurrence: Occurrence, rect: Rect) {
    // Still being written (spec 2026-10-09, §2.6): no second change on top.
    if (isPending(occurrence.detail.id, occurrence.startMs)) return;
    closeGridEvent();
    pendingDelete = { occurrence, anchor: rect };
  }

  async function refreshAfterDismissal() {
    await refreshInvites();
    await reload();
  }

  /** Hide, from the popover or the delete panel (`hidden.ts`): local only,
   *  so no sync after it, just the reload a tray dismissal does — the event
   *  leaves the views and the tray together. This calendar's copy only, as
   *  every change from the popover is ("Changes apply only to this
   *  calendar's copy"). */
  async function hideOccurrence(occurrence: Occurrence) {
    closeGridEvent();
    let key: HiddenKey | null;
    try {
      key = await hideEvent(occurrence.detail.id);
    } catch (e) {
      // Not followed by the reload: a reload clears `error`, and nothing
      // changed to reload for.
      error = `Could not hide the event: ${e}`;
      return;
    }
    // The event is gone from the screen and Settings is a long way to go for
    // a slip, so the toast says what went and offers it back. A series goes
    // whole, which one clicked occurrence does not suggest.
    if (key) {
      const undo = key;
      const { title, is_recurring } = occurrence.detail;
      const name = title ? `“${title}”` : 'The event';
      showToast(is_recurring ? `${name} hidden, every occurrence` : `${name} hidden`,
        { label: 'Undo', run: () => { void showHiddenAgain(undo); } });
    }
    await refreshAfterDismissal();
  }

  async function showHiddenAgain(key: HiddenKey) {
    try {
      await unhideEvent(key);
    } catch (e) {
      error = `Could not show the event again: ${e}`;
      return;
    }
    await refreshAfterDismissal();
  }

  let responseRefreshRunning = false;
  let responseRefreshRequested = false;
  async function refreshAfterResponse() {
    responseRefreshRequested = true;
    if (responseRefreshRunning) return;
    responseRefreshRunning = true;
    try {
      while (responseRefreshRequested) {
        await responsesIdle();
        responseRefreshRequested = false;
        try {
          await refreshInvites();
          await syncCalendar(true);
          await refreshStatus();
          await reload();
          await refreshInvites();
        } catch (e) {
          error = `The response was saved, but OmaCal could not refresh: ${e}`;
          // A later reply may have requested another pass during the failed
          // one. Catch per iteration so that request is never discarded.
        }
      }
    } finally {
      responseRefreshRunning = false;
    }
  }

  /**
   * Reconcile successful edits, creates and deletes. RSVPs use the batched
   * background path above.
   *
   * A *sync*, not just a re-read, and that is the whole point of the function.
   * Two of the write paths deliberately leave the local store alone: a `'this'`
   * edit or delete against a bare recurring master patches a Google resource
   * this app has no row for, so the backend correctly skips its write-back
   * (see `update_event`'s and `delete_event_cmd`'s own comments), and a
   * `'following'` delete opened from an exception row is the same shape. Asking
   * the database again would repaint exactly what is already on screen — the
   * old title, or the block the user just deleted — for up to a sync interval.
   *
   * The local reload runs first and unconditionally, so whatever the write
   * *did* fold back shows immediately and a sync that cannot reach Google still
   * leaves the grid as current as the store is. The failure is reported without
   * claiming the write itself did not happen, because it did.
   */
  async function refreshAfterWrite() {
    await reload();
    // Edits and deletes can also change which invitations need attention.
    await refreshInvites();
    busy = true;
    try {
      await syncCalendar(true);
      await refreshStatus();
      await reload();
    } catch (e) {
      error = `The change was made, but OmaCal could not refresh from Google: ${e}`;
    } finally {
      busy = false;
    }
  }

  /**
   * How a queued change (spec 2026-10-09) reaches the store and the screen.
   * Sync first, then reload once: the reload is what clears the pending card,
   * and only a sync that began after the write puts "this occurrence" of a
   * series into the store (`refreshAfterWrite` describes that case), so the
   * queue waits for the sync before any load may clear the card. No `busy`:
   * the app stays usable while this runs. If the sync fails, Google still has
   * the change, so the card stays drawn and the next background sync retries
   * (`resyncPending` in the `sync-finished` listener).
   */
  const queuedRefresh = {
    sync: async () => { await syncCalendar(true); await refreshStatus(); },
    reload: async () => {
      await reload();
      await refreshInvites();
      if (healing !== null && writeError === healing) writeError = null;
      healing = null;
    },
    onsyncfailure: (e: unknown) => {
      writeError = `The change was made, but OmaCal could not refresh from Google: ${e}`;
    },
  };

  /**
   * `queuedRefresh` whose sync covers only the calendars a write touched.
   *
   * The full sync fails whenever any account or feed does, and a failed
   * follow-up sync leaves the saved event dimmed and locked until a later
   * one succeeds, so one broken WebCal feed froze every edit. The written
   * calendar is the only one whose state the queue needs (backend:
   * `sync_one_calendar`). A thunk, because a drop learns its calendar inside
   * its own write. With none known it falls back to the full sync.
   */
  function refreshOf(written: () => (number | null | undefined)[]) {
    return {
      ...queuedRefresh,
      sync: async () => {
        const ids = [...new Set(written().filter((c): c is number => c != null))];
        if (ids.length === 0) { await syncCalendar(true); }
        else {
          // After any sync already running, as `syncCalendar(true)` waits: it
          // may have read the calendar before this write, so it is neither
          // enough on its own nor something to overlap.
          await syncInFlight?.catch(() => {});
          for (const id of ids) await syncNow(id);
        }
        await refreshStatus();
      },
    };
  }

  /** The banner's button for a refused create (part 3 spec §6): shown only
   *  while the banner still holds the message it was set with, so the next
   *  load (which clears the banner) or a later error takes it away. */
  let retry = $state<{ forError: string; label: string; run: () => void } | null>(null);

  /**
   * A queued write, kept when the server took it and only the local half
   * failed (`landedButNotStored`: events.rs `CREATED_NOT_STORED` and
   * `SAVED_NOT_STORED`). That is not a refusal — the change happened — so it
   * stays drawn: the banner says what happened, and the write resolves
   * without `true`, so the follow-up sync brings it in. Anything else is a
   * refusal, rethrown for the queue to undo.
   */
  async function keptIfLanded(write: () => Promise<unknown>): Promise<unknown> {
    try {
      return await write();
    } catch (e) {
      if (!landedButNotStored(e)) throw e;
      writeError = String(e);
      healing = writeError;
      return false;
    }
  }

  /**
   * A new event, drawn at once and created behind (part 3 spec, 2026-10-10).
   *
   * **`result.notify`, never a constant**: a create can invite people, the
   * form asks, and this carries the answer.
   *
   * `create_impl` stores the row it answers with, so a write that answers says
   * the store holds it (part 2's rule) and the next load draws the real event.
   * One failure is not a failure: the backend's fixed created-not-stored
   * sentence (events.rs, safelisted verbatim) means the event exists and its
   * guests are already mailed, so it must not be undone the way a refusal is,
   * which would invite creating it again. It stays drawn, the banner keeps the
   * sentence, and the follow-up sync fetches it like any other.
   */
  function queueCreate(result: EventFormResult) {
    error = null; writeError = null;
    const title = result.fields.summary ?? '(no title)';
    void queueChange(createChange(result, calendars, ymdMs, unsavedId()), {
      write: () => keptIfLanded(async () => {
        await createEvent(result.calendarId, result.fields, result.notify);
        return true;
      }),
      ...refreshOf(() => [result.calendarId]),
      onfailure: (e) => {
        const message = `Could not create “${title}”: ${String(e)}`;
        writeError = message;
        retry = {
          forError: message, label: 'Reopen',
          run: () => {
            writeError = null;
            retry = null;
            form = { mode: 'create', anchor: keyboardAnchor(), initial: result.value };
          },
        };
      },
    });
  }

  async function saveForm(result: EventFormResult) {
    const request = form;
    if (!request) return;
    form = null;
    if (request.mode === 'edit') {
      // Drawn as saved at once (part 2 spec, 2026-10-09); the write runs in
      // the queue behind it, and a refusal puts the meeting back.
      error = null; writeError = null;
      const title = result.fields.summary ?? '(no title)';
      void queueChange(
        editChange({
          id: request.id,
          occurrenceStartMs: request.occurrenceStartMs,
          wasAllDay: request.initial.isAllDay,
          isRecurring: request.isRecurring,
          calendarId: request.initial.calendarId,
        }, result, calendars, ymdMs),
        {
          // `request.occurrenceStartMs`, never `detail.start_ms`: for a series
          // the second is the master's DTSTART, and an edit aimed at it patches
          // occurrence #0 with the whole form as its payload. The scope comes
          // from the form's own chooser (Task 9).
          //
          // **`result.notify`, never a constant.** This used to be `'all'`, on
          // the reasoning that a time typed on purpose and saved is exactly the
          // change guests need to hear about. That was right while the form
          // could only change the event; guest-list spec §3 makes it a choice,
          // because the same Save now also fixes a typo in an address, and
          // mailing the whole room about that is the outcome the choice exists
          // to prevent. `App` does not decide it — the form asks, and this
          // carries the answer.
          // `result.calendarId` is the picker's value, sent on every save: the
          // backend reads "the calendar it is already on" as no move at all, so
          // there is nothing here to decide about whether it changed.
          //
          // The answer is the row read back after the write: when its times
          // moved, the store already holds the change (`storeHoldsShift`).
          write: () => keptIfLanded(async () => storeHoldsShift(request.rowTimes, await updateEvent(
            request.id, result.scope, request.occurrenceStartMs, result.fields, result.notify,
            result.calendarId,
          ))),
          // Both ends of a move between calendars changed.
          ...refreshOf(() => [result.calendarId, request.initial.calendarId]),
          // Reopen, as a refused create offers: the typing was as much.
          onfailure: (e) => {
            const message = `Could not save “${title}”: ${String(e)}`;
            writeError = message;
            retry = {
              forError: message, label: 'Reopen',
              run: () => {
                writeError = null;
                retry = null;
                form = { ...request, anchor: keyboardAnchor(), initial: result.value };
              },
            };
          },
        },
      );
      return;
    }

    queueCreate(result);
  }

  /** Quick-add's direct create: the same queued create as the form's
   *  (`queueCreate`), with its created-not-stored rule. */
  function saveQuick(result: EventFormResult) {
    if (!quickAdd) return;
    quickAdd = null;
    queueCreate(result);
  }

  function continueQuick(value: EventFormValue) {
    quickAdd = null;
    form = { mode: 'create', anchor: keyboardAnchor(), initial: value };
  }

  /**
   * A drop that needs asking before it writes.
   *
   * Held here, not written: the dialog is mounted from this, and the write
   * happens in `commitMove` once the user has answered. `anchor` is the block
   * as it was dropped, so the panel appears beside what was moved.
   */
  let pendingMove = $state<{
    event: UiEvent;
    span: { startMs: number; endMs: number };
    detail: EventDetail;
    anchor: Rect;
    /** The drop, already drawn where it landed while the question is open. */
    hold: symbol;
  } | null>(null);

  /**
   * A dropped drag.
   *
   * **Two questions decide whether anything is asked**, and both come off the
   * detail rather than off the gesture: does this event have anybody to notify,
   * and does it repeat. Neither → write immediately, `'none'`, no dialog. §2 is
   * explicit that silence is correct where there is nobody to tell, and a
   * confirmation nobody needs is a confirmation people learn to dismiss.
   *
   * Either or both → one dialog (`MoveConfirm`), never two in sequence. When an
   * event both repeats and has guests the scope prompt carries the notify
   * choice, which is spec §3's "at most one dialog per drop".
   */
  async function moveOccurrence(event: UiEvent, span: { startMs: number; endMs: number }) {
    error = null;
    // Drawn where it was dropped from this instant: while the detail is read,
    // and while any question is open (spec 2026-10-09, §2.4). Held as `'this'`;
    // the answer re-makes it with the scope chosen.
    const hold = holdChange(moveChange(event, span, 'this'));
    let detail: EventDetail;
    try {
      detail = await getEventDetail(event.id);
    } catch (e) {
      releaseHold(hold);
      error = String(e);
      return;
    }

    // Anybody the move could email. None on CalDAV however many attendees
    // there are (`mails_guests`), so a one-off there moves unasked — the same
    // silence the form's Save keeps on that provider.
    const guests = detail.mails_guests ? detail.attendees.filter((a) => !a.is_self).length : 0;
    if (guests === 0 && !detail.is_recurring) {
      // Nobody to tell and one occurrence to move: nothing to ask.
      commitMove(event, span, { scope: 'all', sendUpdates: 'none' }, hold);
      return;
    }

    const anchor = gridRectFor(event);
    pendingMove = { event, span, detail, anchor, hold };
  }

  /** The guest's time, accepted: the write a drop makes, told to the guests,
   *  and the calendar on the day it went to. */
  function acceptProposal() {
    if (!proposal) return;
    const p = proposal;
    proposal = null;
    error = null; writeError = null;
    const event = {
      id: p.event_id, calendar_id: p.calendar_id, title: p.title ?? '(no title)',
      start_ms: p.start_ms, end_ms: p.end_ms,
    };
    const span = { startMs: p.proposed_start_ms, endMs: p.proposed_end_ms };
    const scope: Scope = p.repeats ? 'this' : 'all';
    commitMove(event, span, { scope, sendUpdates: p.mails_guests ? 'all' : 'none' },
      holdChange(moveChange(event, span, scope)));
    goToDate(p.proposed_start_ms);
  }

  /** What a move needs to know of the event: a block on the grid has it, and
   *  so does a proposal read from a file. */
  type MovedEvent = {
    id: UiEvent['id']; calendar_id?: UiEvent['calendar_id']; title: UiEvent['title'];
    start_ms: UiEvent['start_ms']; end_ms: UiEvent['end_ms'];
  };

  /** The change a drop makes, for the overlay to draw. */
  function moveChange(event: MovedEvent, span: { startMs: number; endMs: number }, scope: Scope): PendingChange {
    return { kind: 'move', id: event.id, occurrenceStartMs: event.start_ms, scope, startMs: span.startMs, endMs: span.endMs };
  }

  /**
   * The write behind a drop, once there is an answer.
   *
   * `sendUpdates` arrives from the caller and is **never chosen here**: an
   * unasked drop passes `'none'` above, and the other callers are a dialog's
   * own confirm. That is what makes a "Move and notify guests" button,
   * `MoveConfirm`'s or `ProposalPanel`'s, the only place in this path where
   * `'all'` can come from.
   *
   * Since 2026-10-09 it does not wait: the drop is already drawn where it
   * landed (`pending.svelte.ts`), and the write runs in the queue behind it.
   */
  function commitMove(
    event: MovedEvent,
    span: { startMs: number; endMs: number },
    choice: { scope: Scope; sendUpdates: SendUpdates },
    hold: symbol,
  ) {
    let written = event.calendar_id;
    void commitChange(hold, moveChange(event, span, choice.scope), {
      write: () => keptIfLanded(async () => {
        const detail = await getEventDetail(event.id);
        written = detail.calendar_id;
        const value = valueFromDetail(detail, event.start_ms, event.end_ms);
        // The source instants are carried through untouched, and that is
        // deliberate rather than an oversight: `instantOf` passes one through
        // only while the civil pair beside it still reads as that instant, which
        // after a move it never does. Nulling them would be dead code here — a
        // mutation keeping them reddened nothing — and actively wrong for the
        // resize this grows into, where the *untouched* end should be sent as
        // the instant it was read off rather than re-derived without its
        // seconds.
        const moved: EventFormValue = {
          ...value,
          date: dateOf(span.startMs),
          endDate: dateOf(span.endMs),
          start: timeOf(span.startMs),
          end: timeOf(span.endMs),
        };
        // The same answer the form's Save reads (`storeHoldsShift`): an
        // "all events" drop the store already took is not shifted twice.
        return storeHoldsShift(detail, await updateEvent(
          event.id,
          choice.scope,
          event.start_ms,
          toEventInput(moved, value, zoneName()),
          choice.sendUpdates,
        ));
      }),
      ...refreshOf(() => [written]),
      // The drop is undone on screen the moment Google refuses it, and says
      // why: §6's "a drag that appears to have worked and silently did not is
      // worse than one that visibly refuses" still holds, it just holds now.
      onfailure: (e) => { writeError = `Could not move “${event.title}”: ${String(e)}`; },
    });
  }

  /** The dropped block's own rect, for the dialog to sit beside. Falls back to
   *  the viewport centre if the block is no longer in the DOM — a background
   *  reload can replace the week between the drop and this call. */
  function gridRectFor(event: UiEvent): Rect {
    const el = [...document.querySelectorAll<HTMLElement>('.ev')].find(
      (n) => n.getAttribute('title') === (event.title ?? ''),
    );
    if (!el) return { top: window.innerHeight / 2, left: window.innerWidth / 2, width: 0, height: 0 };
    const r = el.getBoundingClientRect();
    return { top: r.top, left: r.left, width: r.width, height: r.height };
  }

  /** The confirmed delete (spec 2026-10-09): hidden at once, written behind.
   *  The scope rule still bites hardest here: `'this'` aimed at the master's
   *  DTSTART removes the series' *first* occurrence rather than the one the
   *  user clicked, so the clicked occurrence's own start is what travels. */
  function runDelete(scope: Scope) {
    const target = pendingDelete;
    if (!target) return;
    pendingDelete = null;
    error = null; writeError = null;
    const { detail, startMs } = target.occurrence;
    void queueChange({ kind: 'delete', id: detail.id, occurrenceStartMs: startMs, scope }, {
      write: () => keptIfLanded(() => deleteEvent(detail.id, scope, startMs)),
      ...refreshOf(() => [detail.calendar_id]),
      onfailure: (e) => { writeError = `Could not delete “${detail.title ?? 'this event'}”: ${String(e)}`; },
    });
  }

  // Keys are dropped when the user is typing or inside any dialog. The latter
  // lets event details own Tab, native copy, and Enter on a focused link
  // without a calendar shortcut firing behind them.
  function isTypingTarget(e: KeyboardEvent): boolean {
    const t = e.target as HTMLElement | null;
    if (!t) return false;
    // A synthetic event can be dispatched on `window` itself (and the
    // WebKit contract spec does exactly that), which is an EventTarget but
    // not an Element and therefore has no `matches` method.
    if (typeof t.matches === 'function'
        && t.matches('input, textarea, select, [contenteditable="true"]')) return true;
    // A disabled control can drop focus to <body> while its dialog remains
    // open. The dialog still owns the keyboard then; looking only upward from
    // the event target would let a global `n` create a form behind an RSVP
    // popover at exactly that moment.
    return !!t.closest?.('[role="dialog"]')
      || document.querySelector('[role="dialog"][aria-modal="true"]') !== null;
  }

  /**
   * What each shortcut does. Keyed by `ShortcutId`, so `Record` makes an entry
   * added to `SHORTCUTS` without a handler here a **compile error** rather
   * than a row in the help sheet that does nothing when pressed. That is the
   * whole reason the table and this map are two halves of one thing: the
   * sheet and the handler read the same array, and neither can grow a key the
   * other lacks.
   *
   * The five view keys are numbers, not initials, because `Y` is wanted for
   * both "year" and "yes, accept" (spec §7.6) — the reason `KEY_VIEW` gave
   * before this map replaced it. Their target now travels in the table's own
   * `view` field, so a key that switches views says so in one place.
   */
  const SHORTCUT_ACTIONS: Record<ShortcutId, () => void> = {
    day: () => pick('day'),
    week: () => pick('week'),
    month: () => pick('month'),
    year: () => pick('year'),
    bigyear: () => pick('bigyear'),
    prev: () => step(-1),
    next: () => step(1),
    prevDay: () => navigateSelectedDay(-1),
    nextDay: () => navigateSelectedDay(1),
    prevEvent: () => navigateSelectedEvent(-1),
    nextEvent: () => navigateSelectedEvent(1),
    today: goToday,
    // `/` joins the bare-key family rather than inventing a modifier chord: it
    // is the search key everywhere that has one, it collides with nothing
    // here, and it is unshifted on the layouts this ships to. `isTypingTarget`
    // keeps it out of every field, which is what makes a punctuation key safe
    // to claim. Its `consumes` flag is why — see below.
    search: () => (searchOpen = true),
    quickCreate: openQuickAdd,
    openSelected: openSelectedEvent,
    deleteSelected: () => { void deleteSelectedEvent(); },
    create: newEventOnAnchor,
    // `F`, joining the same bare-key family as the rest (spec §1). It is a
    // no-op in Year and Big Year, where the control it duplicates is absent —
    // see `toggleList`.
    list: toggleList,
    // `X`, what goes in a checkbox (#165). Toggles, as Menu → Tasks… does.
    tasks: () => (tasksOpen = !tasksOpen),
    fullscreen: () => { void toggleFullscreen().catch(() => {}); },
    about: () => { settingsTab = 'About'; settingsOpen = true; },
    help: () => (helpOpen = true),
  };

  function handleKeydown(e: KeyboardEvent) {
    // The conventional preferences chord is application-wide, but it never
    // stacks Settings over another modal. Claimed before `isTypingTarget` so
    // the shortcut itself remains global; an open form/search/popover is what
    // prevents the second dialog, not which child happened to hold focus.
    if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key === ',') {
      e.preventDefault();
      if (!document.querySelector('[role="dialog"][aria-modal="true"]')) {
        settingsTab = 'General';
        settingsOpen = true;
      }
      return;
    }
    // Ctrl+K / Ctrl+Shift+P (⌘ on Mac) toggles the command palette (#256),
    // including from plain inputs like the Tasks sidebar, without stacking over
    // another modal. The key is only claimed when the palette opens or closes:
    // in a modal's field Ctrl+K stays the text field's own (on macOS, delete to
    // the end of the line).
    if ((e.ctrlKey || e.metaKey) && !e.altKey) {
      const chordKey = shortcutKeyFor(e.key, e.code);
      if ((chordKey === 'k' && !e.shiftKey) || (chordKey === 'p' && e.shiftKey)) {
        const canOpen = !form && !pendingDelete && !searchOpen && !quickAdd && !helpOpen && !settingsOpen
          && !document.querySelector('[role="dialog"][aria-modal="true"]');
        if (!paletteOpen && !canOpen) return;
        e.preventDefault();
        // A held chord is one toggle, not a flicker.
        if (e.repeat) return;
        if (paletteOpen) void closePalette();
        else openPalette();
        return;
      }
    }
    // Ctrl+F / ⌘F opens search (#242), including while typing in an input
    // (such as the Tasks sidebar), where bare `/` and function keys leave the
    // field alone. Like `Ctrl+,`, it never stacks over an open modal dialog.
    if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && shortcutKeyFor(e.key, e.code) === 'f') {
      e.preventDefault();
      if (!form && !pendingDelete && !searchOpen && !quickAdd && !helpOpen && !paletteOpen
          && !document.querySelector('[role="dialog"][aria-modal="true"]')) {
        searchOpen = true;
      }
      return;
    }
    if (isTypingTarget(e)) return;
    // Ctrl+V (⌘V) pastes the copied event. Ahead of the modifier bail-out
    // below, and narrower than it
    // looks — an empty buffer passes the chord through untouched, so V means
    // nothing new until a copy has meant something first. Copy's half lives
    // in `EventPopover`, the only place that knows a popover is open in
    // every view; the same guard set as the bare keys keeps a paste from
    // opening a second form over one already up.
    if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === 'v') {
      if (copiedEvent && !form && !pendingDelete && !searchOpen && !quickAdd && !helpOpen && !paletteOpen) {
        e.preventDefault();
        pasteCopied();
      }
      return;
    }
    // ⌘1–⌘9 (Ctrl elsewhere) show the Nth saved calendar group. Matched on
    // `e.code`, not `e.key`: a layout with its own script writes no ASCII
    // digits on the top row (issue #38, `shortcutKeyFor`). Only the chord —
    // bare 1–5 are views. Left alone when there is no Nth group, so the key
    // means whatever the platform says until a group gives it a meaning, and
    // held back by the same open-panel guards as paste (and by Settings, which
    // is a dialog) so it cannot swap the calendars out from under a form.
    if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey) {
      const n = groupIndexForCode(e.code);
      if (n !== null) {
        if (n < calendarGroups.length && !form && !pendingDelete && !searchOpen && !quickAdd && !helpOpen && !paletteOpen
            && !document.querySelector('[role="dialog"][aria-modal="true"]')) {
          e.preventDefault();
          // A held chord is one apply, not one per auto-repeat.
          if (!e.repeat) void applyGroup(n);
        }
        return;
      }
    }
    // Ctrl+= / Ctrl+- / Ctrl+0 zoom the hours in Day and Week — the keyboard's
    // pinch (2026-09-03). `=` as well as `+`, because on the layouts this
    // ships to `+` is Shift-`=`, and browsers have always read either as
    // zoom in; Shift is therefore allowed here alone among the chords. The
    // webview's own zoom hotkeys are off (`zoomHotkeysEnabled: false`), so
    // these keys meant nothing before. Claimed only where a grid is on
    // screen; anywhere else they still mean nothing. With the visible hours
    // fitted they zoom the grid's own height over them, never the stored
    // one, and Ctrl+0 fits them again.
    if ((e.ctrlKey || e.metaKey) && !e.altKey && ['=', '+', '-', '0'].includes(e.key)) {
      if ((view === 'day' || view === 'week') && !listMode) {
        e.preventDefault();
        if (visibleHours().fit) {
          if (e.key === '0') weekGrid?.fitAgain();
          else weekGrid?.zoomFitted(e.key === '-' ? -1 : 1);
          return;
        }
        hourPx = e.key === '0' ? HOUR_PX_DEFAULT : hourPxStepped(hourPx, e.key === '-' ? -1 : 1);
      }
      return;
    }
    // A modifier means the key belongs to the browser or the OS, not to
    // omacal: ⌘N opens a window and ⌘L focuses a location bar. Every shortcut
    // below is a bare key, so this turns nothing off that ever worked — and it
    // keeps ⌘N in particular from opening an event form behind whatever the
    // platform does with it.
    //
    // Shift is deliberately *not* here: `?` is Shift-`/` on the layouts this
    // ships to, and the sheet it opens is the one shortcut a reader needs
    // before they know any of the others.
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    // Nothing on the keyboard reaches the views while a form, a delete
    // confirmation, the search overlay or the shortcut sheet is open. Their
    // scrims have already made everything behind them unclickable, and `n`
    // opening a second form on top of the first is the same mistake by
    // keyboard. Escape is unaffected: each panel listens for it on `window`
    // itself.
    if (form || pendingDelete || searchOpen || quickAdd || helpOpen || paletteOpen) return;
    // Nor while a header panel is open (the menu, the calendar list, the
    // invitation tray, the connect chooser): each marks itself
    // `data-overlay`. They are not modal, so the dialog check above misses
    // them, and `n` opened a form behind the open menu.
    if (document.querySelector('[data-overlay]')) return;

    // Lowercased, which is what makes `H` step like `h` — the old `switch`
    // did the same, and digits and punctuation are unaffected (`'?'` and
    // `'/'` lowercase to themselves). A layout that writes its own script
    // is read by the physical key instead — see `shortcutKeyFor`.
    const key = shortcutKeyFor(e.key, e.code);
    // Enter on a focused control belongs to that control. The alias opens the
    // calendar selection only from the calendar surface itself.
    if (key === 'enter' && (e.target as HTMLElement | null)?.closest?.(
      'button, a, input, textarea, select, [contenteditable="true"]',
    )) return;
    const hit = SHORTCUT_LIST.find((s) => s.key === key || s.aliases?.includes(key));
    if (!hit) return;
    if (hit.id === 'fullscreen' && e.repeat) {
      e.preventDefault();
      return;
    }
    // Consumed where the table says so. `/`, `n`, and `q` need it because
    // WebKitGTK runs the keydown's default insertion after the new panel has
    // focused its field; `o`/Enter share the flag so the open action cannot
    // also activate the surface that happened to sit under the selection.
    if (hit.consumes) e.preventDefault();
    SHORTCUT_ACTIONS[hit.id]();
  }
</script>

<svelte:window onkeydown={handleKeydown} onmousemove={trackPointer} />

{#if keyboardStatus}
  <p class="kbd-status" aria-live="polite">{keyboardStatus}</p>
{/if}

<!-- How OmaCal starts at login, asked once rather than assumed. -->
{#if !loginAsked}
  <LoginPrompt {desktop} onanswered={(s) => (loginAsked = s.startOnLoginAsked)} />
{/if}

<!-- The webview's own context menu — Reload, Back, View Source — is browser
     chrome inside what presents itself as a native app, so it is suppressed
     everywhere except the places right-click genuinely works for the user:
     text fields, where it carries copy and paste. The grid's own right-click
     behaviour (create at that slot) lives in WeekGrid; this only decides
     whether the browser menu may appear. -->
<main
  oncontextmenu={(e) => {
    const t = e.target as HTMLElement;
    if (t.closest('input, textarea, select, [contenteditable="true"]')) return;
    e.preventDefault();
  }}
>
  <Header
    bind:settingsOpen
    bind:settingsTab
    onshortcuts={() => (helpOpen = true)}
    {status} {anchorMs} weekStartMs={pannedWeekStartMs} {weekStartsToday} weekDays={weekViewDays}
    {showWeekNumbers} weekPanned={weekPanDays % 7 !== 0}
    weekNumberStartMs={hideWeekends() ? weekdayOnOrAfter(pannedWeekStartMs) : pannedWeekStartMs}
    yearShown={view === 'bigyear' ? bigYearNum : yearNum}
    {busy} error={writeError ?? error ?? syncError} {calendars} {view} {listMode}
    errorAction={retry && retry.forError === (writeError ?? error) ? retry : null}
    onDismissError={() => { writeError = null; error = null; syncError = null; retry = null; }}
    onToggleList={toggleList}
    groups={calendarGroups}
    onapplygroup={applyGroup}
    onsavegroups={saveGroups}
    onPrev={() => { keyboardActive = false; step(-1); }}
    onNext={() => { keyboardActive = false; step(1); }}
    onToday={() => { keyboardActive = false; goToday(); }}
    onQuickAdd={openQuickAdd}
    onSearch={() => (searchOpen = true)}
    ontasks={() => (tasksOpen = !tasksOpen)}
    onappearancechange={(s) => {
      appearanceChoices += 1;
      applyAppearance(s);
    }}
    onsettingschange={(s) => {
      if (combineIdenticalEvents !== s.combineIdenticalEvents ||
          historySpan !== s.historySpan || showDeclinedEvents !== s.showDeclinedEvents) {
        combineIdenticalEvents = s.combineIdenticalEvents;
        historySpan = s.historySpan;
        showDeclinedEvents = s.showDeclinedEvents;
        void reload();
      }
      calendarGroups = s.calendarGroups;
      defaultCalendarId = s.defaultCalendarId;
      defaultEventDurationMinutes = s.defaultEventDurationMinutes;
      setClockFormat(s.timeFormat);
      setLocationClick(s.locationClick);
      applyVisibleHours(s.visibleStartHour, s.visibleEndHour, s.visibleHoursFit);
      applyHideWeekends(s.hideWeekends);
      // Answering in Settings → General is an answer too.
      loginAsked = s.startOnLoginAsked;
      setDateFormat(s.dateFormat);
      setSecondZone(s.secondTimezone);
      setTaskSort(s.taskSort);
      setZoneName(s.effectiveTimezone);
      setTemperatureUnit(s.temperatureUnit);
      followOmarchyFont(s.useOmarchyFont);
      weekViewChoices += 1;
      applyWeekSettings(s, true);
      // The weather toggle lives in the same modal; refetching on every
      // settings change is one cache read, and it is what makes flipping
      // the switch change the headers now rather than within the hour.
      void refreshWeather();
    }}
    {signingIn}
    onCancelSignIn={handleCancelSignIn}
    onSignIn={handleSignIn}
    onWhatsNew={() => { void openLatestRelease(); }}
    onRestart={() => { void restartApp(); }}
    onUpdate={installUpdate}
    onSync={handleSync}
    oncalendarchange={handleCalendarChange}
    {invites}
    {declines}
    {changes}
    syncing={syncing || addingCalendar}
    oninvitesanswered={refreshAfterResponse}
    oninvitesdismissed={refreshAfterDismissal}
    oninvitejump={(to) => { void goToTrayRow(to); }}
    onpick={pick}
    bind:open={pickerOpen}
  />
  <!-- **One preference, branched per view.** `listMode` is a single stored
       value (spec §4) and Year and Big Year simply have no branch for it (§2);
       the two that do reach the same `Filmstrip`, differing only in which
       payload it was built from.

       `WeekGrid` and `MonthGrid` are not mounted at all while it is on, which
       is what makes "drag is absent, not disabled" (spec §6) a property of the
       markup rather than a flag somebody has to keep passing down. -->
  <!-- The calendar and, when it is open, the tasks list beside it. A row
       rather than an overlay: tasks are something you work *next to* the
       week, and a panel over the grid hides the thing the dates refer to. -->
  <div class="workspace">
    {#if tasksOpen}
      <TasksSidebar onclose={() => (tasksOpen = false)}
                    focusTaskId={focusTaskId}
                    onfocused={() => (focusTaskId = null)}
                    width={tasksWidth}
                    onresize={(px) => (tasksWidth = px)} />
    {/if}
    <!-- `pointerdown`, not `click`, so a drag or a right-click puts the
         keyboard's ring away too — see `keyboardActive`. And on the way down:
         a task's drag and the draft's stop the press before it would bubble
         back up to here. -->
    <div class="view" use:periodPaging onpointerdowncapture={() => (keyboardActive = false)}>
    {#if view === 'month'}
      {#if shownMonth}
        {#if listMode}
          <Filmstrip days={daysFromMonth(shownMonth)} {weather} {weatherStale} onweather={openWeather} {revealNowRequest}
                     keyboardCursor={visibleKeyboardCursor}
                     onopen={openGridEvent} />
        {:else}
          <div class="pager" bind:this={pagerEl}>
            <MonthGrid {showWeekNumbers} month={shownMonth} keyboardCursor={visibleKeyboardCursor} onopen={openGridEvent}
                       onedit={editGridEvent}
                       ondaypick={handleDayPick} oncreate={newEventOnDay} />
          </div>
        {/if}
      {/if}
    {:else if view === 'year'}
      <!-- No `oncreate` here, and deliberately: every day in Year view is
           already a button that opens that day (`ondaypick`, spec §5), so there
           is no empty space in the grid left to mean anything else. The route to
           a new event from Year is the one the view is for — pick the day, then
           create in it, or press `n`. -->
      {#if year}
        <div class="pager" bind:this={pagerEl}>
          <YearGrid {year} {showWeekNumbers} ondaypick={handleDayPick} />
        </div>
      {/if}
    {:else if view === 'bigyear'}
      {#if shownBigYear}
        <!-- `gridSelId`/`gridSelStart` are handed straight down: they already
             name the occurrence whose popover is open — `isGridSelected` above
             tests exactly this pair — and the ribbon keeps every segment of it
             lit while it is. Nothing new is tracked here; the state existed. -->
        <BigYearRibbon
          ribbon={shownBigYear}
          {calendars}
          ontoggle={toggleCalendarShown}
          openId={gridSelId}
          openStart={gridSelStart}
          onopen={openGridEvent}
          oncreate={newEventOnDay}
        />
      {/if}
    {:else if shownWeek && visibleWeek}
      {#if listMode}
        <Filmstrip days={daysFromWeek(visibleWeek)} {weather} {weatherStale} onweather={openWeather} {revealNowRequest}
                   keyboardCursor={visibleKeyboardCursor}
                   onopen={openGridEvent} />
      {:else}
        <WeekGrid bind:this={weekGrid} week={shownWeek} {calendars} {visibleStartMs} visibleDays={visibleCount}
                  onerror={(m) => (error = m)}
                  {weather} {weatherStale} onweather={openWeather}
                  tasks={weekTasks} ontaskmove={moveTask} ontaskdue={retimeTask} ontasktoggle={completeTask}
                  {formPreview} {createColor} {revealNowRequest} bind:hourPx
                  keyboardCursor={visibleKeyboardCursor}
                  onpan={panView}
                  panAlign={view === 'week' && !weekStartsToday ? panAlignColumns : null}
                  oncreate={newEventAt} oncreateallday={newAllDayEventOver}
                  onedit={openEdit} ondelete={askDelete} onhide={hideOccurrence}
                  oncopy={copyOccurrence}
                  ondone={showToast}
                  onduplicate={createCalendarId === null ? null : duplicateOccurrence}
          onmove={moveOccurrence}
          ondraftmove={(span) => formEl?.applySpan(span)}
          onresponded={refreshAfterResponse} />
      {/if}
    {/if}
    </div>
  </div>

</main>

{#if pendingMove}
  <!-- One dialog per drop, never two: `MoveConfirm` carries the scope choice
       and the notify choice together when the event needs both. Cancelling
       releases the hold and writes nothing — the block goes back. -->
  {@const p = pendingMove}
  <MoveConfirm
    detail={p.detail}
    anchor={p.anchor}
    onconfirm={(choice) => {
      // Read into plain locals **before** clearing `pendingMove`. `{@const}`
      // is a lazily re-derived value in Svelte 5, not a snapshot taken at
      // render, so `p` follows the state it was derived from — clearing first
      // and reading `p.event` afterwards throws on null, which is precisely
      // what it did.
      const { event, span, hold } = p;
      pendingMove = null;
      commitMove(event, span, choice, hold);
    }}
    oncancel={() => {
      // Nothing written: the drop goes back where it came from.
      if (pendingMove) releaseHold(pendingMove.hold);
      pendingMove = null;
    }}
  />
{/if}

{#if searchOpen}
  <SearchOverlay onclose={() => (searchOpen = false)} onpick={pickHit} />
{/if}

{#if quickAdd}
  <QuickEventModal
    nowMs={quickAdd.nowMs}
    anchorDayMs={quickAdd.anchorDayMs}
    calendarId={createCalendarId}
    defaultDurationMinutes={defaultEventDurationMinutes}
    {calendars}
    oncreate={saveQuick}
    onedit={continueQuick}
    onclose={() => (quickAdd = null)}
  />
{/if}

{#if helpOpen}
  <ShortcutSheet onclose={() => (helpOpen = false)} />
{/if}

{#if paletteOpen}
  <CommandPalette
    rows={buildPaletteRows({
      view,
      eventSelected: selectedEvent() !== null,
      calendarGroups,
      calendars,
    })}
    {calendars}
    onrun={(row) => { void runFromPalette(row); }}
    onclose={() => { void closePalette(); }}
  />
{/if}

{#if gridSelId !== null && gridSelStart !== null && gridAnchor && gridDetail}
  {@const startMs = gridSelStart}
  {@const rect = gridAnchor}
  <!-- Captured at this render, not read back off the module state inside the
       callbacks: `openEdit`/`askDelete` both call `closeGridEvent()` first, so
       by the time they need these values the state they came from is null.
       `endMs` falls back to `startMs` only to satisfy the type — the `{#if}`
       above already proves a block is selected, and `gridSelEnd` is assigned
       and cleared in lockstep with `gridSelStart`. -->
  {@const occurrence = { detail: gridDetail, startMs, endMs: gridSelEnd ?? startMs }}
  {#key gridDetail.id}
  <EventPopover
    detail={overlayDetail(gridDetail, pendingChanges(), startMs)}
    {calendars}
    copies={gridCopies}
    onchoosecopy={(copy) => { void openOccurrence(copy.id, copy.start_ms, copy.end_ms, rect, gridCopies); }}
    anchor={gridAnchor}
    occurrenceStartMs={startMs}
    occurrenceEndMs={occurrence.endMs}
    onclose={closeGridEvent}
    onresponded={refreshAfterResponse}
    onedit={() => openEdit(occurrence, rect)}
    ondelete={() => askDelete(occurrence, rect)}
    onhide={() => hideOccurrence(occurrence)}
    oncopy={() => copyOccurrence(occurrence)}
    ondone={showToast}
    onduplicate={createCalendarId === null ? null : () => duplicateOccurrence(occurrence, rect)}
  />
  {/key}
{/if}

{#if weatherCard && weatherReport && weather?.get(dateKey(weatherCard.dayStartMs))}
  <WeatherPopover
    day={weather.get(dateKey(weatherCard.dayStartMs))!}
    report={weatherReport}
    today={dateKey(weatherCard.dayStartMs) === dateKey(Date.now())}
    anchor={weatherCard.anchor}
    onclose={() => (weatherCard = null)}
  />
{/if}

{#if importPath}
  <ImportPanel
    path={importPath}
    {calendars}
    onclose={() => (importPath = null)}
    onimported={importDone}
  />
{/if}

{#if proposal}
  <ProposalPanel {proposal} onmove={acceptProposal} onclose={() => (proposal = null)} />
{/if}

<Toast news={toast} ondone={() => (toast = null)} />

{#if form}
  <EventForm
    bind:this={formEl}
    anchor={form.anchor}
    initial={form.initial}
    chooseCalendar={form.mode === 'create' && form.chooseCalendar === true}
    onimport={form.mode === 'create' && form.chooseCalendar !== true ? importFromForm : undefined}
    {calendars}
    onsave={saveForm}
    oncancel={() => (form = null)}
    onvaluechange={(v) => (formPreview = previewGhost(v, calendarColor(v.calendarId, calendars)))}
  />
{/if}

{#if pendingDelete}
  <DeleteConfirm
    detail={pendingDelete.occurrence.detail}
    anchor={pendingDelete.anchor}
    onconfirm={runDelete}
    onhide={() => { const { occurrence } = pendingDelete!; pendingDelete = null; void hideOccurrence(occurrence); }}
    oncancel={() => (pendingDelete = null)}
  />
{/if}

<style>
  /* The flex chain every view hangs off, and the whole of this app's opinion
     about height.

     Each of the four views used to size itself with `calc(100vh - <a guess at
     what surrounds it>)` — 150px in three of them, 190px in the ribbon — and
     every guess was too big. Measured at 1920x1080 before this changed: Week
     left 42px of the window unclaimed below its last hour, Month 69px, Year
     79px, and Big Year 123px with no legend on it (~95px with one, which is
     what got reported). The guesses could not have been right for long
     anyway: `Header`'s own height is whatever its buttons and its
     `flex-wrap` come to, and it grows by a whole error banner the moment
     anything fails.

     So nothing here names a chrome height. `main` fills the window, `Header`
     takes what it needs, and the view takes the rest — see each view's own
     `flex: 1` for the other half of it. */
  :global(html), :global(body), :global(#app) { height: 100%; }
  /* `--omarchy-font` is the Omarchy font and its comma when "Use the Omarchy
     font" is on (`font.ts`), and unset otherwise. Its fallback is empty, so
     unset this is exactly the stack it always was; only the family is ever
     prepended, and the rest stays behind it for any glyph it lacks. Text
     and the controls that set `font: inherit` follow it from here. */
  :global(body) { background: var(--calendar-canvas, var(--bg)); color: var(--text); margin: 0;
                  font-family: var(--omarchy-font,) -apple-system, 'SF Pro Text', Inter, system-ui, sans-serif; }

  /* `border-box` is load-bearing: without it the 28px of vertical padding
     lands *outside* the 100%, and the window scrolls by exactly that much.
     28px is still what this costs vertically — `Header` carries the top 14 as
     its own `padding-top` rather than taking it from here.

     That move is layout-neutral by construction and not cosmetic. With
     `titleBarStyle: "Overlay"` the webview reaches the top edge of the window,
     and a drag region only covers its own box: 14px of `main`'s padding above
     the header left the strip a macOS user reaches for first doing nothing at
     all. Inside `Header` the same 14px is part of an element that *is* a drag
     region. Nothing moves — the header's content still starts at y=14, its
     `margin-bottom` still puts a view at y=49, and `APP_CHROME_PX` is still
     63 (0 + 37 + 12 + 14 rather than 14 + 23 + 12 + 14); `app.spec.ts`'s "a
     standalone view gets the same box the app gives it" is what proves that
     rather than this comment.

     The horizontal 16 stays here, because it is the gutter every *view* is
     drawn to and not just the header's. */
  main { padding: 0 16px 14px; box-sizing: border-box; height: 100%;
         display: flex; flex-direction: column; }
  /* The sidebar and the view side by side. `min-height: 0` on both so the
     view keeps sizing itself off the window the way it did when it was
     `main`'s own child, rather than off its content. */
  /* Not `.body`: `WeekGrid`'s own scroller already owns that name, and a
     spec measuring one would find two. */
  .workspace { flex: 1; display: flex; min-height: 0; gap: 12px; }
  .view { flex: 1; display: flex; flex-direction: column; min-width: 0; min-height: 0; }
  /* The Month/Year pager wrapping the grid, so the grid's own `flex: 1` still
     resolves against a full-height column, and so the page snap has one element
     to animate. It is the same height as `.view` minus nothing — the wrapper
     adds no chrome. */
  .pager { flex: 1; display: flex; flex-direction: column; min-height: 0; }
  .kbd-status { position: absolute; width: 1px; height: 1px; padding: 0; margin: -1px;
                overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
</style>
