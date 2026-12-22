<!-- ui/src/lib/WeekGrid.svelte -->
<script lang="ts">
  import { pendingResponse } from './responses.svelte';
  import { pendingChanges, closeWhenEditClears } from './pending.svelte';
  import { isUnsaved, overlayDetail } from './pendingview';
  import { visibleHours } from "./visiblehours.svelte";
  import { hideWeekends } from './hideweekends.svelte';
  import { clockFormat } from './clock.svelte';
  import { gutterWidth, secondZone } from './secondzone.svelte';
  import { NOW_VIEWPORT_FRACTION } from './filmstrip';
  import { zoneName } from './zonename.svelte';
  import { temperatureUnit } from './tempunit.svelte';
  import { formatTemp } from './temperature';
  import WeatherGlyph from './WeatherGlyph.svelte';
  import { dateKey, type DayWeather } from './weather';
  import type { TaskChip, WeekTasks } from './taskchips';
  import PriorityMarks from './PriorityMarks.svelte';
  import { carried, registerTaskLanding, taskLanding, type TaskLanding } from './taskdrag.svelte';
  import { layOutDay } from './daylayout';
  import { formatClock, gutterLabel, zoneAbbrev, zoneGutterLabel } from './timefmt';
  import { tick, untrack } from 'svelte';
  import { HOUR_PX_DEFAULT, hourPxAfterPinch, hourPxAfterWheel, hourPxFitting, hourPxStepped, scrollTopKeeping } from './zoom';
  import { onPinch, type Pinch } from './pinch';
  import {
    BAND_ROWS, FLING_MIN_V, PAGE_FLICK_PX_PER_MS, STRONG_SWIPE_MIN_PX, STRONG_SWIPE_PX_PER_MS, TOUCH_LIFT_WHEEL_MS,
    NO_DECAY, RESIST_PX_PER_MS, decayStep, filterWeekends, momentumBegun, momentumTail, packBandLanes,
    pageTarget, panCommit, resist,
    settleTarget, skipWeekendStart, sliceWeek, springAt, springPlan, velocityOf, visibleIndex, type PanSample,
  } from './weekwindow';
  import type { DayColumn, Lane, Placed, WeekPayload, UiEvent } from './api';
  import { calendarInk, type Calendar } from './calendars';
  import { containsPlacement } from './combined';
  import type { Rect } from './position';
  import EventBlock from './EventBlock.svelte';
  import AllDayBand from './AllDayBand.svelte';
  import EventPopover from './EventPopover.svelte';
  import { getEventDetail, refreshEvent, type EventDetail, type Occurrence } from './eventdetail';
  import {
    RESIZE_EDGE_PX, SNAP_MS, beganDrag, colsMoved, edgeAt, hasResizeEdges, spanForMove,
    spanForResize, sweepAsk,
  } from './drag';
  import { cursorNamesEvent, type KeyboardCursor } from './keyboardnav';
  import { dateOf } from './eventform';

  let { week, calendars = [], weather = null, weatherStale = false, onweather = null, tasks = null, ontaskmove = null, ontaskdue = null, ontasktoggle = null, formPreview = null, createColor = null, revealNowRequest = 0, keyboardCursor = null, onpan = null, panAlign = null, hourPx = $bindable(HOUR_PX_DEFAULT), visibleStartMs = null, visibleDays = null, onerror = null, oncreate, oncreateallday, onedit, ondelete, onhide, oncopy, onduplicate, onmove, ondraftmove = null, onresponded }: {
    /** Padded since 2026-09-03: `visibleDays` from `visibleStartMs` are what
     *  is on screen, and the days either side are the track's to slide into
     *  under a finger (`weekwindow.ts`). Both null — a standalone mount, a
     *  stub — shows the whole payload, which is what every payload used to
     *  be. */
    week: WeekPayload;
    visibleStartMs?: number | null;
    visibleDays?: number | null;
    /** How tall an hour is (2026-09-03). Bound, because both ends write it:
     *  the grid, from a pinch or Ctrl+scroll over itself, and `App`, from the
     *  keys and the stored preference. `zoom.ts` owns the arithmetic and the
     *  range; this grid only ever asks it. */
    hourPx?: number;
    /** A horizontal wheel/trackpad gesture asking the window to slide by
     *  whole days — positive is forward. Optional: a grid without it (a
     *  future embedding) simply keeps the wheel native. */
    onpan?: ((days: number) => void) | null;
    /** The window's slide off its alignment, in days (`App`'s
     *  `weekPanDays`), when the view has a fixed first day to align to; `null`
     *  in a rolling week or Day view. With it a strong swipe lands on a whole
     *  aligned week (`settleTarget`'s `align`). */
    panAlign?: number | null;
    /** The forecast by ISO date (`weather.ts`), or null for none — off, not
     *  yet fetched, or failed all look the same here: a header with no sky,
     *  which is what this header looked like for its whole life until now. */
    weather?: Map<string, DayWeather> | null;
    /** Whether the forecast behind `weather` is old enough to warn about
     *  (`weather.ts`'s `freshness`). The glyph fades and says so, so a
     *  stale sky is noticed without opening a card. */
    weatherStale?: boolean;
    /** Tasks due in this week, by the ISO date they fall on (`weather.ts`'s
     *  `dateKey`) and by where they are drawn — `taskChips` decides which
     *  go in the row and which at their hour. A row with nothing in it is
     *  not drawn at all: a strip of chrome for a week with nothing due is
     *  the cost Option B was warned about, and it is avoidable. */
    tasks?: WeekTasks | null;
    /** A task chip was dragged to another day: its id and that day's start.
     *  The grid decides which column, never what a due date becomes — the
     *  hour and the all-day flag are the caller's to keep. */
    ontaskmove?: ((id: number, dayStartMs: number) => void) | null;
    /** A task drawn at its hour was dragged to another time: its id and the
     *  instant it now lands on, snapped the way an event's move is. */
    ontaskdue?: ((id: number, dueMs: number) => void) | null;
    /** A task's checkbox was ticked. Awaited: the box stays disabled until
     *  the write answers, and unticks again if the task is still open. */
    ontasktoggle?: ((id: number, done: boolean) => void | Promise<void>) | null;
    /** The sky in a day header was clicked: that day's start and the
     *  glyph's own rect, for App to open the weather card over. Optional —
     *  a grid without it keeps the glyph as the label it always was. */
    onweather?: ((dayStartMs: number, anchor: import('./position').Rect) => void) | null;
    /** The span the open event form currently describes, drawn as a dashed
     *  ghost so the user watches the event land while typing its times —
     *  create and edit alike. Null draws nothing. */
    formPreview?: import('./eventform').FormGhost | null;
    /** The open form's draft was dragged or resized to this span. Fired
     *  continuously through the gesture, not once at the end: the ghost is
     *  drawn from `formPreview`, which comes back from the form, so the
     *  draft follows the pointer only because each move round-trips. Null
     *  leaves the ghost inert, which is what it was before it could be
     *  grabbed at all. */
    ondraftmove?: ((span: { startMs: number; endMs: number }) => void) | null;
    /** The colour a create started here would land in — the calendar the form
     *  will open pre-set to. The sweep wears it so the gesture and the draft
     *  it becomes are the same colour as well as the same shape: releasing
     *  the button must change the ribbon's dress, not its identity. Null
     *  falls back to `--accent`, which is also what an unwritable-to app
     *  (no calendar a create can land on) draws. */
    createColor?: string | null;
    /** Incremented by App for every explicit Today action, including when the
     *  anchor already names today and therefore no payload navigation occurs. */
    revealNowRequest?: number;
    keyboardCursor?: KeyboardCursor | null;
    /** A sweep that crossed day columns: an all-day span, first day to last
     *  inclusive. Separate from `oncreate` rather than a flag on it — the two
     *  ends here are *days*, and a caller reading a wall clock off them would
     *  be reading something that was never there. */
    oncreateallday: (firstDayMs: number, lastDayMs: number, rect: Rect) => void;
    /** A click on empty space in a day column, at the half hour it landed in,
     *  or a **sweep** across it, which names an `endMs` as well.
     *  `rect` is the anchor to put the form beside — the column at the height
     *  of the click, so the form appears next to where the user pointed.
     *
     *  One callback for both, deliberately: a sweep and a click ask for the
     *  same thing — the event form, opened on a time — and differ only in
     *  whether the grid knows how long. A second prop would be a second way to
     *  create an event, and this grid still creates none of them itself. */
    oncreate: (startMs: number, rect: Rect, endMs?: number) => void;
    /** Edit was clicked in this grid's own popover. The `Occurrence` carries
     *  the *clicked block's* own `start_ms`/`end_ms` alongside the detail —
     *  never `detail.start_ms`, which for a series is the master's DTSTART.
     *  See `eventdetail.ts`'s `updateEvent`. */
    onedit: (occurrence: Occurrence, rect: Rect) => void;
    /** Delete was clicked there, carrying the same `Occurrence` for the same
     *  reason. Nothing is deleted by this: the caller confirms first. */
    ondelete: (occurrence: Occurrence, rect: Rect) => void;
    /** The popover's Hide, relayed the way Delete is: the caller hides and
     *  reloads (see `EventPopover`'s `onhide`). */
    onhide: (occurrence: Occurrence, rect: Rect) => void;
    /** Ctrl+C landed in that popover: `App` should hold this occurrence as
     *  what Ctrl+V pastes. Not through `relay` — a copy leaves the popover
     *  open, the way every selection survives being copied. */
    oncopy: (occurrence: Occurrence) => void;
    calendars?: Calendar[];
    onduplicate: ((occurrence: Occurrence, rect: Rect) => void) | null;
    /** A completed drag, handed up rather than written here: the grid decides
     *  *which occurrence* moved and *where to*, and `App` owns every write —
     *  the same split `oncreate`/`onedit`/`ondelete` already use. `WeekGrid`
     *  contains no `invoke`, and that is a property worth keeping. */
    onmove: (event: UiEvent, span: { startMs: number; endMs: number }) => void;
    /** A click that could not be answered — the event's detail would not
     *  load. Handed up because `App` owns the one error line the window
     *  has; the grid has nowhere of its own to say it. */
    onerror?: ((message: string) => void) | null;
    /** Told after a successful RSVP, so `App` reloads the payload. The
     *  `responseOverrides` restyle below is display only: the struck block
     *  still carries the master's row id, and reopening it fetched the
     *  master's own answer — eternally the old one — until a reload swapped
     *  the exception row in (seen live, 2026-08-11: decline, reopen, "Yes"). */
    onresponded?: () => void;
  } = $props();

  // Day view shows the single day `App` asked for, whichever weekday that
  // is — hiding weekends is about not walking through one, never about
  // refusing a day reached on purpose (a search hit, a reminder, a Month
  // click, Today on a Saturday). So neither derivation below runs for it:
  // `visibleDays` is the one signal `App` always hands down for this, 1 and
  // only 1 for Day view.
  const isDayView = $derived(visibleDays === 1);

  // `week` with Saturday and Sunday columns dropped, when the setting asks
  // for it. Every derivation below reads this instead of `week` itself, so
  // the drag/resize/keyboard-nav arithmetic they do by column index keeps
  // working against a contiguous array — it is just a shorter one.
  const filteredWeek = $derived(hideWeekends() && !isDayView ? filterWeekends(week) : week);
  // The anchor `App` handed down, moved off a weekend onto the weekday after
  // it — `week` itself, not `filteredWeek`, so the walk can see the very
  // days that were dropped. A fixed Saturday week-start, or a window whose
  // math otherwise lands the anchor there, would else ask `visibleIndex` for
  // a day this payload no longer has at all.
  const effectiveVisibleStartMs = $derived(
    hideWeekends() && !isDayView && visibleStartMs != null
      ? skipWeekendStart(week.days, visibleStartMs) : visibleStartMs
  );

  // The calendar window `App` actually asked for — `visibleDays` real days
  // starting at the (possibly skipped-forward) anchor — read off `week`,
  // never `filteredWeek`: hiding weekends changes which of these days draw
  // a column, never how many calendar days the window spans. A fixed week
  // is still seven days long; two of them just stop being Saturday and
  // Sunday's business to draw.
  const rawVis = $derived(visibleIndex(week.days, effectiveVisibleStartMs ?? week.days[0]?.start_ms ?? 0));
  const rawVisStart = $derived(Math.max(rawVis, 0));
  const rawVisible = $derived(rawVis < 0 ? week.days.length : (visibleDays ?? week.days.length));

  // The window: how many days are on screen, where they start in the
  // payload, and the payload as if only they had been fetched. Everything
  // about *what is on screen* — today, the ruler's reference day, the
  // opening scroll — reads `visibleWeek`; only the track below ever draws
  // the padding.
  const vis = $derived(visibleIndex(filteredWeek.days, effectiveVisibleStartMs ?? filteredWeek.days[0]?.start_ms ?? 0));
  // A payload without the window — see `visibleIndex` — is shown whole.
  // Otherwise: `rawVisible` calendar days unless weekends are hidden, in
  // which case only however many of them are not Saturday or Sunday — a
  // fixed week always loses exactly two; a rolling one loses however many
  // the stretch from today happens to cross.
  const visible = $derived.by(() => {
    if (vis < 0) return filteredWeek.days.length;
    // Day view always draws exactly the one day it was asked for — counting
    // only its weekdays would draw nothing at all for one that falls on a
    // Saturday or Sunday on purpose.
    if (!hideWeekends() || isDayView) return rawVisible;
    return week.days.slice(rawVisStart, rawVisStart + rawVisible).filter((d) => {
      const day = new Date(d.start_ms).getDay();
      return day !== 0 && day !== 6;
    }).length;
  });
  const visStart = $derived(Math.max(vis, 0));
  /** Whether the band shows every row or folds the rest behind "+N more".
   *  Sticky across navigation on purpose: a week with nothing hidden draws
   *  the rows it needs either way, so leaving it open costs nothing and
   *  closing it on every step would fight the user who opened it. */
  let bandExpanded = $state(false);
  const bandRows = $derived(bandExpanded ? Infinity : BAND_ROWS);
  const visibleWeek = $derived(sliceWeek(filteredWeek, visStart, visible, bandRows));

  /** The hours drawn: the visible ones, or with those fitted to the pane,
   *  the whole day around them. */
  const drawnHours = $derived(visibleHours().fit ? { start: 0, end: 24 } : visibleHours());
  /** The pane's height, which fitted hours share: watched only while they
   *  are fitted, so the plain grid carries no observer it does not need. */
  let bodyHeight = $state(0);
  $effect(() => {
    const el = bodyEl;
    if (!visibleHours().fit || !el) return;
    const ro = new ResizeObserver(() => { bodyHeight = el.clientHeight; });
    ro.observe(el);
    return () => ro.disconnect();
  });
  /** A zoom over fitted hours, or `null` while they are as fitted. Never
   *  stored, so the grid opens fitted every time; `fitAgain` clears it. */
  let fitHourPx: number | null = $state(null);
  /** How tall an hour draws: the zoom's, or with the visible hours fitted,
   *  the pane less `.body`'s headroom for the first label, shared among
   *  them. Never written to `hourPx`: that is the stored zoom, and it stays
   *  what it was for the day the switch goes off. */
  const drawnPx = $derived.by(() => {
    if (!visibleHours().fit) return hourPx;
    if (fitHourPx !== null) return fitHourPx;
    const headroom = bodyEl ? parseFloat(getComputedStyle(bodyEl).paddingTop) || 0 : 0;
    return hourPxFitting(bodyHeight - headroom, visibleHours().end - visibleHours().start);
  });
  // Every hour, not every second one: a rule at 10:00 with nothing at 11:00
  // makes a meeting's edge unplaceable by eye.
  const HOURS = $derived(Array.from({ length: drawnHours.end - drawnHours.start }, (_, i) => i + drawnHours.start));
  const visibleHeight = $derived(Math.round(drawnPx) * (drawnHours.end - drawnHours.start));
  const DOW = ['SUN', 'MON', 'TUE', 'WED', 'THU', 'FRI', 'SAT'];
  // Named from the day's own date, not its position in the week — the same
  // rule works for a 7-column week and a 1-column day.
  const dayName = (ms: number) => DOW[new Date(ms).getDay()];

  // Where wall-clock hour `h` falls in a column, as a fraction of that column's
  // *true* span. Both halves matter on a DST day: the span is 23 or 25 hours,
  // and the elapsed time to 09:00 is not 9 hours if the clocks moved overnight.
  // Reading the hour back off a Date gets both right, in the same zone the
  // events were laid out in. Rust computes the geometry against these same
  // boundaries, so blocks and rules cannot drift apart.
  const hourFrac = (day: { start_ms: number; end_ms: number }, h: number) => {
    const d = new Date(day.start_ms);
    d.setHours(h, 0, 0, 0);
    return (d.getTime() - day.start_ms) / (day.end_ms - day.start_ms);
  };

  function crop(day: { start_ms: number; end_ms: number }) {
    const start = hourFrac(day, drawnHours.start), end = hourFrac(day, drawnHours.end);
    return end > start ? { start, span: end - start } : { start: 0, span: 1 };
  }
  /** Whether the draft's ghost in `day` is tall enough to carry resize
   *  grips — `edgeAt`'s own rule, in the ghost's own pixels. Below it a
   *  press anywhere on the ghost moves it, so a resize cursor there would
   *  promise a gesture `startDraftDrag` refuses. */
  function ghostHasGrips(day: { start_ms: number; end_ms: number }): boolean {
    if (formPreview?.kind !== 'timed') return false;
    const s = Math.max(formPreview.startMs, day.start_ms);
    const e = Math.min(formPreview.endMs, day.end_ms);
    if (e <= s) return false;
    const columnHeight = visibleHeight / crop(day).span;
    return hasResizeEdges(((e - s) / (day.end_ms - day.start_ms)) * columnHeight);
  }

  function columnStyle(day: { start_ms: number; end_ms: number }) {
    const range = crop(day), height = visibleHeight / range.span;
    return `height:${height}px;min-height:0;top:${-range.start * height}px`;
  }
  // The gutter labels are shared by all seven columns, so they use the first
  // ordinary-length day; a DST day's own rules still come from its own span.
  const gutterDay = $derived(
    visibleWeek.days.find((d) => d.end_ms - d.start_ms === 86_400_000) ?? visibleWeek.days[0]
  );

  // The instant a primary hour line marks — `hourFrac`'s own Date, kept as
  // milliseconds, so the second zone's label describes exactly the rule it
  // sits beside (and lands on `:30` where the zones are half an hour apart,
  // which is the honest reading, not a rounding error).
  const hourMs = (day: { start_ms: number }, h: number) => {
    const d = new Date(day.start_ms);
    d.setHours(h, 0, 0, 0);
    return d.getTime();
  };

  // The zone this grid is laid out in — the process's own, which is the
  // display zone when one is set. Named only when a second clock appears:
  // one clock needs no label, two clocks unlabelled are a guessing game.
  // Taken from the backend rather than `Intl`, so the lane and the header
  // cannot spell the same zone two ways (`zonename.svelte.ts`, #140).
  const primaryZone = $derived(zoneName());

  // Current-time line, recomputed each minute. Held as an instant and divided by
  // the column it lands in, rather than assuming a 1440-minute day.
  //
  // The focus listener is the suspend story: a laptop that sleeps past
  // midnight wakes with the interval up to a minute out, and the first thing
  // the user does is focus the window — snapping the clock then is what
  // makes "today" already right when they look.
  let nowMs = $state(Date.now());
  $effect(() => {
    const id = setInterval(() => { nowMs = Date.now(); }, 60_000);
    const snap = () => { nowMs = Date.now(); };
    window.addEventListener('focus', snap);
    return () => { clearInterval(id); window.removeEventListener('focus', snap); };
  });

  // **Derived from the ticking clock, never computed once.** This was a
  // plain `const` evaluated at mount, and an app left running overnight —
  // or through a suspend — kept yesterday ringed as today while the
  // current-time line, whose column is chosen by this value, ran off the
  // bottom of yesterday and vanished (seen live, 2026-08-19, after a night
  // of sleep with the app open).
  const todayStart = $derived.by(() => {
    const d = new Date(nowMs);
    d.setHours(0, 0, 0, 0);
    return d.getTime();
  });

  // Opening at midnight puts the working day off-screen. Preserve the existing
  // once-on-mount placement at one third of the viewport; weeks without today
  // open at 08:00. An explicit Today request instead puts now at 45%, and
  // repeats even when the anchor was already today—which is why it cannot be
  // inferred from a `week` prop change.
  //
  // Deliberately once, not on every week change: navigating away and back should
  // keep where you were looking, which is what every desktop calendar does.
  let bodyEl: HTMLDivElement | undefined = $state();
  let hasScrolled = false;

  // ---- Zoom: the one absolute number, and keeping the pointer's instant put.
  /** The height the columns currently draw at. Compared against `drawnPx` in
   *  the effect below to tell a change apart from a re-run. */
  let appliedPx = hourPx;
  /** Where the next change should hold still, in pixels below the body's
   *  top edge: the pointer, for a wheel or a pinch. `null` — a key, or the
   *  stored preference arriving — holds the middle of the pane. */
  let zoomAnchorY: number | null = null;
  /** The height when the pinch began; its cumulative scale applies to this. */
  let pinchStartPx = 0;

  /** Rescale the scroll so the instant under the anchor stays under it.
   *  `$effect.pre`, because `scrollTop` has to be read *before* the columns
   *  change height — afterwards a zoom-out may already have clamped it. The
   *  write waits for the DOM, since until then the taller column does not
   *  exist to scroll into. */
  $effect.pre(() => {
    const target = drawnPx;
    if (target === appliedPx) return;
    const el = bodyEl;
    if (!el) { appliedPx = target; return; }
    // Fitted hours change height with the window, and the top edge is where
    // they start: holding it keeps the chosen hours filling the pane, and a
    // key's step over them keeps the first of them where it is.
    const anchorY = zoomAnchorY ?? (visibleHours().fit ? 0 : el.clientHeight / 2);
    const next = scrollTopKeeping(el.scrollTop, anchorY, appliedPx, target);
    appliedPx = target;
    zoomAnchorY = null;
    tick().then(() => { el.scrollTop = next; });
  });

  /** A pinch over the grid. Anywhere else in the window — the Linux event
   *  is app-wide — is not this grid's to answer. Above the body counts: the
   *  day headers are the grid too, and a pinch that starts on a date and
   *  drifts is one gesture. */
  function handlePinch(p: Pinch) {
    if (!bodyEl) return;
    const r = bodyEl.getBoundingClientRect();
    if (p.clientX < r.left || p.clientX > r.right || p.clientY > r.bottom) return;
    if (p.phase === 'begin') { pinchStartPx = drawnPx; return; }
    if (p.phase === 'end') { pinchStartPx = 0; return; }
    // An update with no begin — the gesture began off the grid and drifted
    // on — takes the current height as its start, undoing the scale it has
    // already accumulated, so it continues from here rather than jumping.
    if (!pinchStartPx) pinchStartPx = drawnPx / p.scale;
    zoomAnchorY = Math.max(0, p.clientY - r.top);
    zoomTo(hourPxAfterPinch(pinchStartPx, p.scale));
  }

  /** Where a gesture's height goes: over fitted hours it is theirs for the
   *  session, otherwise it is the stored zoom. */
  function zoomTo(px: number) {
    if (visibleHours().fit) fitHourPx = px;
    else hourPx = px;
  }

  $effect(() => {
    if (!bodyEl) return;
    return onPinch(bodyEl, handlePinch);
  });

  // ---- Sideways: the track under the finger.
  /** The finger's travel in columns, positive when the content has moved
   *  right; the fraction of a column the track is currently offset by. Whole
   *  columns are handed up as a shift of the window the moment they are
   *  crossed (`panCommit`), and the offset compensates in the same flush, so
   *  the day under the finger never moves — the window's start moves
   *  through the padding instead, and the payload for the new window
   *  arrives underneath whenever it does. */
  let panDays = $state(0);
  /** While a swipe is in progress or settling, the track draws every day the
   *  payload holds, padding included, so there is something to slide into.
   *  At rest it draws the window alone, which is exactly the DOM it drew
   *  before the payload was padded. */
  let panActive = $state(false);
  let panLull: ReturnType<typeof setTimeout> | undefined;
  let snapRaf = 0;
  /** A column's width, measured once when a gesture begins. Measuring on
   *  every wheel event forced a layout per event on top of the one the
   *  move itself cost — the lag (2026-09-03). */
  let panColWidth = 0;
  /** The last wheel events, for the speed at lift. Timed by each event's
   *  own `timeStamp`, when the input happened, not by when this handler got
   *  to run: under load (a balanced power profile, 2026-09-15) the events
   *  are handled in bursts, and handler time made a steady swipe look
   *  jerky, so the strong/gentle call and the glide came out random. */
  let panSamples: PanSample[] = [];
  /** Travel gathered from a gesture's wheel events, applied once per frame
   *  (`flushPan`) however many arrive in it; a touchpad sends about two a
   *  frame. The gesture's first event applies at once, so a lone event
   *  moves the track immediately. */
  let panPending = 0;
  let panFrame = 0;
  /** Columns handed up since the gesture began, in pan units. With `panDays`
   *  it is the gesture's whole travel, which is what the settle is decided
   *  on: `panDays` alone forgets every column already crossed. */
  let panHanded = 0;
  /** Whether the settle's spring is running, so a wheel that arrives during
   *  it starts a new gesture from where the track is rather than extending
   *  the one that already ended. */
  let panSettling = false;
  /** Finger travel to column travel on a touchpad. One to one made a week the
   *  whole width of a touchpad, since a wheel's pixels are the finger's; at
   *  two, a week is a comfortable swipe and a day still lands where you
   *  meant. Tuned by feel on the omarchy box, 2026-09-03. A finger on the
   *  screen itself is one to one (`panTouch`): the day under it stays under it. */
  const PAN_GAIN = 2;
  /** A wheel this long unheard is the fingers lifting: WebKit reports no
   *  gesture phases on a DOM wheel event, so on a touchpad the pause is the
   *  only signal. Momentum on macOS keeps the events coming and so keeps the
   *  track moving, which is what a scroll view would do. A touchscreen says
   *  so directly (`endTouchPan`) and never waits for this. */
  const PAN_LULL_MS = 120;
  /** A Mac, whose touchpad deltas come accelerated and carry a fast flick
   *  past the page it lands on (`RESIST_PX_PER_MS`). Linux's do not. */
  const ACCELERATED_WHEEL = typeof navigator !== 'undefined' && /Mac/.test(navigator.platform);

  /** The gesture under way is a finger on the screen, not a touchpad: set by
   *  the press that began it, which a touchpad swipe never makes. */
  let panTouch = false;
  /** `panAlign` as it stood when the gesture began: the strong swipe's one
   *  week is counted from the week on screen then, not from wherever the
   *  momentum has carried the slide by the time it settles. */
  let panAlignStart: number | undefined;
  /** The run of shrinking wheel events the gesture is in (`decayStep`): five
   *  of them at a strong swipe's speed are a Mac's momentum, and the swipe is
   *  decided there, while its speed is still the hand's. */
  let panDecay = NO_DECAY;
  /** The momentum still arriving after a swipe was decided on it: swallowed,
   *  so it neither drags the settle on nor starts a gesture of its own. */
  let panTail: { sign: number; abs: number; at: number } | null = null;
  /** The fastest the gesture went since its current run of shrinking events
   *  began: the hand's speed as it lifted, which is what a strong swipe is
   *  judged on everywhere else. Read at the moment momentum is recognised,
   *  five events later, the speed has already lost a little to the decay. */
  let panRunPeakV = 0;
  /** When the last finger left the screen. See `wheelPan` for the wheel
   *  event WebKitGTK sends right after, which is not movement. */
  let touchLiftAt = -Infinity;

  /** Any column's width — they are all one width, and the track is sized
   *  from the visible count, so this is the pane's width over `visible`. */
  function colWidth(): number {
    const col = bodyEl?.querySelector('.col');
    return col ? col.getBoundingClientRect().width : 0;
  }

  /** Whether a finger is on the screen now. A gesture is a touch gesture if
   *  one is when it begins; a touchpad swipe never presses anything, so a
   *  finger that tapped earlier cannot make the touchpad one to one. */
  let touchDown = false;

  /** A press on either grid root, seen before anything inside handles it. */
  function notePress(e: PointerEvent) {
    if (e.pointerType === 'touch') touchDown = true;
  }

  /** The finger left the screen. If it was sliding the track, that is the
   *  end of the gesture, now rather than a lull later. */
  function endTouchPan(e: PointerEvent) {
    if (e.pointerType !== 'touch') return;
    touchDown = false;
    touchLiftAt = Number.isFinite(e.timeStamp) && e.timeStamp > 0 ? e.timeStamp : performance.now();
    if (panActive && !panSettling) {
      clearTimeout(panLull);
      settlePan();
    }
  }

  /** The fingers lifted. One spring from where the track is to the column it
   *  should rest on (`settleTarget`), carrying the speed they left with, and
   *  whole days handed up as their columns pass. `lift` is the hand's speed
   *  when it is known better than the last events say: momentum's first
   *  frames have already slowed (`panRunPeakV`). */
  function settlePan(lift?: number) {
    clearTimeout(panLull);
    flushPan();
    if (panColWidth <= 0) {
      panDays = 0;
      panActive = false;
      return;
    }
    const x = panHanded + panDays;
    const now = velocityOf(panSamples);
    const v = lift !== undefined && Math.abs(lift) > Math.abs(now) ? Math.sign(now) * Math.abs(lift) : now;
    panSamples = [];
    // A strong swipe is the ‹ / › step, a page of `visible` days; Day view
    // under a finger pages on every flick (#127). The strong thresholds are
    // speeds of the hand, so they go through the gain and the column width
    // here rather than being counted in days. See `settleTarget`.
    const pager = panTouch && visible === 1;
    const perPx = (panTouch ? 1 : PAN_GAIN) / panColWidth;
    const target = settleTarget(x, v, {
      page: visible,
      pager,
      minV: pager ? PAGE_FLICK_PX_PER_MS / panColWidth : FLING_MIN_V,
      strongV: STRONG_SWIPE_PX_PER_MS * perPx,
      strongX: STRONG_SWIPE_MIN_PX * perPx,
      align: panAlignStart,
    });
    const plan = springPlan(x, target, v);
    const started = performance.now();
    panSettling = true;
    const step = (t: number) => {
      const s = springAt(plan, Math.max(0, t - started));
      const { shift, rest } = panCommit(s.x - panHanded);
      if (shift !== 0) {
        panHanded -= shift;
        onpan?.(shift);
      }
      panDays = rest;
      if (!s.done) {
        snapRaf = requestAnimationFrame(step);
        return;
      }
      panDays = 0;
      panHanded = 0;
      panSettling = false;
      panActive = false;
    };
    snapRaf = requestAnimationFrame(step);
  }

  /** Whether the gesture, as it stands, is a strong swipe: the same speed
   *  and travel `settlePan` asks of it, in the hand's pixels. */
  function strongAt(speed: number): boolean {
    if (panColWidth <= 0) return false;
    const perPx = (panTouch ? 1 : PAN_GAIN) / panColWidth;
    return speed >= STRONG_SWIPE_PX_PER_MS * perPx
      && Math.abs(panHanded + panDays + panPending) >= STRONG_SWIPE_MIN_PX * perPx;
  }

  /** Moves the track by `days` of travel, handing up whole columns as they
   *  are crossed. Both in one flush: the window moves a day and the track
   *  moves back a column, and the day under the finger stays where it is. */
  function movePan(days: number) {
    panDays += days;
    const { shift, rest } = panCommit(panDays);
    if (shift !== 0) {
      panDays = rest;
      panHanded -= shift;
      onpan?.(shift);
    }
  }

  /** The frame's gathered travel, applied once. */
  function flushPan() {
    cancelAnimationFrame(panFrame);
    panFrame = 0;
    if (panPending === 0) return;
    const days = panPending;
    panPending = 0;
    movePan(days);
  }

  /** When an input event happened, on `performance.now()`'s clock. A
   *  timestamp that is missing, zero or older than the last sample (an engine
   *  that does not carry the platform's time) falls back to now. */
  function eventTime(e: Event): number {
    const t = e.timeStamp;
    const last = panSamples[panSamples.length - 1]?.t ?? -Infinity;
    return Number.isFinite(t) && t > 0 && t >= last && t <= performance.now() + 1 ? t : performance.now();
  }

  /** A sideways swipe has begun, so whatever a press inside the grid had
   *  started is not what the hand meant. Without this, a finger swiping
   *  across the grid swept out a new all-day event and opened its form, and
   *  one starting on an event dragged the event (found 2026-09-15 with a
   *  virtual touchscreen). Each ends the way Escape ends it: nothing written,
   *  and the click the release would dispatch swallowed. */
  function cancelPressGestures() {
    if (drag) {
      draggedNotClicked = true;
      endDrag();
    }
    if (sweep) {
      draggedNotClicked = true;
      endSweep();
    }
    if (taskDrag) endTaskDrag(false);
    if (pinDrag) endPinDrag(false);
    if (draftDrag) {
      const origin = draftDrag.origin;
      endDraftDrag();
      ondraftmove?.(origin);
    }
  }
  let handledRevealNowRequest: number | null = null;
  const INITIAL_VIEWPORT_FRACTION = 1 / 3;

  $effect(() => {
    if (!bodyEl || visibleWeek.days.length === 0) return;
    const el = bodyEl;
    const now = Date.now();
    // Among the days on screen: today in the padding is not a reason to
    // open next week at the current hour.
    const today = visibleWeek.days.find((d) => now >= d.start_ms && now < d.end_ms);
    if (handledRevealNowRequest === null) handledRevealNowRequest = revealNowRequest;
    const revealRequested = revealNowRequest !== handledRevealNowRequest;

    // When Today also navigated from another period, its request reaches this
    // component before the new payload can. Leave it pending until the payload
    // containing now arrives; handling it against the old week would scroll an
    // unrelated 08:00 into view and consume the user's request.
    if (revealRequested && !today) return;
    if (!revealRequested && hasScrolled) return;

    const fullFrac = today
      ? (now - today.start_ms) / (today.end_ms - today.start_ms)
      : hourFrac(gutterDay, 8);
    const range = crop(today ?? gutterDay);
    const frac = (fullFrac - range.start) / range.span;
    hasScrolled = true;
    if (revealRequested) handledRevealNowRequest = revealNowRequest;
    // After layout: scrollHeight is meaningless until the columns have height.
    requestAnimationFrame(() => {
      // Fitted hours are the view itself: they open at the top, and Today
      // puts them back there rather than centring now.
      if (visibleHours().fit) { el.scrollTop = fittedTop(); return; }
      const viewportFraction = revealRequested
        ? NOW_VIEWPORT_FRACTION
        : INITIAL_VIEWPORT_FRACTION;
      el.scrollTop = Math.max(
        0,
        frac * el.scrollHeight - el.clientHeight * viewportFraction,
      );
    });
  });

  /** With the visible hours fitted: the scroll that puts the first of them
   *  where hour 0 sits unscrolled, its label in the same headroom. Before the
   *  first payload there is no day to measure, and the top is the top. */
  const fittedTop = () => gutterDay ? hourFrac(gutterDay, visibleHours().start) * visibleHeight : 0;

  /** The hours as fitted again, the first of them at the top: Ctrl+0 and a
   *  reopened window, from `App`. */
  export function fitAgain() {
    fitHourPx = null;
    const el = bodyEl;
    if (el) requestAnimationFrame(() => { el.scrollTop = fittedTop(); });
  }

  /** Ctrl+= / Ctrl+- over fitted hours, from `App`: a step from the height
   *  drawn, the fitted one at first. */
  export function zoomFitted(dir: 1 | -1) {
    fitHourPx = hourPxStepped(drawnPx, dir);
  }

  // Turning the switch on, or changing the hours under it, places them as
  // opening does. Not on a change of week: like every other placement here,
  // navigating keeps where you were looking.
  $effect(() => {
    const { fit } = visibleHours();
    if (fit && bodyEl) fitAgain();
  });

  // The open popover. `selectedId`/`selectedStartMs` name the *UiEvent block
  // that was clicked* — every expanded occurrence of a recurring master
  // shares that master's store row id, so only the block's own `start_ms`
  // says which occurrence was actually clicked, and `respondToEvent` needs
  // exactly that value (see eventdetail.ts).
  //
  // A pair of primitives, not the `UiEvent` object itself: reassigning an
  // object into a `$state` variable proxies it, and a later `===`/`!==`
  // against the original (unproxied, or differently-proxied) reference can
  // then read as unequal even for "the same" event — Svelte's own
  // `state_proxy_equality_mismatch` warning exists exactly for this
  // mistake. `id` + `start_ms` are plain numbers; equality between two
  // reads of a number never depends on which proxy either passed through.
  let selectedId = $state<number | null>(null);
  let selectedStartMs = $state<number | null>(null);
  // Carried for the same reason `selectedStartMs` is, one step further: the
  // event form needs the clicked occurrence's whole span, and deriving its end
  // from the master's duration is wrong for any occurrence whose own length
  // crosses a daylight-saving transition the master's does not. Deliberately
  // *not* part of `isSelected` — `id` + `start_ms` already name an occurrence
  // uniquely, and a third term could only ever make two reads of the same
  // block disagree.
  let selectedEndMs = $state<number | null>(null);
  let anchor = $state<Rect | null>(null);
  let detail = $state<EventDetail | null>(null);
  let selectedEvent = $state<UiEvent | null>(null);

  function isSelected(event: UiEvent): boolean {
    return selectedId === event.id && selectedStartMs === event.start_ms;
  }

  // Optimistic RSVP overrides, keyed by "id:startMs" so one occurrence's
  // answer never bleeds onto another sharing the same recurring master's
  // row id. Reassigned wholesale on every change (`handleResponded`, the
  // eviction effect below) — same reasoning as `CalendarPopover`'s own
  // `busy` Set: `$state` does not make a plain `Map`'s own mutations
  // reactive, only the variable binding does.
  //
  // Deliberately *not* mutating `week.days[...].events[...].response`
  // directly: `week` is this component's own prop, not something it was
  // ever given via `$state()` here, and whether mutating a nested field of
  // it is even observable depends on machinery this component does not
  // control (whether the caller's own `week` happens to be a deep-reactive
  // `$state` proxy). An override this component declares and owns with its
  // own `$state` is guaranteed reactive regardless of what `week` is.
  //
  // `baseline` is the payload's *own* response at the moment the override
  // was recorded — not just the overridden value. Without it, an override
  // would win over every future payload for the rest of the session:
  // decline locally, then accept from another device, and the next sync's
  // payload would arrive saying "accepted" while the grid kept showing
  // "declined" until the app relaunched. Comparing the *current* payload
  // against `baseline` (see the eviction effect below) is what lets a
  // fresher sync win once it actually disagrees with what this override
  // was recorded against — the in-place mutation this replaced self-healed
  // on the next payload for free; an owned override has to do it on purpose.
  type Override = { response: UiEvent['response']; baseline: UiEvent['response'] };
  let responseOverrides = $state<Map<string, Override>>(new Map());

  function overrideKey(id: number, startMs: number): string {
    return `${id}:${startMs}`;
  }

  /** The payload's own (un-overridden) response for one occurrence, or
   *  `undefined` if `week` no longer carries it at all (the week navigated
   *  away, or the occurrence fell out of the window). */
  function payloadResponse(id: number, startMs: number): UiEvent['response'] | undefined {
    for (const d of week.days) {
      const found = d.events.find((e) => e.id === id && e.start_ms === startMs);
      if (found) return found.response;
    }
    return undefined;
  }

  // Evicts any override whose recorded `baseline` no longer matches what
  // `week` itself says — a fresher payload landed and disagrees, so it
  // wins. Runs whenever `week` changes (that's what `payloadResponse`
  // reads); reassigning `responseOverrides` here also re-triggers this
  // effect, but only entries actually evicted are ever removed, so the
  // second pass finds nothing left to do and settles immediately.
  $effect(() => {
    let next: Map<string, Override> | null = null;
    for (const [key, ov] of responseOverrides) {
      const [idStr, startMsStr] = key.split(':');
      const current = payloadResponse(Number(idStr), Number(startMsStr));
      if (current !== undefined && current !== ov.baseline) {
        (next ??= new Map(responseOverrides)).delete(key);
      }
    }
    if (next) responseOverrides = next;
  });

  // What actually renders: `week.days`, but with any occurrence that still
  // has a live (not yet evicted) override showing its overridden `response`
  // instead of the payload's own.
  //
  // All-day events are outside this, and do not need to be in it. They live
  // in `week.all_day_events`, never in a day column, and an `AllDayBand`
  // chip renders no RSVP state at all — so there is nothing on a chip for an
  // override to restyle. `payloadResponse` walks only `week.days` and
  // therefore returns `undefined` for one, which makes `handleResponded`
  // record nothing for a chip; the answer still reaches Google either way.
  // Give chips a response style and both this and `payloadResponse` have to
  // grow an all-day arm together.
  const effectiveDays = $derived(
    filteredWeek.days.map((d) => ({
      ...d,
      events: d.events.map((e) => {
        const response = pendingResponse(e.id, e.start_ms)
          ?? responseOverrides.get(overrideKey(e.id, e.start_ms))?.response;
        return response ? { ...e, response } : e;
      }),
    })),
  );

  /** What the track draws: the window at rest, every day while sliding —
   *  and the offset that keeps the window's first day at the track's left
   *  edge either way. `renderVis` is the columns of padding to the left of
   *  the window, zero at rest because none are drawn. */
  const renderedDays = $derived(panActive ? effectiveDays : effectiveDays.slice(visStart, visStart + visible));
  const renderVis = $derived(panActive ? visStart : 0);
  /** The track's offset while sliding: the window's first day at the pane's
   *  edge plus the fraction of a column the gesture has moved it. Inline and
   *  on `.cols` only, so a frame of panning restyles one element. */
  const trackTransform = $derived(
    panActive ? `translateX(${((panDays - renderVis) / renderedDays.length) * 100}%)` : undefined,
  );
  /** The band's rows while sliding: packed for the window the gesture began
   *  on and held for its whole length — re-packing per day crossed would
   *  reshuffle rows under the swipe — and only re-packed when the payload
   *  itself is replaced. At rest, the window's own rows (`sliceWeek`). */
  let panLanes = $state<Lane[]>([]);
  /** And its "+N more", frozen with the rows for the same reason: a count
   *  that changed per day crossed would take the row it sits on with it,
   *  which is a height change under the gesture. */
  let panHidden = $state<number[]>([]);
  $effect.pre(() => {
    const active = panActive;
    const lanes = filteredWeek.all_day;
    const rows = bandRows;
    if (!active) return;
    const packed = packBandLanes(
      lanes, untrack(() => visStart), untrack(() => visible), true, rows,
    );
    panLanes = packed.lanes;
    panHidden = packed.hidden;
  });
  const renderedLanes = $derived(panActive ? panLanes : visibleWeek.all_day);
  const renderedHidden = $derived(panActive ? panHidden : visibleWeek.overflow);

  /**
   * An in-flight drag, or `null`.
   *
   * **Task 3 writes nothing.** This moves a block and puts it back; the write,
   * the notify dialog and the recurring-scope question are Task 4's. Keeping
   * the gesture on its own first is what lets it be got right while being
   * wrong is free.
   *
   * `offsetPct` is what the block is rendered with, and is a percentage of the
   * column so it lands wherever the column happens to be sized — the same unit
   * the block's own `top` is in.
   */
  type Drag = {
    /** The occurrence being dragged, kept whole so the drop can hand it up
     *  without the grid having to find it again in a `week` that may have been
     *  replaced by a background reload while the pointer was down. */
    event: UiEvent;
    id: number;
    startMs: number;
    originX: number;
    originY: number;
    colHeight: number;
    colWidth: number;
    dayMs: number;
    origin: { startMs: number; endMs: number };
    /** Which end was grabbed, or `null` for the body of the block — decided
     *  once, at the press, by `edgeAt`. Deciding it again on each move would
     *  let a gesture change from a resize into a move halfway through, because
     *  the pointer leaves the band it started in almost immediately. */
    edge: 'start' | 'end' | null;
    /** Past the threshold. Below it this is still a click. */
    moving: boolean;
    /** The span this drag would write. `null` until it has moved at all. */
    landed: { startMs: number; endMs: number } | null;
    /** Where the block is drawn while dragging, relative to where `Placed`
     *  put it. Presentational only — the write reads `landed`, so the two can
     *  never disagree by being derived from one another. */
    preview: { topDeltaPct: number; heightDeltaPct: number; dx: number } | null;
  };
  let drag = $state<Drag | null>(null);

  /**
   * Whether the press that just ended was a *drag*, so the `click` the browser
   * dispatches after `pointerup` does not also open the popover.
   *
   * **Assigned on every release, never merely set**, which is what stops it
   * outliving the gesture it describes. A drag cancelled by Escape leaves it
   * true with no click to consume it; the next press's own `pointerup` then
   * assigns it `false` before that press's `click` is dispatched, so a stale
   * `true` can never reach a click that deserved to open something.
   *
   * An earlier version also cleared it on `pointerdown`. That read as prudent
   * and was dead: the release above already assigns it on every gesture, and a
   * mutation deleting the clear reddened nothing at all.
   */
  let draggedNotClicked = false;

  /** The preview for `event`, or `null` when it is not the one being dragged. */
  const previewFor = (event: UiEvent) =>
    drag && drag.moving && drag.id === event.id && drag.startMs === event.start_ms
      ? drag.preview
      : null;

  /** The span the drag would write, for the dragged block's own card to say
   *  — `landed` is the drop's value, so the clock on the card and the write
   *  cannot disagree. Same identity test as `previewFor`. */
  const liveSpanFor = (event: UiEvent) =>
    drag && drag.moving && drag.id === event.id && drag.startMs === event.start_ms
      ? drag.landed
      : null;

  /** How tall a task drawn at its hour is: one line, the height a
   *  15-minute block's title needs. Fixed in pixels rather than minutes, so
   *  the chip reads the same at every zoom — and it is this height, turned
   *  back into time, that the task occupies when it shares an hour with a
   *  meeting, so what is laid out is exactly what is drawn. */
  const TASK_PIN_PX = 20;

  /** Where `ms` falls in `day`'s column, as the column's own fraction. */
  const fracOf = (day: { start_ms: number; end_ms: number }, ms: number) =>
    (ms - day.start_ms) / (day.end_ms - day.start_ms);

  /** The day's timed tasks whose hour is on screen. One outside the visible
   *  hours would be drawn in the part of the column the crop cuts away —
   *  a task nobody can see — so it keeps the row instead (`rowTasksFor`). */
  function pinTasksFor(day: { start_ms: number; end_ms: number }): TaskChip[] {
    const r = crop(day);
    return (tasks?.timed.get(dateKey(day.start_ms)) ?? []).filter((c) => {
      const f = fracOf(day, c.dueMs);
      return f >= r.start && f < r.start + r.span;
    });
  }

  /** What the row draws on `day`: the tasks due on it, and the timed ones
   *  whose hour the visible hours leave out. */
  function rowTasksFor(day: { start_ms: number; end_ms: number }): TaskChip[] {
    const key = dateKey(day.start_ms);
    const pinned = new Set(pinTasksFor(day).map((c) => c.id));
    return [
      ...(tasks?.row.get(key) ?? []),
      ...(tasks?.timed.get(key) ?? []).filter((c) => !pinned.has(c.id)),
    ];
  }

  /** Tasks a day shows in the row before "+N more" (#227). Twenty overdue
   *  tasks used to stack on today and push the hours off the screen; three
   *  say what is due, and the Tasks pane keeps the full list. */
  const TASK_ROW_CAP = 3;
  /** The days whose tasks are all shown, by `dateKey`. Each day opens on its
   *  own: the day with twenty overdue tasks is not every day. */
  let tasksOpen = $state(new Set<string>());
  function toggleTasksOpen(key: string) {
    const next = new Set(tasksOpen);
    if (!next.delete(key)) next.add(key);
    tasksOpen = next;
  }
  /** Whether a day on screen is open past the cap. Then the row scrolls at
   *  38% of the window, the all-day band's own limit: twenty tasks opened
   *  must not push the hours off the screen, which is what #227 is about. */
  const tasksRowOpen = $derived(renderedDays.some((d) =>
    tasksOpen.has(dateKey(d.start_ms)) && rowTasksFor(d).length > TASK_ROW_CAP));

  /** Whether any visible day has something for the row. It exists only then,
   *  and while a task is carried in from the Tasks pane: the row is where a
   *  task lands with a date and no hour, so it has to be there to aim at. */
  const anyTasks = $derived(renderedDays.some((d) => rowTasksFor(d).length > 0) || carried() !== null);

  /** A task carried in from the Tasks pane (#115): what is under a point. An
   *  hour column answers with its day and the quarter hour there, floored in
   *  local wall-clock minutes for `slotAt`'s reason; the TASKS row answers
   *  with its day and no hour. Anywhere else is nowhere to land. */
  function landingAt(x: number, y: number): TaskLanding | null {
    const under = document.elementFromPoint(x, y);
    const cell = under?.closest<HTMLElement>('.tcell[data-start-ms]');
    if (cell) {
      const dayStartMs = Number(cell.dataset.startMs);
      return { dayStartMs, dueMs: dayStartMs, allDay: true };
    }
    const col = under?.closest<HTMLElement>('.col[data-start-ms]');
    const day = col && renderedDays.find((d) => d.start_ms === Number(col.dataset.startMs));
    if (!col || !day) return null;
    const r = col.getBoundingClientRect();
    const frac = Math.min(Math.max((y - r.top) / r.height, 0), 1);
    const at = new Date(day.start_ms + frac * (day.end_ms - day.start_ms));
    at.setMinutes(Math.floor(at.getMinutes() / 15) * 15, 0, 0);
    return { dayStartMs: day.start_ms, dueMs: at.getTime(), allDay: false };
  }
  $effect(() => registerTaskLanding(landingAt));
  const paneLanding = $derived(carried() ? taskLanding() : null);

  type Pin = { chip: TaskChip; placed: Placed };

  /**
   * Each day's geometry: its events, and the tasks drawn among them.
   *
   * A day without a timed task keeps the backend's own `placed`, untouched.
   * A day with one is laid out again here, events and tasks together, so a
   * task at 11:30 splits the column with the 11:00 meeting it falls inside
   * rather than covering its title — `daylayout.ts` is the same function,
   * held to the Rust one by a golden file. A task's span is its chip's
   * height turned into time at the current zoom, and is lifted to end at the
   * last visible hour when it would hang past it, so a task due at 23:50 is
   * drawn whole at the bottom of the column instead of half-cut by the crop.
   */
  const dayLayouts = $derived.by(() => {
    const out = new Map<number, { placed: Placed[]; pins: Pin[] }>();
    for (const day of renderedDays) {
      const chips = pinTasksFor(day);
      if (chips.length === 0) {
        out.set(day.start_ms, { placed: day.placed, pins: [] });
        continue;
      }
      const r = crop(day);
      const dayMs = day.end_ms - day.start_ms;
      const columnPx = visibleHeight / r.span;
      const pinMs = columnPx > 0 ? (TASK_PIN_PX / columnPx) * dayMs : SNAP_MS;
      const lastMs = day.start_ms + (r.start + r.span) * dayMs - pinMs;
      const spans = [
        ...day.events.map((e) => ({ startMs: e.start_ms, endMs: e.end_ms })),
        ...chips.map((c) => {
          const startMs = Math.max(day.start_ms, Math.min(c.dueMs, lastMs));
          return { startMs, endMs: startMs + pinMs };
        }),
      ];
      const all = layOutDay(spans, day.start_ms, day.end_ms);
      const n = day.events.length;
      out.set(day.start_ms, {
        placed: all.slice(0, n),
        pins: chips.map((chip, i) => ({ chip, placed: all[n + i] })),
      });
    }
    return out;
  });

  /** Tasks whose completion is being written, so a second click cannot send
   *  a second write racing the first behind the same etag. */
  let ticking = $state<Set<number>>(new Set());

  /** A checkbox on a task chip, in the row or at its hour.
   *
   *  The box is not bound to anything — the chip only exists while the task
   *  is open — so once the write has answered, a box still on screen belongs
   *  to a task that is *still open*: the write failed, and the box says so
   *  by unticking. It used to stay ticked over an open task, and a second
   *  click to undo sent a second completion (found 2026-09-17). */
  async function tickTask(chip: TaskChip, box: HTMLInputElement) {
    if (!ontasktoggle || ticking.has(chip.id)) {
      box.checked = false;
      return;
    }
    ticking = new Set([...ticking, chip.id]);
    try {
      await ontasktoggle(chip.id, true);
    } finally {
      const next = new Set(ticking);
      next.delete(chip.id);
      ticking = next;
      box.checked = false;
    }
  }

  /** A task chip being dragged across the row: which one, from where, and
   *  how many columns the pointer has travelled. */
  let taskDrag = $state<
    { chip: TaskChip; id: number; fromMs: number; originX: number; colWidth: number; cols: number; moving: boolean } | null
  >(null);

  /** The day a drag currently points at, or null when nothing is moving.
   *  One derived answer rather than a function called per cell, so the
   *  landing chip and the lit column cannot disagree about where it is. */
  const taskDropMs = $derived.by(() => {
    if (!taskDrag || !taskDrag.moving) return null;
    const days = renderedDays.map((d) => d.start_ms);
    const i = days.indexOf(taskDrag.fromMs);
    if (i < 0) return null;
    return days[Math.min(days.length - 1, Math.max(0, i + taskDrag.cols))];
  });
  /** Whether a chip is the one in flight, and so drawn under the pointer
   *  rather than in the column it came from. */
  const inFlight = (chip: TaskChip) => taskDrag?.moving === true && taskDrag.id === chip.id;

  function startTaskDrag(chip: TaskChip, dayMs: number, e: PointerEvent) {
    if (e.button !== 0 || !chip.canWrite || !ontaskmove) return;
    const col = (e.currentTarget as HTMLElement).closest('.tcell');
    if (!col) return;
    taskDrag = {
      chip,
      id: chip.id,
      fromMs: dayMs,
      originX: e.clientX,
      colWidth: col.getBoundingClientRect().width,
      cols: 0,
      moving: false,
    };
    window.addEventListener('pointermove', onTaskDragMove);
    window.addEventListener('pointerup', onTaskDragEnd);
    window.addEventListener('keydown', onTaskDragKey);
    window.addEventListener('pointercancel', onTaskDragLost);
    window.addEventListener('blur', onTaskDragLost);
  }

  function onTaskDragMove(e: PointerEvent) {
    if (!taskDrag) return;
    const dx = e.clientX - taskDrag.originX;
    if (!taskDrag.moving && !beganDrag(dx, 0)) return;
    taskDrag.moving = true;
    taskDrag.cols = colsMoved(dx, taskDrag.colWidth);
  }

  function endTaskDrag(commit: boolean) {
    const d = taskDrag;
    taskDrag = null;
    window.removeEventListener('pointermove', onTaskDragMove);
    window.removeEventListener('pointerup', onTaskDragEnd);
    window.removeEventListener('keydown', onTaskDragKey);
    window.removeEventListener('pointercancel', onTaskDragLost);
    window.removeEventListener('blur', onTaskDragLost);
    if (!d || !d.moving || !commit || d.cols === 0) return;
    const days = renderedDays.map((x) => x.start_ms);
    const i = days.indexOf(d.fromMs);
    if (i < 0) return;
    const j = Math.min(days.length - 1, Math.max(0, i + d.cols));
    if (days[j] !== d.fromMs) ontaskmove?.(d.id, days[j]);
  }

  const onTaskDragEnd = () => endTaskDrag(true);
  /** The pointer or the window was lost mid-drag (Alt-Tab, palm rejection):
   *  abandoned as Escape abandons it, never dropped on a later release. The
   *  same rule for every drag here; the sweep already had it. */
  const onTaskDragLost = () => endTaskDrag(false);
  /** Escape puts it back, the same escape the event drag honours. */
  const onTaskDragKey = (e: KeyboardEvent) => {
    if (e.key === 'Escape') endTaskDrag(false);
  };

  /**
   * A task drawn at its hour, being dragged to another one.
   *
   * The event drag's geometry exactly — `colsMoved` for the day, and
   * `spanForMove` for the snap, the civil day and the clamp — on a span with
   * no length, because a due date is an instant. What differs is the write:
   * one `ontaskdue` at the drop, and no confirm, since a task has nobody to
   * notify.
   */
  let pinDrag = $state<{
    id: number; dueMs: number; originX: number; originY: number;
    colHeight: number; colWidth: number; dayMs: number; moving: boolean;
    landedMs: number; topDeltaPct: number; dx: number;
  } | null>(null);

  /** Whether `chip` is the task in flight, drawn where it would land. */
  const pinMoving = (chip: TaskChip) => pinDrag?.moving === true && pinDrag.id === chip.id;

  function startPinDrag(chip: TaskChip, day: { start_ms: number; end_ms: number }, e: PointerEvent) {
    if (e.button !== 0 || !chip.canWrite || !ontaskdue) return;
    const col = (e.currentTarget as HTMLElement).closest('.col');
    if (!col) return;
    const box = col.getBoundingClientRect();
    e.stopPropagation();
    pinDrag = {
      id: chip.id, dueMs: chip.dueMs, originX: e.clientX, originY: e.clientY,
      colHeight: box.height, colWidth: box.width, dayMs: day.end_ms - day.start_ms,
      moving: false, landedMs: chip.dueMs, topDeltaPct: 0, dx: 0,
    };
    window.addEventListener('pointermove', onPinDragMove);
    window.addEventListener('pointerup', onPinDragEnd);
    window.addEventListener('keydown', onPinDragKey);
    window.addEventListener('pointercancel', onPinDragLost);
    window.addEventListener('blur', onPinDragLost);
  }

  function onPinDragMove(e: PointerEvent) {
    if (!pinDrag) return;
    const dx = e.clientX - pinDrag.originX;
    const dy = e.clientY - pinDrag.originY;
    if (!pinDrag.moving && !beganDrag(dx, dy)) return;
    pinDrag.moving = true;
    const dyFrac = pinDrag.colHeight === 0 ? 0 : dy / pinDrag.colHeight;
    const cols = colsMoved(dx, pinDrag.colWidth);
    const origin = { startMs: pinDrag.dueMs, endMs: pinDrag.dueMs };
    pinDrag.landedMs = spanForMove(origin, dyFrac, pinDrag.dayMs, renderedDays.length, cols, SNAP_MS).startMs;
    // Drawn on the two axes separately, for `onDragMove`'s reason: a day is
    // a sideways step, not a column's height further down.
    const vertical = spanForMove(origin, dyFrac, pinDrag.dayMs, renderedDays.length, 0, SNAP_MS).startMs;
    pinDrag.topDeltaPct = ((vertical - pinDrag.dueMs) / pinDrag.dayMs) * 100;
    pinDrag.dx = cols * pinDrag.colWidth;
  }

  function endPinDrag(commit: boolean) {
    const d = pinDrag;
    pinDrag = null;
    window.removeEventListener('pointermove', onPinDragMove);
    window.removeEventListener('pointerup', onPinDragEnd);
    window.removeEventListener('keydown', onPinDragKey);
    window.removeEventListener('pointercancel', onPinDragLost);
    window.removeEventListener('blur', onPinDragLost);
    if (d && d.moving && commit && d.landedMs !== d.dueMs) ontaskdue?.(d.id, d.landedMs);
  }

  const onPinDragEnd = () => endPinDrag(true);
  const onPinDragLost = () => endPinDrag(false);
  const onPinDragKey = (e: KeyboardEvent) => {
    if (e.key === 'Escape') endPinDrag(false);
  };

  function startDrag(event: UiEvent, day: { start_ms: number; end_ms: number }, e: PointerEvent) {
    // Primary button only: a right-click opens a context menu and must not
    // leave a half-armed drag behind it.
    if (e.button !== 0) return;
    const target = e.currentTarget as HTMLElement;
    const col = target.closest('.col');
    if (!col) return;
    const colBox = col.getBoundingClientRect();
    // Decide once at pointer-down. Releasing Alt during the sweep must not
    // turn a new event into a move/resize of the event underneath it.
    if (e.altKey) {
      e.preventDefault();
      startSweep(day, renderedDays.findIndex((d) => d.start_ms === day.start_ms), e, colBox);
      return;
    }
    if (event.copies && event.copies.length > 1) {
      // A combined block has no single event to move. Choose a copy in its
      // details first.
      draggedNotClicked = false;
      return;
    }
    const box = target.getBoundingClientRect();

    drag = {
      event,
      id: event.id,
      startMs: event.start_ms,
      originX: e.clientX,
      originY: e.clientY,
      colHeight: colBox.height,
      colWidth: colBox.width,
      // Decided from where the press landed *within the block*, which is what
      // `edgeAt` answers and what a band drawn as an element could disagree
      // with.
      edge: edgeAt(e.clientY - box.top, box.height),
      dayMs: day.end_ms - day.start_ms,
      origin: { startMs: event.start_ms, endMs: event.end_ms },
      moving: false,
      landed: null,
      preview: null,
    };

    window.addEventListener('pointermove', onDragMove);
    window.addEventListener('pointerup', onDragEnd);
    window.addEventListener('keydown', onDragKey);
    window.addEventListener('pointercancel', onDragLost);
    window.addEventListener('blur', onDragLost);
  }

  function onDragMove(e: PointerEvent) {
    if (!drag) return;
    const dx = e.clientX - drag.originX;
    const dy = e.clientY - drag.originY;

    // Below the threshold this is still a click, and nothing has moved yet.
    if (!drag.moving && !beganDrag(dx, dy)) return;
    drag.moving = true;

    // The geometry is `drag.ts`'s, never recomputed here — the snap, the
    // duration rule, the civil day, the inversion clamp and how many columns
    // a sideways travel crosses all live there with a table each.
    const dyFrac = drag.colHeight === 0 ? 0 : dy / drag.colHeight;
    // A resize is one edge of one block and never crosses a day.
    const cols = drag.edge ? 0 : colsMoved(dx, drag.colWidth);

    // What would be written. Stored rather than reconstructed on drop, so the
    // instants that go to Google are the ones the geometry produced and not a
    // second derivation of them.
    drag.landed = drag.edge
      ? spanForResize(drag.origin, drag.edge, dyFrac, drag.dayMs, SNAP_MS)
      : spanForMove(drag.origin, dyFrac, drag.dayMs, renderedDays.length, cols, SNAP_MS);

    // What is drawn, and **the two axes are drawn separately**: a day is a
    // sideways translation, not a hundred percent of a column's height. Asking
    // the same span for both puts a block dragged one column right a whole
    // column *down* as well — `top: calc(105%)`, off the bottom of the grid,
    // which is exactly what it did.
    const vertical = drag.edge
      ? drag.landed
      : spanForMove(drag.origin, dyFrac, drag.dayMs, renderedDays.length, 0, SNAP_MS);

    // Deltas on `Placed`, not absolutes: a block's position comes from the
    // backend's own layout and is not recoverable from its instants.
    //
    // `d` rather than `drag`: the closure below outlives the null check above
    // as far as the compiler is concerned, and narrowing a module-level `let`
    // is not something it will carry into one.
    const d = drag;
    const pct = (ms: number) => (ms / d.dayMs) * 100;
    const wasMs = d.origin.endMs - d.origin.startMs;
    drag.preview = {
      topDeltaPct: pct(vertical.startMs - d.origin.startMs),
      heightDeltaPct: pct(vertical.endMs - vertical.startMs - wasMs),
      // Whole columns in pixels: a block is a fraction of a column's width, so
      // translating it by its own width would land it somewhere arbitrary.
      dx: cols * d.colWidth,
    };
  }

  /**
   * Dragging the form's own draft, which is the same gesture as dragging a
   * saved event and deliberately shares its geometry: `edgeAt` decides move
   * from resize, `colsMoved` counts days crossed, and `spanForMove` /
   * `spanForResize` do the snapping, the duration rule and the inversion
   * clamps. A second implementation of any of that would be a second set of
   * answers to questions `drag.ts` has already answered once, with a table
   * each.
   *
   * What differs is where the result goes. A saved event's drop calls
   * `onmove` once, at the end, because the write is a request. A draft has
   * nothing to write: it reports **every** move to the form, which owns the
   * times, and the ghost redraws because `formPreview` comes back changed.
   * The gesture is therefore its own preview, and this function keeps no
   * preview state at all.
   */
  let draftDrag: {
    originX: number; originY: number; colHeight: number; colWidth: number;
    dayMs: number; edge: ReturnType<typeof edgeAt>;
    origin: { startMs: number; endMs: number }; moving: boolean;
  } | null = null;

  function startDraftDrag(e: PointerEvent, day: { start_ms: number; end_ms: number }) {
    // Primary button only, and only a timed draft: an all-day ghost is a
    // ribbon over whole days, placed by the sideways sweep, and `applySpan`
    // on the form refuses it for the same reason.
    if (e.button !== 0 || !ondraftmove || formPreview?.kind !== 'timed') return;
    const target = e.currentTarget as HTMLElement;
    const col = target.closest('.col');
    if (!col) return;
    const colBox = col.getBoundingClientRect();
    const box = target.getBoundingClientRect();

    // The whole draft, not the slice this column draws: a span crossing
    // midnight is one event in two columns, and moving it by the piece under
    // the pointer would stretch it instead.
    draftDrag = {
      originX: e.clientX, originY: e.clientY,
      colHeight: colBox.height, colWidth: colBox.width,
      dayMs: day.end_ms - day.start_ms,
      edge: edgeAt(e.clientY - box.top, box.height),
      origin: { startMs: formPreview.startMs, endMs: formPreview.endMs },
      moving: false,
    };
    e.stopPropagation(); // never also start a sweep underneath
    window.addEventListener('pointermove', onDraftMove);
    window.addEventListener('pointerup', endDraftDrag);
    window.addEventListener('keydown', onDraftKey);
    window.addEventListener('pointercancel', onDraftLost);
    window.addEventListener('blur', onDraftLost);
  }

  function onDraftMove(e: PointerEvent) {
    if (!draftDrag) return;
    const dx = e.clientX - draftDrag.originX;
    const dy = e.clientY - draftDrag.originY;
    if (!draftDrag.moving && !beganDrag(dx, dy)) return;
    draftDrag.moving = true;

    const dyFrac = draftDrag.colHeight === 0 ? 0 : dy / draftDrag.colHeight;
    const cols = draftDrag.edge ? 0 : colsMoved(dx, draftDrag.colWidth);
    const landed = draftDrag.edge
      ? spanForResize(draftDrag.origin, draftDrag.edge, dyFrac, draftDrag.dayMs, SNAP_MS)
      : spanForMove(
          draftDrag.origin, dyFrac, draftDrag.dayMs, renderedDays.length, cols, SNAP_MS,
        );
    ondraftmove?.(landed);
  }

  /** Escape puts the draft back where the gesture found it, matching what
   *  Escape does to a real drag — and leaving the form open, because the
   *  draft is what the form is about. */
  function onDraftKey(e: KeyboardEvent) {
    if (e.key !== 'Escape' || !draftDrag) return;
    e.stopPropagation();
    e.preventDefault();
    const origin = draftDrag.origin;
    endDraftDrag();
    ondraftmove?.(origin);
  }

  function endDraftDrag() {
    draftDrag = null;
    window.removeEventListener('pointermove', onDraftMove);
    window.removeEventListener('pointerup', endDraftDrag);
    window.removeEventListener('keydown', onDraftKey);
    window.removeEventListener('pointercancel', onDraftLost);
    window.removeEventListener('blur', onDraftLost);
  }

  /** Lost mid-drag: the draft goes back where the gesture found it, as
   *  Escape puts it. */
  function onDraftLost() {
    if (!draftDrag) return;
    const origin = draftDrag.origin;
    endDraftDrag();
    ondraftmove?.(origin);
  }

  function onDragEnd() {
    if (!drag) return;
    draggedNotClicked = drag.moving;

    // **§4: a drop that lands where it started takes no action at all.** Not
    // "writes the same values" — no request, no dialog, nothing. Grabbing an
    // event and putting it back must be free, and the only way to guarantee
    // that is to decide it here, before anything downstream can be asked to
    // notice that a write would be a no-op.
    //
    // Compared as instants rather than as pixels: two pointer positions inside
    // one 15-minute slot are the same drop, and the geometry has already said
    // so by returning the span it did.
    // One question, asked of the span rather than of the gesture: a press that
    // never passed the threshold has no preview and so lands on its own
    // origin, which is the same answer for the same reason.
    //
    // **Both ends**, now that a resize is possible: a resize leaves the start
    // exactly where it was and moves only the end, so a comparison of starts
    // alone would call every resize a no-op and write nothing.
    const landed = drag.landed ?? drag.origin;
    const changed =
      landed.startMs !== drag.origin.startMs || landed.endMs !== drag.origin.endMs;
    const event = drag.event;

    endDrag();
    if (changed) onmove(event, landed);
  }

  function onDragKey(e: KeyboardEvent) {
    if (e.key !== 'Escape' || !drag) return;
    // Cancelled: the block returns to its origin and the pointer release that
    // follows must not be read as a drop.
    e.stopPropagation();
    draggedNotClicked = drag.moving;
    endDrag();
  }

  function endDrag() {
    drag = null;
    window.removeEventListener('pointermove', onDragMove);
    window.removeEventListener('pointerup', onDragEnd);
    window.removeEventListener('keydown', onDragKey);
    window.removeEventListener('pointercancel', onDragLost);
    window.removeEventListener('blur', onDragLost);
  }

  /** Lost mid-drag: back to its origin, as Escape does, and the release
   *  that follows is no drop. */
  function onDragLost() {
    if (!drag) return;
    draggedNotClicked = drag.moving;
    endDrag();
  }

  /**
   * Opens the details card on one occurrence — or, with `thenEdit`, goes
   * straight past it into the editor (#109).
   *
   * **One detail path, not two.** A right-click could have fetched the event
   * itself and skipped this function entirely, and that is exactly the second
   * set of guards this comment exists to refuse: `draggedNotClicked`, the
   * superseded-while-loading check and the "say so on failure" rule are all
   * here, and a shortcut around them would have to keep its own copy in step.
   * The editor is reached at the end, after those have had their say.
   */
  async function openPopover(event: UiEvent, rect: Rect, thenEdit = false) {
    // The `click` that follows a drag's `pointerup` is not a click on this
    // block; swallow it. See `draggedNotClicked` for why the flag is cleared
    // on press rather than here.
    if (draggedNotClicked) return;
    // Not on Google yet: nothing to open until it saves (part 3 spec §5).
    if (isUnsaved(event)) return;

    hoveredOccurrence = null;
    selectedEvent = event;
    selectedId = event.id;
    selectedStartMs = event.start_ms;
    selectedEndMs = event.end_ms;
    anchor = rect;
    detail = null;

    let d: EventDetail;
    try {
      d = await getEventDetail(event.id);
    } catch (e) {
      // Nothing to show. Close rather than leave an empty shell open, but
      // only if the user hasn't already clicked something else while this
      // was in flight — **and say so**. Closing silently made a failed
      // fetch indistinguishable from a dead control: reported 2026-09-04
      // as "I press an all-day event and nothing happens", which is
      // exactly what a click looks like when the detail behind it cannot
      // be read and the app keeps that to itself.
      if (isSelected(event)) {
        closePopover();
        onerror?.(`Could not open "${event.title}" · ${String(e)}`);
      }
      return;
    }
    if (!isSelected(event)) return; // superseded while loading

    // Right-click's whole point: the card never appears. Taken before
    // `detail` is assigned so it cannot paint for a frame on the way past.
    //
    // **`can_edit` gates this exactly as it gates the card's own Edit
    // button**, and for the reason written there: an editor opened on a
    // subscribed holiday calendar can only produce a Save the server
    // refuses, after the user has decided to go through with it. A
    // right-click that cannot edit falls through to the card rather than
    // doing nothing — a control that answers nothing reads as broken.
    if (thenEdit && d.can_edit) {
      const occurrence = { detail: d, startMs: event.start_ms, endMs: event.end_ms };
      closePopover();
      onedit(occurrence, rect);
      return;
    }

    detail = d;

    // Fires only once the popover has painted the local detail — a
    // freshness optimisation, not a load, so a rejection (offline, a
    // revoked token) is silently ignored and the last-synced detail already
    // on screen stands unchanged.
    await tick();
    if (!isSelected(event)) return;
    refreshEvent(event.id)
      .then((fresh) => {
        if (isSelected(event) && JSON.stringify(fresh) !== JSON.stringify(detail)) {
          detail = fresh;
        }
      })
      .catch(() => {});
  }

  function closePopover() {
    selectedEvent = null;
    selectedId = null;
    selectedStartMs = null;
    selectedEndMs = null;
    anchor = null;
    detail = null;
  }
  closeWhenEditClears(() => (detail && selectedStartMs !== null ? { detail, startMs: selectedStartMs } : null), closePopover);

  /**
   * The half hour a click landed in, in the day it landed on.
   *
   * Read as a fraction of the column's own height and applied to that column's
   * own span, both halves for the reason `hourFrac` above documents: a DST day
   * is 23 or 25 hours long, and dividing by a fixed 24 puts every click after
   * the transition an hour out.
   *
   * Snapped in *local* wall-clock minutes rather than by flooring the instant
   * to a multiple of thirty minutes: a zone offset at :45 (Kathmandu, Chatham)
   * has no half hour on a whole-half-hour UTC boundary at all, and the arrival
   * of one would be a form offering 09:15 for a click on the 09:30 line.
   */
  function slotAt(day: { start_ms: number; end_ms: number }, e: MouseEvent): number {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const frac = Math.min(Math.max((e.clientY - r.top) / r.height, 0), 1);
    const at = new Date(day.start_ms + frac * (day.end_ms - day.start_ms));
    at.setMinutes(at.getMinutes() < 30 ? 0 : 30, 0, 0);
    return at.getTime();
  }

  /** Where a right button went down, or `null`. The release decides whether
   *  it was a click (create here) or a drag (nothing) — see the `.newhere`
   *  handlers. */
  let rightPress: { x: number; y: number } | null = null;

  function startCreate(day: { start_ms: number; end_ms: number }, e: MouseEvent) {
    // The `click` the browser dispatches after a sweep's `pointerup` is not a
    // click on empty grid — it is the tail of a gesture that has already asked
    // for a form. Without this the user gets two: one on the span they swept,
    // and then one on the half hour the release happened to land in, which is
    // the one that wins. Same flag, and the same reasoning, as `openPopover`.
    if (draggedNotClicked) return;
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    // Anchored at the click's own height rather than the column's top: the
    // column is 1680px tall inside a scrolling body, and a form placed against
    // its top edge would open somewhere off-screen above the click.
    oncreate(slotAt(day, e), { top: e.clientY, left: r.left, width: r.width, height: 0 });
  }

  /**
   * A sweep across empty grid, or `null`.
   *
   * **This creates nothing.** It ends by handing a span up through `oncreate`,
   * the same callback a click already uses, and the form does the creating
   * through the path it has always used — a new event needs a title, and the
   * form is where that lives. A create command reached from here would be a
   * second way to make an event, and the less-used one rots.
   *
   * Separate state from `drag` rather than a fourth `edge` value on it: the two
   * gestures start on different elements, one has an occurrence and the other
   * has a column, and only one of them can be in flight at a time anyway. A
   * union would have made every field of both optional.
   *
   * **Sideways is a different event.** Stay in one column and this is a timed
   * event, exactly as it always was. Cross a boundary and it becomes an
   * all-day span over the days crossed (requested 2026-08-31). The rule this
   * replaces refused sideways travel precisely to avoid a sweep "silently"
   * producing a three-day event — so the ghost below stops it being silent:
   * every covered column is lit for its whole height while the button is
   * down, and the form then opens with All day already ticked.
   */
  type Sweep = {
    /** The day swept in — both the arithmetic and which column draws it. */
    dayStartMs: number;
    dayMs: number;
    /** Its index in `effectiveDays`, so sideways travel can name the days it
     *  crosses without re-measuring anything. */
    dayIndex: number;
    /** The column's box at the press. `colHeight` is what the pointer's travel
     *  is divided by; the other two only place the form. */
    colHeight: number;
    colLeft: number;
    colWidth: number;
    originX: number;
    originY: number;
    /** Where the press landed, as a fraction of the column's height. The one
     *  absolute reading this gesture takes — it names a *time*, once. */
    fromFrac: number;
    /** The last pointer position, for the rect the form opens beside — the
     *  same "next to where the user pointed" rule `startCreate` follows. */
    clientX: number;
    clientY: number;
    /** Past the threshold. Below it this is still a click. */
    sweeping: boolean;
    /** What the form would open on. `null` until the hand has moved at all. */
    ask: import('./drag').SweepAsk | null;
  };
  let sweep = $state<Sweep | null>(null);
  let altHeld = $state(false);
  let hoveredOccurrence = $state<{ day: number; id: number; startMs: number } | null>(null);
  // Indices belong to one payload. A drag or sync can change them without a
  // pointer move, so resolve the hovered occurrence against the current data.
  const hoveredPlacement = $derived.by(() => {
    const hover = hoveredOccurrence;
    if (!hover) return null;
    const day = renderedDays.find(d => d.start_ms === hover.day);
    const idx = day?.events.findIndex(e => e.id === hover.id && e.start_ms === hover.startMs) ?? -1;
    return idx < 0 ? null : { day: hover.day, idx };
  });
  function trackEventHover(day: DayColumn, e: PointerEvent) {
    if (e.buttons) return; // A move/resize keeps the event picked up at the press.
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const x = (e.clientX - r.left) / r.width;
    const y = (e.clientY - r.top) / r.height;
    const placed = dayLayouts.get(day.start_ms)?.placed ?? day.placed;
    const underTime = placed.filter(p => y >= p.top + 1 / r.height && y < p.top + p.height - 1 / r.height);
    // Use the packed columns, not the expanded DOM boxes: otherwise the first
    // event to expand owns every subsequent hover over its neighbours.
    const current = underTime.find(p => hoveredPlacement?.day === day.start_ms && p.idx === hoveredPlacement.idx);
    const candidate = underTime.find(p => x >= p.column / p.columns && x < (p.column + 1) / p.columns);
    // Shared copy targets may fill lanes belonging to staggered meetings.
    // Keep those targets until the pointer leaves this event's time span;
    // only completely covered meetings need an internal handoff.
    const keepShared = current && (day.events[current.idx].copies?.length ?? 0) > 1
      && candidate && !containsPlacement(current, candidate);
    const p = keepShared ? current : candidate ?? current;
    const event = p && day.events[p.idx];
    hoveredOccurrence = event ? { day: day.start_ms, id: event.id, startMs: event.start_ms } : null;
  }
  // The gesture is chosen at pointer-down; pressing Alt during a move must
  // not advertise creation, and releasing it during a sweep must not end it.
  const createMode = $derived(sweep !== null || (altHeld && drag === null));
  /** Whether the event a hover is resting on is a **combined** one — several
   *  calendars' copies of the same meeting drawn as one block.
   *
   *  The colour strip along a card's bottom edge, and the blanking of the
   *  labels underneath it, belong to that case and only that case: the strip
   *  names the copies the single block stands for. Merely *overlapping*
   *  meetings got the same treatment until 2026-09-22, which drew a full-width
   *  line under any card that happened to cover a neighbour — reported as a
   *  stray line by someone who had never turned combining on, and fairly:
   *  nothing had been merged, so the strip stood for nothing. An overlapped
   *  neighbour is still reachable the way it always was, by moving off the
   *  card that covers it.
   */
  const combinedAt = (day: DayColumn, idx: number) =>
    (day.events[idx]?.copies?.length ?? 0) > 1;

  const hoverContext = $derived.by(() => {
    const hover = hoveredPlacement;
    if (!hover || createMode || drag) return null;
    const day = renderedDays.find(d => d.start_ms === hover.day);
    const placed = day && (dayLayouts.get(day.start_ms)?.placed ?? day.placed);
    const active = placed?.find(p => p.idx === hover.idx);
    if (!day || !active) return null;
    // Only roll up cards that this expansion completely covers. Staggered
    // overlaps (and a longer enclosing event) remain reachable above/below
    // the active card, so leave their labels visible and omit their markers.
    // Fractions such as 10/24 + 1/24 can slightly exceed 11/24; tolerate that
    // rounding when two cards share their start or end boundary.
    const peers = placed!.filter(p => containsPlacement(active, p));
    const segments = peers.flatMap(p => {
      const ev = day.events[p.idx];
      const colors = ev.copies?.map(copy => copy.color) ?? [ev.color];
      return colors.map((color, i) => ({ color,
        left: (p.column + i / colors.length) / p.columns,
        width: 1 / (p.columns * colors.length) }));
    });
    const copyHoverLane = peers.length > 1
      ? { left: active.column / active.columns, width: 1 / active.columns } : undefined;
    return { day: day.start_ms, idx: active.idx, peers, segments, copyHoverLane };
  });
  const trackAlt = (e: KeyboardEvent | PointerEvent) => { altHeld = e.altKey; };
  function trackPointer(e: PointerEvent) {
    trackAlt(e);
    // Swapping the pointer-transparent label for copy panels under a stationary
    // cursor can skip Chromium's column leave event. The next move outside the
    // columns must still return that event to its resting appearance.
    // A handoff may remove the old copy target before this window handler
    // runs. The dispatch path still names its column; the detached target's
    // current ancestors do not, and would immediately cancel the new hover.
    const path = e.composedPath();
    if (!bodyEl || !path.includes(bodyEl) || !path.some(node => node instanceof Element && node.matches('.col'))) {
      hoveredOccurrence = null;
    }
  }

  let viewportWidth = $state(0);
  let viewportHeight = $state(0);
  let feedbackWidth = $state(0);
  let feedbackHeight = $state(0);
  const sweepFeedback = $derived.by(() => {
    const ask = sweep?.ask;
    if (!ask) return null;
    if (ask.kind === 'allDay') {
      const days = renderedDays.filter((d) => d.start_ms >= ask.firstDayMs && d.start_ms <= ask.lastDayMs).length;
      return { duration: `${days} ${days === 1 ? 'day' : 'days'}`, range: 'All day' };
    }
    // Read the snapped span that will open in the form, including reverse
    // drags and boundary clamping, rather than measuring the pointer again.
    const minutes = Math.round((ask.endMs - ask.startMs) / 60_000);
    const hours = Math.floor(minutes / 60);
    const rest = minutes % 60;
    const duration = hours ? `${hours}h${rest ? ` ${rest}m` : ''}` : `${minutes} min`;
    const range = `${formatClock(ask.startMs, clockFormat())} – ${formatClock(ask.endMs, clockFormat())}`;
    return { duration, range };
  });

  function startSweep(
    day: { start_ms: number; end_ms: number }, dayIndex: number, e: PointerEvent,
    box = (e.currentTarget as HTMLElement).getBoundingClientRect(),
  ) {
    // Primary button only, for the same reason `startDrag` says so.
    if (e.button !== 0) return;
    sweep = {
      dayStartMs: day.start_ms,
      dayMs: day.end_ms - day.start_ms,
      dayIndex,
      colHeight: box.height,
      colLeft: box.left,
      colWidth: box.width,
      originX: e.clientX,
      originY: e.clientY,
      fromFrac: box.height === 0 ? 0 : (e.clientY - box.top) / box.height,
      clientX: e.clientX,
      clientY: e.clientY,
      sweeping: false,
      ask: null,
    };

    window.addEventListener('pointermove', onSweepMove);
    window.addEventListener('pointerup', onSweepEnd);
    window.addEventListener('keydown', onSweepKey);
    window.addEventListener('pointercancel', cancelSweep);
    window.addEventListener('blur', cancelSweep);
  }

  function onSweepMove(e: PointerEvent) {
    if (!sweep) return;
    const dx = e.clientX - sweep.originX;
    const dy = e.clientY - sweep.originY;

    // Below the threshold this is still a click on empty grid, and a click
    // still creates at the half hour it landed in.
    if (!sweep.sweeping && !beganDrag(dx, dy)) return;
    sweep.sweeping = true;
    sweep.clientX = e.clientX;
    sweep.clientY = e.clientY;

    // The far end is the near end **plus how far the hand travelled**, never a
    // second absolute reading of where the pointer is. The column is 1200px
    // inside a pane that scrolls, so an absolute reading would need the box
    // re-measured on every move and would then make the span answer to the
    // *pane* as well as to the hand: flick the trackpad with the button held
    // and a sweep nobody moved would grow. A delta answers to the hand only,
    // which is what the move and the resize beside it already do.
    //
    // The geometry itself is `drag.ts`'s: the snap, the direction rule and the
    // minimum span all live there with a table each.
    const toFrac = sweep.colHeight === 0 ? 0 : sweep.fromFrac + dy / sweep.colHeight;
    // Sideways is read the same way a move-drag reads it, by whole columns,
    // so the two gestures agree about when a column has been crossed.
    sweep.ask = sweepAsk(
      renderedDays,
      sweep.dayIndex,
      colsMoved(dx, sweep.colWidth),
      sweep.fromFrac,
      toFrac,
      SNAP_MS,
    );
  }

  function onSweepEnd() {
    if (!sweep) return;
    const s = sweep;
    // Assigned on every release, never merely set — see `draggedNotClicked`.
    draggedNotClicked = s.sweeping;
    endSweep();
    // `span` is assigned only once the threshold has been passed, so this is
    // the whole question: a press that never became a sweep has none, and the
    // `click` behind this release is what creates. Asking `sweeping` as well
    // would read as prudent and be dead — the two are set on the same line.
    if (!s.ask) return;
    const rect = { top: s.clientY, left: s.colLeft, width: s.colWidth, height: 0 };
    if (s.ask.kind === 'allDay') {
      sweptAllDayFrac = s.fromFrac;
      oncreateallday(s.ask.firstDayMs, s.ask.lastDayMs, rect);
    } else {
      oncreate(s.ask.startMs, rect, s.ask.endMs);
    }
  }

  function onSweepKey(e: KeyboardEvent) {
    if (e.key !== 'Escape' || !sweep) return;
    // Cancelled: no form is asked for, and the release that follows must not be
    // read as the end of a sweep.
    e.stopPropagation();
    cancelSweep();
  }

  function cancelSweep() {
    if (!sweep) return;
    draggedNotClicked = sweep.sweeping;
    endSweep();
  }

  /**
   * Ends a sweep and takes its handlers back off `window`.
   *
   * The three removals are **not** covered by a spec and cannot be: identical
   * `(handler, options)` pairs are deduplicated by `addEventListener`, so a
   * leak never doubles anything, and every handler above returns immediately
   * once `sweep` is null. They earn their place by cost rather than by
   * behaviour — a window-level `pointermove` that fires on every mouse move for
   * the life of the view. The case that *was* observable is the unmount below.
   */
  function endSweep() {
    sweep = null;
    window.removeEventListener('pointermove', onSweepMove);
    window.removeEventListener('pointerup', onSweepEnd);
    window.removeEventListener('keydown', onSweepKey);
    window.removeEventListener('pointercancel', cancelSweep);
    window.removeEventListener('blur', cancelSweep);
  }

  /**
   * **A gesture cannot outlive the grid it was made in.**
   *
   * Both gestures hang their handlers off `window` on purpose — a pointer that
   * leaves the column must still be followed — and both take them off again
   * when they end. Neither ends if the component goes away first: switching to
   * Month unmounts this grid with the button still down, and the release then
   * lands in a closure belonging to a grid nobody is looking at. A sweep asked
   * `App` for a form on a span from a week that had gone; a **drag wrote**,
   * which is the same shape and costs a request to Google.
   *
   * Nothing else here needed a teardown, which is why there was none: every
   * other listener in this file is `$effect`-owned and Svelte removes it. These
   * two are added from an event handler, so they are this component's to clean
   * up. The drag half of this has been true since Task 3; it is fixed here
   * rather than left because the sweep was about to be a second copy of it.
   */
  // Every gesture's window listeners, not two of them: an unmount mid-drag
  // (a view switch from the keyboard) left the task, pin and draft drags
  // listening to a window they no longer belonged to.
  $effect(() => () => { endDrag(); endSweep(); endTaskDrag(false); endPinDrag(false); endDraftDrag(); });

  /**
   * The inline style for the ghost drawn over `day` while it is being swept,
   * or `null` when nothing is being swept there.
   *
   * §6 for the one gesture with no block to follow: without it the user drags
   * across nothing at all and a form appears afterwards carrying times they
   * never watched being chosen. Percentages of the column, like every other
   * position in this grid, so it lands wherever the column happens to be sized.
   */
  /** The form ghost's geometry in this day's column, clamped to it — a span
   *  that crosses midnight draws its slice in each column it touches, the
   *  same rule real events follow. */
  /** Where the all-day ribbon was drawn, kept past the release.
   *
   *  The draft has to stay *where the hand put it* — "the strip should not
   *  disappear but become an all-day strip which is not yet finalised"
   *  (2026-08-31). Anchoring the draft to the top of the column instead put
   *  it at midnight, which on a pane scrolled to the morning is off-screen:
   *  the ribbon still vanished, just for a different reason. Null when no
   *  sweep drew one, and then no grid ghost is drawn at all — an all-day
   *  form opened any other way has no position to claim. */
  let sweptAllDayFrac = $state<number | null>(null);

  /** How tall the all-day sweep's ribbon is drawn — half an hour of the
   *  column. Thin enough to read as a bar rather than a blackout, tall
   *  enough to see at a glance across seven columns. */
  const ALL_DAY_GHOST_MS = 30 * 60_000;

  /** Which sides of an all-day ribbon segment continue into the next column,
   *  so the run reads as one bar rather than a row of chips — the same
   *  `cl`/`cr` idiom `AllDayBand` uses for a span crossing a week edge. */
  function sweepEdges(day: { start_ms: number }): { cl: boolean; cr: boolean } {
    const ask = sweep?.ask;
    if (ask?.kind !== 'allDay') return { cl: false, cr: false };
    return { cl: day.start_ms > ask.firstDayMs, cr: day.start_ms < ask.lastDayMs };
  }

  /** `--ghost: <colour>;`, or nothing when there is no colour to declare and
   *  the stylesheet's `--accent` fallback should stand. A custom property
   *  rather than the declarations that read it, so the dashed border, the
   *  tint and the spine can never end up different colours. */
  const ghostInk = (color: string | null) => (color ? `--ghost:${color};` : '');

  function sweepStyle(day: { start_ms: number; end_ms: number }): string | null {
    const ask = sweep?.ask;
    if (!ask) return null;
    // The colour the form is about to open on. The gesture used to be
    // `--accent` on the grounds that no calendar had been chosen yet, but one
    // has: the create lands on the default calendar unless the form is told
    // otherwise, and drawing the sweep in anything else meant the tile changed
    // colour on release for no reason the user could see.
    const ink = ghostInk(createColor);
    // An all-day sweep draws a thin ribbon across the days it covers,
    // anchored at the height the press landed at. Not full columns: those
    // shouted, and half a screen of tint to say "three days" is more
    // emphasis than the fact deserves. The strip stays at the press height
    // rather than following the pointer, because for an all-day event the
    // vertical position means nothing and a ribbon that slid up and down
    // would keep implying it did.
    if (ask.kind === 'allDay') {
      if (day.start_ms < ask.firstDayMs || day.start_ms > ask.lastDayMs) return null;
      const span = day.end_ms - day.start_ms;
      const height = (ALL_DAY_GHOST_MS / span) * 100;
      const top = Math.min(Math.max(sweep!.fromFrac * 100, 0), 100 - height);
      return `${ink}top:${top}%;height:${height}%`;
    }
    if (sweep!.dayStartMs !== day.start_ms) return null;
    const span = day.end_ms - day.start_ms;
    const top = ((ask.startMs - day.start_ms) / span) * 100;
    const height = ((ask.endMs - ask.startMs) / span) * 100;
    return `${ink}top:${top}%;height:${height}%`;
  }

  // The remembered position belongs to one draft; when that draft is gone,
  // so is the claim on it.
  $effect(() => {
    if (!formPreview) sweptAllDayFrac = null;
  });

  function formPreviewStyle(day: { start_ms: number; end_ms: number }): string | null {
    if (!formPreview) return null;
    // The draft is drawn in the colour of the calendar it would be written to,
    // and follows the picker: switching calendar in the open form recolours
    // the tile, which is the whole point — "so it's visually more clear which
    // calendar I'm using to create a meeting" (2026-08-31).
    const ink = ghostInk(formPreview.color);
    // An all-day draft keeps the ribbon the sweep drew, moved to the top of
    // the column — where an all-day thing belongs, and a position that
    // claims no hour. Dates compared with dates: ISO strings sort
    // chronologically, and no missing midnight can shift the match.
    if (formPreview.kind === 'allDay') {
      if (sweptAllDayFrac === null) return null;
      const d = dateOf(day.start_ms);
      if (d < formPreview.firstDate || d > formPreview.lastDate) return null;
      const height = (ALL_DAY_GHOST_MS / (day.end_ms - day.start_ms)) * 100;
      const top = Math.min(Math.max(sweptAllDayFrac * 100, 0), 100 - height);
      return `${ink}top:${top}%;height:${height}%`;
    }
    const s = Math.max(formPreview.startMs, day.start_ms);
    const e = Math.min(formPreview.endMs, day.end_ms);
    if (e <= s) return null;
    const span = day.end_ms - day.start_ms;
    const top = ((s - day.start_ms) / span) * 100;
    const height = ((e - s) / span) * 100;
    return `${ink}top:${top}%;height:${height}%`;
  }

  /** The continuation edges for an all-day draft, so a multi-day one reads
   *  as one dashed bar exactly as its sweep did. */
  function formPreviewEdges(day: { start_ms: number }): { cl: boolean; cr: boolean } {
    if (formPreview?.kind !== 'allDay') return { cl: false, cr: false };
    const d = dateOf(day.start_ms);
    return { cl: d > formPreview.firstDate, cr: d < formPreview.lastDate };
  }

  /**
   * Hands the caller the clicked occurrence and closes this popover.
   *
   * `occ` and `rect` are captured by the *caller of this function* at render
   * time (see the `{@const}`s below), never read back off the module state
   * here: `closePopover` clears all of it on the next line, and both handlers
   * need values that survive that.
   */
  function relay(
    to: (occurrence: Occurrence, rect: Rect) => void,
    occurrence: Occurrence,
    rect: Rect,
  ) {
    closePopover();
    to(occurrence, rect);
  }

  // A successful "this one" RSVP against a bare master leaves `detail`
  // itself unchanged — the backend deliberately skips its local write-back
  // there (see `respond_to_event`'s own comment) — so nothing about the
  // response can be read back off `detail`. `EventPopover` reports the
  // response it just landed directly; recording it as an override, rather
  // than waiting on a re-fetch, is what makes the grid restyle without
  // waiting on the next sync.
  //
  // `id`/`startMs` are captured by the caller *at render time* (see the
  // `{@const}` below), not read back off `selectedId`/`selectedStartMs`
  // here: `respond()` is async and keeps running after this popover
  // unmounts, and a scrim click or another block opening in the meantime
  // would otherwise record the override under the wrong occurrence, or not
  // at all.
  //
  // Two things this deliberately does not do, both self-correcting:
  //
  // Answering with `scope: 'all'` restyles only the block that was clicked,
  // even though every occurrence of that series just changed. The override is
  // keyed by `id:startMs` and this only knows the one occurrence, so the rest
  // of the week keeps the payload's own colour until the next `week` lands —
  // at which point they all agree, and the clicked block's override is
  // evicted by the effect above for disagreeing with its baseline.
  //
  // A `scope: 'this'` RSVP against a bare master materialises an exception on
  // Google's side. The next sync stores that exception as a row of its own,
  // so the occurrence comes back with a *different* store row id — and this
  // override's key, built from the master's, can never match anything again.
  // It is inert rather than wrong (nothing renders against a key nothing
  // has), and the eviction effect cannot reach it either, since
  // `payloadResponse` returns `undefined` for it. It simply sits in the Map
  // until the app closes.
  function handleResponded(id: number, startMs: number, response: 'accepted' | 'tentative' | 'declined') {
    const baseline = payloadResponse(id, startMs);
    // Not in this week's payload (any more) — nothing to restyle, and
    // nothing to record a baseline against.
    if (baseline === undefined) { onresponded?.(); return; }
    const next = new Map(responseOverrides);
    next.set(overrideKey(id, startMs), { response, baseline });
    responseOverrides = next;
    // The override bridges the visible gap; this is what closes it for real.
    onresponded?.();
  }

  /** Horizontal panning (spec 2026-08-28 §3; continuous since 2026-09-03):
   *  the track follows the finger a column per column, hands whole days up
   *  as they are crossed, and settles when the fingers lift. The old rule was
   *  a day per 90px of wheel with nothing moving in between — the finger's
   *  travel and the column's never matched, and every day was a fetch away.
   *  A gesture begins only on a dominantly horizontal wheel, so scrolling
   *  through the hours stays native; once it has begun it keeps the axis
   *  until it settles, so a finger's small vertical wobble mid-swipe neither
   *  scrolls the hours nor stalls the track. */
  function wheelPan(e: WheelEvent) {
    // Ctrl+scroll zooms the hours (2026-09-03). `App` has already cancelled
    // the browser's own page zoom on every Ctrl+wheel, so this only has to
    // give the gesture a meaning; anchored on the pointer, and on the
    // *body's* frame even from the day headers above it, which share this
    // handler but not this scroller.
    if (e.ctrlKey) {
      e.preventDefault();
      if (bodyEl) zoomAnchorY = Math.max(0, e.clientY - bodyEl.getBoundingClientRect().top);
      zoomTo(hourPxAfterWheel(drawnPx, e.deltaY));
      return;
    }
    if (!onpan) return;
    const sideways = Math.abs(e.deltaX) > Math.abs(e.deltaY);
    // **Not movement (#127).** When a finger leaves the screen, WebKitGTK
    // follows its `pointerup` with one wheel event of its own whose deltaX
    // is the finger's speed in px/s, with the opposite sign to the swipe:
    // measured with a virtual touchscreen on 2.52.6, a rightward swipe of
    // `deltaX -46` steps ends in `+554` slow, `+1669` brisk, `+5512` fast.
    // Read as travel it threw the track days the wrong way, and fed the
    // same wrong speed to the settle. `endTouchPan` has already ended the
    // gesture; this only keeps the event from reaching anything else.
    const at = Number.isFinite(e.timeStamp) && e.timeStamp > 0 ? e.timeStamp : performance.now();
    if (Math.abs(at - touchLiftAt) < TOUCH_LIFT_WHEEL_MS) {
      if (sideways || panActive) e.preventDefault();
      return;
    }
    // Only a sideways event can be the tail: a vertical scroll straight
    // after a flick scrolls the hours. An event with no travel at all keeps
    // the tail's last size, or the next frame of it would read as a push.
    if (panTail) {
      if ((sideways || e.deltaY === 0) && momentumTail(panTail, e.deltaX, at)) {
        e.preventDefault();
        panTail = { sign: panTail.sign, abs: e.deltaX === 0 ? panTail.abs : Math.abs(e.deltaX), at };
        return;
      }
      panTail = null;
    }
    const tracking = panActive && !panSettling;
    if (!sideways && !tracking) return;
    e.preventDefault();
    if (!tracking) {
      // A new gesture, from rest or from inside a settle it interrupts.
      if (!panActive) panColWidth = colWidth();
      cancelAnimationFrame(snapRaf);
      cancelAnimationFrame(panFrame);
      panFrame = 0;
      panPending = 0;
      panSettling = false;
      panHanded = 0;
      panSamples = [];
      panTouch = touchDown;
      panAlignStart = panAlign ?? undefined;
      panDecay = NO_DECAY;
      panRunPeakV = 0;
      cancelPressGestures();
    }
    if (panColWidth <= 0) return;
    panActive = true;
    const gain = panTouch ? 1 : PAN_GAIN;
    let days = -(e.deltaX * gain) / panColWidth;
    // The samples keep the hand's own travel: the speed is the hand's.
    panSamples.push({ t: eventTime(e), days });
    if (panSamples.length > 12) panSamples.shift();
    const speed = Math.abs(velocityOf(panSamples));
    if (ACCELERATED_WHEEL && !panTouch && days !== 0 && speed * panColWidth / gain >= RESIST_PX_PER_MS) {
      const x = panHanded + panDays + panPending;
      days = resist(x, days, pageTarget(x, Math.sign(days), visible, panAlignStart));
    }
    if (!tracking) {
      movePan(days);
    } else {
      panPending += days;
      if (!panFrame) panFrame = requestAnimationFrame(flushPan);
    }
    // A Mac's momentum, begun at a strong swipe's speed: decide it now, a
    // page on. Waiting for the lull after it read the tail's speed, which is
    // never strong. A finger on the screen sends no momentum.
    panDecay = decayStep(panDecay, e.deltaX);
    panRunPeakV = panDecay.n === 0 ? speed : Math.max(panRunPeakV, speed);
    if (!panTouch && momentumBegun(panDecay) && strongAt(panRunPeakV)) {
      panTail = { sign: Math.sign(e.deltaX), abs: Math.abs(e.deltaX), at };
      settlePan(panRunPeakV);
      return;
    }
    clearTimeout(panLull);
    panLull = setTimeout(settlePan, PAN_LULL_MS);
  }
</script>

<svelte:window onkeydown={trackAlt} onkeyup={trackAlt} onpointermove={trackPointer}
  onpointerup={endTouchPan} onpointercancel={endTouchPan}
  onblur={() => { altHeld = false; hoveredOccurrence = null; }}
  bind:innerWidth={viewportWidth} bind:innerHeight={viewportHeight} />

<div class="grid" style="--cols:{renderedDays.length}; --visible:{visible}; --gutter:{gutterWidth()}" onwheel={wheelPan} onpointerdowncapture={notePress}>
  <div class="gutter head">
    {#if secondZone()}
      <!-- Which clock is which, Google's own layout: the convenience zone in
           the outer lane, the zone the grid actually lives in beside the
           columns it governs. Absent entirely with one clock — a ruler that
           has always been unlabelled does not grow a caption for nothing. -->
      <span class="zl z2">{zoneAbbrev(secondZone()!)}</span>
      <span class="zl z1">{zoneAbbrev(primaryZone)}</span>
    {/if}
  </div>
  <div class="track"><div class="cols" class:sliding={panActive} style:transform={trackTransform}>
  {#each renderedDays as d (d.start_ms)}
    <div class="head" class:today={d.start_ms === todayStart}
         class:keyboard={keyboardCursor?.dayStartMs === d.start_ms}>
      <!-- One line since 2026-09-04, by request: the day name, the number and
           the sky side by side rather than the name stacked over the other
           two. It gives the grid back a row's worth of height at the top of
           every week. Three grid tracks (1fr / auto / 1fr) rather than a
           flow, because the number must sit at the column's centre whether
           or not that day has a forecast — a week half-covered by weather
           must not have its numbers zigzag, which is the invariant the old
           absolutely-positioned `.wx` existed to keep. -->
      <span class="dow">{dayName(d.start_ms)}</span>
      <b>{new Date(d.start_ms).getDate()}</b>
      {#if weather?.get(dateKey(d.start_ms))}
        {@const wx = weather.get(dateKey(d.start_ms))!}
        <!-- Absent for any day the forecast does not cover — the past, the
             far future — so the header never guesses; the empty third track
             holds the number in place regardless. -->
        <!-- A button since the card (2026-09-07): the same label it was,
             now the way into the forecast for that day and, first of all,
             for which place. -->
        <button type="button" class="wx" class:stale={weatherStale}
                aria-label="Weather for {dayName(d.start_ms)} {new Date(d.start_ms).getDate()}: {wx.bucket}, {formatTemp(wx.tmax, temperatureUnit())}°{weatherStale ? ', possibly out of date' : ''}"
                onclick={(e) => {
                  e.stopPropagation();
                  onweather?.(d.start_ms, (e.currentTarget as HTMLElement).getBoundingClientRect());
                }}>
          <WeatherGlyph bucket={wx.bucket} size={15} />{formatTemp(wx.tmax, temperatureUnit())}°
        </button>
      {/if}
    </div>
  {/each}
  </div></div>
</div>

<!-- `openPopover` unchanged, and deliberately so: a chip hands it the same
     `UiEvent` + viewport rect an `EventBlock` does, and an all-day
     occurrence's `start_ms` is its own day (`commands::assemble_week` calls
     `to_ui` per expanded occurrence), which is exactly what
     `occurrenceStartMs` has to carry. -->
<!-- Tasks get a row of their own rather than a place in the all-day band:
     an event is a commitment at a time and a task is something to finish,
     and a band holding both makes the busiest strip on the screen busier.
     Drawn only when the visible week has something due, so a week with no
     tasks carries no chrome for them. -->
{#if anyTasks}
  <!-- The day columns' own track and gutter, for the all-day band's reason:
       the row's label sits over the hour ruler and its cells over the days,
       so it takes `--gutter` (wider with a second clock) and slides with the
       columns, or its chips shear off their days. -->
  <div class="trow" class:dragging={taskDrag?.moving} class:expanded={tasksRowOpen} style="--gutter:{gutterWidth()}">
    <div class="tgutter">TASKS</div>
    <!-- `quiet-scroll`, as the band's track and the body: open past 38vh it
         scrolls, and a scrollbar here would narrow the columns under it. -->
    <div class="track quiet-scroll"><div class="tcols" class:sliding={panActive}
         style="--cols:{renderedDays.length}; --visible:{visible}" style:transform={trackTransform}>
      {#each renderedDays as d (d.start_ms)}
        {@const dayTasks = rowTasksFor(d)}
        {@const open = tasksOpen.has(dateKey(d.start_ms))}
        <div class="tcell" data-start-ms={d.start_ms}
             class:drop={(taskDropMs === d.start_ms && taskDropMs !== taskDrag?.fromMs)
               || (paneLanding?.allDay === true && paneLanding.dayStartMs === d.start_ms)}>
          {#each open ? dayTasks : dayTasks.slice(0, TASK_ROW_CAP) as chip (chip.id)}
            {#if !inFlight(chip)}
              <div class="tchip" class:over={chip.overdue} style:--cal={calendarInk(chip.color)}>
                <input
                  type="checkbox"
                  checked={false}
                  disabled={!chip.canWrite || ticking.has(chip.id)}
                  aria-label="Complete {chip.summary}"
                  onchange={(e) => void tickTask(chip, e.currentTarget)}
                />
                <PriorityMarks priority={chip.priority} />
                <!-- The title is the grab handle: a button rather than the
                     whole chip, so the checkbox beside it stays its own
                     control instead of nesting inside one. -->
                <button class="tt" disabled={!chip.canWrite}
                        onpointerdown={(e) => startTaskDrag(chip, d.start_ms, e)}>{chip.summary}</button>
              </div>
            {/if}
          {/each}
          {#if dayTasks.length > TASK_ROW_CAP}
            <!-- Up to seven of these in a row, so each names its day to a
                 screen reader; the band's one button needs no day. -->
            <button class="tmore" type="button" aria-expanded={open}
                    onclick={() => toggleTasksOpen(dateKey(d.start_ms))}>
              {open ? 'Show fewer' : `+${dayTasks.length - TASK_ROW_CAP} more`}<span class="vh"> on {dayName(d.start_ms)} {new Date(d.start_ms).getDate()}</span>
            </button>
          {/if}
          <!-- The chip in flight, drawn in the column it would land in. -->
          {#if taskDropMs === d.start_ms && taskDrag?.moving}
            <div class="tchip landing" class:over={taskDrag.chip.overdue}
                 style:--cal={calendarInk(taskDrag.chip.color)}>
              <PriorityMarks priority={taskDrag.chip.priority} />
              <span class="tt">{taskDrag.chip.summary}</span>
            </div>
          {/if}
          <!-- A task from the Tasks pane, landing on this day with no hour. -->
          {#if paneLanding?.allDay && paneLanding.dayStartMs === d.start_ms}
            <div class="tchip landing" style:--cal={calendarInk(carried()?.color)}>
              <PriorityMarks priority={carried()?.priority ?? 0} />
              <span class="tt">{carried()?.summary}</span>
            </div>
          {/if}
        </div>
      {/each}
    </div></div>
  </div>
{/if}

<AllDayBand
  lanes={renderedLanes}
  events={week.all_day_events}
  overflow={renderedHidden}
  expanded={bandExpanded}
  onexpand={() => (bandExpanded = !bandExpanded)}
  columns={renderedDays.length}
  {visible}
  vis={renderVis}
  pan={panDays}
  sliding={panActive}
  dayStarts={renderedDays.map((day) => day.start_ms)}
  {keyboardCursor}
  onopen={openPopover}
/>

<div class="grid body quiet-scroll" class:creating={createMode} style="--cols:{renderedDays.length}; --visible:{visible}; --gutter:{gutterWidth()}; --hour-px:{Math.round(drawnPx)}px" bind:this={bodyEl} data-testid="week-body" onwheel={wheelPan} onpointerdowncapture={notePress}>
  <div class="hour-crop ruler" style:height={`${visibleHeight}px`}><div class="gutter" style={columnStyle(gutterDay)}>
    {#each HOURS as h}
      {#if secondZone()}
        <!-- The second clock's reading of this same rule — one instant, two
             spellings, which is the entire feature. Same top, so the eye can
             run straight across. -->
        <span class="z2" style="top:{hourFrac(gutterDay, h) * 100}%">
          {zoneGutterLabel(hourMs(gutterDay, h), secondZone()!, clockFormat())}</span>
      {/if}
      <span style="top:{hourFrac(gutterDay, h) * 100}%">{gutterLabel(h, clockFormat())}</span>
    {/each}
  </div></div>

  <div class="track"><div class="cols" class:sliding={panActive} style:transform={trackTransform}>
  {#each renderedDays as day, dayIndex (day.start_ms)}
    {@const isToday = day.start_ms === todayStart}
    {@const ghost = sweepStyle(day)}
    {@const layout = dayLayouts.get(day.start_ms) ?? { placed: day.placed, pins: [] }}
    <div class="hour-crop" style:height={`${visibleHeight}px`}><div class="col" role="group" style={columnStyle(day)} class:today={isToday}
         onpointermove={(e) => trackEventHover(day, e)}
         onpointerleave={() => { hoveredOccurrence = null; }}
         class:keyboard={keyboardCursor?.dayStartMs === day.start_ms}
         data-start-ms={day.start_ms}
         data-kbd-selected-day={keyboardCursor?.dayStartMs === day.start_ms ? '' : undefined}>
      <!-- Empty grid space, as a real control rather than a click handler on
           the column div: the role, the pointer target and the accessible name
           come with the element. First in the column so every block, rule and
           now-line paints over it, and `tabindex="-1"` because seven identical
           invisible tab stops per week would be noise — the keyboard route to
           the same form is `n`, which needs no target at all.

           Both a click and a press: a click creates at the half hour it landed
           in, exactly as it always has, and a press that then travels 4px
           sweeps a span out instead. The threshold is what keeps the older of
           the two working. -->
      <button
        class="newhere"
        aria-label="New event"
        tabindex="-1"
        onclick={(e) => startCreate(day, e)}
        onpointerdown={(e) => {
          // Right-click is the other spelling of "new event here" — but not
          // right-DRAG, which "a right-button drag over empty grid sweeps
          // nothing" pins: a create cannot ride `contextmenu`, which fires at
          // the press, before the gesture has a shape. So the press is only
          // remembered here, and the release below decides — the same
          // threshold discipline the left button's click/sweep split uses.
          if (e.button === 2) {
            rightPress = { x: e.clientX, y: e.clientY };
            return;
          }
          startSweep(day, dayIndex, e);
        }}
        onpointerup={(e) => {
          if (e.button !== 2 || !rightPress) return;
          const still = !beganDrag(e.clientX - rightPress.x, e.clientY - rightPress.y);
          rightPress = null;
          if (still) startCreate(day, e);
        }}
        oncontextmenu={(e) => e.preventDefault()}
      ></button>

      {#each HOURS as h}
        <div class="rule" style="top:{hourFrac(day, h) * 100}%"></div>
      {/each}

      <!-- Raised above saved events, including the one under the pointer.
           Pointer-transparent so the preview cannot interrupt its own sweep. -->
      {#if ghost}
        {@const edge = sweepEdges(day)}
        <div class="sweep" class:cl={edge.cl} class:cr={edge.cr} style={ghost}></div>
      {/if}

      <!-- The open form's live ghost: above the blocks (a draft usually
           overlaps something) and translucent and dashed so it reads as
           not-yet-real.
           It takes the pointer when it is a *timed* draft, because a draft
           should be placeable by hand the way a saved event is; an all-day
           ghost stays transparent to it, since the gesture that places one
           is the sideways sweep it must not interrupt. -->
      {#if formPreviewStyle(day)}
        {@const fedge = formPreviewEdges(day)}
        {@const grabbable = !!ondraftmove && formPreview?.kind === 'timed'}
        <button
          type="button"
          class="formghost" class:cl={fedge.cl} class:cr={fedge.cr}
          class:grabbable data-testid="form-preview" style={formPreviewStyle(day)}
          tabindex="-1"
          aria-hidden={grabbable ? undefined : 'true'}
          aria-label={grabbable ? 'Draft event — drag to move, drag an edge to resize' : undefined}
          onpointerdown={grabbable ? (e) => startDraftDrag(e, day) : undefined}
        >
          <!-- The resize cursor's home, and nothing else's — `EventBlock`'s
               own grips (#77), for #131: the draft's edges are resizable and
               said so nowhere, because a pseudo-element's `cursor` is not
               what the pointer lands on. Real elements are, and a spec can
               ask `elementFromPoint` what is under the edge. -->
          {#if grabbable && ghostHasGrips(day)}
            <span class="grip" style="top:0; height:{RESIZE_EDGE_PX}px" aria-hidden="true"></span>
            <span class="grip" style="bottom:0; height:{RESIZE_EDGE_PX}px" aria-hidden="true"></span>
          {/if}
        </button>
      {/if}

      <!-- A drag or sync can reorder the packed array. Keep focus and copy
           panels with their occurrence, never with its old array position. -->
      <!-- A pending copy keys apart: occurrences of one series share an id, so
           a card dropped onto its sibling's slot would otherwise share the
           sibling's key (review finding 2, 2026-10-09). -->
      {#each layout.placed as p (`${day.events[p.idx].id}:${day.events[p.idx].start_ms}${day.events[p.idx].pending ? ':p' : ''}`)}
        <EventBlock
          event={day.events[p.idx]}
          placed={p}
          {createMode}
          {calendars}
          onfocuschange={(focused) => {
            const event = day.events[p.idx];
            if (focused) {
              hoveredOccurrence = { day: day.start_ms, id: event.id, startMs: event.start_ms };
            } else if (hoveredOccurrence?.day === day.start_ms && hoveredOccurrence.id === event.id
              && hoveredOccurrence.startMs === event.start_ms) {
              // Removing a copy panel can blur it after hover has already
              // moved to a neighbor. Only release this event's expansion.
              hoveredOccurrence = null;
            }
          }}
          onopencopy={(copy, rect, thenEdit = false) => {
            draggedNotClicked = false;
            void openPopover({ ...day.events[p.idx], ...copy }, rect, thenEdit);
          }}
          hovered={hoveredPlacement?.day === day.start_ms && hoveredPlacement.idx === p.idx}
          overlapColors={hoverContext?.day === day.start_ms && hoverContext.idx === p.idx
            && combinedAt(day, hoverContext.idx) && hoverContext.peers.length > 1
            ? hoverContext.segments : []}
          copyHoverLane={hoverContext?.day === day.start_ms && hoverContext.idx === p.idx ? hoverContext.copyHoverLane : undefined}
          obscured={hoverContext?.day === day.start_ms && hoverContext.idx !== p.idx
            && hoverContext.peers.some(peer => peer.idx === p.idx)}
          onopen={openPopover}
          onedit={(ev, r) => { if (!ev.pending) openPopover(ev, r, true); }}
          ongrab={(ev, e) => {
            // A card still saving is not grabbed (pending-changes spec §2.6).
            // The flag is cleared as `startDrag`'s combined-block branch does:
            // this press starts no drag, so no release would clear it, and
            // the click that opens this card's details would be swallowed.
            if (ev.pending) { draggedNotClicked = false; return; }
            startDrag(ev, day, e);
          }}
          preview={previewFor(day.events[p.idx])}
          liveSpan={liveSpanFor(day.events[p.idx])}
          keyboardSelected={keyboardCursor
            ? cursorNamesEvent(keyboardCursor, day.start_ms, day.events[p.idx])
            : false}
        />
      {/each}

      <!-- Tasks due at an hour, among the meetings (2026-09-17, macOS
           Calendar's shape). Laid out with the events rather than over them
           (`dayLayouts`), one line tall, and dressed as the row's chips are:
           a checkbox first and a tint instead of a spine, because a task is
           something to finish and not a commitment at a time. -->
      {#each layout.pins as pin (pin.chip.id)}
        {@const chip = pin.chip}
        {@const width = 100 / pin.placed.columns}
        {@const moving = pinMoving(chip)}
        <!-- The press below is the marks' share of the title's drag, a
             pointer gesture only: the title <button> is the pin's handle
             for a keyboard and a screen reader, so the pin takes no role. -->
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div class="tchip tpin" class:dragging={moving} class:create-mode={createMode}
             style:--cal={calendarInk(chip.color)}
             style:top="calc({pin.placed.top * 100}% + {moving ? pinDrag!.topDeltaPct : 0}% + 1px)"
             style:height="{TASK_PIN_PX - 2}px"
             style:left="calc({pin.placed.column * width}% + 3px)"
             style:width="calc({width}% - 6px)"
             style:transform={moving && pinDrag!.dx !== 0 ? `translateX(${pinDrag!.dx}px)` : undefined}
             style:z-index={pin.placed.column + 1}
             onpointerdown={(e) => {
               // The marks drag as the title does; the title and the
               // checkbox handle their own presses.
               if ((e.target as Element).closest('.prio')) startPinDrag(chip, day, e);
             }}>
          <input
            type="checkbox"
            checked={false}
            disabled={!chip.canWrite || ticking.has(chip.id)}
            aria-label="Complete {chip.summary}"
            onchange={(e) => void tickTask(chip, e.currentTarget)}
          />
          <PriorityMarks priority={chip.priority} />
          <!-- The title is the grab handle, as in the row. While it moves
               it reads the hour it would land on, the way a dragged block's
               card reads its span. -->
          <button class="tt" disabled={!chip.canWrite}
                  aria-label="{chip.summary}, due {formatClock(chip.dueMs, clockFormat())}"
                  oncontextmenu={(e) => e.preventDefault()}
                  onpointerdown={(e) => startPinDrag(chip, day, e)}>{#if moving}<span class="tclock">{formatClock(pinDrag!.landedMs, clockFormat())}</span>{/if}{chip.summary}</button>
        </div>
      {/each}

      <!-- A task from the Tasks pane, landing at an hour: drawn as the pin it
           will become, reading the time it would be due, as a dragged pin's
           card does. -->
      {#if paneLanding && !paneLanding.allDay && paneLanding.dayStartMs === day.start_ms}
        <div class="tchip tpin landing" style:--cal={calendarInk(carried()?.color)}
             style:top="calc({((paneLanding.dueMs - day.start_ms) / (day.end_ms - day.start_ms)) * 100}% + 1px)"
             style:height="{TASK_PIN_PX - 2}px" style:left="3px" style:width="calc(100% - 6px)">
          <PriorityMarks priority={carried()?.priority ?? 0} />
          <span class="tt"><span class="tclock">{formatClock(paneLanding.dueMs, clockFormat())}</span>{carried()?.summary}</span>
        </div>
      {/if}

      {#if isToday}
        <div
          class="now"
          style="top:{((nowMs - day.start_ms) / (day.end_ms - day.start_ms)) * 100}%"
        ></div>
      {/if}
    </div></div>
  {/each}
  </div></div>
</div>

{#if sweep && sweepFeedback}
  <div class="sweep-feedback" role="status" aria-label="New event duration"
    bind:clientWidth={feedbackWidth} bind:clientHeight={feedbackHeight}
    style:left="{Math.max(8, Math.min(sweep.clientX + 16, viewportWidth - feedbackWidth - 8))}px"
    style:top="{Math.max(8, sweep.clientY + 16 + feedbackHeight > viewportHeight - 8
      ? sweep.clientY - feedbackHeight - 16 : sweep.clientY + 16)}px">
    <strong>{sweepFeedback.duration}</strong>
    <span>{sweepFeedback.range}</span>
  </div>
{/if}

{#if selectedId !== null && selectedStartMs !== null && anchor && detail}
  <!-- `id`/`startMs` are captured *now*, at this render, not read back off
       `selectedId`/`selectedStartMs` inside the callback below. `respond()`
       is async and keeps running after this block unmounts — a scrim click
       or Escape while an RSVP is still in flight clears the selection (or,
       after another block is opened, replaces it) before the response
       lands. Reading the module-level state at that point would restyle
       the wrong block or nothing at all; closing over the pair captured
       here restyles the one block this popover was ever open for,
       regardless of what has since been clicked. -->
  {@const id = selectedId}
  {@const startMs = selectedStartMs}
  <!-- `endMs` falls back to `startMs` only to satisfy the type: the `{#if}`
       above already proves a block is selected, and `selectedEndMs` is
       assigned and cleared in lockstep with `selectedStartMs`, so the
       fallback is unreachable. Written this way rather than added to the
       `{#if}` because a fourth condition there would suggest the three
       states can disagree. -->
  {@const occurrence = { detail, startMs, endMs: selectedEndMs ?? startMs }}
  {@const rect = anchor}
  {#key detail.id}
  <!-- The details as a pending edit left them (part 2 spec §1.3); Edit and
       Delete are already hidden by the popover's own lock. -->
  <EventPopover
    detail={overlayDetail(detail, pendingChanges(), startMs)}
    {calendars}
    copies={selectedEvent?.copies}
    onchoosecopy={(copy) => { if (selectedEvent) void openPopover({ ...selectedEvent, ...copy }, rect); }}
    {anchor}
    occurrenceStartMs={startMs}
    occurrenceEndMs={occurrence.endMs}
    onclose={closePopover}
    onresponded={(r) => handleResponded(id, startMs, r)}
    onedit={() => relay(onedit, occurrence, rect)}
    ondelete={() => relay(ondelete, occurrence, rect)}
    onhide={() => relay(onhide, occurrence, rect)}
    oncopy={() => oncopy(occurrence)}
    onduplicate={onduplicate ? () => relay(onduplicate!, occurrence, rect) : null}
  />
  {/key}
{/if}

<style>
  /* Clipped **vertically only** (#116). The crop exists to cut the hours
     outside the visible range, which is a vertical question — but `overflow:
     clip` cut sideways too, and a move preview is a `translateX`: one column
     over put the whole block outside its own day's box and the user watched
     their event vanish mid-drag. The drop still landed correctly, so every
     write test passed and only the painting was wrong.

     `visible` survives beside `clip` rather than computing to `auto` — the
     one pairing the spec allows — so this keeps the vertical cut and adds no
     scroll container. The track below still clips the week horizontally,
     which is what stops a dragged block escaping into the ruler. */
  .hour-crop { overflow-x: visible; overflow-y: clip; min-width: 0; }
  /* Real headroom works in WebKit too; overflow-clip-margin alone does not.
     The negative margin keeps hour labels aligned with the event grid. */
  .ruler { padding-top: 8px; margin-top: -8px; }
  .creating .newhere { cursor: crosshair; }
  /* `--gutter` from `secondzone.svelte`'s one exported width: 44px alone,
     wider when the second clock takes the outer lane. A var rather than two
     hardcodings because the head row here, the body row below and the
     all-day band between them must all move together or the columns shear. */
  .grid { display: grid; grid-template-columns: var(--gutter, 44px) 1fr; }
  /* The track (2026-09-03): the ruler stays put and the columns slide past
     it. `.cols` is as many columns wide as the payload has days, each
     exactly a visible column wide, pulled left by the padding before the
     window and pushed by the finger's travel — so at rest, with the window
     alone drawn, it is 100% wide at offset zero, the grid this was before
     it could slide. A margin rather than a transform, deliberately: a
     transformed ancestor becomes the containing block of every
     `position: fixed` descendant, and EventBlock's tooltip is one. `clip`
     rather than `hidden`, because `hidden` on one axis turns the other into
     a scroller, and this must never scroll the hours on its own. */
  .track { min-width: 0; overflow-x: clip; }
  .cols { display: grid; grid-template-columns: repeat(var(--cols), 1fr);
          width: calc(100% * var(--cols) / var(--visible)); }
  /* Moved by transform only while sliding (2026-09-03): a margin re-laid
     out three weeks of columns on every wheel event, and that was the lag.
     A transform is the compositor's alone — but a transformed ancestor is
     the containing block of every `position: fixed` descendant, and
     EventBlock's tooltip is one, so the transform exists only during the
     gesture, when nothing is being hovered, and the tooltip is hidden for
     its duration. At rest there is no transform at all and the window's
     first column sits at the track's edge by construction. The percentage
     is of `.cols`' own width, `--cols` columns wide. */
  /* The offset itself is set inline (`trackTransform`), on this element
     alone. It used to be custom properties on the grid's root, and a custom
     property inherits: every wheel event restyled every column, hour rule
     and block beneath it, 10–15 ms an event at a quarter of this laptop's
     speed, which is what a balanced power profile felt like (2026-09-15). */
  .cols.sliding { will-change: transform; }
  .cols.sliding :global(.tip) { display: none; }
  /* The last of this component's three roots, and the only one that stretches:
     the day-name row and the all-day band above it are content-sized, so
     `flex: 1` here means "the rest of whatever App's `main` has left", rather
     than the `calc(100vh - 150px)` guess this replaced. It shrinks below its
     1200px of columns and scrolls them rather than pushing the window, and
     `overflow-y` is what buys that: a flex item whose overflow is not
     `visible` has no automatic minimum size, so no `min-height: 0` is needed
     beside it. Measured — adding one moves nothing, at 400px or at 720p. */
  /* 8px of headroom, for the ruler's first labels: every label centres on
     its rule (`translateY(-50%)` below), so hour 0's top half has always
     hung above this box's edge and been clipped at scroll-top. Half a "00"
     was furniture nobody missed; the second zone made that same label read
     "21:30" and the clipping started hiding information (reported
     2026-08-26, the first field run of v0.6.0). Padding rather than a
     special case for hour 0: the rules position as fractions *inside* the
     columns, so everything — labels, rules, blocks, the now line — shifts
     down together and nothing can shear. */
  .body { flex: 1; overflow-y: auto; position: relative; padding-top: 8px; }

  .head { text-align: center; font-size: 11px; color: var(--muted);
          letter-spacing: .05em; padding-bottom: 8px; }
  /* The day headers only: `.gutter.head` above the ruler carries the two
     zone labels and wants none of this. The outer tracks are equal, so the
     number holds the column's centre whatever sits beside it, and a
     container query rather than a window one because what runs out of room
     is the *column*, which the window's width alone cannot say (seven of
     them, or three, or one). */
  .head:not(.gutter) { display: grid; grid-template-columns: 1fr auto 1fr;
                       align-items: center; column-gap: 6px;
                       container-type: inline-size; }
  .dow { justify-self: end; }
  /* The sky, at the number's own size, in the day name's muted voice.
     Tabular °digits, so a week of temperatures forms a row the eye can run
     across. Dropped below a column width that cannot hold it: a clipped
     forecast is worth less than the date it would crowd. */
  .wx { justify-self: start; display: inline-flex; align-items: center; gap: 3px;
        font-size: 15px; font-weight: 500; letter-spacing: -.02em;
        color: var(--muted); font-variant-numeric: tabular-nums;
        /* A button that looks exactly like the label it replaced. */
        appearance: none; -webkit-appearance: none; background: none; border: 0;
        padding: 0; margin: 0; font-family: inherit; cursor: pointer; }
  .wx:hover, .wx:focus-visible { color: var(--text); }
  /* Faded, not hidden: the number is still the best one there is, and the
     fade is what makes somebody click and find out it is two days old. */
  .wx.stale { opacity: .45; }

  /* The tasks row. Quieter than the all-day band above it: a task is
     something to finish rather than a commitment at a time, and the row
     says so by being flatter — no fill of the calendar's colour, a tick
     instead of a spine, and a checkbox as the first thing in it. */
  /* `.grid`'s two tracks, and `--gutter` set on the row itself: it sits
     outside `.grid`, so an inherited one never reached it, and the label
     column shrank to the word "TASKS" — close enough to 44px to pass for
     aligned with one clock, and well short of the 104px two clocks take,
     which drew each chip half over the day before (reported 2026-09-17
     with a screenshot). */
  .trow { display: grid; grid-template-columns: var(--gutter, 44px) 1fr;
          border-top: 1px solid var(--hairline);
          border-bottom: 1px solid var(--hairline);
          background: color-mix(in srgb, var(--text) 3%, transparent); }
  .trow.dragging { cursor: grabbing; }
  .tgutter { font-size: 9.5px; color: var(--muted); letter-spacing: .06em; text-align: right;
             padding: 7px 8px 0 0; }
  /* `.cols`, and for its reasons: as many columns as are drawn, each a
     visible column wide, moved by transform only while sliding. */
  .tcols { display: grid; grid-template-columns: repeat(var(--cols), minmax(0, 1fr));
           width: calc(100% * var(--cols) / var(--visible)); padding: 4px 0; }
  .tcols.sliding { will-change: transform; }
  /* Inset 3px each side, as a timed block is, so a chip's edges stand over
     the edges of the meetings in its column. */
  .tcell { min-width: 0; display: flex; flex-direction: column; gap: 2px; padding: 0 3px; }
  /* #227: the band's own "+N more" look, a quiet line under the chips. */
  .tmore { align-self: flex-start; appearance: none; -webkit-appearance: none;
           font: inherit; font-size: 11px; color: var(--muted);
           background: none; border: 0; padding: 0 2px; cursor: pointer; }
  .tmore:hover, .tmore:focus-visible { color: var(--text); text-decoration: underline; }
  .trow.expanded .track { max-height: 38vh; overflow-y: auto; }
  .tcell.drop { background: color-mix(in srgb, var(--accent) 7%, transparent);
                box-shadow: inset 1px 0 0 0 color-mix(in srgb, var(--accent) 40%, transparent),
                            inset -1px 0 0 0 color-mix(in srgb, var(--accent) 40%, transparent); }
  /* Not `.chip`: the all-day band already owns that name, and a spec
     asking for one would find both. */
  .tchip { display: flex; align-items: center; gap: 6px; min-width: 0;
          font-size: 11.5px; font-weight: 500; padding: 2px 7px;
          border-radius: var(--event-chip-radius, 4px);
          background: color-mix(in srgb, var(--cal) 10%, var(--bg));
          color: var(--text); }
  .tchip.over { background: color-mix(in srgb, var(--error) 12%, var(--bg)); }
  .tchip.landing { outline: 1px solid var(--accent); cursor: grabbing; }
  /* 50 is the drag band — `.ev.dragging` and `.tpin.dragging`. It was 60,
     which is the Settings scrim's, and nothing but the band system keeps a
     grid decoration from painting over a modal. */
  .tpin.landing { z-index: 50; pointer-events: none; opacity: .9; }
  .tchip input { width: 11px; height: 11px; flex: 0 0 11px; margin: 0; }
  .tt { appearance: none; -webkit-appearance: none; font: inherit; border: 0; background: none;
        color: inherit; padding: 0; text-align: left; min-width: 0; cursor: grab;
        touch-action: none; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .tt:disabled { cursor: default; }
  /* In the hour grid: placed like a block, one line, above the rules. */
  /* A container, for the marks below: what runs out of room is the pin,
     which a meeting or another pin can halve or third. Its width is always
     set inline, so containing it costs the layout nothing. */
  .tpin { position: absolute; box-sizing: border-box; padding: 0 6px; gap: 5px;
          container-type: inline-size; }
  .tpin .tt { flex: 1; line-height: 1; }
  /* The marks never shrink (`PriorityMarks`), so in a pin sharing its column
     three ways they took the title's last pixels: the checkbox, the gaps and
     `!!!` came to ~30px of a ~25px inside, the title went to 0 and there was
     nothing left to point at or grab. Below 42px inside, where `!!!` would
     leave the title under 2ch, the marks leave the paint but not the
     accessibility tree (`.vh`'s rules), so the title is as wide as a pin
     with no priority. The hover lift widens the pin to its column, and they
     come back with the whole title. */
  /* Lifted, the marks are part of the handle. A left-lane pin cannot grow
     leftward (its left edge is the column's), so the marks come back where
     the title began and the pointer that lifted it is on them: the lift holds
     over the marks (below), a press on them drags (`onpointerdown` on the
     pin), and they reach across the gap to the title so no pixel between the
     two drops it. */
  .tpin :global(.prio) { margin-right: -5px; padding-right: 5px; cursor: grab; touch-action: none; }
  @container (max-width: 42px) {
    .tpin :global(.prio) { position: absolute; width: 1px; height: 1px; margin: -1px; padding: 0;
                           border: 0; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
  }
  /* `EventBlock`'s hover lift, for its reason: a task squeezed into half a
     column beside a meeting reads "Call the …" until it is pointed at.
     `!important` against the inline geometry, as there. */
  /* **Hovering the title lifts it, not hovering the pin.** The lift moves the
     pin's left edge to the column's, which moved the checkbox out from under
     the pointer reaching for it — 86px on a right-lane pin — and slid the
     title into the space it left. The title is the drag handle, so a tick
     became a drag; CI caught it as `<button class="tt"> intercepts pointer
     events` and it reproduces every time. Keyed off `.tt` the geometry cannot
     move while the checkbox is the target, and reading a squeezed title still
     works: a pin in a middle or right lane grows leftward and keeps its
     right edge, so the point being hovered stays inside the title. The
     left lane's grows rightward, and the marks it brings back push the title
     ~13px right, under the pointer: keyed off the title alone, the pin
     shrank, the title slid back and it lifted again, on every mouse move in
     WebKit (Chromium never lifted). So the marks hold the lift as well. */
  .tpin:has(.tt:hover, :global(.prio):hover):not(.create-mode) { left: 3px !important; width: calc(100% - 6px) !important;
                                  z-index: 20 !important; box-shadow: 0 4px 14px rgba(0, 0, 0, .5); }
  .tpin.dragging { z-index: 50 !important; opacity: .85; outline: 1px solid var(--accent); }
  .tpin.create-mode { pointer-events: none; }
  .tclock { font-variant-numeric: tabular-nums; opacity: .7; margin-right: 5px; }
  @container (max-width: 104px) { .wx { display: none; } }
  .head b { font-size: 15px; color: var(--text);
            font-weight: 500; letter-spacing: -.02em; }
  .head.today b { background: var(--accent-fill); color: var(--on-accent); width: 23px; height: 23px;
                  line-height: 23px; border-radius: 50%; font-weight: 600; }
  .head.keyboard:not(.today) b { color: var(--accent); font-weight: 650; }

  /* No column borders: the grid reads through alignment, not rules (spec §7.1). */
  /* 70px per hour (24 x 70 = 1680), up from 50 (2026-08-14): at 50 a
     typical laptop pane put ~19 hours on screen at once and every slot was
     a sliver — macOS shows about ten. This is a *floor on slot height*, not
     a cap on hours: the pane divided by 70 is what fits, so a small window
     shows ~12 hours and a tall monitor simply shows more. The initial
     scroll, the sweep math and the hour rules are all fractions of the
     column, so nothing else knows the number — which is what made it
     zoomable (2026-09-03): `--hour-px` is `hourPx`, 70 until a pinch,
     Ctrl+scroll or Ctrl+=/- says otherwise, and `zoom.ts` holds the range. */
  .col { position: relative; min-height: calc(var(--hour-px, 70px) * 24); }
  .col.today { background: var(--today-tint); border-radius: 6px; }
  .col.keyboard { box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 45%, transparent);
                  border-radius: 6px; }

  .gutter { position: relative; }
  /* 11.5px at .85, up from 10.5 at .7 (2026-08-26, by request twice over):
     the ruler was the faintest text on the grid — fine as furniture, hard
     to actually read a meeting's hour off — and once a second clock stood
     beside it, the two lanes were indistinguishable in rank. */
  .gutter span { position: absolute; right: 8px; font-size: 11.5px; color: var(--muted);
                 opacity: .85; transform: translateY(-50%); font-variant-numeric: tabular-nums; }
  /* The second clock's lane, one step down in both size and wash — the
     hierarchy is the point: the primary is the ruler the grid obeys, the
     second an annotation about it, and quieting the annotation says so
     without the primary having to shout. Offset past the primary labels so
     the two columns of digits stay columns. */
  .gutter span.z2 { right: 60px; font-size: 10.5px; opacity: .55; }

  /* The zone captions over the ruler, only rendered when there are two
     clocks to tell apart. Small on purpose — they are column headers for
     digits, not content — and bottom-aligned so they sit just over the
     first labels the way the day names sit over their columns.

     The outer caption anchors LEFT while its digits anchor right, and the
     width cap is load-bearing: two "GMT+X:30"-shaped names right-anchored
     to adjacent lanes met in the middle and read as one mashed string
     ("GMT+3GMT+5:30" on the first field run, 2026-08-26). Left vs right
     anchoring keeps the gap where the names are widest, and the ellipsis
     bounds the worst pair the tz database can produce. */
  .zl { position: absolute; bottom: 8px; font-size: 9px; color: var(--muted);
        letter-spacing: .04em; max-width: 46px; overflow: hidden;
        text-overflow: ellipsis; white-space: nowrap; }
  /* The captions carry their lanes' own ranks. */
  .zl.z2 { left: 4px; opacity: .55; }
  .zl.z1 { right: 8px; opacity: .85; }

  /* Fills the column, paints nothing, and sits under everything else in it —
     it is first in the DOM and every sibling that could cover it is either
     positioned later or explicitly transparent to the pointer below. */
  .newhere { appearance: none; -webkit-appearance: none; position: absolute; inset: 0;
             background: none; border: 0; padding: 0; margin: 0; font: inherit;
             cursor: cell; }

  /* `pointer-events: none` on both, and load-bearing — measured, not assumed.
     They are positioned *after* `.newhere` in the column, so without this the
     hour lines and the current-time line swallow the click instead: probed in
     both engines, a point within half a pixel of an hour line returns `.rule`
     from `elementFromPoint`, and further away returns `.newhere`. That is a
     1px dead band every hour, sitting exactly on the line somebody aims
     at to make a 10:00 meeting. `WeekGrid`'s "clicking exactly on an hour
     line" spec fails the moment the declaration on `.rule` goes.

     `.now` is the same geometry — plus a 7px dot — and gets the same treatment
     for the same reason, but has no spec of its own: it renders only in
     today's column, and every fixture here is anchored on a Monday fixed in
     the past precisely so that nothing driven by the real wall clock can
     appear (see `MON` in fixtures.ts). Reaching it would mean a fixture whose
     week moves with the calendar, which is a worse trade than an unspec'd
     one-line declaration. */
  .rule { position: absolute; left: 0; right: 0; border-top: 1px solid var(--hour-rule);
          pointer-events: none; }

  /* The span being swept out, drawn as the event it is about to become: the
     same 6px radius and the same left spine an `EventBlock` has, so what the
     gesture promises and what appears afterwards read as the same object.
     `--ghost` is the calendar the create would land on, declared inline by
     `sweepStyle`; `--accent` stands in when there is no such calendar. */
  .sweep { position: absolute; left: 3px; right: 3px;
           border-radius: var(--event-card-radius, 6px);
           background: color-mix(in srgb, var(--ghost, var(--accent)) 14%, var(--bg));
           box-shadow: inset 2px 0 0 0 var(--ghost, var(--accent));
           pointer-events: none; z-index: 50; }
  .sweep-feedback { position: fixed; z-index: 70; pointer-events: none;
                    display: flex; flex-direction: column; gap: 3px;
                    padding: 7px 10px; border-radius: 6px;
                    border: 1px solid var(--accent); background: var(--surface);
                    color: var(--text); box-shadow: 0 3px 12px rgba(0, 0, 0, .3);
                    max-width: calc(100vw - 16px); font-size: 12px; }
  .sweep-feedback strong { font-size: 13px; }
  /* A multi-day ribbon: square off the edges that continue, and drop the
     spine on every segment but the first, so N columns read as one bar and
     not as N separate events. A continuing edge sits at **0** — the column's
     own boundary, which its neighbour also starts at, so the two meet
     exactly. Negative values put the edge *outside* the column instead: the
     first attempt used -4px both sides, overlapping by 8px, and two
     translucent fills stacked there drew a bright seam at every join — the
     very thing joining them was meant to remove. Measured, not eyeballed. */
  .sweep.cl { left: 0; border-top-left-radius: 0; border-bottom-left-radius: 0;
              box-shadow: none; }
  .sweep.cr { right: 0; border-top-right-radius: 0; border-bottom-right-radius: 0; }
  /* The dashed draft continues the same way, so releasing the button
     changes the ribbon's dress and not its shape. */
  .formghost.cl { left: 0; border-top-left-radius: 0; border-bottom-left-radius: 0;
                  border-left: 0; }
  .formghost.cr { right: 0; border-top-right-radius: 0; border-bottom-right-radius: 0;
                  border-right: 0; }

  /* The form's draft, dressed as not-yet-real: dashed where every real
     block is solid, tinted rather than filled so whatever it covers still
     reads through — and in the colour of the calendar it would be written
     to, which the open form can change under it (`--ghost`, declared inline
     by `formPreviewStyle`; `--accent` when the calendar lends no colour). */
  /* A <button> for the reason `.ev` is one: it is grabbed, and an element
     with a pointer handler owes the keyboard and the screen reader an
     answer. `appearance` cleared for `.ev`'s reason too — WKWebView keeps
     native chrome otherwise. Never a tab stop: the keyboard route to these
     times is the form's own fields, which are two tabs away and can say
     "09:30" exactly. */
  .formghost { appearance: none; -webkit-appearance: none; padding: 0;
               position: absolute; left: 3px; right: 3px;
               border-radius: var(--event-card-radius, 6px);
               background: color-mix(in srgb, var(--ghost, var(--accent)) 18%, transparent);
               border: 1.5px dashed var(--ghost, var(--accent));
               pointer-events: none; z-index: 6; }
  /* Only a timed draft is grabbed, and it wears the same cursors a saved
     block does — `grab` over the body, `ns-resize` in the same
     `RESIZE_EDGE_PX` band at each end — so the gesture is discoverable by
     the hand rather than only by being told about it. */
  /* Above the form's scrim, which is `position: fixed; inset: 0; z-index: 40`
     and otherwise swallows every press on the grid behind it — the draft
     would be visibly there and untouchable. 41 rather than 42 so the form
     itself still wins: `.pop` is also 41 and `App` renders the form after
     the grid, so paint order puts the panel over the ghost where they
     overlap. Neither `.col` nor `.body` creates a stacking context, so these
     numbers compare directly. */
  .formghost.grabbable { pointer-events: auto; cursor: grab; touch-action: none;
                         z-index: 41; }
  .formghost .grip { position: absolute; left: 0; right: 0; cursor: ns-resize; }

  /* The loudest thing on screen, deliberately. */
  .now { position: absolute; left: 0; right: 0; border-top: 1.5px solid var(--now); z-index: 5;
         pointer-events: none; }
  .now::before { content: ''; position: absolute; left: -3px; top: -3.5px;
                 width: 7px; height: 7px; border-radius: 50%; background: var(--now); }
</style>
