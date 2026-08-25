import type {
  UiEvent, Placed, Lane, WeekPayload, MonthPayload, MonthRow, YearPayload, YearMonth,
  BigYearPayload, RibbonRow,
} from '../src/lib/api';
import type { AppStatus } from '../src/lib/status';
import { dateKey, type DayWeather, type WeatherReport } from '../src/lib/weather';
import type { Task } from '../src/lib/tasks';
import type { Calendar } from '../src/lib/calendars';
import type { Proposal } from '../src/lib/proposal';
import type { Attendee, EventDetail } from '../src/lib/eventdetail';
import type { Rect } from '../src/lib/position';
import { blankValue, valueFromDetail, type EventFormValue } from '../src/lib/eventform';
import { daysFromMonth, daysFromWeek } from '../src/lib/filmstrip';
// A *generated* fixture — see `crossZoneWeek` at the bottom of this file, and
// `src-tauri/src/golden.rs` for why one payload in here is not written by hand.
// Never edit the JSON; `OMACAL_REGENERATE_GOLDEN=1 cargo test --workspace`
// rewrites it, and an ordinary `cargo test` fails when it has gone stale.
// The `with { type: 'json' }` attribute is not decoration: this file is loaded
// two ways — by Vite for the browser harness, and by Node for the Playwright
// runner — and Node's ESM loader refuses a JSON module without it.
import crossZoneWeekGolden from './generated/cross-zone-week.json' with { type: 'json' };

// `ViewSwitcher`'s own `View` union isn't imported here: it lives in a
// `<script module>` block, which plain `tsc` (this file's own
// `tsconfig.test.json` check, unlike `svelte-check`'s svelte-aware pass)
// resolves through the generic `*.svelte` ambient module — default export
// only, no named `View`. A literal union avoids a second, driftable copy of
// the type declaration while still type-checking `header()`'s own call sites.
type View = 'day' | 'week' | 'month' | 'year' | 'bigyear';

const H = 3_600_000;
// Fixed well in the past (not just "a Monday", but a Monday that will never
// again be *today*) so WeekGrid's today-highlight and current-time line —
// both driven by the real wall clock, not this fixture — never render into
// the committed baselines. A future-dated Monday would eventually collide
// with a real run date and make every screenshot in this file flaky forever.
/** Monday 2024-01-01 00:00:00 UTC. */
export const MON = 1_704_067_200_000;

// …and the clock the WeekGrid specs freeze to, which is what turns the
// paragraph above from a hope into a fact.
//
// "A Monday that will never again be today" is true, but nothing was asserting
// it: `weekgrid-empty.png` and `weekgrid-populated.png` were stable because the
// *run date* happened to fall outside the fixture week, not because anything
// made it so. Change `MON` to a current week — or run the suite in a year that
// somehow lands on it — and both baselines gain an accent day-number pill, a
// tinted column and a red current-time line, none of which any spec asks for.
//
// Deliberately outside `MON`'s week, so the committed baselines are exactly the
// ones this replaced; `the today-highlight and the current-time line appear
// when today is on screen` is the spec that stops that being vacuous, by moving
// the clock *into* the week and asserting both marks arrive. Noon rather than
// midnight, for the reason `MONTH_2026_NOW` is not midnight: a boundary instant
// is the one value a fencepost error agrees with.
/** Thursday 2026-06-11 12:00 UTC — a fixed instant far outside `MON`'s week. */
export const WEEK_NOW = Date.UTC(2026, 5, 11, 12);

/** Wednesday of `MON`'s week at 10:30 UTC — the clock the today-highlight spec
 *  uses, so "today" really is the third column and the current-time line has a
 *  non-degenerate position to take (43.75% down the day, not 0% or 100%). */
export const WEEK_NOW_INSIDE = MON + 2 * 24 * H + 10 * H + 30 * 60_000;

// `Header`'s "Synced …" text calls `relativeTime` with the real wall clock, so
// a fixture timestamp alone is not enough to keep it inert — the spec must
// also freeze the page clock (via `page.clock.setFixedTime`) to this instant
// before navigating. One hour into the fixed Monday, well clear of MON itself.
/** The instant the Header spec freezes `Date.now()` to. */
export const FIXED_NOW = MON + H;

// The App specs need two *adjacent* weeks that fall in different months, so a
// stale repaint is visible in the header title as well as in the grid. The
// week of Monday 2024-01-29 is followed by the week of Monday 2024-02-05.
/** Monday 2024-01-29 00:00:00 UTC — the week `App.svelte` opens on. */
export const APP_MON = Date.UTC(2024, 0, 29);
/** Midday of that Monday: what the App specs freeze `Date.now()` to. */
export const APP_NOW = APP_MON + 12 * H;
/** Five minutes before `APP_NOW`, so the header reads "Synced 5 min ago". */
export const APP_FIVE_MIN_AGO = APP_NOW - 5 * 60_000;

const ev = (o: Partial<UiEvent> & { title: string; start_ms: number; end_ms: number }): UiEvent => ({
  id: Math.floor(o.start_ms / 1000),
  location: null,
  color: '#5b8def',
  response: 'accepted',
  is_all_day: false,
  // Solo, one-off, no meeting — the quiet defaults; the fixtures that are
  // *about* the list row's meta declare their own.
  attendees: 0,
  recurring: false,
  conference: null,
  // Nobody has declined: the quiet default again, and the one every fixture
  // that predates the mark describes.
  all_guests_declined: false,
  // Busy and default visibility: what every event was before Show as and
  // visibility were read, so every older fixture draws exactly as it did.
  transparency: 'opaque',
  visibility: 'default',
  ...o,
});

const placed = (top: number, height: number, column = 0, columns = 1, idx = 0): Placed =>
  ({ idx, column, columns, top, height });

const day = (offset: number, events: UiEvent[], p: Placed[]) => ({
  start_ms: MON + offset * 24 * H,
  end_ms: MON + (offset + 1) * 24 * H,
  events,
  placed: p,
});

/** An empty week anchored anywhere — `emptyWeek` below is this at `MON`, which
 *  is what every component fixture in this file wants. The App-level write
 *  fixtures need one at `APP_MON` instead, so that a click on empty grid space
 *  lands on the same date the app actually opened on. */
const emptyWeekAt = (weekStartMs: number, dayCount = 7): WeekPayload => ({
  days: Array.from({ length: dayCount }, (_, i) => ({
    start_ms: weekStartMs + i * 24 * H,
    end_ms: weekStartMs + (i + 1) * 24 * H,
    events: [] as UiEvent[],
    placed: [] as Placed[],
  })),
  all_day: [],
  all_day_events: [],
  overflow: [],
});

const emptyWeek = (): WeekPayload => emptyWeekAt(MON);

/**
 * An `AllDayBand` props fixture lifted back into the `WeekPayload` it is a
 * projection of, so `fixtures.spec.ts`'s lane sweep can hold it to the same
 * invariants as every other payload.
 *
 * Exact rather than a contortion: `WeekGrid` hands `AllDayBand` these fields
 * unchanged —
 *
 *     lanes={week.all_day} events={week.all_day_events}
 *     overflow={week.overflow} columns={week.days.length}
 *
 * (`WeekGrid.svelte:344-349`) — so a props fixture *is* these fields of a week
 * payload with the rest of the week dropped. Putting them back on an otherwise
 * empty range restores exactly what was dropped and invents nothing. The
 * optional column count preserves a rolling three-, five-, or seven-day
 * range; older fixtures omit it and therefore remain seven-day weeks.
 */
export const bandAsWeek = (
  p: { lanes: Lane[]; events: UiEvent[]; overflow: number[]; columns?: number },
): WeekPayload => ({
  ...emptyWeekAt(MON, p.columns ?? 7),
  all_day: p.lanes,
  all_day_events: p.events,
  overflow: p.overflow,
});

const populatedWeek = (): WeekPayload => {
  const w = emptyWeek();
  // Monday: a single 60-minute meeting.
  w.days[0] = day(0, [ev({ title: 'Excitel weekly', location: 'Meet',
    start_ms: MON + 11 * H, end_ms: MON + 12 * H })], [placed(11 / 24, 1 / 24)]);
  // Thursday: two meetings at identical times => 50/50 split.
  const th = MON + 3 * 24 * H;
  w.days[3] = day(3, [
    ev({ title: 'Ops review', location: 'Meet', start_ms: th + 10 * H, end_ms: th + 11 * H }),
    ev({ id: 7301, title: 'Investors', location: 'Zoom', response: 'needsAction', color: '#f472b6',
         start_ms: th + 10 * H, end_ms: th + 11 * H }),
  ], [placed(10 / 24, 1 / 24, 0, 2, 0), placed(10 / 24, 1 / 24, 1, 2, 1)]);
  // All-day band: one span inside the week, one arriving from the previous week.
  w.all_day_events = [
    ev({ title: 'Rahul on leave', is_all_day: true, color: '#e2a03f',
         start_ms: MON, end_ms: MON + 3 * 24 * H }),
    ev({ title: 'Q3 planning', is_all_day: true, color: '#2dd4bf',
         start_ms: MON - 2 * 24 * H, end_ms: MON + 2 * 24 * H }),
  ];
  w.all_day = [
    { idx: 0, lane: 0, start_col: 0, end_col: 2, cont_left: false, cont_right: false },
    { idx: 1, lane: 1, start_col: 0, end_col: 1, cont_left: true, cont_right: false },
  ];
  return w;
};

/** A one-day payload — Day view is `assemble_days` at `n = 1`, so the fixture
 *  shape is the same `WeekPayload` with a single column. */
const singleDayWeek = (): WeekPayload => ({
  days: [day(0, [], [])],
  all_day: [],
  all_day_events: [],
  overflow: [],
});

/** Two overlapping meetings on a one-day grid, laid out exactly as
 *  `populatedWeek`'s Thursday pair — half-width columns each — so the spec
 *  can prove that half of a *day's* width still clears the 80px floor a
 *  seventh of a week's width would not. */
const singleDayOverlapWeek = (): WeekPayload => {
  const w = singleDayWeek();
  w.days[0] = day(0, [
    ev({ title: 'Ops review', location: 'Meet', start_ms: MON + 10 * H, end_ms: MON + 11 * H }),
    ev({ id: 7301, title: 'Investors', location: 'Zoom', response: 'needsAction', color: '#f472b6',
         start_ms: MON + 10 * H, end_ms: MON + 11 * H }),
  ], [placed(10 / 24, 1 / 24, 0, 2, 0), placed(10 / 24, 1 / 24, 1, 2, 1)]);
  return w;
};

/**
 * The week the filmstrip is read off, built to be able to witness all four of
 * the claims the list makes (filmstrip spec §7). Each day is here for a reason:
 *
 * - **Mon** carries two timed events **in the wrong order** — 14:00 stored
 *   ahead of 09:00, which `assemble_days` really can produce, since it pushes
 *   occurrences in whatever order the store rows and the expansion give and
 *   never sorts (unlike `assemble_month`, which does). A list that renders the
 *   payload as given shows the afternoon first.
 * - **Tue** is empty, and it is an *interior* gap rather than a trailing one:
 *   an implementation that merely stopped at the last populated day would still
 *   pass a fixture whose only empty days are at the end.
 * - **Wed** holds an all-day span *and* a timed event, which is the only shape
 *   that can tell "all-day first" from whatever order the payload arrived in.
 * - **Thu and Fri** hold nothing but the middle and last day of that span, so
 *   a list that placed a multi-day event on its first day alone would skip
 *   them as empty.
 * - **Sat and Sun** are empty, the trailing case.
 *
 * `placed` is `lay_out_day`'s own arithmetic for two non-overlapping events, so
 * the fixture sweep can recompute it: each takes the full width, and `idx` is
 * the position in `events` rather than the chronological order.
 */
/** The forecast as `App` hands it down: a map keyed by ISO date. The
 *  entries name three different buckets so a spec can pin that each day
 *  draws its *own* sky rather than the first one repeated. Days without an
 *  entry are the absence case — the forecast horizon's edge. */
export const weatherMap = (entries: Array<[string, DayWeather]>): Map<string, DayWeather> =>
  new Map(entries);

export const WEEK_WEATHER = weatherMap([
  ['2024-01-01', { date: '2024-01-01', bucket: 'clear', tmax: 31, tmin: 24 }],
  ['2024-01-02', { date: '2024-01-02', bucket: 'thunder', tmax: 29, tmin: 23 }],
  ['2024-01-03', { date: '2024-01-03', bucket: 'snow', tmax: 2, tmin: -3 }],
]);

/** One Monday exercising each piece of row meta on its own row, so a spec
 *  failure names the feature that broke rather than "the busy row changed".
 *  The plain row is the control: nothing in the meta cluster may appear on
 *  an event that carries none of it. */
export const filmstripMeta = (): WeekPayload => {
  const w = emptyWeek();
  w.days[0] = day(0, [
    ev({ title: 'Standup', recurring: true,
         start_ms: MON + 9 * H, end_ms: MON + 9 * H + 30 * 60_000 }),
    ev({ title: 'Mesh discussion', location: 'Room 4A', attendees: 4,
         start_ms: MON + 11 * H, end_ms: MON + 12 * H }),
    ev({ title: 'Daily Dev Sync', conference: 'https://us02web.zoom.us/j/9',
         start_ms: MON + 12 * H, end_ms: MON + 12 * H + 30 * 60_000 }),
    ev({ title: 'Solo focus', start_ms: MON + 15 * H, end_ms: MON + 16 * H }),
  ], [
    placed(9 / 24, 0.5 / 24, 0, 1, 0), placed(11 / 24, 1 / 24, 0, 1, 1),
    placed(12 / 24, 0.5 / 24, 0, 1, 2), placed(15 / 24, 1 / 24, 0, 1, 3),
  ]);
  return w;
};

export const filmstripWeek = (): WeekPayload => {
  const w = emptyWeek();
  const wed = MON + 2 * 24 * H;

  w.days[0] = day(0, [
    ev({ title: 'Ops review', location: 'Room 4A', start_ms: MON + 14 * H, end_ms: MON + 15 * H }),
    ev({ title: 'Standup', start_ms: MON + 9 * H, end_ms: MON + 9 * H + 30 * 60_000 }),
  ], [placed(14 / 24, 1 / 24, 0, 1, 0), placed(9 / 24, 0.5 / 24, 0, 1, 1)]);

  w.days[2] = day(2, [
    ev({ title: 'Board prep', location: 'https://us02web.zoom.us/j/1',
         start_ms: wed + 11 * H, end_ms: wed + 12 * H }),
  ], [placed(11 / 24, 1 / 24)]);

  // Wed–Fri, entirely inside the week, so no continuation flag is claimed that
  // the columns do not support.
  w.all_day_events = [
    ev({ title: 'Rahul on leave', is_all_day: true, color: '#e2a03f',
         start_ms: wed, end_ms: MON + 5 * 24 * H }),
  ];
  w.all_day = [
    { idx: 0, lane: 0, start_col: 2, end_col: 4, cont_left: false, cont_right: false },
  ];
  return w;
};

/** The week a payload belongs to, as an ISO date — `2024-01-29`. */
export const weekLabel = (weekStartMs: number) =>
  new Date(weekStartMs).toISOString().slice(0, 10);

/**
 * A week whose single event is named after the week it came from.
 *
 * The point is identification, not looks: when two `get_week` responses are in
 * flight for different weeks, the grid has to say out loud which one painted
 * it, or a stale repaint is indistinguishable from a correct one.
 */
export const labelledWeek = (weekStartMs: number, dayCount = 7): WeekPayload => ({
  days: Array.from({ length: dayCount }, (_, i) => ({
    start_ms: weekStartMs + i * 24 * H,
    end_ms: weekStartMs + (i + 1) * 24 * H,
    events: i === 0
      ? [ev({ title: weekLabel(weekStartMs),
              start_ms: weekStartMs + 11 * H, end_ms: weekStartMs + 12 * H })]
      : [],
    placed: i === 0 ? [placed(11 / 24, 1 / 24)] : [],
  })),
  all_day: [],
  all_day_events: [],
  overflow: [],
});

export const KEYBOARD_FIRST_ID = 901;
export const KEYBOARD_SECOND_ID = 902;
export const KEYBOARD_NEXT_DAY_ID = 903;
export const KEYBOARD_ALL_DAY_ID = 904;
export const KEYBOARD_TODAY_ALL_DAY_ID = 905;

/** A week whose ordering can distinguish every keyboard edge: two events on
 * the first day beneath an all-day chip, one on the next, an empty day, then
 * another all-day chip. Built at the requested boundary so paging across a
 * payload edge remains truthful. */
export const keyboardWeek = (weekStartMs: number): WeekPayload => {
  const w = emptyWeekAt(weekStartMs);
  if (w.days[0]) {
    w.days[0].events = [
      ev({ id: KEYBOARD_FIRST_ID, title: 'Plan the launch',
           start_ms: weekStartMs + 9 * H, end_ms: weekStartMs + 10 * H,
           conference: 'https://meet.example.test/launch' }),
      ev({ id: KEYBOARD_SECOND_ID, title: 'Review notes',
           start_ms: weekStartMs + 11 * H, end_ms: weekStartMs + 12 * H }),
    ];
    w.days[0].placed = [placed(9 / 24, 1 / 24, 0, 1, 0), placed(11 / 24, 1 / 24, 0, 1, 1)];
    w.all_day_events.push(
      ev({ id: KEYBOARD_TODAY_ALL_DAY_ID, title: 'All-day planning', is_all_day: true,
           start_ms: weekStartMs, end_ms: weekStartMs + 24 * H }),
    );
    w.all_day.push(
      { idx: 0, lane: 0, start_col: 0, end_col: 0, cont_left: false, cont_right: false },
    );
  }
  if (w.days[1]) {
    const start = weekStartMs + 24 * H;
    w.days[1].events = [
      ev({ id: KEYBOARD_NEXT_DAY_ID, title: 'Tuesday brief',
           start_ms: start + 10 * H, end_ms: start + 11 * H }),
    ];
    w.days[1].placed = [placed(10 / 24, 1 / 24)];
  }
  if (w.days[3]) {
    const start = weekStartMs + 3 * 24 * H;
    w.all_day_events.push(
      ev({ id: KEYBOARD_ALL_DAY_ID, title: 'Off-site', is_all_day: true,
           start_ms: start, end_ms: start + 24 * H }),
    );
    w.all_day.push(
      { idx: w.all_day_events.length - 1, lane: 0, start_col: 3, end_col: 3,
        cont_left: false, cont_right: false },
    );
  }
  return w;
};

const block = (title: string, mins: number, response: UiEvent['response'],
               location: string | null = 'Room 4A') => ({
  event: ev({ title, location, response, start_ms: MON + 9 * H,
              end_ms: MON + 9 * H + mins * 60_000 }),
  placed: placed(0.2, mins / (24 * 60)),
  // None of EventBlock's own specs click the block; a no-op still keeps
  // the fixture a valid set of props for the component's real signature.
  onopen: noop,
});

// Header's action props are callbacks, never events, so no-ops satisfy the
// component without a real App.svelte behind them.
const noop = () => {};

// `calendars: []` matches every existing Header fixture below: none of them
// exercise the popover, and an empty list is exactly what keeps it from
// rendering at all — the same DOM these fixtures produced before Task 5.
//
// `view: 'week'` matches `App`'s own default, so the switcher these fixtures
// now render always shows Week as current; none of these specs click it, so
// no fixture needs a different value. `onpick: noop` for the same reason
// none of `Header`'s other action props do more than satisfy the type here.
// `anchorMs: MON` alongside `weekStartMs: MON`: MON *is* a Monday, so the
// two agree here and every existing Header assertion — including the two
// screenshots — sees exactly the DOM it saw before the title learned to
// follow the view.
//
// `listMode: false` for the same reason `view: 'week'` is what it is: it
// matches `App`'s own starting state, and it is the value under which every
// screenshot in this block was framed. Week *is* a listable view, so the
// filmstrip toggle renders in all of these — deliberately, since a header
// fixture that hid a control the real header shows would be describing a header
// nobody has.
// `needs_reauth` and `update` are defaulted here rather than restated in
// every fixture: both fields arrived long after this block, and an account
// needing re-consent or a pending update is one fixture's story each, not
// thirty fixtures' boilerplate.
const header = (
  status: Omit<AppStatus, 'needs_reauth' | 'caldav_reauth' | 'update' | 'version' | 'system_tz_change' | 'self_update'> & {
    needs_reauth?: string[];
    caldav_reauth?: string[];
    update?: AppStatus['update'];
    version?: string;
    system_tz_change?: string | null;
    self_update?: boolean;
  },
  busy = false,
) => ({
  // '9.9.9' rather than the real version: a spec asserting the footer must
  // fail when the wiring breaks, not ride along on a hardcoded string that
  // happens to match the build.
  status: {
    needs_reauth: [], caldav_reauth: [], update: null, version: '9.9.9', system_tz_change: null, self_update: false,
    ...status,
  } as AppStatus,
  anchorMs: MON, weekStartMs: MON, busy, error: null as string | null, calendars: [] as Calendar[],
  view: 'week' as View, onpick: noop, listMode: false, onToggleList: noop,
  onPrev: noop, onNext: noop, onToday: noop, onSearch: noop, onSignIn: noop, onSync: noop,
  oncalendarchange: noop, onWhatsNew: noop, onRestart: noop,
  // Resolves and nothing more: in the app, success means the process
  // restarts out from under the button, which a fixture cannot reproduce —
  // so a spec asserts the button's own "Updating…" state, not what follows.
  onUpdate: async () => {},
});

/** Exactly five minutes before `FIXED_NOW`, so a frozen clock always reads "5 min ago". */
const FIVE_MIN_AGO = FIXED_NOW - 5 * 60_000;

const cal = (o: Partial<Calendar> & { id: number; account_email: string; summary: string }): Calendar => ({
  account_id: 1,
  provider: 'google',
  color_hex: '#5b8def',
  // No override by default: every fixture that predates per-calendar colour
  // describes a calendar following Google's own, which is what they all were.
  color_override: null,
  selected: true,
  sync_enabled: true,
  is_primary: false,
  // Every CalendarPopover fixture below predates this field and shows every
  // calendar regardless of role, which is right — you can hide a holiday
  // calendar you cannot write to. `owner` keeps their DOM exactly as it was.
  // `EventForm`'s own fixtures name the role explicitly, because for that
  // component it is the thing under test.
  access_role: 'owner',
  supports_events: true,
  ...o,
});

/** Same address and repeated names across Google and two distinct CalDAV
 * connections. Interleaved input must still form three account groups. */
const SAME_EMAIL_CALENDARS = [
  cal({ id: 101, account_id: 10, account_email: 'shared@example.com', summary: 'Personal' }),
  cal({ id: 201, account_id: 20, account_email: 'shared@example.com', summary: 'Personal', provider: 'caldav', color_hex: '#20b080' }),
  cal({ id: 102, account_id: 10, account_email: 'shared@example.com', summary: 'Work' }),
  cal({ id: 301, account_id: 30, account_email: 'shared@example.com', summary: 'Personal', provider: 'caldav', color_hex: '#e2a03f' }),
];


/** A fixture instant as the `yyyy-mm-dd` its calendar keeps it on.
 *
 *  Every all-day fixture here sits at **UTC** midnight, so the calendar these
 *  fixtures describe is a UTC one and `toISOString` reads the date back
 *  exactly. Deliberately not `dateOf`, which answers in whatever zone the
 *  reader is in — the very substitution `valueFromDetail` no longer makes. */
const utcDate = (ms: number): string => new Date(ms).toISOString().slice(0, 10);

const attendee = (o: Partial<Attendee> & { email: string }): Attendee => ({
  display_name: null,
  response_status: 'needsAction',
  optional: false,
  is_self: false,
  ...o,
});

const detail = (o: Partial<EventDetail> & { id: number }): EventDetail => ({
  calendar_id: 1,
  title: 'Standup',
  description: null,
  location: null,
  conference_uri: null,
  start_ms: MON + 9 * H,
  end_ms: MON + 9 * H + 30 * 60_000,
  // `null` on both, matching `is_all_day: false` below — the Rust side sends
  // dates for an all-day event and for nothing else, and sends both or neither.
  //
  // **Every all-day fixture must therefore override both**, and they all do.
  // The pairing `is_all_day: true` with these defaults is a shape
  // `event_detail_impl` cannot produce, and it used to sit in four fixtures
  // here — which mattered, because a null-defaulting fixture invites a
  // defensive `detail.start_date ?? dateOf(start_ms)` in `valueFromDetail`,
  // and that fallback is the browser-zone derivation this branch exists to
  // delete. It would have kept the defect alive with every spec green.
  // `valueFromDetail` throws on a null date rather than substituting one, so a
  // fixture that forgets them fails loudly at import instead.
  start_date: null,
  end_date: null,
  is_all_day: false,
  is_recurring: false,
  // A master, not a detached occurrence. The RSVP path branches on this, so a
  // recurring fixture that means "one moved occurrence" must set it.
  is_series_exception: false,
  recurrence: null,
  // What `write::repeat_from_rrule` answers for `recurrence: null`, so the two
  // defaults agree. A fixture that sets one must set the other.
  repeat: 'never',
  weekly_days: [],
  repeat_interval: 1,
  repeat_end: { kind: 'never' },
  color: '#5b8def',
  organizer_email: null,
  self_response: 'needsAction',
  can_respond: true,
  // The user's own event, with the organizer's reach: what every fixture
  // here has always behaved as. A spec about a guest's copy sets
  // `is_organizer: false` on purpose, and it is the one that would have
  // passed by fixture if the default went the other way.
  is_organizer: true,
  guests_can_modify: false,
  // Busy and default: what a server reports for an event that says nothing.
  transparency: 'opaque',
  visibility: 'default',
  // A Google event, which is what every fixture here was written against. A
  // CalDAV spec sets `mails_guests: false` on purpose.
  mails_guests: true,
  // `false`, so a spec that finds "Copy link" found it because it asked for
  // one, not because every fixture offers it.
  has_web_link: false,
  // `false`, deliberately, and not because any fixture here wants it: nothing
  // reads this field yet, and Task 10 ships the Edit and Delete controls that
  // will.
  //
  // Which default is safe turns on which way a wrong fixture fails. With
  // `true`, a spec asserting the controls are *shown* passes no matter what
  // the code does — every fixture is editable, so the assertion is satisfied
  // by the fixture rather than by the component, and a `can_edit` check that
  // was never written looks implemented. With `false`, that same spec fails
  // loudly until its fixture opts in, and the "hidden" spec is the one that
  // could pass vacuously — but a control that is *absent* is the safe state,
  // so a vacuous pass there does not ship a control to somebody who may not
  // use it.
  //
  // Task 10 must therefore set `can_edit: true` explicitly on any fixture
  // meant to show Edit and Delete, and should keep at least one spec that
  // proves the controls appear, so the pair discriminates in both directions.
  can_edit: false,
  attendees: [],
  reminders: { use_default: true, overrides: [] },
  calendar_default_reminders: [],
  ...o,
});

/** An arbitrary on-screen anchor — no EventPopover spec asserts on placement
 *  itself (that's `position.spec.ts`'s job), only on what the popover shows. */
const ANCHOR: Rect = { top: 100, left: 100, width: 120, height: 40 };

/** 200 characters with no break opportunity anywhere in them.
 *
 *  Exported so a spec can assert its own premise — that the token really is
 *  longer than the 320px panel could ever lay out on one line — rather than
 *  trusting a literal it cannot see. Used by the `unbreakable` fixture below. */
export const UNBREAKABLE = 'w'.repeat(200);

/** Monday 10 Aug 2026 06:00 UTC — a series' DTSTART, used as `detail.start_ms`
 *  for the recurring fixtures below. This is the value the trap named in the
 *  task brief passes to `respondToEvent` when it's read off `detail` instead
 *  of the clicked block. */
const SERIES_DTSTART = 1_786_341_600_000;
/** Thursday 13 Aug 2026 06:00 UTC — the fourth occurrence of that series
 *  (Mon/Tue/Wed/Thu), three days later. What the clicked block's own
 *  `start_ms` actually is, and the only value `respondToEvent` may see. */
const FOURTH_OCCURRENCE = 1_786_600_800_000;

// Fix round 1 — WeekGrid-level popover-flow specs. `EventPopover`'s own
// specs mount it standalone with a fixture that already carries the right
// `occurrenceStartMs`, so they can only prove the popover honours its own
// prop, never that `WeekGrid` computed that prop correctly in the first
// place — the actual trap this task exists to guard against. These four
// events, and the `WeekGrid` `popover` fixture built from them below, exist
// so a spec can click a real block and drive the whole `openPopover` path.
//
// Each non-recurring event's own `start_ms` is otherwise inert to `WeekGrid`
// (a block's on-screen position comes from its `Placed` entry, not from the
// timestamps of the event it belongs to) — only the recurring one's matters,
// since it *is* the value under test.
const POPOVER_RECURRING: UiEvent = ev({
  id: 42, title: 'Standup', start_ms: FOURTH_OCCURRENCE, end_ms: FOURTH_OCCURRENCE + 30 * 60_000,
  response: 'needsAction',
});
const POPOVER_REFRESH_TARGET: UiEvent =
  ev({ id: 50, title: 'Sync', start_ms: MON + 9 * H, end_ms: MON + 9 * H + 30 * 60_000 });
const POPOVER_SUPERSESSION_A: UiEvent =
  ev({ id: 60, title: 'Event A', start_ms: MON + 10 * H, end_ms: MON + 10 * H + 30 * 60_000 });
const POPOVER_SUPERSESSION_B: UiEvent =
  ev({ id: 61, title: 'Event B', start_ms: MON + 11 * H, end_ms: MON + 11 * H + 30 * 60_000 });

/** What `event_detail` resolves with per id, for the `WeekGrid` `popover`
 *  fixture below — exported so `harness/tauri.ts` can answer `event_detail`
 *  and `refresh_event` without a second, driftable copy of these ids. */
export const POPOVER_DETAILS: Record<number, EventDetail> = {
  // `start_ms` here is the series DTSTART — deliberately *not*
  // `FOURTH_OCCURRENCE` — mirroring what a real recurring master's detail
  // carries (`event_detail_impl` sets it from `event.start_utc`). The
  // occurrence-trap spec exists to prove `respondToEvent` never sees it.
  42: detail({
    id: 42, title: 'Standup', is_recurring: true,
    // A real cadence, because the popover now says it in words — a fixture
    // recurring with `repeat: 'never'` is a shape the backend cannot produce
    // for a master.
    repeat: 'daily', recurrence: 'RRULE:FREQ=DAILY',
    start_ms: SERIES_DTSTART, end_ms: SERIES_DTSTART + 30 * 60_000,
    self_response: 'needsAction',
    // `can_edit: true`, explicitly and for the same reason the RSVP trap above
    // exists: Task 10's Edit and Delete carry the *same* occurrence-identity
    // rule as the RSVP, through a different code path, and this is the one
    // fixture whose block start and detail start already disagree. Without it
    // the controls never render and `WeekGrid`'s relay cannot be exercised at
    // all.
    can_edit: true,
    attendees: [attendee({ email: 'me@x.com', is_self: true, response_status: 'needsAction' })],
  }),
  50: detail({ id: 50, title: 'Sync', location: 'Room A' }),
  60: detail({ id: 60, title: 'Event A' }),
  61: detail({ id: 61, title: 'Event B' }),
};

POPOVER_DETAILS[KEYBOARD_FIRST_ID] = detail({
  id: KEYBOARD_FIRST_ID,
  title: 'Plan the launch',
  conference_uri: 'https://meet.example.test/launch',
  can_respond: false,
});
POPOVER_DETAILS[KEYBOARD_SECOND_ID] = detail({
  id: KEYBOARD_SECOND_ID, title: 'Review notes', can_edit: true, can_respond: false,
});
POPOVER_DETAILS[KEYBOARD_NEXT_DAY_ID] = detail({
  id: KEYBOARD_NEXT_DAY_ID, title: 'Tuesday brief', can_respond: false,
});
POPOVER_DETAILS[KEYBOARD_ALL_DAY_ID] = detail({
  id: KEYBOARD_ALL_DAY_ID,
  title: 'Off-site',
  is_all_day: true,
  start_date: utcDate(APP_MON + 3 * 24 * H),
  end_date: utcDate(APP_MON + 3 * 24 * H),
  can_respond: false,
});
POPOVER_DETAILS[KEYBOARD_TODAY_ALL_DAY_ID] = detail({
  id: KEYBOARD_TODAY_ALL_DAY_ID,
  title: 'All-day planning',
  is_all_day: true,
  start_date: utcDate(APP_MON),
  end_date: utcDate(APP_MON),
  can_respond: false,
});

/** What `refresh_event(50)` resolves with once a spec releases it — a
 *  different `location` than `POPOVER_DETAILS[50]`, so the after-paint
 *  refresh updating the popover in place is something a spec can actually
 *  observe rather than infer. */
export const POPOVER_REFRESHED_DETAIL: EventDetail = detail({ id: 50, title: 'Sync', location: 'Room B' });

const popoverWeek = (): WeekPayload => {
  const w = emptyWeek();
  const events = [POPOVER_RECURRING, POPOVER_REFRESH_TARGET, POPOVER_SUPERSESSION_A, POPOVER_SUPERSESSION_B];
  w.days[0] = day(
    0, events,
    events.map((_, i) => placed(0.05 + i * 0.1, 30 / (24 * 60), 0, 1, i)),
  );
  return w;
};

/** The `popover` fixture's payload, but with a different `response` for one
 *  event — what the WeekGrid override-eviction specs use to simulate a
 *  fresh sync landing (`App.svelte`'s `loadWeek`, replacing `week` wholesale)
 *  while an optimistic override for that same event is in place.
 *
 *  `popoverWeek()` returns a fresh payload but reuses the module-level
 *  `UiEvent` constants inside it, so the assignment below mutates shared
 *  state: two calls in the same process leave the second starting from what
 *  the first wrote. Harmless as used — each call names the response it wants,
 *  so it never reads what a previous one left — but it is not a pure builder,
 *  and a caller that assumed it was would be wrong. */
export function popoverWeekWithResponse(id: number, response: UiEvent['response']): WeekPayload {
  const w = popoverWeek();
  for (const d of w.days) {
    for (const e of d.events) {
      if (e.id === id) e.response = response;
    }
  }
  return w;
}

// Two occurrences of one recurring series, sharing a single store row id —
// closes a coverage gap `isSelected`'s `start_ms` half otherwise had.
// Every other fixture here has at most one occurrence per id, so dropping
// `start_ms` from that comparison (leaving only `id`) left every other spec
// in this file green.
const TWO_OCC_ID = 70;
const TWO_OCC_1_START = MON + 9 * H;
const TWO_OCC_2_START = TWO_OCC_1_START + 24 * H;
const POPOVER_TWO_OCC_1: UiEvent =
  ev({ id: TWO_OCC_ID, title: 'Daily sync 1', start_ms: TWO_OCC_1_START, end_ms: TWO_OCC_1_START + 30 * 60_000 });
const POPOVER_TWO_OCC_2: UiEvent =
  ev({ id: TWO_OCC_ID, title: 'Daily sync 2', start_ms: TWO_OCC_2_START, end_ms: TWO_OCC_2_START + 30 * 60_000 });

/** `event_detail(70)` resolves the same way regardless of which occurrence
 *  was clicked — both share this one store row, exactly the premise this
 *  whole task exists to handle correctly. */
POPOVER_DETAILS[TWO_OCC_ID] = detail({
  id: TWO_OCC_ID, title: 'Daily sync', is_recurring: true,
  start_ms: TWO_OCC_1_START, end_ms: TWO_OCC_1_START + 30 * 60_000,
});

// The all-day band. `commands::assemble_week` routes every `is_all_day`
// event into `all_day_events` and never into a day column, so a chip is the
// only representation either of these ever gets — there is no `EventBlock`
// path to fall back on.
const ALLDAY_OFFSITE: UiEvent = ev({
  id: 80, title: 'Team off-site', is_all_day: true, color: '#e2a03f',
  start_ms: MON, end_ms: MON + 24 * H,
});
/** An all-day series' own DTSTART — what `event_detail` reports as the
 *  master row's `start_ms`, and the value an RSVP must never send. */
const ALLDAY_SERIES_DTSTART = MON;
/** The third day of that series. All-day occurrences are contiguous by
 *  construction — each ends exactly where the next begins — which is the
 *  shape the backend's `events.instances` lookup resolves most delicately,
 *  and the reason this case is worth a spec of its own. */
const ALLDAY_THIRD_OCCURRENCE = MON + 2 * 24 * H;
const ALLDAY_RECURRING: UiEvent = ev({
  id: 81, title: 'Diwali', is_all_day: true, color: '#2dd4bf',
  start_ms: ALLDAY_THIRD_OCCURRENCE, end_ms: ALLDAY_THIRD_OCCURRENCE + 24 * H,
});

POPOVER_DETAILS[80] = detail({
  id: 80, title: 'Team off-site', is_all_day: true,
  start_ms: MON, end_ms: MON + 24 * H,
  // The dates `event_detail_impl` derives for this row. `end_date` is the
  // **inclusive** last day, so a one-day event names the same date twice —
  // never `end_ms`'s own date, which is the exclusive midnight after it.
  start_date: utcDate(MON), end_date: utcDate(MON),
  attendees: [
    attendee({ email: 'ana@x.com', display_name: 'Ana', response_status: 'accepted' }),
    attendee({ email: 'me@x.com', is_self: true }),
  ],
});
POPOVER_DETAILS[81] = detail({
  id: 81, title: 'Diwali', is_all_day: true, is_recurring: true,
  // The series DTSTART, deliberately *not* the clicked day — the same trap
  // `POPOVER_DETAILS[42]` sets for the timed path, which the all-day path
  // reaches through entirely different markup and so has to prove separately.
  start_ms: ALLDAY_SERIES_DTSTART, end_ms: ALLDAY_SERIES_DTSTART + 24 * H,
  // The **master's** dates, therefore, and not the clicked chip's — derived
  // from the row above, which is the DTSTART. Same trap one field over:
  // `valueFromDetail` has to move them onto the occurrence it is given, or a
  // form opened from the third chip shows the first day of the series.
  start_date: utcDate(ALLDAY_SERIES_DTSTART), end_date: utcDate(ALLDAY_SERIES_DTSTART),
  attendees: [attendee({ email: 'me@x.com', is_self: true })],
});

/** The id `labelledWeek`'s own event gets from `ev()`'s `Math.floor(start_ms
 *  / 1000)` rule, for `APP_MON` specifically — computed here rather than
 *  reimplementing a second id scheme, so `App`'s keyboard-ignore spec (Task
 *  5) can open a real popover, via a real `event_detail` round trip, for the
 *  one event `labelledWeek(APP_MON)` actually renders. */
const APP_WEEK_EVENT_ID = Math.floor((APP_MON + 11 * H) / 1000);
POPOVER_DETAILS[APP_WEEK_EVENT_ID] = detail({
  id: APP_WEEK_EVENT_ID,
  title: weekLabel(APP_MON),
  description: 'Weekly sync agenda.',
  start_ms: APP_MON + 11 * H,
  end_ms: APP_MON + 12 * H,
});

const popoverAllDayWeek = (): WeekPayload => {
  const w = emptyWeek();
  w.all_day_events = [ALLDAY_OFFSITE, ALLDAY_RECURRING];
  // One chip per day, on its own lane, so neither can be clicked by accident.
  w.all_day = [
    { idx: 0, lane: 0, start_col: 0, end_col: 0, cont_left: false, cont_right: false },
    { idx: 1, lane: 1, start_col: 2, end_col: 2, cont_left: false, cont_right: false },
  ];
  return w;
};

const popoverTwoOccurrencesWeek = (): WeekPayload => {
  const w = emptyWeek();
  const events = [POPOVER_TWO_OCC_1, POPOVER_TWO_OCC_2];
  w.days[0] = day(0, events, events.map((_, i) => placed(0.05 + i * 0.1, 30 / (24 * 60), 0, 1, i)));
  return w;
};

// Month grid. Playwright's `timezoneId: 'UTC'` (see playwright.config.ts)
// means the browser reads every timestamp as UTC, so these fixtures use
// plain `Date.UTC` boundaries directly rather than routing through a
// timezone — the same shortcut `labelledWeek` above takes for granted.
//
// August 2026 begins Saturday 1 Aug, so its grid runs Mon 27 Jul - Sun 6 Sep:
// 5 leading out-of-month days, 6 trailing — the same month the Rust suite
// (`commands.rs`'s `august_2026_starts_on_a_saturday_and_needs_six_rows`)
// exercises, chosen here for the same reason.
/** Monday 27 Jul 2026 00:00 UTC — the month grid's anchor. */
const AUG_GRID_START = Date.UTC(2026, 6, 27);
/** Saturday 1 Aug 2026 00:00 UTC. */
const AUG_MONTH_START = Date.UTC(2026, 7, 1);
/** Tuesday 1 Sep 2026 00:00 UTC. */
const SEP_MONTH_START = Date.UTC(2026, 8, 1);

/** An empty 6x7 grid for `year`/`month`, with `in_month` computed the same
 *  way `assemble_month` does — against `[monthStartMs, nextMonthStartMs)` —
 *  so a fixture only has to say what's *inside* a cell, never redo the
 *  boundary arithmetic per cell. */
function emptyMonth(
  year: number, month: number,
  gridStartMs: number, monthStartMs: number, nextMonthStartMs: number,
): MonthPayload {
  const rows: MonthRow[] = Array.from({ length: 6 }, (_, r) => ({
    cells: Array.from({ length: 7 }, (_, c) => {
      const start = gridStartMs + (r * 7 + c) * 24 * H;
      return {
        start_ms: start,
        end_ms: start + 24 * H,
        in_month: start >= monthStartMs && start < nextMonthStartMs,
        timed: [] as UiEvent[],
      };
    }),
    bars: [] as Lane[],
    bar_events: [] as UiEvent[],
    bar_overflow: [] as number[],
  }));
  return { rows, year, month, lane_cap: 3 };
}

/** August 2026: a timed event and a multi-day bar, each named for what its
 *  spec checks. Monday 10 Aug lands at row 2, column 0 — the same cell the
 *  Rust suite's `timed_events_land_in_their_own_day_sorted` uses. */
const augustMonth = (): MonthPayload => {
  const m = emptyMonth(2026, 8, AUG_GRID_START, AUG_MONTH_START, SEP_MONTH_START);

  m.rows[2].cells[0].timed = [
    ev({ title: 'Standup', start_ms: Date.UTC(2026, 7, 10, 9), end_ms: Date.UTC(2026, 7, 10, 9, 30) }),
  ];

  // Mon 3 Aug - Wed 5 Aug, entirely inside row 1 (Aug 3-9): one bar, not one
  // chip per day.
  const berlinTrip = ev({
    title: 'Berlin trip', is_all_day: true,
    start_ms: Date.UTC(2026, 7, 3), end_ms: Date.UTC(2026, 7, 6),
  });
  m.rows[1].bars = [{ idx: 0, lane: 0, start_col: 0, end_col: 2, cont_left: false, cont_right: false }];
  m.rows[1].bar_events = [berlinTrip];

  return m;
};

/** Monday 10 Aug 2026 00:00 UTC — row 2, column 0 of the August grid, and the
 *  cell `busyDayMonth` below fills. Derived by `emptyMonth`'s own rule
 *  (`gridStart + (r * 7 + c) days`) from the grid's own anchor, so it cannot
 *  name a boundary the grid does not have.
 *
 *  It used to be the literal `1_786_341_600_000`, and `busyDayMonth` assigned
 *  that to `cell.start_ms`. That value is Mon 10 Aug **06:00 UTC** — 09:00 in
 *  `Europe/Sofia`, which is what it means in the Rust suite, where it is only
 *  ever an event start or a `now_ms` and never a day boundary. Assigned to a
 *  cell it made an 18-hour day (06:00 to the next midnight) that no
 *  `assemble_month` can produce, and every spec still passed because a UTC
 *  browser reads both instants as day 10. Exactly the drift the generated
 *  fixture at the bottom of this file exists to prevent, found by review
 *  rather than by a test. */
const BUSY_DAY_START_MS = AUG_GRID_START + 14 * 24 * H;

/** Monday 10 Aug 2026 **14:00** UTC — the instant every `MonthGrid` spec
 *  freezes the page clock to.
 *
 *  `MonthGrid` computes its `todayStart` from `new Date()`, while all three of
 *  its fixtures are the same fixed August 2026 grid, so without a frozen clock
 *  the today-highlight is untestable *and* the whole spec block depends on the
 *  run date. Same reasoning and same mechanism as `YEAR_2026_NOW` for
 *  `YearGrid`.
 *
 *  Derived from `BUSY_DAY_START_MS`, so it names the grid's own cell — row 2,
 *  column 0 — rather than carrying a second copy of that date that could drift
 *  from it.
 *
 *  Deliberately *not* midnight. `MonthGrid` truncates the instant to its day
 *  with `setHours(0, 0, 0, 0)` before comparing it to a cell boundary; frozen
 *  on a day boundary, that truncation could be deleted outright with every
 *  spec still green. */
export const MONTH_2026_NOW = BUSY_DAY_START_MS + 14 * H;

/** Two co-existing bars in the same row, deliberately with `idx` and `lane`
 *  diverging for both entries. `pack_lanes` sorts bars longest-first: Berlin
 *  trip (added second, `idx: 1`) is the longer, overlapping span, so it
 *  claims lane 0 ahead of the shorter Team offsite (added first, `idx: 0`),
 *  which is pushed to lane 1. Every other `MonthGrid` fixture puts at most
 *  one bar per row, where `idx === lane` always holds and a
 *  `bar_events[lane.idx]` / `bar_events[lane.lane]` mix-up would render the
 *  right title by coincidence — this is the only fixture built to catch it. */
const twoBarsMonth = (): MonthPayload => {
  const m = emptyMonth(2026, 8, AUG_GRID_START, AUG_MONTH_START, SEP_MONTH_START);
  const teamOffsite = ev({
    title: 'Team offsite', is_all_day: true,
    start_ms: Date.UTC(2026, 7, 4), end_ms: Date.UTC(2026, 7, 6),
  });
  const berlinTrip = ev({
    title: 'Berlin trip', is_all_day: true,
    start_ms: Date.UTC(2026, 7, 3), end_ms: Date.UTC(2026, 7, 7),
  });
  m.rows[1].bar_events = [teamOffsite, berlinTrip];
  m.rows[1].bars = [
    { idx: 1, lane: 0, start_col: 0, end_col: 3, cont_left: false, cont_right: false },
    { idx: 0, lane: 1, start_col: 1, end_col: 2, cont_left: false, cont_right: false },
  ];
  return m;
};

/** One day with four timed events — one more than `MonthGrid`'s `MAX_LINES`
 *  — so `+1 more` appears and can be clicked. */
/** Exported for `harness/tauri.ts`'s `get_month` stub (App-level specs, Task
 *  5's switcher): reusing this fixture rather than inventing a parallel one
 *  is what makes the anchor-survival spec's pinned literal
 *  (`1_786_320_000_000`, `BUSY_DAY_START_MS` above) the same value on both
 *  sides — a `MonthGrid`-level click and an `App`-level one land on the
 *  identical cell. */
export const busyDayMonth = (): MonthPayload => {
  const m = emptyMonth(2026, 8, AUG_GRID_START, AUG_MONTH_START, SEP_MONTH_START);
  // The cell keeps the boundary `emptyMonth` gave it. It used to be overwritten
  // with `BUSY_DAY_START_MS` back when that was 06:00 UTC — see its comment.
  const cell = m.rows[2].cells[0];
  cell.timed = [
    ev({ title: 'Standup', start_ms: BUSY_DAY_START_MS + 9 * H, end_ms: BUSY_DAY_START_MS + 9 * H + 30 * 60_000 }),
    ev({ title: 'Design review', start_ms: BUSY_DAY_START_MS + 10 * H, end_ms: BUSY_DAY_START_MS + 11 * H }),
    ev({ title: 'Lunch', start_ms: BUSY_DAY_START_MS + 12 * H, end_ms: BUSY_DAY_START_MS + 13 * H }),
    ev({ title: 'Retro', start_ms: BUSY_DAY_START_MS + 16 * H, end_ms: BUSY_DAY_START_MS + 17 * H }),
  ];
  return m;
};

/**
 * August 2026, read as a list.
 *
 * The same grid `augustMonth` uses and for the same reason, plus the one shape
 * that fixture has no room for: **a day carrying both a bar and a timed event**
 * (Wed 5 Aug). The bar runs Mon 3 – Wed 5 Aug inside row 1, so 3 and 4 August
 * are days whose only content is the span; 6–9 August are the interior gap; Mon
 * 10 August is the far side of it.
 *
 * `timed` is sorted, because `assemble_month` sorts it — the *unsorted* case is
 * a week-payload shape and is `filmstripWeek`'s to witness.
 */
export const filmstripMonth = (): MonthPayload => {
  const m = emptyMonth(2026, 8, AUG_GRID_START, AUG_MONTH_START, SEP_MONTH_START);

  const berlinTrip = ev({
    title: 'Berlin trip', is_all_day: true,
    start_ms: Date.UTC(2026, 7, 3), end_ms: Date.UTC(2026, 7, 6),
  });
  m.rows[1].bars = [{ idx: 0, lane: 0, start_col: 0, end_col: 2, cont_left: false, cont_right: false }];
  m.rows[1].bar_events = [berlinTrip];

  m.rows[1].cells[2].timed = [
    ev({ title: 'Handover', start_ms: Date.UTC(2026, 7, 5, 15), end_ms: Date.UTC(2026, 7, 5, 16) }),
  ];
  m.rows[2].cells[0].timed = [
    ev({ title: 'Standup', start_ms: Date.UTC(2026, 7, 10, 9), end_ms: Date.UTC(2026, 7, 10, 9, 30) }),
  ];

  return m;
};

/** The id `busyDayMonth`'s own "Standup" event gets from `ev()`'s
 *  `Math.floor(start_ms / 1000)` rule — registered so `App`'s Month-view
 *  popover integration spec (Task 5, Fix round 1, finding 4) can open a
 *  real popover via a real `event_detail` round trip, same reasoning as
 *  `APP_WEEK_EVENT_ID` above for Week's own event. */
const APP_MONTH_EVENT_ID = Math.floor((BUSY_DAY_START_MS + 9 * H) / 1000);
POPOVER_DETAILS[APP_MONTH_EVENT_ID] = detail({
  id: APP_MONTH_EVENT_ID,
  title: 'Standup',
  // A weekly series whose master DTSTART is a **week before** the block
  // `busyDayMonth` renders, which is the whole point of the fixture (Fix round
  // 1, finding 1). `App` builds its own `{@const occurrence}` for the Month and
  // Big Year popover — a second instance of the Plan 2 defect, in code
  // `WeekGrid`'s specs never touch — and while these two timestamps were equal
  // it could be handed `gridDetail.start_ms` with the whole suite still green.
  // Unequal, the Month edit spec's own Date assertion catches it for free.
  //
  // Recurring, not a one-off with a mismatched start: only a series master ever
  // reports a `start_ms` that is not its clicked block's, so a non-recurring
  // fixture shaped this way would be describing an event that cannot exist.
  is_recurring: true,
  recurrence: 'RRULE:FREQ=WEEKLY',
  repeat: 'weekly',
  start_ms: BUSY_DAY_START_MS + 9 * H - 7 * 24 * H,
  end_ms: BUSY_DAY_START_MS + 9 * H - 7 * 24 * H + 30 * 60_000,
  // `can_edit: true` (Task 10), explicitly: `App` renders its *own*
  // `EventPopover` for Month and Big Year rather than `WeekGrid`'s, so the
  // Edit/Delete wiring on that second instance is a separate piece of code
  // with its own way of being missed — the same gap Fix round 1's finding 4
  // found for `onopen` on exactly this popover.
  can_edit: true,
});

// Real 2026 day counts and lead-blank (Monday-first weekday of the 1st)
// values, cross-checked against the Rust suite's own pinned facts
// (`commands.rs`'s `a_year_has_twelve_months_with_the_right_day_counts` and
// `lead_blanks_line_the_first_up_under_its_weekday`: Jan opens on a Thursday
// — 3 blanks — and Jun opens on a Monday — 0 blanks).
const YEAR_2026_DAYS = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
const YEAR_2026_LEAD_BLANKS = [3, 6, 6, 2, 4, 0, 2, 5, 1, 3, 6, 1];

/** An empty 12-month grid for `year`, every day's `start_ms` its own real UTC
 *  midnight — real dates, not placeholders, since `YearGrid`'s own
 *  today-highlight reads the actual wall clock and has nothing else to
 *  compare it against. */
function emptyYear(year: number, daysInMonth: number[], leadBlanks: number[]): YearPayload {
  const months: YearMonth[] = daysInMonth.map((n, mi) => ({
    month: mi + 1,
    lead_blanks: leadBlanks[mi],
    days: Array.from({ length: n }, (_, d) => ({
      start_ms: Date.UTC(year, mi, d + 1),
      day: d + 1,
      has_all_day: false,
      unsynced: false,
    })),
  }));
  return { year, months };
}

/** 2026: all of January marked `unsynced` — mirroring §6, where an Aug 2026
 *  "now" puts the synced window's start in February, so an empty January
 *  must not read as free — and one all-day event (15 March) dotting the
 *  grid elsewhere, clear of the unsynced range. */
const y2026 = (): YearPayload => {
  const y = emptyYear(2026, YEAR_2026_DAYS, YEAR_2026_LEAD_BLANKS);
  for (const d of y.months[0].days) d.unsynced = true;
  y.months[2].days[14].has_all_day = true;
  return y;
};

/** An instant inside 2026, for freezing the page clock before `YearGrid`'s
 *  own today-highlight spec. `YearGrid` reads the real wall clock via
 *  `new Date()` (same as `MonthGrid`'s `todayStart`), and `y2026` is a fixed
 *  calendar year — without freezing the clock to a date inside it, that spec
 *  is a permanent failure waiting for 2027-01-01, for reasons unconnected to
 *  any code change. Clear of both January (all marked `unsynced`) and 15
 *  March (the dotted day), so the three specs stay independent. */
/** Wed 10 Jun 2026 **14:00** UTC — what every `YearGrid` spec freezes to.
 *
 *  Not midnight, for the reason `MONTH_2026_NOW` is not: `YearGrid` truncates
 *  the instant to its day with `setHours(0, 0, 0, 0)` before comparing it to a
 *  day's `start_ms`, and while this constant *was* midnight that truncation
 *  could be deleted outright with the whole suite still green — the frozen
 *  instant already was the day boundary, so the comparison matched either way.
 *  Verified: with the old value, removing `setHours` from `YearGrid.svelte`
 *  left all ten specs in the block passing. */
export const YEAR_2026_NOW = Date.UTC(2026, 5, 10, 14);

// Big Year ribbon. 1 Jan 2026 is a Thursday in UTC (same as the Rust suite's
// own Europe/Sofia computation for the same year), so the Monday on or
// before it is 29 Dec 2025 — the ribbon's anchor.
const RIBBON_START = Date.UTC(2025, 11, 29);
const YEAR_2026_START = Date.UTC(2026, 0, 1);
const YEAR_2027_START = Date.UTC(2027, 0, 1);
/** Row 1 begins exactly 28 days after the ribbon's own anchor. */
const ROW1_START = RIBBON_START + 28 * 24 * H;

/** An empty 14x28 ribbon for `year`, `in_year` computed the same way
 *  `assemble_big_year` does — against `[yearStartMs, nextYearStartMs)` — so
 *  a fixture only has to say what's *inside* a row, never redo the boundary
 *  arithmetic per day. Mirrors `emptyMonth`/`emptyYear` above. */
function emptyBigYear(
  year: number, ribbonStartMs: number, yearStartMs: number, nextYearStartMs: number,
): BigYearPayload {
  const rows: RibbonRow[] = Array.from({ length: 14 }, (_, r) => ({
    days: Array.from({ length: 28 }, (_, c) => {
      const start = ribbonStartMs + (r * 28 + c) * 24 * H;
      return {
        start_ms: start,
        in_year: start >= yearStartMs && start < nextYearStartMs,
        unsynced: false,
      };
    }),
    pills: [] as Lane[],
    pill_events: [] as UiEvent[],
    overflow: [] as number[],
  }));
  return { year, rows, lane_cap: 3 };
}

/** The legend under the ribbon reads the app's calendar list, not the
 *  payload: every syncing calendar, dimmed when hidden. Four calendars so a
 *  spec can tell the three states apart — shown, hidden (listed, dimmed) and
 *  not syncing at all (not listed: there is nothing to show). */
/** A week with more all-day events than the band draws: six across the
 *  window (columns 7..13 of the padded payload, so each needs its own row)
 *  and three lying in the left padding. Four rows are drawn, so "+2 more"
 *  counts the two hidden window spans and none of the padding — the count
 *  the band used to take from the payload, three weeks wide (2026-09-04,
 *  Michael Brennan's "+70 more" that did nothing). */
export const allDayOverflowWeek = (): WeekPayload => {
  const w = labelledWeek(MON - 7 * 24 * H, 21);
  const span = (id: number, title: string, from: number, to: number) => ev({
    id, title, start_ms: MON + (from - 7) * 24 * H, end_ms: MON + (to - 6) * 24 * H,
    is_all_day: true,
  });
  w.all_day_events = [
    ...[0, 1, 2, 3, 4, 5].map((i) => span(800 + i, `Window span ${i + 1}`, 7, 13)),
    ...[0, 1, 2].map((i) => span(810 + i, `Padding span ${i + 1}`, 0, 6)),
  ];
  // As `pack_lanes` would leave them: first-fit by start column, then
  // sorted by (lane, start_col). The padding spans share rows 0-2 with the
  // window spans because their columns do not overlap.
  const at = (idx: number, lane: number, start_col: number, end_col: number) =>
    ({ idx, lane, start_col, end_col, cont_left: false, cont_right: false });
  w.all_day = [
    at(6, 0, 0, 6), at(0, 0, 7, 13),
    at(7, 1, 0, 6), at(1, 1, 7, 13),
    at(8, 2, 0, 6), at(2, 2, 7, 13),
    at(3, 3, 7, 13),
    at(4, 4, 7, 13),
    at(5, 5, 7, 13),
  ];
  return w;
};

/** See the `padded-allday` fixture. Columns are over the 21-day payload:
 *  the window is columns 7..13. */
export const paddedAllDayWeek = (): WeekPayload => {
  const w = labelledWeek(MON - 7 * 24 * H, 21);
  const allDay = (id: number, title: string, from: number, to: number) => ev({
    id, title, start_ms: MON + (from - 7) * 24 * H, end_ms: MON + (to - 6) * 24 * H, is_all_day: true,
  });
  w.all_day_events = [
    allDay(701, 'From the padding', 3, 9),
    allDay(702, 'Inside the window', 8, 10),
    allDay(703, 'Padding only', 0, 2),
  ];
  // The payload's own rows, the other way round from what the band packs
  // for the window (A above B): a payload packed over a wider range hands
  // out rows for that range, and the band must not read them.
  w.all_day = [
    { idx: 1, lane: 0, start_col: 8, end_col: 10, cont_left: false, cont_right: false },
    { idx: 2, lane: 1, start_col: 0, end_col: 2, cont_left: false, cont_right: false },
    { idx: 0, lane: 1, start_col: 3, end_col: 9, cont_left: false, cont_right: false },
  ];
  return w;
};

export const RIBBON_CALENDARS: Calendar[] = [
  cal({ id: 1, account_email: 'plamen@excitel.com', summary: 'plamen@excitel.com', color_hex: '#e2a03f' }),
  cal({ id: 2, account_email: 'plamen@excitel.com', summary: 'work@excitel.com', color_hex: '#2dd4bf' }),
  cal({ id: 3, account_email: 'plamen@excitel.com', summary: 'Holidays in Bulgaria', selected: false }),
  cal({ id: 4, account_email: 'plamen@excitel.com', summary: 'Old team', sync_enabled: false }),
];
const RIBBON_SAME_NAME_CALENDARS: Calendar[] = [
  cal({ id: 1, account_email: 'plamen@excitel.com', summary: 'Holidays in Bulgaria', color_hex: '#e2a03f' }),
  cal({ id: 2, account_email: 'work@excitel.com', summary: 'Holidays in Bulgaria', color_hex: '#2dd4bf' }),
];

/** 2026's ribbon: two pills on two different calendars, in two different
 *  rows, clear of any row boundary — enough for a two-item legend and a
 *  clickable pill, without also exercising the row-crossing case
 *  `crossingBigYear` covers on its own. */
const bigYear2026 = (): BigYearPayload => {
  const b = emptyBigYear(2026, RIBBON_START, YEAR_2026_START, YEAR_2027_START);

  // Row 0, columns 8-10: Jan 6-8 2026, three days.
  const leave = ev({
    id: 900, title: 'Rahul on leave', is_all_day: true, color: '#e2a03f',
    start_ms: RIBBON_START + 8 * 24 * H, end_ms: RIBBON_START + 11 * 24 * H,
  });
  b.rows[0].pill_events = [leave];
  b.rows[0].pills = [
    { idx: 0, lane: 0, start_col: 8, end_col: 10, cont_left: false, cont_right: false },
  ];

  // Row 1, columns 4-6: Jan 30 - Feb 1 2026, three days.
  const offsite = ev({
    id: 901, title: 'Team off-site', is_all_day: true, color: '#2dd4bf',
    start_ms: ROW1_START + 4 * 24 * H, end_ms: ROW1_START + 7 * 24 * H,
  });
  b.rows[1].pill_events = [offsite];
  b.rows[1].pills = [
    { idx: 0, lane: 0, start_col: 4, end_col: 6, cont_left: false, cont_right: false },
  ];

  return b;
};

/** The id every occurrence of `recurringBigYear`'s series shares. */
export const RIBBON_SERIES_ID = 960;
/** The start of the occurrence a highlight spec hovers — the second of three,
 *  so a broken implementation that lit "the first" or "all of them" is not
 *  accidentally right. Row 0, column 7. */
export const RIBBON_SERIES_HOVERED = RIBBON_START + 7 * 24 * H;

/** A weekly all-day series: three occurrences, **one shared `id`**, three
 *  different `start_ms`, plus one unrelated event on the same row.
 *
 *  This is the fixture the highlight feature is actually dangerous without.
 *  Every occurrence of a series carries its master row's id — `to_ui(src, ...)`
 *  in `commands.rs` builds each expanded occurrence from the same `StoredEvent`
 *  — so an implementation that lights "every pill with this id" lights the
 *  whole year. A ribbon of single events cannot show that: there, id and
 *  occurrence are the same thing, and the broken version passes.
 *
 *  What distinguishes them is `start_ms`, and that is a property of the
 *  assembler rather than of this file: `occurrences()` returns each occurrence's
 *  own interval, and `expand()` (`recur.rs`) *filters* by the row window
 *  without ever clamping to it. So two occurrences of one series differ here,
 *  and the row-segments of a single occurrence — `crossingBigYear` above — do
 *  not.
 *
 *  Same weekday on purpose: a 28-day row puts a weekly series in one column,
 *  which is what it looks like in the real ribbon. */
const recurringBigYear = (): BigYearPayload => {
  const b = emptyBigYear(2026, RIBBON_START, YEAR_2026_START, YEAR_2027_START);

  const occurrence = (col: number) => ev({
    id: RIBBON_SERIES_ID, title: 'Standup', is_all_day: true, color: '#5b8def',
    start_ms: RIBBON_START + col * 24 * H,
    end_ms: RIBBON_START + (col + 1) * 24 * H,
  });

  // A second event with a *different* id, so a spec can also say the highlight
  // does not simply light everything on the row.
  const other = ev({
    id: 961, title: 'Diwali', is_all_day: true, color: '#e2a03f',
    start_ms: RIBBON_START + 21 * 24 * H, end_ms: RIBBON_START + 22 * 24 * H,
  });

  b.rows[0].pill_events = [occurrence(0), occurrence(7), occurrence(14), other];
  b.rows[0].pills = [
    { idx: 0, lane: 0, start_col: 0, end_col: 0, cont_left: false, cont_right: false },
    { idx: 1, lane: 0, start_col: 7, end_col: 7, cont_left: false, cont_right: false },
    { idx: 2, lane: 0, start_col: 14, end_col: 14, cont_left: false, cont_right: false },
    { idx: 3, lane: 0, start_col: 21, end_col: 21, cont_left: false, cont_right: false },
  ];

  return b;
};

/** Three pills in one row, chosen so a spec can see the *rendered* end of
 *  `foregroundFor` — not just its return value, which `components.spec.ts`
 *  tables directly.
 *
 *  All three sit on lane 0 with disjoint column ranges, which is what
 *  `pack_lanes` produces for spans that do not overlap; nothing here depends
 *  on the lane budget, so this fixture stays honest whatever the reservation
 *  is.
 *
 *  The colours are not decorative. `#f6bf26` (Google's "Banana") and
 *  `#3f51b5` ("Blueberry") are real palette entries at opposite ends —
 *  relative luminance .57 and .10 against a .179 pivot — and they are the
 *  side-by-side case the brief describes: on a solid fill one needs black on
 *  it and the other white, so a single `color:` cannot serve both. A fixture
 *  of two mid-tones could not witness that.
 *
 *  The third is deliberately not a colour at all. `ev.color` is
 *  non-nullable and `commands.rs`'s `to_ui` only ever produces a hex, so
 *  this is not a payload the backend can send today — it is here to pin what
 *  happens if that ever stops being true, which is the one thing a caller
 *  cannot check for itself: `foregroundFor` must not throw inside the render,
 *  and the pill must stay readable. */
const pillInksBigYear = (): BigYearPayload => {
  const b = emptyBigYear(2026, RIBBON_START, YEAR_2026_START, YEAR_2027_START);

  const pale = ev({
    id: 930, title: 'Banana', is_all_day: true, color: '#f6bf26',
    start_ms: RIBBON_START + 1 * 24 * H, end_ms: RIBBON_START + 8 * 24 * H,
  });
  const dark = ev({
    id: 931, title: 'Blueberry', is_all_day: true, color: '#3f51b5',
    start_ms: RIBBON_START + 9 * 24 * H, end_ms: RIBBON_START + 16 * 24 * H,
  });
  const unreadable = ev({
    id: 932, title: 'Unreadable', is_all_day: true, color: 'not-a-colour',
    start_ms: RIBBON_START + 17 * 24 * H, end_ms: RIBBON_START + 24 * 24 * H,
  });

  b.rows[0].pill_events = [pale, dark, unreadable];
  b.rows[0].pills = [
    { idx: 0, lane: 0, start_col: 1, end_col: 7, cont_left: false, cont_right: false },
    { idx: 1, lane: 0, start_col: 9, end_col: 15, cont_left: false, cont_right: false },
    { idx: 2, lane: 0, start_col: 17, end_col: 23, cont_left: false, cont_right: false },
  ];

  return b;
};

/** A single all-day span straddling the row 0/1 boundary: row 0 carries its
 *  clipped tail (`cont_right`), row 1 its clipped head (`cont_left`) —
 *  mirrors the Rust suite's own
 *  `a_span_crossing_a_row_boundary_splits_and_both_halves_know_it`, and the
 *  reason `pill_events` is genuinely per-row (the same event appears twice,
 *  once in each row's own array) rather than shared across rows, same as
 *  `MonthRow.bar_events`. */
/** `crossingBigYear`'s span: one occurrence, two row-segments, and the same
 *  `start_ms` on both — which is what makes it the multi-row witness. Exported
 *  so the `crossing-open` fixture below and its spec name the occurrence from
 *  the one place the payload does, rather than each carrying a copy. */
export const RIBBON_CROSSING_ID = 910;
export const RIBBON_CROSSING_START = RIBBON_START + 25 * 24 * H;

const crossingBigYear = (): BigYearPayload => {
  const b = emptyBigYear(2026, RIBBON_START, YEAR_2026_START, YEAR_2027_START);

  const spanEvent = (id: number) => ev({
    id, title: 'Sun-Tue trip', is_all_day: true, color: '#5b8def',
    start_ms: RIBBON_CROSSING_START, end_ms: RIBBON_START + 30 * 24 * H,
  });

  b.rows[0].pill_events = [spanEvent(910)];
  b.rows[0].pills = [
    { idx: 0, lane: 0, start_col: 25, end_col: 27, cont_left: false, cont_right: true },
  ];
  b.rows[1].pill_events = [spanEvent(910)];
  b.rows[1].pills = [
    { idx: 0, lane: 0, start_col: 0, end_col: 1, cont_left: true, cont_right: false },
  ];

  return b;
};

/** Two co-existing pills in one row, deliberately with `idx` and `lane`
 *  diverging for both entries — same shape as `MonthGrid`'s `twoBarsMonth`,
 *  guarding the same `pill_events[lane.idx]` / `pill_events[lane.lane]`
 *  mix-up for this component. Neither `bigYear2026` nor `crossingBigYear`
 *  above ever packs more than one pill per row, where `idx === lane` always
 *  holds and a mix-up would render the right title by coincidence — this is
 *  the only fixture built to catch it. `pack_lanes` sorts longest-first:
 *  Berlin trip (added second, `idx: 1`) is the longer, overlapping span, so
 *  it claims lane 0 ahead of the shorter Team offsite (added first,
 *  `idx: 0`), which is pushed to lane 1. */
const twoPillsBigYear = (): BigYearPayload => {
  const b = emptyBigYear(2026, RIBBON_START, YEAR_2026_START, YEAR_2027_START);

  const teamOffsite = ev({
    title: 'Team offsite', is_all_day: true, color: '#2dd4bf',
    start_ms: RIBBON_START + 4 * 24 * H, end_ms: RIBBON_START + 6 * 24 * H,
  });
  const berlinTrip = ev({
    title: 'Berlin trip', is_all_day: true, color: '#5b8def',
    start_ms: RIBBON_START + 3 * 24 * H, end_ms: RIBBON_START + 7 * 24 * H,
  });
  b.rows[0].pill_events = [teamOffsite, berlinTrip];
  b.rows[0].pills = [
    { idx: 1, lane: 0, start_col: 3, end_col: 6, cont_left: false, cont_right: false },
    { idx: 0, lane: 1, start_col: 4, end_col: 5, cont_left: false, cont_right: false },
  ];

  return b;
};

/** Row 0 packed to `pack_lanes`'s full three-lane cap *and* overflowing, next
 *  to rows with no pills at all. The busiest shape the assembler can produce,
 *  and the one the pill strip's height has to survive: with `.pills`
 *  content-sized, this row's strip grew tall enough to squeeze `.rdays` to
 *  zero height — but each `.rday` inside it kept its own 15px content height
 *  and painted at `.rdays`'s would-be position anyway, landing inside the
 *  *next* row rather than vanishing. The weekend stripe was never missing,
 *  just in the wrong place, overlapping the row below it. Row 1 is left
 *  empty on purpose, so a spec can compare the two and see the day strip is
 *  the same height in both regardless — `.rdays` sits at its own protected
 *  minimum whether or not `.pills` beside it grows past its reservation
 *  (`--lanes`, `BigYearRibbon.svelte`'s stylesheet), which this row's own
 *  third lane and overflow both do. Also registered so a spec can prove
 *  `pack_lanes`'s cap and the strip's *reservation* are different numbers on
 *  purpose: at the suite's 720p viewport the reservation is two, and all three
 *  packed pills still render regardless — the row grows rather than dropping
 *  one. `threeLanesExactBigYear` below is the same shape without the overflow,
 *  for the question this one cannot answer. */
const threeLanesBigYear = (): BigYearPayload => {
  const b = emptyBigYear(2026, RIBBON_START, YEAR_2026_START, YEAR_2027_START);

  const span = (id: number, title: string, color: string, from: number, to: number) => ev({
    id, title, is_all_day: true, color,
    start_ms: RIBBON_START + from * 24 * H, end_ms: RIBBON_START + (to + 1) * 24 * H,
  });

  b.rows[0].pill_events = [
    span(920, 'Berlin trip', '#5b8def', 2, 12),
    span(921, 'Rahul on leave', '#e2a03f', 4, 9),
    span(922, 'Team offsite', '#2dd4bf', 6, 8),
    span(923, 'Diwali', '#f472b6', 7, 7),
  ];
  b.rows[0].pills = [
    { idx: 0, lane: 0, start_col: 2, end_col: 12, cont_left: false, cont_right: false },
    { idx: 1, lane: 1, start_col: 4, end_col: 9, cont_left: false, cont_right: false },
    { idx: 2, lane: 2, start_col: 6, end_col: 8, cont_left: false, cont_right: false },
  ];
  // `pack_lanes` caps at three, so the fourth overlapping span is folded away.
  b.rows[0].overflow = [3];

  return b;
};

/** Row 0 packed to exactly three lanes and **not** overflowing, next to rows
 *  with no pills at all.
 *
 *  `threeLanesBigYear` above cannot answer the question this one is for. Its
 *  row also overflows, so its pill strip carries a fourth implicit track for
 *  the "+N more" line and stands taller than a quiet row's whatever the
 *  reservation is — which makes it useless for asking whether the reservation
 *  levelled the row. Three lanes with nothing folded away is the busiest shape
 *  that a three-lane reservation can actually level, and levelling it is the
 *  whole point of taking the third lane when the window can afford it.
 *
 *  The three spans genuinely overlap — 2-12, 4-9 and 6-8 all cover days 6-8 —
 *  so `pack_lanes` really would put them in three lanes rather than packing
 *  two of them into one. A fixture of three disjoint spans would sit in a
 *  single lane and could not witness anything about lane budgets. */
const threeLanesExactBigYear = (): BigYearPayload => {
  const b = emptyBigYear(2026, RIBBON_START, YEAR_2026_START, YEAR_2027_START);

  const span = (id: number, title: string, color: string, from: number, to: number) => ev({
    id, title, is_all_day: true, color,
    start_ms: RIBBON_START + from * 24 * H, end_ms: RIBBON_START + (to + 1) * 24 * H,
  });

  b.rows[0].pill_events = [
    span(940, 'Berlin trip', '#5b8def', 2, 12),
    span(941, 'Rahul on leave', '#e2a03f', 4, 9),
    span(942, 'Team offsite', '#2dd4bf', 6, 8),
  ];
  b.rows[0].pills = [
    { idx: 0, lane: 0, start_col: 2, end_col: 12, cont_left: false, cont_right: false },
    { idx: 1, lane: 1, start_col: 4, end_col: 9, cont_left: false, cont_right: false },
    { idx: 2, lane: 2, start_col: 6, end_col: 8, cont_left: false, cont_right: false },
  ];

  return b;
};

/** The ribbon's §6 case: the first two rows fall before the synced window's
 *  start, exactly as they do in real use — the window opens 180 days back, so
 *  a ribbon anchored the previous December always begins outside it. Nothing
 *  else distinguishes those days from an in-window day with nothing on it, so
 *  without the hatch an unsynced stretch reads as "free". Mirrors `y2026`'s
 *  unsynced January for the year grid. */
const unsyncedBigYear = (): BigYearPayload => {
  const b = emptyBigYear(2026, RIBBON_START, YEAR_2026_START, YEAR_2027_START);
  for (const row of b.rows.slice(0, 2)) {
    for (const d of row.days) d.unsynced = true;
  }
  return b;
};

// --- The event form -------------------------------------------------------

/** Wed 5 Aug 2026 09:12 UTC — what every `EventForm` spec freezes the page
 *  clock to. Deliberately *not* on a half-hour boundary: "the next half hour"
 *  is then 09:30, a value no fixture could have handed the form by accident. */
export const FORM_NOW = Date.UTC(2026, 7, 5, 9, 12);
/** 09:00 that same morning — the clicked occurrence's own start for the edit
 *  fixtures below, and clear of `FORM_NOW` so a form that ignored `initial`
 *  and defaulted everything would show 09:30 instead and be caught. */
const FORM_START = Date.UTC(2026, 7, 5, 9, 0);
const FORM_END = FORM_START + 30 * 60_000;

/**
 * Four calendars, one per access role Google reports.
 *
 * Two writable, two not. The `freeBusyReader` is not decoration: with only a
 * `reader` in the list, a filter written as "anything but reader" would pass
 * the same assertions as the whitelist the backend actually applies, and the
 * two differ on exactly this row. One account throughout, so an option's label
 * is the plain calendar name and "none of them is the reader's" is a
 * straightforward text assertion.
 */
const FORM_CALENDARS: Calendar[] = [
  cal({ id: 1, account_email: 'me@x.com', summary: 'Personal', is_primary: true, access_role: 'owner' }),
  cal({ id: 2, account_email: 'me@x.com', summary: 'Team', access_role: 'writer' }),
  cal({ id: 3, account_email: 'me@x.com', summary: 'Holidays in Bulgaria', access_role: 'reader' }),
  cal({ id: 4, account_email: 'me@x.com', summary: 'Meeting rooms', access_role: 'freeBusyReader' }),
];

/**
 * One CalDAV calendar, for the attendee editor (issue #114).
 *
 * A separate list rather than a fifth row on `FORM_CALENDARS`: the editor's
 * whole behaviour turns on the *selected* calendar's provider, and a fixture
 * where the first writable calendar is Google would test the Google form with
 * extra steps.
 */
const FORM_CALDAV_CALENDARS: Calendar[] = [
  cal({ id: 7, account_id: 3, account_email: 'me@dav.example', summary: 'Radicale', provider: 'caldav', access_role: 'owner', is_primary: true }),
];

/**
 * `FORM_CALENDARS` plus one writable calendar on a **second account**.
 *
 * A move is same-account only — across accounts there is no move, only a copy
 * that re-invites every guest — so the picker filters by `account_id` on an
 * edit. That rule is invisible against a one-account fixture: every list would
 * look correct whether the filter existed or not.
 */
const FORM_TWO_ACCOUNT_CALENDARS: Calendar[] = [
  ...FORM_CALENDARS,
  cal({
    id: 5, account_id: 2, account_email: 'work@x.com', summary: 'Work', access_role: 'owner',
  }),
];

/** The second account's calendar name — the option an edit must not offer. */
export const FORM_OTHER_ACCOUNT_NAME = 'Work';

/** The names of the two calendars a create must never be offered — exported so
 *  the spec asserts against the same strings the fixture is built from. */
export const FORM_UNWRITABLE_NAMES = ['Holidays in Bulgaria', 'Meeting rooms'];
/** The `reader`'s own id, and the id a form seeded with it must not keep. */
export const FORM_UNWRITABLE_ID = 3;
/** The first writable calendar's id — what that seed must fall back to. */
export const FORM_FALLBACK_ID = 1;

/** A form value for editing `d`, anchored on the 09:00 occurrence above.
 *  Routed through the real `valueFromDetail` rather than hand-written, so the
 *  mapping the app will actually use in Task 10 is the one under test here. */
const editing = (d: EventDetail, startMs = FORM_START, endMs = FORM_END): EventFormValue =>
  valueFromDetail(d, startMs, endMs);

/** Tuesday 4 Aug 2026, 09:00 — the occurrence the `fortnightly-edit` form is
 *  opened on, the day before `FORM_START`'s Wednesday. */
const FORTNIGHTLY_START = Date.UTC(2026, 7, 4, 9, 0);

/** Monday 10 Aug 2026, all day, for three days: Mon, Tue, Wed. `end_ms` is the
 *  *exclusive* midnight Google and the store both use — Thursday — so a form
 *  that showed it unchanged would read a day long, and one that sent back what
 *  it showed would shorten the trip by a day and mail everyone about it. */
const TRIP_START = Date.UTC(2026, 7, 10);
const TRIP_END_EXCLUSIVE = TRIP_START + 3 * 24 * H;
/** The last day a person would name: Wednesday 12 Aug. */
export const TRIP_LAST_DAY = '2026-08-12';
export const TRIP_FIRST_DAY = '2026-08-10';
/** The same exclusive end as `TRIP_END_EXCLUSIVE`, named as the date it is —
 *  which is what an all-day `EventInput` now carries. Thursday, one day past
 *  the last one a person would name. */
export const TRIP_END_DATE = '2026-08-13';

// --- App-level create, edit and delete ------------------------------------
//
// The `writable` App scenario. Every other scenario keeps `labelledWeek`'s
// single event, whose detail carries the `detail()` default of
// `can_edit: false` — which is what keeps the "Edit and Delete are hidden"
// half of that pair honest. Nothing here changes that; this adds a second
// scenario whose events can actually be edited, so the other half has
// something real to appear on.

/** Monday 29 Jan 2024 09:00 UTC — the recurring series' own DTSTART, and what
 *  `event_detail` reports as its master row's `start_ms`. The value every
 *  write command below must *not* be given. */
export const APP_SERIES_DTSTART = APP_MON + 9 * H;
/** Thursday 1 Feb 2024 09:00 UTC — the clicked block's own `start_ms`, three
 *  days and a month boundary away from the DTSTART so a command handed the
 *  wrong one cannot look plausible. */
export const APP_SERIES_OCCURRENCE = APP_MON + 3 * 24 * H + 9 * H;
export const APP_SERIES_ID = 4242;
export const APP_ONE_OFF_ID = 4243;
export const APP_ONE_OFF_START = APP_MON + 14 * H;
/** 4246, not 4245: `XZONE_ID` is read out of a golden payload rather than
 *  declared here, and it happens to be 4245 — its own `POPOVER_DETAILS` entry
 *  is assigned further down the file and silently replaced this one. The
 *  collision cost an hour and left a fixture that looked right in the source
 *  and was a Berlin trip at runtime. */
export const APP_GUESTS_ID = 4246;
/** A repeating event with **nobody on it**, and the only fixture that is one.
 *
 *  The confirmation's two questions are independent, and without this the
 *  *repeats-but-no-guests* corner has no fixture at all: deleting the recurring
 *  half of the check reddened nothing, because every repeating fixture also had
 *  guests and every guest-free one was a one-off. §3 wants the scope prompt on
 *  any series, guests or not. */
export const APP_SOLO_SERIES_ID = 4247;
/** Tuesday 10:00. The *column* it renders in is Monday's, like the other two —
 *  `Placed` decides that, not this — so what this buys is only a start instant
 *  distinct from its neighbours', which is what a spec asserting the moved
 *  span needs. */
const APP_GUESTS_START = APP_MON + 24 * H + 10 * H;
const APP_SOLO_SERIES_START = APP_MON + 24 * H + 16 * H;
/** Two events the user was *invited to* — somebody else's meetings on their
 *  own calendar, which `can_edit` says nothing about. 'Vendor review' is the
 *  ordinary case, a guest's copy Google keeps apart from the organizer's;
 *  'Design review' is the one whose organizer ticked "guests can modify". */
export const APP_GUEST_OF_ID = 4248;
export const APP_SHARED_ID = 4249;
const APP_GUEST_OF_START = APP_MON + 48 * H + 10 * H;
const APP_SHARED_START = APP_MON + 48 * H + 13 * H;
/** Two CalDAV events with attendees, where `mails_guests` is `false`: OmaCal
 *  sends nobody mail there, so a drag must never offer to. 'Book club' is a
 *  one-off (moves unasked), 'Choir' repeats (asks the scope, nothing else). */
export const APP_CALDAV_ONE_OFF_ID = 4250;
export const APP_CALDAV_SERIES_ID = 4251;
const APP_CALDAV_ONE_OFF_START = APP_MON + 72 * H + 10 * H;
const APP_CALDAV_SERIES_START = APP_MON + 72 * H + 13 * H;
export const APP_ALLDAY_ID = 4244;
/** Monday 29 Jan 2024, all day — the all-day series' own DTSTART, and what
 *  `event_detail` reports as its master row's `start_ms`. */
export const APP_ALLDAY_SERIES_DTSTART = APP_MON;
/** Wednesday 31 Jan 2024, all day — the *chip* the specs click, two days into
 *  the series. All-day occurrences are contiguous (each ends exactly where the
 *  next begins), so a route that reached for the master's start instead lands
 *  on a real neighbouring day rather than on something obviously wrong, which
 *  is why the two are deliberately different days here. */
export const APP_ALLDAY_OCCURRENCE = APP_MON + 2 * 24 * H;

/** What `get_weather` answers for the `weather` scenario only — every other
 *  scenario stays deliberately weatherless (see the stub's own `get_weather`
 *  case). `tmax: 31` is `WEEK_WEATHER`'s own Monday reading, reused rather
 *  than invented, so the header's `31°`/`88°` here matches the numbers
 *  `components.spec.ts` already pins for the same conversion.
 *
 *  Dated through `utcDate` rather than written out, because the date is not a
 *  fact of its own: it is whichever Monday the app opens on. The suite fixes
 *  the browser to UTC (`playwright.config.ts`), so this is the same string
 *  `dateKey` derives from the rendered column — which is the whole of why the
 *  lookup hits. A literal would go on naming 29 January after `APP_MON` moved.
 *
 *  One day and not seven, so "every header drew the same sky" is a different
 *  count rather than the same one. */
export const APP_WEATHER: WeatherReport = {
  days: [{
    date: utcDate(APP_MON), bucket: 'clear', tmax: 31, tmin: 24,
    rain_chance: 10, wind_max_kmh: 12.4, sunrise: '06:05', sunset: '18:30',
  }],
  // The card (2026-09-07) leads with the place and how it was decided, so
  // the scenario carries both — and a `current`, since `APP_MON` is the
  // app's frozen today and today's card is "now".
  place: 'Gurugram',
  source: 'detected',
  current: { bucket: 'clear', temp: 26.4, feels: 29.1, humidity: 73, wind_kmh: 4.3, at: `${utcDate(APP_MON)}T07:15` },
  // Twenty minutes before the app's frozen now, so the app scenario is a
  // fresh forecast and its headers are not faded.
  fetched_at: APP_NOW - 20 * 60_000,
};

/** The card on its own, for `components.spec.ts`: today's "now" over the
 *  day's range, a later day's forecast, and a place the user chose. */
const CARD_ANCHOR = { top: 40, left: 320, width: 44, height: 18 };
const CARD_DAY: DayWeather = {
  date: '2026-09-07', bucket: 'clear', tmax: 33.2, tmin: 25.1,
  rain_chance: 10, wind_max_kmh: 12.4, sunrise: '06:05', sunset: '18:30',
};
const CARD_LATER: DayWeather = {
  date: '2026-09-10', bucket: 'drizzle', tmax: 31.0, tmin: 24.6,
  rain_chance: 85, wind_max_kmh: 18.0, sunrise: '06:06', sunset: '18:29',
};
const CARD_REPORT: WeatherReport = {
  days: [CARD_DAY, CARD_LATER],
  place: 'Gurugram',
  source: 'detected',
  current: { bucket: 'clear', temp: 26.4, feels: 29.1, humidity: 73, wind_kmh: 4.3, at: '2026-09-07T07:15' },
  // Relative to the wall clock rather than a literal: the card reads
  // `Date.now()`, which these component specs do not freeze, so a fixed
  // stamp would age into a staleness warning overnight and redden a golden.
  fetched_at: Date.now() - 20 * 60_000,
};
export const WEATHER_CARD_FIXTURES = {
  today: { day: CARD_DAY, report: CARD_REPORT, today: true, anchor: CARD_ANCHOR, onclose: () => {} },
  later: { day: CARD_LATER, report: CARD_REPORT, today: false, anchor: CARD_ANCHOR, onclose: () => {} },
  configured: {
    day: CARD_LATER, report: { ...CARD_REPORT, place: 'Sofia', source: 'configured' as const },
    today: false, anchor: CARD_ANCHOR, onclose: () => {},
  },
  /** Set in OmaCal's own Settings (#117). */
  settings: {
    day: CARD_LATER, report: { ...CARD_REPORT, place: 'Plovdiv', source: 'settings' as const },
    today: false, anchor: CARD_ANCHOR, onclose: () => {},
  },
  /** The connection told only the country (2026-09-17: the card had named
   *  the city "21.997400", the coordinates of India's middle). */
  country: {
    day: CARD_LATER, report: { ...CARD_REPORT, place: 'India', source: 'country' as const },
    today: false, anchor: CARD_ANCHOR, onclose: () => {},
  },
  /** Three days old: the case the age line exists for — every number on
   *  this card is the same shape as the fresh one, and only the age says
   *  not to trust it. */
  stale: {
    day: CARD_DAY,
    report: { ...CARD_REPORT, fetched_at: Date.now() - 3 * 24 * 3600_000 },
    today: true, anchor: CARD_ANCHOR, onclose: () => {},
  },
  // A cache from before the card: today, but no `current` and no extras.
  bare: {
    day: { date: '2026-09-07', bucket: 'rain', tmax: 30, tmin: 24 },
    report: { days: [{ date: '2026-09-07', bucket: 'rain', tmax: 30, tmin: 24 }], place: null },
    today: true, anchor: CARD_ANCHOR, onclose: () => {},
  },
};

/** The calendar a create must land on: the user's own primary. Third in the
 *  list below on purpose — a seed that took `calendars[0]` would pick the
 *  holiday calendar and a seed that took the first *writable* one would pick
 *  Team, so this id rejects both. */
export const APP_PRIMARY_CALENDAR_ID = 9;
/** The `reader` in that list, which a create may never land on. */
export const APP_READER_CALENDAR_ID = 7;

/** One account, three roles, the two unwritable-then-writable ordering above.
 *  A subscribed holiday calendar really is a `reader`; this is what a real
 *  `get_calendars` looks like. */
export const APP_WRITE_CALENDARS: Calendar[] = [
  cal({ id: APP_READER_CALENDAR_ID, account_email: 'me@x.com',
        summary: 'Holidays in Bulgaria', access_role: 'reader' }),
  // Its own colour, so a spec can watch the form's dot follow the picker.
  cal({ id: 8, account_email: 'me@x.com', summary: 'Team', access_role: 'writer',
        color_hex: '#2fbf71' }),
  cal({ id: APP_PRIMARY_CALENDAR_ID, account_email: 'me@x.com', summary: 'Personal',
        is_primary: true, access_role: 'owner' }),
];

const APP_SERIES_BLOCK: UiEvent = ev({
  id: APP_SERIES_ID, title: 'Standup',
  start_ms: APP_SERIES_OCCURRENCE, end_ms: APP_SERIES_OCCURRENCE + 30 * 60_000,
});
const APP_ONE_OFF_BLOCK: UiEvent = ev({
  id: APP_ONE_OFF_ID, title: 'Board prep',
  start_ms: APP_ONE_OFF_START, end_ms: APP_ONE_OFF_START + 60 * 60_000,
});
/** A one-off **with guests**, and the only fixture that is one.
 *
 *  The drag confirmation turns on two independent questions — has it guests,
 *  does it repeat — and the two blocks above answer them together: 'Board prep'
 *  is neither, 'Standup' is both. Without this third block the guests-only case
 *  has no fixture, and the panel it renders (notify buttons, *no* scope
 *  chooser) is a shape nothing would ever draw. */
const APP_GUESTS_BLOCK: UiEvent = ev({
  id: APP_GUESTS_ID, title: 'Client call',
  start_ms: APP_GUESTS_START, end_ms: APP_GUESTS_START + 30 * 60_000,
});

/** January 2024 as Month view draws it, carrying 'Board prep' on Mon 29 Jan
 *  (row 4, the first cell) — what an App spec sets with
 *  `setResponseData({ month })` to reach App's own details card for the
 *  meeting the Week specs edit. The harness's default Month is August 2026. */
export const appJanuaryMonth = (): MonthPayload => {
  const m = emptyMonth(2024, 1, Date.UTC(2024, 0, 1), Date.UTC(2024, 0, 1), Date.UTC(2024, 1, 1));
  m.rows[4].cells[0].timed = [{ ...APP_ONE_OFF_BLOCK }];
  return m;
};
const APP_SOLO_SERIES_BLOCK: UiEvent = ev({
  id: APP_SOLO_SERIES_ID, title: 'Gym',
  start_ms: APP_SOLO_SERIES_START, end_ms: APP_SOLO_SERIES_START + 45 * 60_000,
});
const APP_GUEST_OF_BLOCK: UiEvent = ev({
  id: APP_GUEST_OF_ID, title: 'Vendor review',
  start_ms: APP_GUEST_OF_START, end_ms: APP_GUEST_OF_START + 30 * 60_000,
});
const APP_SHARED_BLOCK: UiEvent = ev({
  id: APP_SHARED_ID, title: 'Design review',
  start_ms: APP_SHARED_START, end_ms: APP_SHARED_START + 30 * 60_000,
});
const APP_CALDAV_ONE_OFF_BLOCK: UiEvent = ev({
  id: APP_CALDAV_ONE_OFF_ID, title: 'Book club',
  start_ms: APP_CALDAV_ONE_OFF_START, end_ms: APP_CALDAV_ONE_OFF_START + 30 * 60_000,
});
const APP_CALDAV_SERIES_BLOCK: UiEvent = ev({
  id: APP_CALDAV_SERIES_ID, title: 'Choir',
  start_ms: APP_CALDAV_SERIES_START, end_ms: APP_CALDAV_SERIES_START + 30 * 60_000,
});
/** The band chip. `commands::assemble_week` routes every `is_all_day` event
 *  into `all_day_events` and never into a day column, so a chip is the only
 *  representation this event ever gets — there is no `EventBlock` to fall back
 *  on, and therefore no other App-level route to its edit and delete. */
const APP_ALLDAY_CHIP: UiEvent = ev({
  id: APP_ALLDAY_ID, title: 'Diwali', is_all_day: true, color: '#e2a03f',
  start_ms: APP_ALLDAY_OCCURRENCE, end_ms: APP_ALLDAY_OCCURRENCE + 24 * H,
});

POPOVER_DETAILS[APP_SERIES_ID] = detail({
  id: APP_SERIES_ID, title: 'Standup', can_edit: true,
  calendar_id: APP_PRIMARY_CALENDAR_ID,
  is_recurring: true, recurrence: 'RRULE:FREQ=WEEKLY', repeat: 'weekly',
  // The series start, deliberately not the block's — the trap the whole task
  // is built around, set here so an App-level spec can prove the value that
  // reaches `update_event`/`delete_event_cmd` is the block's.
  start_ms: APP_SERIES_DTSTART, end_ms: APP_SERIES_DTSTART + 30 * 60_000,
  // A Google event with a page to link to, so "Copy link" can be shown to ask
  // for the block's occurrence too.
  has_web_link: true,
  attendees: [
    attendee({ email: 'ana@x.com', display_name: 'Ana', response_status: 'accepted' }),
    attendee({ email: 'petya@x.com' }),
    attendee({ email: 'me@x.com', is_self: true }),
  ],
});
/** Two guests, not three: the delete confirmation must not count the person
 *  doing the deleting. */
export const APP_SERIES_GUESTS = 2;

POPOVER_DETAILS[APP_ONE_OFF_ID] = detail({
  id: APP_ONE_OFF_ID, title: 'Board prep', can_edit: true,
  calendar_id: APP_PRIMARY_CALENDAR_ID,
  start_ms: APP_ONE_OFF_START, end_ms: APP_ONE_OFF_START + 60 * 60_000,
});

POPOVER_DETAILS[APP_GUESTS_ID] = detail({
  id: APP_GUESTS_ID, title: 'Client call', can_edit: true,
  calendar_id: APP_PRIMARY_CALENDAR_ID,
  start_ms: APP_GUESTS_START, end_ms: APP_GUESTS_START + 30 * 60_000,
  attendees: [
    attendee({ email: 'ana@x.com', display_name: 'Ana', response_status: 'accepted' }),
    attendee({ email: 'me@x.com', is_self: true }),
  ],
});
/** One guest, not two: the person doing the moving is never counted. */
export const APP_GUESTS_COUNT = 1;

/** The all-day chips of the `padded-allday` WeekGrid fixture, so a spec can
 *  click one and get a popover rather than the silent nothing a missing
 *  detail produces (2026-09-04: that silence was the bug report). */
POPOVER_DETAILS[701] = detail({
  id: 701, title: 'From the padding', can_edit: true, is_all_day: true,
  start_ms: MON - 4 * 24 * H, end_ms: MON + 3 * 24 * H,
  start_date: '2024-01-25', end_date: '2024-01-31',
});

/** The reported case (2026-09-04): a meeting the user organised and accepted,
 *  whose only guest declined. The popover names it above the guest list. */
export const APP_ALL_DECLINED_ID = 9241;
POPOVER_DETAILS[APP_ALL_DECLINED_ID] = detail({
  id: APP_ALL_DECLINED_ID, title: 'Plamen - Teodor 1:1', can_edit: true,
  calendar_id: APP_PRIMARY_CALENDAR_ID,
  start_ms: APP_GUESTS_START, end_ms: APP_GUESTS_START + 30 * 60_000,
  attendees: [
    attendee({ email: 'teodor@x.com', display_name: 'Teodor', response_status: 'declined' }),
    attendee({ email: 'me@x.com', is_self: true, response_status: 'accepted' }),
  ],
});

POPOVER_DETAILS[APP_GUEST_OF_ID] = detail({
  id: APP_GUEST_OF_ID, title: 'Vendor review', can_edit: true,
  calendar_id: APP_PRIMARY_CALENDAR_ID,
  start_ms: APP_GUEST_OF_START, end_ms: APP_GUEST_OF_START + 30 * 60_000,
  organizer_email: 'ana@x.com', is_organizer: false, guests_can_modify: false,
  attendees: [
    attendee({ email: 'ana@x.com', display_name: 'Ana', response_status: 'accepted' }),
    attendee({ email: 'me@x.com', is_self: true, response_status: 'accepted' }),
  ],
});
POPOVER_DETAILS[APP_SHARED_ID] = detail({
  id: APP_SHARED_ID, title: 'Design review', can_edit: true,
  calendar_id: APP_PRIMARY_CALENDAR_ID,
  start_ms: APP_SHARED_START, end_ms: APP_SHARED_START + 30 * 60_000,
  organizer_email: 'ana@x.com', is_organizer: false, guests_can_modify: true,
  attendees: [
    attendee({ email: 'ana@x.com', display_name: 'Ana', response_status: 'accepted' }),
    attendee({ email: 'me@x.com', is_self: true, response_status: 'accepted' }),
  ],
});

POPOVER_DETAILS[APP_CALDAV_ONE_OFF_ID] = detail({
  id: APP_CALDAV_ONE_OFF_ID, title: 'Book club', can_edit: true,
  calendar_id: APP_PRIMARY_CALENDAR_ID, mails_guests: false,
  start_ms: APP_CALDAV_ONE_OFF_START, end_ms: APP_CALDAV_ONE_OFF_START + 30 * 60_000,
  attendees: [
    attendee({ email: 'ana@x.com', display_name: 'Ana', response_status: 'accepted' }),
    attendee({ email: 'me@x.com', is_self: true }),
  ],
});
POPOVER_DETAILS[APP_CALDAV_SERIES_ID] = detail({
  id: APP_CALDAV_SERIES_ID, title: 'Choir', can_edit: true,
  calendar_id: APP_PRIMARY_CALENDAR_ID, mails_guests: false,
  is_recurring: true, recurrence: 'RRULE:FREQ=WEEKLY', repeat: 'weekly',
  start_ms: APP_CALDAV_SERIES_START, end_ms: APP_CALDAV_SERIES_START + 30 * 60_000,
  // Somebody else organizes it: on Google that is the own-copy notice, which
  // is Google's rule and must not appear here.
  organizer_email: 'ana@x.com', is_organizer: false,
  attendees: [
    attendee({ email: 'ana@x.com', display_name: 'Ana', response_status: 'accepted' }),
    attendee({ email: 'petya@x.com' }),
    attendee({ email: 'me@x.com', is_self: true }),
  ],
});

POPOVER_DETAILS[APP_SOLO_SERIES_ID] = detail({
  id: APP_SOLO_SERIES_ID, title: 'Gym', can_edit: true,
  calendar_id: APP_PRIMARY_CALENDAR_ID,
  is_recurring: true, recurrence: 'RRULE:FREQ=DAILY', repeat: 'daily',
  start_ms: APP_SOLO_SERIES_START, end_ms: APP_SOLO_SERIES_START + 45 * 60_000,
});

/** The all-day series behind the band chip. `can_edit: true` **explicitly**:
 *  `detail()`'s own default is `false` (see its comment), so without this the
 *  Edit and Delete controls never render and the chip route cannot be driven
 *  at all.
 *
 *  Recurring, with the DTSTART two days before the clicked chip, for the same
 *  reason `POPOVER_DETAILS[APP_SERIES_ID]` above is: only a series master ever
 *  reports a `start_ms` that is not the block's own, and unless the two differ
 *  a route that read `detail.start_ms` would carry the right value by
 *  coincidence. */
POPOVER_DETAILS[APP_ALLDAY_ID] = detail({
  id: APP_ALLDAY_ID, title: 'Diwali', can_edit: true,
  calendar_id: APP_PRIMARY_CALENDAR_ID,
  is_all_day: true,
  is_recurring: true, recurrence: 'RRULE:FREQ=DAILY', repeat: 'daily',
  start_ms: APP_ALLDAY_SERIES_DTSTART, end_ms: APP_ALLDAY_SERIES_DTSTART + 24 * H,
  // The **master's** own dates — Mon 29 Jan — because that is what the backend
  // derives from the row above, and the clicked chip is Wed 31 Jan. The gap is
  // the point: `valueFromDetail` must move these onto the occurrence it is
  // given, and `app.spec.ts`'s "editing from an all-day chip sends the chip's
  // own day" asserts the form shows 2024-01-31. Taking `start_date` verbatim
  // is `detail.start_ms` all over again and fails there.
  start_date: utcDate(APP_ALLDAY_SERIES_DTSTART),
  end_date: utcDate(APP_ALLDAY_SERIES_DTSTART),
  attendees: [
    attendee({ email: 'ana@x.com', display_name: 'Ana', response_status: 'accepted' }),
    attendee({ email: 'me@x.com', is_self: true }),
  ],
});

/** The `writable` scenario's week: three events on Monday's column and inside
 *  its top eighth, so a spec can click empty grid space further down without
 *  hitting any of them. Their on-screen positions come from `Placed`, not from
 *  their own timestamps, which is what lets the recurring one keep a Thursday
 *  `start_ms` while rendering in Monday's column.
 *
 *  The four answer the drag confirmation's two questions between them:
 *  'Board prep' has neither guests nor a rule, 'Client call' has guests alone,
 *  'Gym' repeats with nobody on it, and 'Standup' has both. All four corners,
 *  because the two questions are independent and three of them leave one
 *  undrawn. */
export const appWritableWeek = (): WeekPayload => {
  const w = emptyWeekAt(APP_MON);
  const events = [APP_SERIES_BLOCK, APP_ONE_OFF_BLOCK, APP_GUESTS_BLOCK, APP_SOLO_SERIES_BLOCK];
  w.days[0] = {
    start_ms: APP_MON,
    end_ms: APP_MON + 24 * H,
    events,
    placed: [placed(0.02, 0.02, 0, 1, 0), placed(0.06, 0.02, 0, 1, 1),
             placed(0.10, 0.02, 0, 1, 2), placed(0.14, 0.02, 0, 1, 3)],
  };
  // The all-day band, on Wednesday's column: one chip, on its own lane, well
  // clear of the two blocks above (which live in Monday's column, and in the
  // scrolling body rather than in the band at all).
  w.all_day_events = [APP_ALLDAY_CHIP];
  w.all_day = [
    { idx: 0, lane: 0, start_col: 2, end_col: 2, cont_left: false, cont_right: false },
  ];
  // Somebody else's meetings, on the third day: what a guest's drag reaches
  // is the drag dialog's third question, independent of the first two.
  w.days[2] = {
    start_ms: APP_MON + 48 * H,
    end_ms: APP_MON + 72 * H,
    events: [APP_GUEST_OF_BLOCK, APP_SHARED_BLOCK],
    placed: [placed(0.02, 0.02, 0, 1, 0), placed(0.06, 0.02, 0, 1, 1)],
  };
  // CalDAV events with attendees, on the fourth day: nobody is mailed there,
  // so neither may be offered a notify choice.
  w.days[3] = {
    start_ms: APP_MON + 72 * H,
    end_ms: APP_MON + 96 * H,
    events: [APP_CALDAV_ONE_OFF_BLOCK, APP_CALDAV_SERIES_BLOCK],
    placed: [placed(0.02, 0.02, 0, 1, 0), placed(0.06, 0.02, 0, 1, 1)],
  };
  return w;
};

/** What the `create_event` stub resolves with. Never read by anything under
 *  test — `App` reloads the grid rather than rendering the returned detail —
 *  but it has to be a well-shaped `EventDetail` to satisfy the command's type. */
export const CREATED_DETAIL: EventDetail = detail({ id: 9001, title: 'Lunch' });

// --- An all-day event on a calendar east of the display --------------------
//
// Plan 7's closing witness: the grid, the popover and the edit form must all
// name the **same** day for an all-day event whose calendar is in a different
// zone from the display — and it must be the *calendar's* day.
//
// Every other fixture in this file is a UTC calendar shown in a UTC browser,
// where a stored midnight, the column it falls in and the date it reads back
// as are all the same thing and an agreement spec would pass vacuously. This
// one separates all three:
//
//   * the calendar is `Pacific/Auckland` (UTC+12 through August), so its
//     midnight falls on the **previous** UTC date. That is what witnesses the
//     *calendar-zone* side.
//   * the display — and this fixture's spec's browser — is `Europe/Sofia`
//     (UTC+3 through August), so a column's own midnight is still the previous
//     day in UTC. That is what witnesses the *display-zone* side; a UTC display
//     witnesses neither, because there a column's date is the same read in any
//     zone.
//
// `America/New_York` would witness neither: at UTC-4 a midnight is 04:00Z on
// the same date, so both derivations agree (it is the zone that witnesses the
// *end* of a span, which is a Rust-side claim and is covered there).
//
// **This is the one fixture in this file that is not written by hand.** Every
// other one restates a payload; this one *is* the payload, generated by
// `commands.rs`'s
// `the_cross_zone_week_golden_file_is_what_assemble_week_produces` from a real
// `assemble_week` call and committed as `generated/cross-zone-week.json`.
//
// It was the hardest fixture here to establish by hand — the only way to know
// the literal was right was to mutate Rust, read the real output off a
// throwaway probe test, and paste it in, with a person in the middle of the
// causal chain — and it is the one an end-to-end spec leans on hardest. Now the
// Rust test fails when `assemble_days` changes, with nothing to regenerate and
// nobody to notice.
//
// The constants below are read *out of* that payload rather than restated
// beside it, so a spec cannot pin a number the backend has stopped producing.
// The two `XZONE_*` **dates** stay literals deliberately: they are what the
// spec compares the payload's instants against, in the browser's own zone, and
// deriving them from the payload would be asserting the fixture against itself.

/** The generated payload, named as the type the app's own `invoke<WeekPayload>`
 *  promises.
 *
 *  The cast is a **second** net, and a narrower one than it looks. Measured, on
 *  a Rust-side `#[serde(rename = "allDay")]`:
 *
 *  * with the file as committed, `npm run check` is **exit 0**. The JSON has not
 *    moved, so `tsc` sees nothing to object to. The Rust golden test is the
 *    first and only thing that catches a rename — which is the better design,
 *    not the worse one.
 *  * `tsc` fires only *after* someone regenerates, and that is the case it is
 *    genuinely good for: a regenerated file whose shape no longer matches the
 *    types the app reads it through.
 *
 *  It also does not see every shape change. Measured after regeneration: a
 *  renamed field fails (TS2352), a **removed** field fails, an **added** one
 *  passes entirely. And the removal is caught by accident — every array in this
 *  particular file is empty, so `events` and `placed` infer as `never[]`, and it
 *  is that, not the missing field, that blocks the reverse direction of the
 *  comparability check. A populated golden file would infer real element types
 *  and a removal would slip through (confirmed on an isolated repro). Worth
 *  knowing when the first golden file with timed events lands.
 *
 *  A value moving inside an unchanged shape it never sees at all. That is the
 *  Rust test's job, and the Rust test is the one to rely on. */
const XZONE_GOLDEN = crossZoneWeekGolden as WeekPayload;

/** Wed 12 Aug 2026 00:00 `Pacific/Auckland` — `2026-08-11T12:00:00Z`. What the
 *  store holds for an all-day event on that calendar: midnight in the
 *  **calendar's** zone, which is a day earlier read anywhere west of it. */
export const XZONE_STORED_START = XZONE_GOLDEN.all_day_events[0].start_ms;
/** Thu 13 Aug 2026 00:00 `Pacific/Auckland` — the **exclusive** end Google
 *  sends and the store keeps, so this one-day event covers 12 Aug only. */
export const XZONE_STORED_END = XZONE_GOLDEN.all_day_events[0].end_ms;
/** Mon 10 Aug 2026 00:00 `Europe/Sofia` — `2026-08-09T21:00:00Z`, still Sunday
 *  in UTC. The week the app opens on with its clock frozen inside it. */
export const XZONE_WEEK_START = XZONE_GOLDEN.days[0].start_ms;
/** The one day this event is on, in its own calendar's zone. The day the chip,
 *  the popover and the form must all agree on. */
export const XZONE_DAY = '2026-08-12';
/** The day the *display* reads the stored instant on — Sofia and UTC both say
 *  Tue 11 Aug. The column the chip used to be drawn under. */
export const XZONE_DISPLAY_MISREADING = '2026-08-11';
/** The stored row's id, as the golden payload carries it — the key the popover
 *  detail below is registered under, so the chip and its detail are the same
 *  event by construction. */
export const XZONE_ID = XZONE_GOLDEN.all_day_events[0].id;
/** Mon 10 Aug 2026 12:00 `Europe/Sofia`. Inside the week above, so
 *  `weekStart(new Date(anchorMs))` lands on `XZONE_WEEK_START` — and on a
 *  *different* day from the chip's, so the today-highlight never shares a
 *  column with the thing under test. */
export const XZONE_NOW = XZONE_WEEK_START + 12 * H;

/** The detail behind that chip. `start_date`/`end_date` are written as the
 *  literal `2026-08-12` and deliberately **not** through `utcDate()`: that
 *  helper reads an instant back in UTC, which for this event is 11 Aug. These
 *  are what `write::all_day_span_dates` answers for these two instants in
 *  `Pacific/Auckland` — the same derivation `all_day_columns` places the chip
 *  with, which is why the two cannot drift apart.
 *
 *  `end_date` is the **inclusive** last day, so a one-day event names the same
 *  date twice. Non-recurring, so `detail.start_ms` *is* the chip's own
 *  `start_ms` and `occurrenceDate` shifts by zero days: the occurrence trap is
 *  covered by `APP_ALLDAY_ID` above, and this fixture isolates the zone.
 *
 *  `can_edit: true` explicitly — `detail()`'s own default is `false`, so
 *  without it the Edit control never renders and the form half of the
 *  agreement cannot be reached at all. */
POPOVER_DETAILS[XZONE_ID] = detail({
  id: XZONE_ID, title: 'Berlin trip', can_edit: true,
  calendar_id: APP_PRIMARY_CALENDAR_ID,
  is_all_day: true,
  start_ms: XZONE_STORED_START, end_ms: XZONE_STORED_END,
  start_date: XZONE_DAY, end_date: XZONE_DAY,
});

/** The Sofia week Mon 10 - Sun 16 Aug 2026 with that one Auckland chip in it,
 *  exactly as `assemble_week` builds it.
 *
 *  Its `all_day` lane runs `start_col: 2` to `end_col: 2` — column 2 is Wed 12
 *  Aug in Sofia, the date the event's own calendar keeps it on. The stored
 *  instant falls in **column 1** (column 2's span is Tue 11 Aug 21:00 - Wed 12
 *  Aug 21:00 UTC; the instant is 12:00Z on the 11th, inside column 1's), which
 *  is where the chip used to be drawn — and its exclusive end fell in column 2,
 *  so the old placement drew a *two-column* bar under Tue **and** Wed for a
 *  one-day event. That is the payload this fixture's spec is written to reject,
 *  and now also the payload the Rust golden test would produce if the placement
 *  regressed, which is where it would be caught first.
 *
 *  Cloned per call rather than handed out directly: every other fixture here is
 *  a function returning a fresh object, and a shared one that a spec mutated
 *  would leak into the next `get_week` of the same run. */
export const crossZoneWeek = (): WeekPayload => structuredClone(XZONE_GOLDEN);

/** Two task lists with tasks on both, which is the only shape in which a
 *  picker that filters can be told from one that does not (#68). `Work`
 *  carries a done row as well, so the Done section is filtered too. */
export const TASK_LISTS: { calendarId: number; name: string; color: string | null; local: boolean }[] = [
  // Kept on this device, so the pane can rename and delete it; `Work` is a
  // server's list, which the pane must leave alone.
  { calendarId: 1, name: 'Personal', color: '#5b8def', local: true },
  { calendarId: 2, name: 'Work', color: '#2dd4bf', local: false },
];

/** The list `create_local_task_list` makes: no server behind it, which is
 *  what a Google-only install can have (Plamen, 2026-09-16). */
export const LOCAL_TASK_LIST = { calendarId: 77, name: 'Tasks on this device', color: null, local: true };
export const TASKS: Task[] = [
  // Dated against `APP_NOW` (Mon 29 Jan 2024), so "By when" has an overdue
  // row, a today row and an undated one — the three groups that differ.
  { id: 11, calendarId: 1, summary: 'Buy milk', notes: null, dueMs: null, dueAllDay: true,
    completed: false, status: 'needs-action', completedMs: null, calendar: 'Personal', color: '#5b8def', priority: 0, canWrite: true, repeats: false },
  { id: 12, calendarId: 2, summary: 'Ship the release', notes: null,
    dueMs: APP_MON + 12 * H, dueAllDay: true,
    completed: false, status: 'needs-action', completedMs: null, calendar: 'Work', color: '#2dd4bf', priority: 0, canWrite: true, repeats: false },
  { id: 14, calendarId: 2, summary: 'Answer the issue', notes: 'the offline one',
    dueMs: APP_MON - 3 * 24 * H, dueAllDay: true,
    completed: false, status: 'needs-action', completedMs: null, calendar: 'Work', color: '#2dd4bf', priority: 0, canWrite: true, repeats: false },
  // Done this morning, so the Done list's "today" has something in it.
  { id: 13, calendarId: 2, summary: 'Old standup note', notes: null, dueMs: null, dueAllDay: true,
    completed: true, status: 'completed', completedMs: APP_NOW - 3 * H, calendar: 'Work', color: '#2dd4bf', priority: 0, canWrite: true, repeats: false },
  // Done last week: `list_tasks` still carries a week of them, and the Done
  // list must not show it as today's.
  { id: 16, calendarId: 1, summary: 'Renew the passport', notes: null, dueMs: null, dueAllDay: true,
    completed: true, status: 'completed', completedMs: APP_NOW - 4 * 24 * H, calendar: 'Personal', color: '#5b8def', priority: 0, canWrite: true, repeats: false },
];

/** The `repeating-task` scenario's extra row (#145): a weekly task due today.
 *  Its own scenario, so the specs counting `TASKS` rows are not changed. */
export const REPEATING_TASK: Task = {
  id: 17, calendarId: 1, summary: 'Water the plants', notes: null, dueMs: APP_MON + 12 * H, dueAllDay: true,
  completed: false, status: 'needs-action', completedMs: null, calendar: 'Personal', color: '#5b8def', priority: 0,
  canWrite: true, repeats: true,
};

/** The `task-visibility` scenario's tasks: one on `Team` (8) and one on
 *  `Personal` (9), both due Monday. The real `list_tasks` only answers for
 *  lists whose calendar is shown, so a spec can tell a task surface that
 *  re-reads after a visibility change from one that keeps what it had. */
export const VISIBILITY_TASKS: Task[] = [
  { id: 31, calendarId: 8, summary: 'Team errand', notes: null, dueMs: APP_MON + 12 * H, dueAllDay: true,
    completed: false, status: 'needs-action', completedMs: null, calendar: 'Team', color: '#2fbf71', priority: 0, canWrite: true, repeats: false },
  { id: 32, calendarId: 9, summary: 'Home errand', notes: null, dueMs: APP_MON + 12 * H, dueAllDay: true,
    completed: false, status: 'needs-action', completedMs: null, calendar: 'Personal', color: '#5b8def', priority: 0, canWrite: true, repeats: false },
];

/** Done long enough ago that `list_tasks` no longer carries them: only the
 *  Done list's search (`search_done_tasks`) reaches these. Newest first, as
 *  the backend orders them — and one titled in Bulgarian, and one found
 *  only by its note. */
export const DONE_HISTORY: Task[] = [
  { id: 21, calendarId: 2, summary: 'Close the Q4 books', notes: 'with the accountant', dueMs: null, dueAllDay: true,
    completed: true, status: 'completed', completedMs: APP_NOW - 20 * 24 * H, calendar: 'Work', color: '#2dd4bf', priority: 0, canWrite: true, repeats: false },
  { id: 22, calendarId: 1, summary: 'Обади се на банката', notes: null, dueMs: null, dueAllDay: true,
    completed: true, status: 'completed', completedMs: APP_NOW - 40 * 24 * H, calendar: 'Personal', color: '#5b8def', priority: 0, canWrite: true, repeats: false },
  { id: 23, calendarId: 1, summary: 'Fix the bike', notes: null, dueMs: null, dueAllDay: true,
    completed: true, status: 'completed', completedMs: null, calendar: 'Personal', color: '#5b8def', priority: 0, canWrite: true, repeats: false },
];

/** A task due at an hour, which the grid draws among the meetings rather than
 *  in the row — at 11:30, inside `labelledWeek`'s 11:00–12:00 block, so the
 *  two have to share the column. Its own scenario (`timed-task`) rather than
 *  a row of `TASKS`: a day holding one is laid out again from its events'
 *  instants, and the `writable` week's hand-placed blocks sit in columns
 *  their instants do not belong to, so every drag spec there would be
 *  aiming at a block that had moved. */
export const TIMED_TASK: Task = {
  id: 15, calendarId: 1, summary: 'Call the bank', notes: null,
  dueMs: APP_MON + 11.5 * H, dueAllDay: false,
  completed: false, status: 'needs-action', completedMs: null, calendar: 'Personal', color: '#5b8def', priority: 0, canWrite: true, repeats: false,
};

/** The `many-tasks` scenario (#227). Twenty overdue tasks land on today,
 *  which holds 22 with the two `TASKS` already put there: enough that an
 *  open day must scroll rather than push the hours off the screen. Tuesday
 *  holds exactly three (no "+N more"), Wednesday four ("+1 more"), so a
 *  cap that is off by one, or one click opening every day, shows. */
const manyTask = (id: number, summary: string, dueMs: number): Task => ({
  id, calendarId: 2, summary, notes: null, dueMs, dueAllDay: true,
  completed: false, status: 'needs-action', completedMs: null, calendar: 'Work', color: '#2dd4bf', priority: 0, canWrite: true, repeats: false,
});
export const MANY_OVERDUE: Task[] = [
  ...Array.from({ length: 20 }, (_, i) => manyTask(40 + i, `Overdue chore ${i + 1}`, APP_MON - (i + 1) * 24 * H)),
  ...Array.from({ length: 3 }, (_, i) => manyTask(70 + i, `Tuesday task ${i + 1}`, APP_MON + 24 * H)),
  ...Array.from({ length: 4 }, (_, i) => manyTask(80 + i, `Wednesday task ${i + 1}`, APP_MON + 2 * 24 * H)),
];

/** What `plan_ics_import` answers, by the shape a spec asks for: a file
 *  with something to import and something refused, and one with nothing.
 *  Two guest entries, because the panel's whole job is saying that out
 *  loud before anything is written. */
/** The clicked block in the `export-occurrence` fixture: the fourth day of a
 *  daily series, deliberately not its DTSTART. */
export const EXPORT_OCCURRENCE_START = MON + 3 * 24 * H + 9 * H;
/** The clicked block in the `shareable` fixture: the third day of a daily
 *  series, not its DTSTART, so a link asked for by `detail.start_ms` shows. */
export const SHARE_OCCURRENCE_START = MON + 2 * 24 * H + 14 * H;

export const IMPORT_PLANS: Record<string, any[]> = {
  mixed: [
    { kind: 'import', summary: 'Lunch', start_ms: 1788910200000, all_day: false, date: null,
      repeat: null, dropped_guests: 2 },
    { kind: 'import', summary: 'Standup', start_ms: 1788910200000, all_day: false, date: null,
      repeat: 'weekdays', dropped_guests: 0 },
    { kind: 'skip', summary: 'Third Thursday',
      reason: 'repeats in a way this version cannot store; import it from the app that wrote it' },
  ],
  nothing: [],
  /** An all-day event beside a timed one: the preview must say the day and
   *  stop there for the first, because midnight is not a time the file gave
   *  it. Its own plan rather than an addition to `mixed`, whose counts three
   *  specs already assert. */
  allday: [
    // Its day as the file states it, 8 September, held by a calendar ahead
    // of the suite's UTC: Auckland's midnight is the 7th, 12:00 UTC.
    { kind: 'import', summary: 'Berlin trip', start_ms: Date.UTC(2026, 8, 7, 12), all_day: true,
      date: '2026-09-08', repeat: null, dropped_guests: 0 },
    { kind: 'import', summary: 'Lunch', start_ms: 1788910200000, all_day: false, date: null,
      repeat: null, dropped_guests: 0 },
  ],
};

/** Proposed new times, by the name of the file each arrives in, for the
 *  meetings of the `writable` week: a meeting with a guest, one date of a
 *  series, and a meeting nobody is emailed about. */
export const PROPOSALS: Record<string, Proposal> = {
  invite: {
    event_id: APP_GUESTS_ID, calendar_id: APP_PRIMARY_CALENDAR_ID, title: 'Client call',
    start_ms: APP_GUESTS_START, end_ms: APP_GUESTS_START + 30 * 60_000,
    proposed_start_ms: APP_MON + 2 * 24 * H + 15 * H, proposed_end_ms: APP_MON + 2 * 24 * H + 16 * H,
    repeats: false, from_name: 'Ana', from_email: 'ana@x.com', from_is_guest: true, mails_guests: true,
  },
  // Into the week after, where only `goToDate` shows it.
  series: {
    event_id: APP_SERIES_ID, calendar_id: APP_PRIMARY_CALENDAR_ID, title: 'Standup',
    start_ms: APP_SERIES_OCCURRENCE, end_ms: APP_SERIES_OCCURRENCE + 30 * 60_000,
    proposed_start_ms: APP_MON + 8 * 24 * H + 11 * H, proposed_end_ms: APP_MON + 8 * 24 * H + 11.5 * H,
    repeats: true, from_name: null, from_email: 'petya@x.com', from_is_guest: true, mails_guests: true,
  },
  caldav: {
    event_id: APP_ONE_OFF_ID, calendar_id: APP_PRIMARY_CALENDAR_ID, title: 'Board prep',
    start_ms: APP_ONE_OFF_START, end_ms: APP_ONE_OFF_START + H,
    proposed_start_ms: APP_ONE_OFF_START + H, proposed_end_ms: APP_ONE_OFF_START + 2 * H,
    repeats: false, from_name: 'Ana', from_email: 'ana@x.com', from_is_guest: true, mails_guests: false,
  },
};
/** `proposal::NOT_HERE`, word for word. */
export const PROPOSAL_REFUSED = 'This is a proposed new time for a meeting that is not on your calendars in OmaCal.';

/** `ProposalPanel` alone, for what it says of each. What it hands on is kept
 *  where a spec can read it, as the import panel's is. */
const proposalPanel = (patch: Partial<Proposal> = {}) => ({
  proposal: { ...PROPOSALS.invite, ...patch },
  onmove: () => { (window as any).__proposalMoved = true; },
  onclose: () => { (window as any).__proposalClosed = true; },
});
export const PROPOSAL_PANEL_FIXTURES = {
  guest: proposalPanel(),
  series: proposalPanel(PROPOSALS.series),
  caldav: proposalPanel(PROPOSALS.caldav),
  stranger: proposalPanel({ from_name: 'Ana', from_email: 'ana@elsewhere.example', from_is_guest: false }),
  // Ends the day after it starts, so its end has to say its day.
  overnight: proposalPanel({ proposed_start_ms: APP_MON + 3 * 24 * H - H, proposed_end_ms: APP_MON + 3 * 24 * H + H }),
  done: proposalPanel({ start_ms: PROPOSALS.invite.proposed_start_ms, end_ms: PROPOSALS.invite.proposed_end_ms }),
  long: proposalPanel({
    from_name: 'Konstantina-Alexandra Papadopoulou-Featherstonehaugh', title: 'Quarterly planning for every region, with the numbers, the plan and the hiring list',
  }),
};

/** A file name the way a browser saves an invitation: an id and then the
 *  event's own words, longer than the panel is wide. */
export const LONG_ICS = 'invite-0b7e2c1a-5d3f-4e8b-9a6c-2f1d4e7b8c90-team-offsite-planning-session-and-dinner-downtown-with-everyone.ics';

/** More calendars to import into than the panel is tall, so the picker's
 *  list has to open past the panel's edge to show them. */
const MANY_IMPORT_CALENDARS: Calendar[] = Array.from({ length: 14 }, (_, i) =>
  cal({ id: 300 + i, account_email: 'me@x.com', summary: `Calendar ${i + 1}`,
        access_role: 'owner', color_hex: '#2fbf71' }));

export const IMPORT_PANEL_FIXTURES = {
  // What the panel hands on, kept where a spec can read it: the harness
  // mounts the panel alone, so nothing closes it after an import or a Cancel.
  mixed: {
    path: '/home/u/Downloads/work.ics', calendars: APP_WRITE_CALENDARS,
    onclose: () => { (window as any).__importClosed = true; },
    onimported: (report: { imported: number }, calendarId: number) => {
      (window as any).__imported = { imported: report.imported, calendarId };
    },
  },
  nothing: {
    path: '/home/u/Downloads/nothing.ics', calendars: APP_WRITE_CALENDARS,
    onclose: () => {}, onimported: () => {},
  },
  allday: {
    path: '/home/u/Downloads/allday.ics', calendars: APP_WRITE_CALENDARS,
    onclose: () => {}, onimported: () => {},
  },
  unreadable: {
    path: '/home/u/Downloads/bad.ics', calendars: APP_WRITE_CALENDARS,
    onclose: () => {}, onimported: () => {},
  },
  longname: {
    path: `/home/u/Downloads/${LONG_ICS}`, calendars: APP_WRITE_CALENDARS,
    onclose: () => {}, onimported: () => {},
  },
  // `nothing` in the path for the stub's empty plan: the shortest panel, so
  // the list has the furthest to go past its edge.
  'many-calendars': {
    path: '/home/u/Downloads/nothing-much.ics', calendars: MANY_IMPORT_CALENDARS,
    onclose: () => {}, onimported: () => {},
  },
};

/**
 * Show as and visibility, one of each on the same day so the looks sit side
 * by side (2026-11-05, Fantastical's free outline and private lock): Tuesday
 * holds a busy event, a free one, a private one and one that is both, an
 * hour apart so none overlap and each takes the full width. Wednesday holds
 * the collision cases: a tentative private event (the `?` and the lock share
 * the corner), a 15-minute private one (the shortest block the lock has to
 * fit in) and an unanswered free one (the dashed ring and the outline at
 * once). The all-day band carries a free span, a private one and a busy one.
 *
 * Its own fixture rather than additions to `populatedWeek`, so no existing
 * golden moves.
 */
export const showAsWeek = (): WeekPayload => {
  const w = emptyWeek();
  const tu = MON + 24 * H;
  w.days[1] = day(1, [
    ev({ id: 8101, title: 'Busy review', location: 'Meet', start_ms: tu + 9 * H, end_ms: tu + 10 * H }),
    ev({ id: 8102, title: 'Focus - free', transparency: 'transparent',
         start_ms: tu + 10.5 * H, end_ms: tu + 11.5 * H }),
    ev({ id: 8103, title: 'Doctor - private', visibility: 'private', color: '#2dd4bf',
         start_ms: tu + 12 * H, end_ms: tu + 13 * H }),
    ev({ id: 8104, title: 'Walk - free private', transparency: 'transparent', visibility: 'confidential',
         color: '#2dd4bf', start_ms: tu + 13.5 * H, end_ms: tu + 14.5 * H }),
  ], [
    placed(9 / 24, 1 / 24, 0, 1, 0), placed(10.5 / 24, 1 / 24, 0, 1, 1),
    placed(12 / 24, 1 / 24, 0, 1, 2), placed(13.5 / 24, 1 / 24, 0, 1, 3),
  ]);
  const we = MON + 2 * 24 * H;
  w.days[2] = day(2, [
    ev({ id: 8201, title: 'Maybe private', visibility: 'private', response: 'tentative', color: '#f472b6',
         start_ms: we + 9 * H, end_ms: we + 10 * H }),
    ev({ id: 8202, title: 'Quick private', visibility: 'private',
         start_ms: we + 11 * H, end_ms: we + 11 * H + 15 * 60_000 }),
    ev({ id: 8203, title: 'Invite - free', transparency: 'transparent', response: 'needsAction', color: '#e2a03f',
         start_ms: we + 13 * H, end_ms: we + 14 * H }),
  ], [
    placed(9 / 24, 1 / 24, 0, 1, 0), placed(11 / 24, 0.25 / 24, 0, 1, 1), placed(13 / 24, 1 / 24, 0, 1, 2),
  ]);
  w.all_day_events = [
    ev({ id: 8301, title: 'Offsite - free', is_all_day: true, transparency: 'transparent', color: '#e2a03f',
         start_ms: MON, end_ms: MON + 2 * 24 * H }),
    ev({ id: 8302, title: 'Leave - private', is_all_day: true, visibility: 'private', color: '#2dd4bf',
         start_ms: MON + 2 * 24 * H, end_ms: MON + 4 * 24 * H }),
    ev({ id: 8303, title: 'Conference', is_all_day: true,
         start_ms: MON + 4 * 24 * H, end_ms: MON + 5 * 24 * H }),
  ];
  w.all_day = [
    { idx: 0, lane: 0, start_col: 0, end_col: 1, cont_left: false, cont_right: false },
    { idx: 1, lane: 0, start_col: 2, end_col: 3, cont_left: false, cont_right: false },
    { idx: 2, lane: 0, start_col: 4, end_col: 4, cont_left: false, cont_right: false },
  ];
  return w;
};

/** `showAsWeek`'s cases in Month: the three all-day kinds as bars in the
 *  second row, and the four timed kinds in Monday 10 Aug's cell. */
export const showAsMonth = (): MonthPayload => {
  const m = emptyMonth(2026, 8, AUG_GRID_START, AUG_MONTH_START, SEP_MONTH_START);
  const d = (n: number) => Date.UTC(2026, 7, n);
  m.rows[1].bar_events = [
    ev({ id: 8401, title: 'Offsite - free', is_all_day: true, transparency: 'transparent', color: '#e2a03f',
         start_ms: d(3), end_ms: d(5) }),
    ev({ id: 8402, title: 'Leave - private', is_all_day: true, visibility: 'private', color: '#2dd4bf',
         start_ms: d(5), end_ms: d(7) }),
    ev({ id: 8403, title: 'Conference', is_all_day: true, start_ms: d(7), end_ms: d(8) }),
  ];
  m.rows[1].bars = [
    { idx: 0, lane: 0, start_col: 0, end_col: 1, cont_left: false, cont_right: false },
    { idx: 1, lane: 0, start_col: 2, end_col: 3, cont_left: false, cont_right: false },
    { idx: 2, lane: 0, start_col: 4, end_col: 4, cont_left: false, cont_right: false },
  ];
  const cell = m.rows[2].cells[0];
  const at = (h: number) => cell.start_ms + h * H;
  cell.timed = [
    ev({ id: 8501, title: 'Busy review', start_ms: at(9), end_ms: at(10) }),
    ev({ id: 8502, title: 'Focus - free', transparency: 'transparent', start_ms: at(10.5), end_ms: at(11.5) }),
    ev({ id: 8503, title: 'Doctor - private', visibility: 'private', color: '#2dd4bf',
         start_ms: at(12), end_ms: at(13) }),
  ];
  // The both-at-once row goes in the next cell: a cell draws three lines.
  m.rows[2].cells[1].timed = [
    ev({ id: 8504, title: 'Walk - free private', transparency: 'transparent', visibility: 'private',
         color: '#2dd4bf', start_ms: m.rows[2].cells[1].start_ms + 13.5 * H,
         end_ms: m.rows[2].cells[1].start_ms + 14.5 * H }),
  ];
  return m;
};

export const FIXTURES: Record<string, Record<string, any>> = {
  WeatherPopover: WEATHER_CARD_FIXTURES,
  ImportPanel: IMPORT_PANEL_FIXTURES,
  ProposalPanel: PROPOSAL_PANEL_FIXTURES,
  WeekGrid: {
    empty: { week: emptyWeek() },
    /* A padded payload (2026-09-03): a week either side of the window, with
     * `labelledWeek`'s one event on the first *padding* day — so at rest,
     * with the window alone on the track, there is nothing to see, and a
     * block appearing would mean the padding leaked. */
    padded: { week: labelledWeek(MON - 7 * 24 * H, 21), visibleStartMs: MON, visibleDays: 7 },
    /* The same padded payload with all-day spans: one from the padding into
     * the window, one inside it overlapping the first, one wholly in the
     * padding where the first row is free — and the payload's own lane
     * numbers deliberately the other way round from the window's, as a
     * payload packed over a wider range hands them out (the reported
     * flicker). */
    'padded-allday': {
      week: paddedAllDayWeek(), visibleStartMs: MON, visibleDays: 7,
    },
    'allday-overflow': {
      week: allDayOverflowWeek(), visibleStartMs: MON, visibleDays: 7,
    },
    // The empty week under a three-day forecast: Mon/Tue/Wed carry distinct
    // skies, Thu onward is past the horizon and must carry nothing.
    weather: { week: emptyWeek(), weather: WEEK_WEATHER },
    populated: { week: populatedWeek() },
    popover: { week: popoverWeek() },
    'popover-two-occurrences': { week: popoverTwoOccurrencesWeek() },
    'popover-all-day': { week: popoverAllDayWeek() },
    'single-day': { week: singleDayWeek() },
    'single-day-overlap': { week: singleDayOverlapWeek() },
    'overlap-with-task': {
      week: singleDayOverlapWeek(),
      tasks: { row: new Map(), timed: new Map([[dateKey(MON), [{
        id: 7901, summary: 'Call the bank', color: '#5b8def', completed: false,
        overdue: false, canWrite: true, repeats: false, dueMs: MON + 10.5 * H,
      }]]]) },
    },
    // Read as a list rather than a grid, but registered **here** so
    // `fixtures.spec.ts`'s sweep holds it to every invariant `assemble_days`
    // guarantees. A list fixture that no assembler could have produced would
    // prove the list renders something, not that it renders the payload.
    filmstrip: { week: filmstripWeek() },
    'show-as': { week: showAsWeek() },
  },
  MonthGrid: {
    august: { month: augustMonth() },
    'busy-day': { month: busyDayMonth() },
    'two-bars': { month: twoBarsMonth() },
    // Same reasoning as `WeekGrid.filmstrip` above.
    filmstrip: { month: filmstripMonth() },
    'show-as': { month: showAsMonth() },
  },
  // The list itself takes `days`, not a payload — the grouping is
  // `filmstrip.ts`'s and is tested against the payloads directly in
  // `filmstrip.spec.ts`. These exist so the *component* can be mounted:
  // derived from the two fixtures above rather than written out again, so a
  // change to either reaches the rendering specs as well.
  Filmstrip: {
    week: { days: daysFromWeek(filmstripWeek()) },
    meta: { days: daysFromWeek(filmstripMeta()), weather: WEEK_WEATHER },
    month: { days: daysFromMonth(filmstripMonth()) },
    'show-as': { days: daysFromWeek(showAsWeek()) },
    /** A period with nothing in it, which has to say so rather than render as
     *  blank (spec §3). `emptyWeek()` rather than a bare `[]`, so the empty
     *  case really is what the grouping returns for an empty payload. */
    empty: { days: daysFromWeek(emptyWeek()) },
  },
  YearGrid: {
    y2026: { year: y2026() },
    "y2026-weeks": { year: y2026(), showWeekNumbers: true },
  },
  BigYearRibbon: {
    y2026: { ribbon: bigYear2026(), calendars: RIBBON_CALENDARS },
    crossing: { ribbon: crossingBigYear(), calendars: RIBBON_CALENDARS },
    'two-pills': { ribbon: twoPillsBigYear(), calendars: RIBBON_CALENDARS },
    /* Two calendars reporting the same `summary` — two accounts subscribed to
     * the same public calendar do. The legend keys by id; keyed by name,
     * Svelte 5 throws `each_key_duplicate` and the whole ribbon fails to
     * mount, rows included. */
    'same-name-legend': { ribbon: bigYear2026(), calendars: RIBBON_SAME_NAME_CALENDARS },
    'three-lanes': { ribbon: threeLanesBigYear(), calendars: RIBBON_CALENDARS },
    'three-lanes-exact': { ribbon: threeLanesExactBigYear(), calendars: RIBBON_CALENDARS },
    recurring: { ribbon: recurringBigYear(), calendars: RIBBON_CALENDARS },
    /* The crossing span with its popover open, which is the only way to reach
     * the `openId`/`openStart` props from a standalone mount: in the app they
     * come from `App.svelte`'s own `gridSelId`/`gridSelStart`, set when it
     * opens the popover. */
    'crossing-open': {
      ribbon: crossingBigYear(),
      openId: RIBBON_CROSSING_ID,
      openStart: RIBBON_CROSSING_START,
    },
    /* An open popover on **one occurrence of a series** — the same trap as
     * hovering, through the other input. Without this, `openId` alone would
     * pass every spec here. */
    'recurring-open': {
      ribbon: recurringBigYear(),
      openId: RIBBON_SERIES_ID,
      openStart: RIBBON_SERIES_HOVERED,
    },
    'pill-inks': { ribbon: pillInksBigYear() },
    unsynced: { ribbon: unsyncedBigYear() },
  },
  EventBlock: {
    // The duration ladder.
    'ladder-15': block('Sync w/ Ivan', 15, 'accepted'),
    'ladder-60': block('Excitel weekly', 60, 'accepted'),
    'ladder-120': block('Board prep', 120, 'accepted'),
    // Every RSVP state at 15 minutes — the height where fill-based state
    // encoding has to earn its keep over a badge.
    'rsvp-accepted-15': block('Standup', 15, 'accepted', null),
    'rsvp-needsAction-15': block('Investors', 15, 'needsAction', null),
    'rsvp-tentative-15': block('Legal review', 15, 'tentative', null),
    'rsvp-declined-15': block('All hands', 15, 'declined', null),
    // The two states that both mean "not happening" and must not be
    // confusable: *you* declined it, and everyone else did (2026-09-04).
    'nobody-coming-15': {
      ...block('Plamen - Teodor 1:1', 15, 'accepted', null),
      event: ev({
        title: 'Plamen - Teodor 1:1', location: null, response: 'accepted',
        attendees: 2, all_guests_declined: true,
        start_ms: MON + 9 * H, end_ms: MON + 9 * H + 15 * 60_000,
      }),
    },
    // The same event at a height that has room for a line, which is where
    // the state is said in words rather than carried by the fill alone.
    'nobody-coming-60': {
      ...block('Plamen - Teodor 1:1', 60, 'accepted', 'Office'),
      event: ev({
        title: 'Plamen - Teodor 1:1', location: 'Office', response: 'accepted',
        attendees: 2, all_guests_declined: true,
        start_ms: MON + 9 * H, end_ms: MON + 10 * H,
      }),
    },
  },
  AllDayBand: {
    // None of these specs click a chip — opening a popover needs a real
    // `WeekGrid` behind it, which is where those specs live. A no-op still
    // keeps the fixture a valid set of props, same as `EventBlock`'s.
    populated: {
      lanes: populatedWeek().all_day,
      events: populatedWeek().all_day_events,
      overflow: [],
      onopen: noop,
    },
    'three-days': (() => {
      const w = populatedWeek();
      return {
        lanes: w.all_day,
        events: w.all_day_events,
        overflow: [],
        columns: 3,
        onopen: noop,
      };
    })(),
    // A band that really overflows, described the way `pack_lanes` would
    // actually have produced it.
    //
    // It used to carry `populatedWeek()`'s two events with `overflow: [2, 3]`,
    // which indexed nothing: `overflow` holds segment indices
    // (`lanes.rs:79`), and there were only entries 0 and 1 to point at. That
    // rendered correctly by luck — `AllDayBand` reads `overflow.length` and
    // never dereferences the indices — and would have become a lie the moment
    // "+2 more" needed to say *which* two.
    //
    // So: four events. The two that fit are packed into the two lanes the week
    // band allows, and the two that did not are named by index. Both of the
    // overflowed pair span Mon–Tue, which is what makes them overflow rather
    // than land in a lane: lane 0 is occupied across Mon–Wed and lane 1 across
    // Mon–Tue, so there is no free lane over that span and `max_lanes` is 2.
    // Their widths (2 columns) are also no wider than the packed pair's, so
    // `pack_lanes`' widest-first sort (`lanes.rs:55`) really would have reached
    // them last — an overflowed segment wider than a packed one would be a
    // payload that sort could not emit.
    //
    // Deliberately *not* `overflow: [0, 1]`, which would resolve but describe
    // an event both packed and overflowed — forbidden by `lanes.rs:70`'s
    // `continue 'next` against `:79`, and asserted by the sweep.
    overflow: (() => {
      const w = populatedWeek();
      return {
        lanes: w.all_day,
        events: [
          ...w.all_day_events,
          ev({ title: 'Diwali', is_all_day: true, color: '#c084fc',
               start_ms: MON, end_ms: MON + 2 * 24 * H }),
          ev({ title: 'Audit window', is_all_day: true, color: '#f472b6',
               start_ms: MON, end_ms: MON + 2 * 24 * H }),
        ],
        overflow: [2, 3],
        onopen: noop,
      };
    })(),
    empty: { lanes: [], events: [], overflow: [], onopen: noop },
    // Every corner state a chip can be in, one per lane, so a spec can
    // snapshot each chip on its own at zero tolerance. `cont_left` flattens
    // the left corners and turns the colour spine dashed; `cont_right`
    // flattens the right ones. A one-sided border meeting a border-radius is
    // exactly the geometry that produced the WKWebView artifact documented
    // in `EventBlock.svelte`, and `.cl` — dashed spine, two flat corners,
    // two round — is the most exposed shape of the four.
    //
    // Separate from `populated` on purpose: that fixture's band-level
    // snapshot is committed, and adding a chip to it would rewrite a
    // baseline that exists to check something else.
    corners: {
      lanes: [
        { idx: 0, lane: 0, start_col: 0, end_col: 1, cont_left: false, cont_right: false },
        { idx: 1, lane: 1, start_col: 0, end_col: 1, cont_left: true, cont_right: false },
        { idx: 2, lane: 2, start_col: 0, end_col: 1, cont_left: false, cont_right: true },
        { idx: 3, lane: 3, start_col: 0, end_col: 1, cont_left: true, cont_right: true },
      ] as Lane[],
      events: [
        ev({ title: 'Rounded both ends', is_all_day: true, color: '#e2a03f',
             start_ms: MON, end_ms: MON + 24 * H }),
        ev({ title: 'From last week', is_all_day: true, color: '#2dd4bf',
             start_ms: MON, end_ms: MON + 24 * H }),
        ev({ title: 'Into next week', is_all_day: true, color: '#5b8def',
             start_ms: MON, end_ms: MON + 24 * H }),
        ev({ title: 'Straight through', is_all_day: true, color: '#f472b6',
             start_ms: MON, end_ms: MON + 24 * H }),
      ],
      overflow: [],
      onopen: noop,
    },
  },
  Header: {
    'shared-email-accounts': {
      ...header({ accounts: ['shared@example.com'], last_sync_ms: FIVE_MIN_AGO, demo: false, overlay_titlebar: false }),
      calendars: SAME_EMAIL_CALENDARS,
    },
    disconnected: header({ accounts: [], last_sync_ms: null, demo: false, overlay_titlebar: false }),
    // **With calendars**, unlike every other fixture in this block, which
    // predate the picker living behind the hamburger and left the list empty.
    // `Calendars` is one of the three controls §1 moves, so at least one
    // fixture has to be a connected account that actually has some — otherwise
    // "the hamburger holds all three" is asserting two.
    connected: {
      ...header({
        accounts: ['me@x.com'], last_sync_ms: FIVE_MIN_AGO, demo: false, overlay_titlebar: false,
      }),
      calendars: [
        cal({ id: 1, account_id: 1, account_email: 'me@x.com', summary: 'Personal', is_primary: true }),
        cal({ id: 2, account_id: 1, account_email: 'me@x.com', summary: 'Team' }),
        // A reader, so "writable ones only" claims about pickers over this
        // fixture discriminate rather than pass vacuously. The rows list in
        // Settings → Calendars legitimately shows it — hide/show is not a
        // write — which is why the counts there read 3.
        cal({ id: 3, account_id: 1, account_email: 'me@x.com',
              summary: 'Holidays in Bulgaria', access_role: 'reader' }),
      ],
    },
    // A newer release exists. Healthy account, working sync — the notice is
    // the only thing different, which is what lets a spec pin its calm.
    update: header({
      accounts: ['me@x.com'], last_sync_ms: FIVE_MIN_AGO, demo: false, overlay_titlebar: false,
      update: { version: '0.2.0', url: 'https://github.com/x3me/omacal/releases/tag/v0.2.0' },
    }),
    // The same newer release, seen from the AppImage: `self_update` turns
    // the notice's sentence into an "Update" button. The fixture above stays
    // `false` deliberately — it is every packaged install, and its spec pins
    // that no button appears where a package manager owns the files.
    updatable: header({
      accounts: ['me@x.com'], last_sync_ms: FIVE_MIN_AGO, demo: false, overlay_titlebar: false,
      self_update: true,
      update: { version: '0.2.0', url: 'https://github.com/x3me/omacal/releases/tag/v0.2.0' },
    }),
    // The AppImage again, but the attempt fails: `onUpdate` rejects with the
    // sentence the backend would have chosen. What the spec pins is recovery
    // — the error shows in place and the button stands back up.
    updatefails: {
      ...header({
        accounts: ['me@x.com'], last_sync_ms: FIVE_MIN_AGO, demo: false, overlay_titlebar: false,
        self_update: true,
        update: { version: '0.2.0', url: 'https://github.com/x3me/omacal/releases/tag/v0.2.0' },
      }),
      onUpdate: async () => { throw 'Could not reach the release server. Try again later.'; },
    },
    // The system zone moved out from under the process — the machine is in
    // Kolkata, the grid still draws whatever zone the webview froze at
    // launch. Healthy account otherwise, so the banner is the one difference.
    tzchange: header({
      accounts: ['me@x.com'], last_sync_ms: FIVE_MIN_AGO, demo: false, overlay_titlebar: false,
      system_tz_change: 'Asia/Kolkata',
    }),
    // An account the backend has stopped syncing: still in `accounts` (it is
    // connected; its data is just going stale), also in `needs_reauth`.
    reauth: header({
      accounts: ['me@x.com'], needs_reauth: ['me@x.com'],
      last_sync_ms: FIVE_MIN_AGO, demo: false, overlay_titlebar: false,
    }),
    // A CalDAV account whose server stopped accepting the stored password.
    caldavreauth: header({
      // Its account rows are the harness's `caldavreauth` status.
      accounts: ['me@icloud.com', 'ana'], caldav_reauth: ['me@icloud.com'],
      last_sync_ms: FIVE_MIN_AGO, demo: false, overlay_titlebar: false,
    }),
    demo: header({ accounts: [], last_sync_ms: null, demo: true, overlay_titlebar: false }),
    // Every fixture in this block is `overlay_titlebar: false` — Omarchy, and
    // macOS before this window asked for `titleBarStyle: "Overlay"` — so the
    // three screenshots below still frame exactly the header they always did.
    // The macOS half is measured where the geometry exists to measure: a
    // `Header` mounted on its own has no `main` around it, and what has to
    // clear the traffic lights is the title's distance from the *window's*
    // edge. See app.spec.ts, "App: one band, not two".
    // What demo mode actually looks like: `seed_demo` inserts a real accounts
    // row, so the header is in the *connected* branch, not the sign-in one —
    // and that branch must not offer a Sync now button that can only fail.
    'connected-demo': header({ accounts: ['demo@omacal.local'], last_sync_ms: FIVE_MIN_AGO, demo: true, overlay_titlebar: false }),
    'busy-disconnected': header({ accounts: [], last_sync_ms: null, demo: false, overlay_titlebar: false }, true),
    'busy-connected': header({ accounts: ['me@x.com'], last_sync_ms: FIVE_MIN_AGO, demo: false, overlay_titlebar: false }, true),
    // The only fixture that renders the error banner *and* the DEMO DATA badge
    // at once, so one mount witnesses both `--error` and `--demo`. No
    // screenshot is taken of it — it exists for the computed-colour spec, which
    // overrides those variables at runtime and watches what moves.
    'error-and-demo': {
      ...header({ accounts: [], last_sync_ms: null, demo: true, overlay_titlebar: false }),
      error: 'Sync failed.' as string | null,
    },
    /** Three answerable invitations to hold and drain in order. */
    'queued-invites': {
      ...header({ accounts: ['me@x.com'], last_sync_ms: FIVE_MIN_AGO, demo: false, overlay_titlebar: false }),
      invites: [901, 902, 903].map((id, i) => ({
        id, title: `Invitation ${i + 1}`,
        start_ms: MON + (34 + i) * H, end_ms: MON + (35 + i) * H,
        is_all_day: false, start_date: null, end_date: null,
        organizer_email: 'ana@example.com', color: '#5b8def', can_respond: true,
        next: { event_id: id, start_ms: MON + (34 + i) * H, end_ms: MON + (35 + i) * H, date: null, end_date: null },
      })),
    },
    /** Two unanswered invitations: one answerable Google invite (buttons)
     *  and one CalDAV all-day span (no buttons — no RSVP write exists).
     *  Timed instants deliberately inside the fixture week so the "when"
     *  line's premise is checkable; the all-day days come as calendar-zone
     *  strings, exactly as `pending_invites` sends them, so no spec here
     *  can accidentally pass through instant-derived dates. */
    'with-invites': {
      ...header({
        accounts: ['me@x.com'], last_sync_ms: FIVE_MIN_AGO, demo: false, overlay_titlebar: false,
      }),
      invites: [
        {
          id: 901, title: 'NVP sync meeting',
          start_ms: MON + 34 * 3_600_000, end_ms: MON + 35 * 3_600_000,
          is_all_day: false, start_date: null, end_date: null,
          organizer_email: 'ana@x.com', color: '#5b8def', can_respond: true,
          next: { event_id: 901, start_ms: MON + 34 * 3_600_000, end_ms: MON + 35 * 3_600_000, date: null, end_date: null },
        },
        {
          id: 902, title: 'Team offsite',
          start_ms: MON + 24 * 3_600_000, end_ms: MON + 96 * 3_600_000,
          is_all_day: true, start_date: '2024-01-30', end_date: '2024-02-01',
          organizer_email: 'ops@x.com', color: '#e2a03f', can_respond: false,
          next: { event_id: 902, start_ms: MON + 24 * 3_600_000, end_ms: MON + 96 * 3_600_000, date: '2024-01-30', end_date: '2024-02-01' },
        },
      ],
    },
    /** Repeating invitations, the case #248's review caught: a weekly series
     *  that began a year before the fixture week, whose next occurrence is a
     *  *moved* one (its own row, 950), and a series whose rule the backend
     *  could not read (`next: null`). The row's `start_ms` is the series'
     *  first, which is exactly where the tray must not land. */
    'with-series-invites': {
      ...header({
        accounts: ['me@x.com'], last_sync_ms: FIVE_MIN_AGO, demo: false, overlay_titlebar: false,
      }),
      invites: [
        {
          id: 911, title: 'Weekly sync',
          start_ms: MON - 52 * 7 * 24 * 3_600_000 + 34 * 3_600_000,
          end_ms: MON - 52 * 7 * 24 * 3_600_000 + 35 * 3_600_000,
          is_all_day: false, start_date: null, end_date: null,
          organizer_email: 'ana@x.com', color: '#5b8def', can_respond: true,
          next: { event_id: 950, start_ms: MON + 36 * 3_600_000, end_ms: MON + 37 * 3_600_000, date: null, end_date: null },
        },
        {
          id: 912, title: 'Odd series',
          start_ms: MON - 30 * 24 * 3_600_000, end_ms: MON - 30 * 24 * 3_600_000 + 3_600_000,
          is_all_day: false, start_date: null, end_date: null,
          organizer_email: 'ana@x.com', color: '#5b8def', can_respond: true,
          next: null,
        },
      ],
    },
    /** One invitation *and* two declines — the tray's mixed state, which is
     *  the only one that renders the section label between the kinds. The
     *  timed decline and the all-day one cover both "when" shapes on the
     *  organizer's side too. */
    'with-declines': {
      ...header({
        accounts: ['me@x.com'], last_sync_ms: FIVE_MIN_AGO, demo: false, overlay_titlebar: false,
      }),
      invites: [
        {
          id: 901, title: 'NVP sync meeting',
          start_ms: MON + 34 * 3_600_000, end_ms: MON + 35 * 3_600_000,
          is_all_day: false, start_date: null, end_date: null,
          organizer_email: 'ana@x.com', color: '#5b8def', can_respond: true,
          next: { event_id: 901, start_ms: MON + 34 * 3_600_000, end_ms: MON + 35 * 3_600_000, date: null, end_date: null },
        },
      ],
      declines: [
        {
          calendar_id: 1, gid: 'weekly-ops', email: 'victor@x.com',
          display_name: 'Victor', title: 'Weekly ops',
          start_ms: MON + 58 * 3_600_000, end_ms: MON + 59 * 3_600_000,
          is_all_day: false, start_date: null, end_date: null, color: '#e2a03f',
        },
        {
          calendar_id: 1, gid: 'offsite', email: 'iskren@x.com',
          display_name: null, title: 'Team offsite',
          start_ms: MON + 24 * 3_600_000, end_ms: MON + 48 * 3_600_000,
          is_all_day: true, start_date: '2024-01-30', end_date: '2024-01-30', color: '#5b8def',
        },
      ],
    },
    /** The attendee's side of the tray: two rescheduled meetings (one timed,
     *  one all-day, so both "old → new" shapes render) and two cancelled,
     *  beside one decline — every section at once, which is the state the
     *  per-kind Dismiss all has to discriminate in. */
    'with-changes': {
      ...header({
        accounts: ['me@x.com'], last_sync_ms: FIVE_MIN_AGO, demo: false, overlay_titlebar: false,
      }),
      declines: [
        {
          calendar_id: 1, gid: 'weekly-ops', email: 'victor@x.com',
          display_name: 'Victor', title: 'Weekly ops',
          start_ms: MON + 58 * 3_600_000, end_ms: MON + 59 * 3_600_000,
          is_all_day: false, start_date: null, end_date: null, color: '#e2a03f',
        },
      ],
      changes: [
        {
          calendar_id: 1, gid: 'nvp', kind: 'moved' as const, title: 'NVP sync',
          is_all_day: false,
          old_start_ms: MON + 34 * 3_600_000, old_end_ms: MON + 35 * 3_600_000,
          new_start_ms: MON + 58 * 3_600_000, new_end_ms: MON + 59 * 3_600_000,
          old_start_date: null, new_start_date: null, color: '#5b8def',
          // Answerable: a moved exception, so the RSVP covers this occurrence.
          event_id: 71, respond_scope: 'this' as const,
          respond_start_ms: MON + 58 * 3_600_000, can_respond: true,
          next: { event_id: 71, start_ms: MON + 58 * 3_600_000, end_ms: MON + 59 * 3_600_000, date: null, end_date: null },
        },
        {
          calendar_id: 1, gid: 'offsite', kind: 'moved' as const, title: 'Offsite',
          is_all_day: true,
          old_start_ms: MON + 24 * 3_600_000, old_end_ms: MON + 48 * 3_600_000,
          new_start_ms: MON + 96 * 3_600_000, new_end_ms: MON + 120 * 3_600_000,
          old_start_date: '2024-01-30', new_start_date: '2024-02-02', color: '#5b8def',
          // A CalDAV move: real, listed, answered at the provider — the gate
          // the backend decides, and the row must honour with no buttons.
          event_id: 72, respond_scope: 'all' as const,
          respond_start_ms: MON + 96 * 3_600_000, can_respond: false,
          next: { event_id: 72, start_ms: MON + 96 * 3_600_000, end_ms: MON + 120 * 3_600_000, date: '2024-02-02', end_date: '2024-02-02' },
        },
        {
          calendar_id: 1, gid: 'retro', kind: 'cancelled' as const, title: 'Retro',
          is_all_day: false,
          old_start_ms: MON + 80 * 3_600_000, old_end_ms: MON + 81 * 3_600_000,
          new_start_ms: null, new_end_ms: null,
          old_start_date: null, new_start_date: null, color: '#e2a03f',
          event_id: null, respond_scope: 'this' as const,
          respond_start_ms: null, can_respond: false, next: null,
        },
        {
          calendar_id: 1, gid: 'townhall', kind: 'cancelled' as const, title: 'Townhall',
          is_all_day: false,
          old_start_ms: MON + 100 * 3_600_000, old_end_ms: MON + 101 * 3_600_000,
          new_start_ms: null, new_end_ms: null,
          old_start_date: null, new_start_date: null, color: '#5b8def',
          event_id: null, respond_scope: 'this' as const,
          respond_start_ms: null, can_respond: false, next: null,
        },
      ],
    },
    /** A rescheduled *series*, the case #248's second review caught: a
     *  weekly meeting from a year before the fixture week, moved an hour.
     *  `new_start_ms` is the master's own start, a year back; `next` is the
     *  occurrence ahead, where the click must land. */
    'with-series-change': {
      ...header({
        accounts: ['me@x.com'], last_sync_ms: FIVE_MIN_AGO, demo: false, overlay_titlebar: false,
      }),
      changes: [
        {
          calendar_id: 1, gid: 'weekly', kind: 'moved' as const, title: 'Weekly sync',
          is_all_day: false,
          old_start_ms: MON - 52 * 7 * 24 * 3_600_000 + 34 * 3_600_000,
          old_end_ms: MON - 52 * 7 * 24 * 3_600_000 + 35 * 3_600_000,
          new_start_ms: MON - 52 * 7 * 24 * 3_600_000 + 35 * 3_600_000,
          new_end_ms: MON - 52 * 7 * 24 * 3_600_000 + 36 * 3_600_000,
          old_start_date: null, new_start_date: null, color: '#5b8def',
          event_id: 81, respond_scope: 'all' as const,
          respond_start_ms: MON - 52 * 7 * 24 * 3_600_000 + 35 * 3_600_000, can_respond: true,
          next: { event_id: 81, start_ms: MON + 35 * 3_600_000, end_ms: MON + 36 * 3_600_000, date: null, end_date: null },
        },
      ],
    },
    // A **connected** account with a recent successful sync *and* an error.
    // Both halves are load bearing: `last_sync_ms` is still set after a sync
    // fails — it records the last one that worked — so a light reading it
    // before the error would report "Synced 5 min ago" in the quiet colour
    // while the calendar goes stale. That is the defect the light exists to
    // make visible, and this is the only fixture that can catch it.
    error: {
      ...header({
        accounts: ['me@x.com'], last_sync_ms: FIVE_MIN_AGO, demo: false, overlay_titlebar: false,
      }),
      error: 'network unreachable' as string | null,
    },
    /** The filmstrip toggle already on. Its own fixture rather than a prop
     *  flipped in a spec, because `listMode` is not `$bindable` — it is `App`'s
     *  state, and this header only reports it. */
    'list-on': {
      ...header({
        accounts: ['me@x.com'], last_sync_ms: FIVE_MIN_AGO, demo: false, overlay_titlebar: false,
      }),
      listMode: true,
    },
    /** Big Year, where the toggle is **absent** rather than present and inert
     *  (filmstrip spec §2). Paired with `year` below so neither view's absence
     *  rests on the other's — §8 of the testing standard: a whole-feature rule
     *  has as many places to be false as it has code paths. */
    bigyear: {
      ...header({
        accounts: ['me@x.com'], last_sync_ms: FIVE_MIN_AGO, demo: false, overlay_titlebar: false,
      }),
      view: 'bigyear' as View,
    },
    year: {
      ...header({
        accounts: ['me@x.com'], last_sync_ms: FIVE_MIN_AGO, demo: false, overlay_titlebar: false,
      }),
      view: 'year' as View,
    },
  },
  CalendarPopover: {
    'shared-email-accounts': { calendars: SAME_EMAIL_CALENDARS, onchange: noop },
    /**
     * **Two calendars with the same name in one account** — the shape that
     * actually trips `each_key_duplicate`, which is not quite the one the
     * rows' comment used to describe.
     *
     * The key is on the *inner* loop, which iterates within a single account
     * group, so two accounts each holding a "UK Holidays" never collide: they
     * are two different `{#each}` instances. One account holding two is one
     * instance with two identical keys, and Svelte **throws** there rather
     * than rendering something merely odd. Google lets you create two
     * calendars with the same name, so this is reachable rather than
     * contrived.
     */
    /** One calendar following Google's colour, one with an override — so the
     *  swatch row can show a chosen state and a cleared one in the same mount,
     *  and "Use Google's" has both a live case and a disabled one. */
    'colours': {
      calendars: [
        cal({ id: 1, account_id: 1, account_email: 'me@x.com', summary: 'Work' }),
        cal({
          id: 2, account_id: 1, account_email: 'me@x.com', summary: 'Personal',
          color_hex: '#e2a03f', color_override: '#e2a03f',
        }),
      ],
      onchange: noop,
    },
    'same-summary-one-account': {
      calendars: [
        cal({ id: 1, account_id: 1, account_email: 'me@x.com', summary: 'UK Holidays' }),
        cal({ id: 2, account_id: 1, account_email: 'me@x.com', summary: 'UK Holidays' }),
      ],
      onchange: noop,
    },
    'two-accounts': {
      calendars: [
        cal({ id: 1, account_id: 1, account_email: 'me@x.com', summary: 'Personal', is_primary: true }),
        cal({ id: 2, account_id: 2, account_email: 'work@x.com', summary: 'Team' }),
      ],
      onchange: noop,
    },
    // Task 7: proves a parent can drive the panel open via the bindable
    // `open` prop, without ever clicking the trigger itself.
    'open-on-mount': {
      calendars: [
        cal({ id: 1, account_id: 1, account_email: 'me@x.com', summary: 'Personal', is_primary: true }),
        cal({ id: 2, account_id: 2, account_email: 'work@x.com', summary: 'Team' }),
      ],
      onchange: noop,
      open: true,
    },
    // One hidden (synced but unticked), one removed (sync stopped — `selected`
    // is left alone per the backend contract, so it can still be true), one
    // ordinary visible calendar.
    mixed: {
      calendars: [
        cal({ id: 1, account_email: 'me@x.com', summary: 'Hidden project', selected: false }),
        cal({ id: 2, account_email: 'me@x.com', summary: 'Old team', sync_enabled: false }),
        cal({ id: 3, account_email: 'me@x.com', summary: 'Main', is_primary: true }),
      ],
      onchange: noop,
    },
    // A single synced, visible calendar — the toggle specs only need one row.
    single: {
      calendars: [
        cal({ id: 1, account_email: 'me@x.com', summary: 'Work', is_primary: true }),
      ],
      onchange: noop,
    },
  },
  EventPopover: {
    // #185: a booking on a meeting room's calendar, as Google shows it. The
    // room is the calendar ("LSG - Boardroom"), the organizer is the room's
    // own machine address (hidden by the organizer line), and there is no
    // Location at all, so the calendar line is the only place the room is
    // named.
    'room-calendar': {
      detail: detail({
        id: 185, calendar_id: 41, title: 'EXT - Bernhard Baumgartner', can_edit: false,
        organizer_email: 'c_188fb2d5f4a6e1c0e3b9d7a2f5c8e1b4@resource.calendar.google.com',
        description: '10 aperitif dinatoire - commandé',
      }),
      calendars: [
        cal({ id: 40, account_email: 'me@x.com', summary: 'LSG - Salle 2', color_hex: '#e67c73' }),
        cal({ id: 41, account_email: 'me@x.com', summary: 'LSG - Boardroom', color_hex: '#7cb342' }),
      ],
      anchor: ANCHOR, occurrenceStartMs: MON + 14 * H, occurrenceEndMs: MON + 18 * H,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // Copy link on a calendar the user cannot edit: copying is reading, so it
    // stays. Google's conference field and a *different* Zoom link in
    // `location` at once, which proves the copied URL is the one Join opens
    // (`conference_uri` wins), not whichever link the popover met first.
    'readonly-conference': {
      detail: detail({
        id: 70, title: 'Project catch-up', can_edit: false,
        conference_uri: 'https://teams.microsoft.com/l/meetup-join/test?context=sample',
        location: 'https://us06web.zoom.us/j/123456?pwd=other',
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 10 * H,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    standup: {
      detail: detail({
        id: 1,
        title: 'Standup',
        // Ana's meeting, which this unanswered row already implied: nobody is
        // sent an invitation to their own event. As the organizer, a No here
        // would ask first (`own-one-on-one` below).
        organizer_email: 'ana@x.com',
        is_organizer: false,
        attendees: [
          attendee({ email: 'ana@x.com', display_name: 'Ana', response_status: 'accepted' }),
          attendee({ email: 'me@x.com', is_self: true, response_status: 'needsAction' }),
          attendee({ email: 'petya@x.com', response_status: 'declined' }),
        ],
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // The tally above the guest list (2026-09-04): one guest, and they said
    // no, which is the case that prompted it. `everyone-declined` and
    // `some-declined` differ only in how many said yes, so the two wordings
    // are pinned against the same shape.
    'everyone-declined': {
      detail: detail({
        id: 3,
        attendees: [
          attendee({ email: 'teodor@x.com', display_name: 'Teodor', response_status: 'declined' }),
          attendee({ email: 'me@x.com', is_self: true, response_status: 'accepted' }),
        ],
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    'some-declined': {
      detail: detail({
        id: 4,
        attendees: [
          attendee({ email: 'teodor@x.com', display_name: 'Teodor', response_status: 'declined' }),
          attendee({ email: 'ana@x.com', display_name: 'Ana', response_status: 'accepted' }),
          attendee({ email: 'ivan@x.com', display_name: 'Ivan', response_status: 'needsAction' }),
          attendee({ email: 'me@x.com', is_self: true, response_status: 'accepted' }),
        ],
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // The raw description is already entity-encoded, as a hostile calendar
    // invite's would be — `descriptionSegments` decodes it back to the
    // literal string `<script>alert(1)</script>` as inert *text*, never as
    // markup (see sanitize.spec.ts). Rendering that string via `{@html}`
    // instead of `{#each}` would turn it back into a real (if inert)
    // `<script>` element — exactly the regression Step 7 breaks on purpose.
    'nasty-description': {
      detail: detail({ id: 2, description: '&lt;script&gt;alert(1)&lt;/script&gt;' }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // The echo (2026-08-11): Google mints events whose location IS the
    // meeting URL while the description spells the same URL out. Three
    // fixtures, because the rule has three faces: the echo drops, a URL the
    // description lacks stays, and a room always stays.
    'location-echoes-description': {
      detail: detail({
        id: 61,
        description: 'Zoom Link: HQ https://zoom.example/j/123?pwd=abc',
        location: 'https://zoom.example/j/123?pwd=abc',
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    'location-url-not-in-description': {
      detail: detail({
        id: 62,
        description: 'Agenda in the wiki',
        location: 'https://zoom.example/j/123?pwd=abc',
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // The gap this closes: an invitation from anyone who is not on Google
    // arrives with its meeting link in `location` and no structured
    // conference data at all, so the app named the provider and offered
    // nothing to click. A real `zoom.us` host — the fixtures above use
    // `zoom.example`, which is deliberately *not* a recognised provider and
    // so goes on testing the echo rule without tripping this one.
    'location-holds-a-real-zoom-link': {
      detail: detail({
        id: 64,
        description: 'Agenda in the wiki',
        location: 'https://us02web.zoom.us/j/123456?pwd=x',
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // A location field holds map pins far more often than meetings.
    'location-holds-a-map-link': {
      detail: detail({
        id: 65,
        description: 'Agenda in the wiki',
        location: 'https://maps.google.com/?q=TAO+Office',
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // The shape issue #19 was about: an anchor written with words. Before
    // `sanitize.ts` understood anchors the stripper removed the tag and left
    // "the pre-read" as bare text — the destination gone, and nothing on
    // screen to say a link had ever been there.
    'labelled-link-description': {
      detail: detail({
        id: 68,
        description: 'Please read <a href="https://docs.example.com/pre-read">the pre-read</a> first.',
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // A join link that only lives in the description, with an ordinary room
    // in `location`.
    'description-holds-a-real-zoom-link': {
      detail: detail({
        id: 69,
        description: 'Join Zoom Meeting: https://us02web.zoom.us/j/123456?pwd=x',
        location: 'Room 4A',
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // The description as Google actually writes it: HTML, not plain text.
    // The join link sits inside an anchor's `href`, which is exactly the
    // shape a naive scan swallows past the closing quote into "…pwd=x">Join.
    'description-holds-an-html-zoom-link': {
      detail: detail({
        id: 70,
        description:
          '<p>Hi team,</p><p><a href="https://us02web.zoom.us/j/123456?pwd=x">Join Zoom Meeting</a></p>',
        location: null,
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // The location still wins when both fields carry a (different)
    // recognised link — one control, not two arguing about which is real.
    'location-and-description-both-hold-a-meeting-link': {
      detail: detail({
        id: 71,
        description: 'Backup bridge: https://us02web.zoom.us/j/999999?pwd=y',
        location: 'https://meet.google.com/abc-defg-hij',
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    'location-room-in-description': {
      detail: detail({
        id: 63,
        description: 'We meet in Room 4A as usual',
        location: 'Room 4A',
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    recurring: {
      detail: detail({
        id: 3,
        is_recurring: true,
        // A real cadence, in the pair the backend keeps in step — the
        // popover now says it in words.
        repeat: 'daily', recurrence: 'RRULE:FREQ=DAILY',
        attendees: [attendee({ email: 'me@x.com', is_self: true })],
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // Every other Tuesday and Thursday, as the backend answers it since #181:
    // `weekly`, the two days, and an interval of 2 — the shape whose preset
    // word ("weekly") is half the truth. Starting on a Tuesday, which a
    // series on those days has to.
    fortnightly: {
      detail: detail({
        id: 3,
        is_recurring: true,
        start_ms: MON + 33 * H, end_ms: MON + 33 * H + 30 * 60_000,
        recurrence: 'RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=TU,TH',
        repeat: 'weekly', weekly_days: ['TU', 'TH'], repeat_interval: 2,
        attendees: [attendee({ email: 'me@x.com', is_self: true })],
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 33 * H, occurrenceEndMs: MON + 33 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    /* A series whose detail start and clicked block deliberately disagree —
     * the master's DTSTART against a later occurrence, which is the shape
     * `POPOVER_DETAILS[42]` exists for one layer up. Every other fixture here
     * has the two equal, so an export that reached for `detail.start_ms`
     * would pass all of them. */
    'export-occurrence': {
      detail: detail({
        id: 3, is_recurring: true,
        repeat: 'daily', recurrence: 'RRULE:FREQ=DAILY',
        start_ms: MON + 9 * H, end_ms: MON + 9 * H + 30 * 60_000,
        attendees: [attendee({ email: 'me@x.com', is_self: true })],
      }),
      anchor: ANCHOR,
      occurrenceStartMs: EXPORT_OCCURRENCE_START,
      occurrenceEndMs: EXPORT_OCCURRENCE_START + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    /* A Google series with a web page to share, opened on a later occurrence:
     * "Copy link" names the occurrence that was clicked. A guest's copy that
     * cannot be edited, because copying a link is reading. */
    shareable: {
      detail: detail({
        id: 91, title: 'Podcast recording', is_recurring: true, has_web_link: true,
        repeat: 'daily', recurrence: 'RRULE:FREQ=DAILY', can_edit: false,
        organizer_email: 'ana@x.com', is_organizer: false,
        start_ms: MON + 14 * H, end_ms: MON + 15 * H,
        attendees: [
          attendee({ email: 'ana@x.com', display_name: 'Ana', response_status: 'accepted' }),
          attendee({ email: 'me@x.com', is_self: true, response_status: 'accepted' }),
        ],
      }),
      anchor: ANCHOR,
      occurrenceStartMs: SHARE_OCCURRENCE_START,
      occurrenceEndMs: SHARE_OCCURRENCE_START + H,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    /* Every text field the panel has, each carrying one 200-character token
     * with nothing in it a line may break at.
     *
     * The reported defect came from the organizer alone, and suppressing that
     * one address (`organizer.ts`) fixes the reported case without fixing the
     * panel. So this fixture deliberately puts the same shape everywhere else
     * as well — title, location, description, conference URI, an attendee's
     * address — and gives the organizer a *real* domain, so it renders and is
     * stressed rather than being suppressed out of the test.
     *
     * `UNBREAKABLE` is one repeated character on purpose: no punctuation, no
     * case change, nothing an engine could treat as a soft break opportunity.
     * A long e-mail address or URL would leave the test at the mercy of each
     * engine's opinion about breaking after `@`, `.` or `/`, and the two do
     * not have to agree. */
    unbreakable: {
      detail: detail({
        id: 8,
        title: UNBREAKABLE,
        location: UNBREAKABLE,
        description: UNBREAKABLE,
        conference_uri: `https://meet.example.com/${UNBREAKABLE}`,
        organizer_email: `${UNBREAKABLE}@example.com`,
        attendees: [attendee({ email: `${UNBREAKABLE}@example.com`, is_self: true })],
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    /* The address Plamen's own calendar produced: a shared calendar organizing
     * its own events. `c_` plus 40 hex characters is Google's own shape for
     * one, kept here rather than shortened, because the length is half of why
     * printing it is wrong. */
    'machine-organizer': {
      detail: detail({
        id: 9,
        organizer_email: 'c_ea77f957e2638e631988cb58ff34ac160c507eac4f5c90b40f3d6c1a2b8e7d94@group.calendar.google.com',
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    /* The other side of the pair. Without it, "the organizer row is hidden"
     * would be satisfied by a component that never renders the row at all. */
    // A colleague's event with no guests (a shared calendar): the organizer
    // is still worth naming.
    'human-organizer': {
      detail: detail({ id: 10, organizer_email: 'plamen@excitel.com', is_organizer: false }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // Your own event with no guests: no guest list at all.
    'own-solo': {
      detail: detail({ id: 11, organizer_email: 'me@x.com', is_organizer: true }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    'organizer-outside-guests': {
      detail: detail({
        id: 101,
        organizer_email: 'ana@x.com',
        is_organizer: false,
        attendees: [
          attendee({ email: 'me@x.com', is_self: true, response_status: 'needsAction' }),
          attendee({ email: 'petya@x.com', response_status: 'declined' }),
        ],
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    'machine-organizer-with-guests': {
      detail: detail({
        id: 102,
        organizer_email: 'c_ea77f957e2638e631988cb58ff34ac160c507eac4f5c90b40f3d6c1a2b8e7d94@group.calendar.google.com',
        is_organizer: false,
        attendees: [
          attendee({ email: 'me@x.com', is_self: true, response_status: 'accepted' }),
        ],
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    readonly: {
      detail: detail({
        id: 4,
        can_respond: false,
        attendees: [
          attendee({ email: 'ana@x.com', response_status: 'accepted' }),
          attendee({ email: 'me@x.com', is_self: true, response_status: 'needsAction' }),
          attendee({ email: 'petya@x.com', response_status: 'declined' }),
        ],
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // The harness's `respond_to_event` stub rejects for this scenario name —
    // see tests/harness/tauri.ts.
    'respond-fails': {
      detail: detail({ id: 5, attendees: [attendee({ email: 'me@x.com', is_self: true })] }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // `detail.start_ms` is the series DTSTART (Monday); the block actually
    // clicked is the fourth occurrence (Thursday) — the trap named in the
    // task brief. `occurrenceStartMs` carries the correct value in
    // regardless of what `detail.start_ms` says, exactly as WeekGrid threads
    // it through in the real app.
    'recurring-fourth-occurrence': {
      detail: detail({
        id: 6,
        is_recurring: true,
        start_ms: SERIES_DTSTART,
        attendees: [attendee({ email: 'me@x.com', is_self: true })],
      }),
      anchor: ANCHOR, occurrenceStartMs: FOURTH_OCCURRENCE, occurrenceEndMs: FOURTH_OCCURRENCE + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // Non-recurring, so the backend really does write back (unlike the
    // bare-master "this one" case above) — the harness's `respond_to_event`
    // stub for this scenario name returns an attendee list carrying the new
    // response, so a spec can assert the guest list's own "you" row catches
    // up to it, not just the RSVP buttons.
    'writes-back': {
      detail: detail({
        id: 7,
        attendees: [attendee({ email: 'me@x.com', is_self: true, response_status: 'needsAction' })],
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // `can_edit: true` *explicitly*: `detail()`'s own default is `false`, and
    // it is false so that a spec asserting the controls are shown fails until
    // its fixture opts in, rather than passing because every fixture happens
    // to be editable. Its pair is `standup` above, which takes the default —
    // between them the two discriminate in both directions.
    // Somebody else's meeting the user is not on, as a colleague's calendar
    // shows one: nobody asked them anything, so there is nothing to hide
    // without answering (2026-12-22).
    'not-invited': {
      detail: detail({
        id: 5, title: 'Their planning', organizer_email: 'ana@x.com', is_organizer: false,
        attendees: [
          attendee({ email: 'ana@x.com', response_status: 'accepted' }),
          attendee({ email: 'petya@x.com', response_status: 'accepted' }),
        ],
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    editable: {
      detail: detail({ id: 8, title: 'Board prep', can_edit: true }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // --- No on your own meeting (2026-10-26). Plamen answered No to today's
    // 1:1 on his own calendar and Teodor was never told: Google mails a
    // guest's No to the organizer, and here the organizer is the one saying
    // it. The reported shape: a one-off with one other person on it.
    'own-one-on-one': {
      detail: detail({
        id: 90, title: 'Plamen - Teodor 1:1 meeting', can_edit: true,
        organizer_email: 'me@x.com', self_response: 'accepted',
        attendees: [
          attendee({ email: 'me@x.com', is_self: true, response_status: 'accepted' }),
          attendee({ email: 'teodor@x.com', display_name: 'Teodor', response_status: 'accepted' }),
        ],
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 13 * H, occurrenceEndMs: MON + 14 * H,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // The case "just mark me out" exists for: a weekly meeting you run, which
    // the others hold without you. Three people still expect it — the room and
    // the guest who already declined do not count.
    'own-weekly-team': {
      detail: detail({
        id: 91, title: 'Team sync', can_edit: true, is_recurring: true,
        repeat: 'weekly', recurrence: 'RRULE:FREQ=WEEKLY',
        organizer_email: 'me@x.com', self_response: 'accepted',
        attendees: [
          attendee({ email: 'me@x.com', is_self: true, response_status: 'accepted' }),
          attendee({ email: 'ana@x.com', display_name: 'Ana', response_status: 'accepted' }),
          attendee({ email: 'ivan@x.com', display_name: 'Ivan', response_status: 'needsAction' }),
          attendee({ email: 'petya@x.com', display_name: 'Petya', response_status: 'tentative' }),
          attendee({ email: 'zoe@x.com', display_name: 'Zoe', response_status: 'declined' }),
          attendee({ email: 'c_4a@resource.calendar.google.com', response_status: 'accepted' }),
        ],
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 10 * H,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // Your own meeting on CalDAV, where OmaCal emails nobody about anything:
    // there is no Google rule to warn about, so No answers as it always has.
    'own-caldav-meeting': {
      detail: detail({
        id: 92, title: 'Plan review', can_edit: true, mails_guests: false,
        organizer_email: 'me@x.com', self_response: 'accepted',
        attendees: [
          attendee({ email: 'me@x.com', is_self: true, response_status: 'accepted' }),
          attendee({ email: 'teodor@x.com', display_name: 'Teodor', response_status: 'accepted' }),
        ],
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 10 * H,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // Your own meeting with a room booked and no one else: nobody to tell.
    'own-meeting-with-a-room': {
      detail: detail({
        id: 93, title: 'Focus block', can_edit: true,
        organizer_email: 'me@x.com', self_response: 'accepted',
        attendees: [
          attendee({ email: 'me@x.com', is_self: true, response_status: 'accepted' }),
          attendee({ email: 'c_4a@resource.calendar.google.com', response_status: 'accepted' }),
        ],
      }),
      anchor: ANCHOR, occurrenceStartMs: MON + 9 * H, occurrenceEndMs: MON + 10 * H,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // --- Task 6's sweep: the `when` line, which read the master's instants --
    //
    // Both of these separate `detail.start_ms` from the clicked block's own,
    // which is the only way `.when` can be caught reading the wrong one — every
    // fixture above has them equal, and the line was unpinned for five plans.
    //
    // A **timed series across a fall-back**. Sofia's clocks go back at 04:00 on
    // 25 Oct 2026, so 09:00 there is UTC+3 before that Sunday and UTC+2 after.
    // The occurrence therefore sits **169 hours** past the master, not 168, and
    // a UTC browser reads the two as 06:00 and 07:00 — the master's clock is an
    // hour off the block the grid drew from `UiEvent.start_ms`. The offsets are
    // written into the literals rather than looked up from the zone: an instant
    // computed *from* `Europe/Sofia` would be 09:00 there by construction and
    // could never disagree with the fixture's own claim.
    'recurring-across-a-fall-back': {
      detail: detail({
        id: 9, title: 'Standup', is_recurring: true, can_edit: true,
        start_ms: Date.parse('2026-10-19T09:00:00+03:00'),
        end_ms: Date.parse('2026-10-19T09:30:00+03:00'),
      }),
      anchor: ANCHOR,
      occurrenceStartMs: Date.parse('2026-10-26T09:00:00+02:00'),
      occurrenceEndMs: Date.parse('2026-10-26T09:30:00+02:00'),
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // An **all-day series on a calendar east of the browser**, which is both
    // residuals of that line in one fixture. `start_ms` is midnight in
    // `Pacific/Auckland` (UTC+12), so it falls on the *previous* UTC date —
    // the "absolute derivation" condition this branch's ledger states — and
    // the clicked chip is the **fourth** day of the series, three whole days
    // past the master's own. Read the instant in any zone and the answer is
    // wrong; take the detail's date verbatim and the answer is the master's.
    //
    // Its spec runs in an `America/New_York` browser, which is what makes the
    // third mutation on that line visible too: a `yyyy-mm-dd` rebuilt through
    // `Date.UTC` and then formatted *without* `timeZone: 'UTC'` lands a day
    // early for every reader west of UTC, and cannot be seen from a UTC one.
    // **A series master.** Both readings of an RSVP are live here — "I can
    // make this week" and "I can make all of these" are different answers and
    // the app cannot pick between them — so the scope question is asked.
    'series-master-asks-the-scope': {
      detail: detail({ id: 11, title: 'Weekly management', is_recurring: true }),
      anchor: ANCHOR,
      occurrenceStartMs: MON + 9 * H,
      occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // **One occurrence its organizer moved**, which is what a rescheduled
    // meeting looks like once it syncs: no `recurrence` of its own, a parent
    // it overrides, and therefore `is_recurring` *and* `is_series_exception`.
    // Only this occurrence is in doubt, so answering must not ask a scope —
    // the rule `omacal_store::changes`' `respond_all` already applies on the
    // invite tray's Rescheduled row.
    'moved-occurrence-answers-itself': {
      detail: detail({
        id: 12, title: 'Weekly management', is_recurring: true, is_series_exception: true,
      }),
      anchor: ANCHOR,
      occurrenceStartMs: MON + 9 * H,
      occurrenceEndMs: MON + 9 * H + 30 * 60_000,
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    'all-day-series-east-of-the-browser': {
      detail: detail({
        id: 10, title: 'Berlin trip', is_all_day: true, is_recurring: true,
        start_ms: Date.parse('2026-08-10T00:00:00+12:00'),
        end_ms: Date.parse('2026-08-11T00:00:00+12:00'),
        // The **master's** dates, `end_date` inclusive — so a one-day
        // occurrence names the same day twice.
        start_date: '2026-08-10', end_date: '2026-08-10',
      }),
      anchor: ANCHOR,
      occurrenceStartMs: Date.parse('2026-08-13T00:00:00+12:00'),
      occurrenceEndMs: Date.parse('2026-08-14T00:00:00+12:00'),
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // **A trip of many days** (Plamen, 2026-11-20: a multi-day all-day event
    // "shows very small amount of information" — its first day and nothing
    // else). 24 Nov to 12 Dec inclusive: nineteen days.
    'all-day-trip': {
      detail: detail({
        id: 13, title: 'Niki 24.11 - 12.12 (LOT)', is_all_day: true,
        start_ms: Date.parse('2026-11-24T00:00:00Z'), end_ms: Date.parse('2026-12-13T00:00:00Z'),
        start_date: '2026-11-24', end_date: '2026-12-12',
      }),
      anchor: ANCHOR,
      occurrenceStartMs: Date.parse('2026-11-24T00:00:00Z'),
      occurrenceEndMs: Date.parse('2026-12-13T00:00:00Z'),
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    'all-day-over-new-year': {
      detail: detail({
        id: 14, title: 'Ski week', is_all_day: true,
        start_ms: Date.parse('2026-12-30T00:00:00Z'), end_ms: Date.parse('2027-01-03T00:00:00Z'),
        start_date: '2026-12-30', end_date: '2027-01-02',
      }),
      anchor: ANCHOR,
      occurrenceStartMs: Date.parse('2026-12-30T00:00:00Z'),
      occurrenceEndMs: Date.parse('2027-01-03T00:00:00Z'),
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // A three-day all-day series; the clicked occurrence is the one a year
    // after the master's, so its range is the master's moved by a year.
    'all-day-series-of-three-days': {
      detail: detail({
        id: 15, title: 'Festival', is_all_day: true, is_recurring: true,
        start_ms: Date.parse('2026-07-10T00:00:00Z'), end_ms: Date.parse('2026-07-13T00:00:00Z'),
        start_date: '2026-07-10', end_date: '2026-07-12',
      }),
      anchor: ANCHOR,
      occurrenceStartMs: Date.parse('2027-07-10T00:00:00Z'),
      occurrenceEndMs: Date.parse('2027-07-13T00:00:00Z'),
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // An overnight flight: the time alone, 22:00–06:00, hid that it lands
    // the next day. Instants in the browser's zone (the spec pins UTC).
    'timed-overnight': {
      detail: detail({
        id: 16, title: 'Flight SOF–DEL',
        start_ms: Date.parse('2026-11-09T22:00:00Z'), end_ms: Date.parse('2026-11-10T06:00:00Z'),
      }),
      anchor: ANCHOR,
      occurrenceStartMs: Date.parse('2026-11-09T22:00:00Z'),
      occurrenceEndMs: Date.parse('2026-11-10T06:00:00Z'),
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
    // Ends on the stroke of midnight: still one evening, not two days.
    'timed-to-midnight': {
      detail: detail({
        id: 17, title: 'Late session',
        start_ms: Date.parse('2026-11-09T22:00:00Z'), end_ms: Date.parse('2026-11-10T00:00:00Z'),
      }),
      anchor: ANCHOR,
      occurrenceStartMs: Date.parse('2026-11-09T22:00:00Z'),
      occurrenceEndMs: Date.parse('2026-11-10T00:00:00Z'),
      onclose: noop, onresponded: noop, onedit: noop, ondelete: noop,
    },
  },
  DeleteConfirm: {
    // Three attendees, one of them the signed-in user, so the notice must say
    // two. A panel whose guests were all strangers would pass whether or not
    // the count excluded the person doing the deleting.
    'one-off': {
      detail: detail({
        id: 20, title: 'Board prep', can_edit: true,
        attendees: [
          attendee({ email: 'ana@x.com', display_name: 'Ana' }),
          attendee({ email: 'petya@x.com' }),
          attendee({ email: 'me@x.com', is_self: true }),
        ],
      }),
      anchor: ANCHOR, onconfirm: noop, oncancel: noop,
    },
    recurring: {
      detail: detail({
        id: 21, title: 'Standup', can_edit: true, is_recurring: true,
        recurrence: 'RRULE:FREQ=WEEKLY', repeat: 'weekly',
        attendees: [
          attendee({ email: 'ana@x.com', display_name: 'Ana' }),
          attendee({ email: 'me@x.com', is_self: true }),
        ],
      }),
      anchor: ANCHOR, onconfirm: noop, oncancel: noop,
    },
    // Somebody else's weekly meeting, on Google: a guest's delete is a
    // decline, and "This and following" would change the organizer's rule
    // (2026-11-23, a weekly review that kept coming back).
    'recurring-guest': {
      detail: detail({
        id: 24, title: 'Weekly review', can_edit: true, is_recurring: true,
        recurrence: 'RRULE:FREQ=WEEKLY', repeat: 'weekly',
        is_organizer: false, organizer_email: 'ashish@corp.com',
        attendees: [
          attendee({ email: 'ashish@corp.com', display_name: 'Ashish' }),
          attendee({ email: 'me@x.com', is_self: true }),
        ],
      }),
      anchor: ANCHOR, onconfirm: noop, oncancel: noop,
    },
    // Nobody to tell. The guest notice must be absent rather than read
    // "0 guests are told by email", which is both untrue and alarming.
    'no-guests': {
      detail: detail({ id: 22, title: 'Focus time', can_edit: true }),
      anchor: ANCHOR, onconfirm: noop, oncancel: noop,
    },
    // CalDAV, with the same guest list as 'one-off': OmaCal mails nobody
    // there, so "2 guests are told by email" would be a promise nobody keeps.
    'caldav-attendees': {
      detail: detail({
        id: 23, title: 'Book club', can_edit: true, mails_guests: false,
        attendees: [
          attendee({ email: 'ana@x.com', display_name: 'Ana' }),
          attendee({ email: 'petya@x.com' }),
          attendee({ email: 'me@x.com', is_self: true }),
        ],
      }),
      anchor: ANCHOR, onconfirm: noop, oncancel: noop,
    },
    // Somebody else's event on CalDAV. Google's own-copy rule ("tells the
    // organizer you declined", "Remove from my calendar") is not CalDAV's.
    'caldav-invitation': {
      detail: detail({
        id: 24, title: 'Choir', can_edit: true, mails_guests: false,
        organizer_email: 'ana@x.com', is_organizer: false,
        attendees: [
          attendee({ email: 'ana@x.com', display_name: 'Ana' }),
          attendee({ email: 'me@x.com', is_self: true }),
        ],
      }),
      anchor: ANCHOR, onconfirm: noop, oncancel: noop,
    },
    'caldav-solo': {
      detail: detail({ id: 25, title: 'Dentist', can_edit: true, mails_guests: false }),
      anchor: ANCHOR, onconfirm: noop, oncancel: noop,
    },
  },
  // `onsave`/`oncancel` are supplied by the harness, not here: they are
  // callback props rather than Tauri commands, so they are captured on the
  // window exactly as `MonthGrid`'s `onopen` is (see harness/mount.svelte.ts).
  EventForm: {
    'shared-email-accounts': {
      anchor: ANCHOR, initial: blankValue(FORM_NOW, 101), calendars: SAME_EMAIL_CALENDARS,
    },
    // Built from `Date.now()` on purpose. The "next half hour" default belongs
    // to `blankValue`, and a fixture that pinned the instant itself could not
    // tell a form that applies the default from one that was handed the answer.
    // Every spec freezes the clock to `FORM_NOW` before navigating; without
    // that this fixture is the dated time bomb the task brief warns about.
    create: { anchor: ANCHOR, initial: blankValue(Date.now(), null), calendars: FORM_CALENDARS },
    /** Same create with the harness's independent Zoom connection enabled. */
    'create-zoom': {
      anchor: ANCHOR, initial: blankValue(Date.now(), null), calendars: FORM_CALENDARS,
    },
    // Seeded with the `reader`'s id — the shape Task 10 can produce, since it
    // picks that second argument. Filtering the option list alone left the
    // select blank and saved calendar 3 anyway, with no error: a Save the
    // backend could only refuse. The value has to be normalised too.
    'create-seeded-unwritable': {
      anchor: ANCHOR, initial: blankValue(FORM_NOW, FORM_UNWRITABLE_ID), calendars: FORM_CALENDARS,
    },
    // A create, for the guest editor on the path that used to refuse one.
    // Deliberately identical to `create` above except for the fixed clock: the
    // guests are typed *by the spec*, because a fixture that seeded them would
    // skip the only way a real create ever gets a guest list and would pass
    // against a form whose Add button did nothing.
    'create-guests': {
      anchor: ANCHOR, initial: blankValue(FORM_NOW, null), calendars: FORM_CALENDARS,
    },
    // The same create, on CalDAV: attendees rather than guests, any calendar
    // user address rather than a mailbox, and nobody mailed. Typed by the spec
    // for `create-guests`' reason — a seeded list would skip the Add path.
    'create-attendees': {
      anchor: ANCHOR, initial: blankValue(FORM_NOW, 7), calendars: FORM_CALDAV_CALENDARS,
    },
    // 14:00 to 13:00 on the same day — backwards by an hour, not by a minute,
    // so no rounding anywhere could make the two ends agree.
    'end-before-start': {
      anchor: ANCHOR,
      initial: { ...blankValue(FORM_NOW, 1), start: '14:00', end: '13:00' },
      calendars: FORM_CALENDARS,
    },
    // Spec §6's UI half: the last Friday of the month, which the form has no
    // way to author, so `write::repeat_from_rrule` answers `custom` and the
    // form must refuse to overwrite it by accident. `repeat` and `recurrence`
    // are set together — the backend derives one from the other, and a fixture
    // where they disagreed would be describing an event that cannot exist.
    // (This was a fortnightly rule until the form learned "Every N" in #181;
    // a fixture left on it would describe a `custom` the backend no longer
    // answers.)
    'custom-repeat': {
      anchor: ANCHOR,
      initial: editing(detail({
        id: 10, title: 'Sprint review', is_recurring: true,
        recurrence: 'RRULE:FREQ=MONTHLY;BYDAY=-1FR', repeat: 'custom', can_edit: true,
      })),
      calendars: FORM_CALENDARS,
    },
    // Every other Tuesday and Thursday, ending after 8: the rule the form
    // can now hold whole (#181). The four fields are the backend's answer for
    // that `recurrence`, set together for the same reason as above — and the
    // interval is not 1, so a form that dropped it on the next save would
    // send something a spec can see. Opened on a Tuesday occurrence, Tuesday
    // 4 August, because a series on those days has no Wednesday to open on.
    'fortnightly-edit': {
      anchor: ANCHOR,
      initial: editing(detail({
        id: 19, title: 'Sprint review', is_recurring: true, can_edit: true,
        recurrence: 'RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=TU,TH;COUNT=8',
        repeat: 'weekly', weekly_days: ['TU', 'TH'], repeat_interval: 2,
        repeat_end: { kind: 'after', count: 8 },
      }), FORTNIGHTLY_START, FORTNIGHTLY_START + 30 * 60_000),
      calendars: FORM_CALENDARS,
    },
    // `fortnightly-edit` with somebody to tell, on Google: what decides
    // whether a change to the interval alone counts as moving the meeting.
    'fortnightly-with-guests': {
      anchor: ANCHOR,
      initial: editing(detail({
        id: 20, title: 'Sprint review', is_recurring: true, can_edit: true,
        recurrence: 'RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=TU,TH;COUNT=8',
        repeat: 'weekly', weekly_days: ['TU', 'TH'], repeat_interval: 2,
        repeat_end: { kind: 'after', count: 8 },
        organizer_email: 'me@x.com',
        attendees: [
          attendee({ email: 'me@x.com', is_self: true }),
          attendee({ email: 'ana@x.com', display_name: 'Ana' }),
        ],
      }), FORTNIGHTLY_START, FORTNIGHTLY_START + 30 * 60_000),
      calendars: FORM_CALENDARS,
    },
    // Five attendees, one of them the signed-in user: the notice must say
    // four. A fixture whose guests were all strangers would pass whether or
    // not the count excluded the person doing the saving.
    //
    // Three more properties the guest editor needs, all on this one fixture
    // rather than on three near-copies of it. **Ana is the organizer**, so the
    // row §5 forbids removing is present and is not the self row — the two
    // rules would be indistinguishable on a fixture where the organizer was
    // also the user. **Ivan is already optional**, so the toggle can be driven
    // in both directions rather than only on. And `me@x.com` is a real row
    // rather than a name, which is what makes "removing yourself" reachable.
    'with-guests': {
      anchor: ANCHOR,
      initial: editing(detail({
        id: 11, title: 'Board prep', can_edit: true,
        organizer_email: 'ana@x.com',
        attendees: [
          attendee({ email: 'ana@x.com', display_name: 'Ana' }),
          attendee({ email: 'petya@x.com' }),
          attendee({ email: 'rahul@x.com' }),
          attendee({ email: 'ivan@x.com', optional: true }),
          attendee({ email: 'me@x.com', is_self: true }),
        ],
      })),
      calendars: FORM_CALENDARS,
    },
    // `with-guests`' room, stored free and private: the form must open on
    // those values rather than on the create defaults, and a save that never
    // touches them must send neither (the event would otherwise go busy and
    // default on every title change).
    'free-private': {
      anchor: ANCHOR,
      initial: editing(detail({
        id: 40, title: 'Focus block', can_edit: true,
        transparency: 'transparent', visibility: 'private',
        organizer_email: 'me@x.com',
        attendees: [
          attendee({ email: 'me@x.com', is_self: true }),
          attendee({ email: 'ana@x.com', display_name: 'Ana' }),
        ],
      })),
      calendars: FORM_CALENDARS,
    },
    'machine-organizer-guests': {
      anchor: ANCHOR,
      initial: editing(detail({
        id: 42, title: 'Room booking', can_edit: true,
        organizer_email: 'c_4a@resource.calendar.google.com',
        attendees: [
          attendee({ email: 'c_4a@resource.calendar.google.com' }),
          attendee({ email: 'me@x.com', is_self: true }),
        ],
      })),
      calendars: FORM_CALENDARS,
    },
    // A visibility the form can show but not choose. No guests, so a save
    // goes straight out and the payload is all there is to read.
    confidential: {
      anchor: ANCHOR,
      initial: editing(detail({ id: 41, title: 'Review', can_edit: true, visibility: 'confidential' })),
      calendars: FORM_CALENDARS,
    },
    // A description that is live markup if anything ever renders it, and that
    // must survive the round trip through the form byte for byte — sanitising
    // it on the way *in* would silently rewrite what its author typed and then
    // save the rewrite back over the real event.
    'nasty-description': {
      anchor: ANCHOR,
      initial: editing(detail({
        id: 12, title: 'Notes', can_edit: true,
        description: '<img src=x onerror=alert(1)>',
      })),
      calendars: FORM_CALENDARS,
    },
    // An ordinary weekly series, for the scope chooser and what it says about
    // "All events".
    'recurring-edit': {
      anchor: ANCHOR,
      initial: editing(detail({
        id: 13, title: 'Standup', is_recurring: true,
        recurrence: 'RRULE:FREQ=WEEKLY', repeat: 'weekly', can_edit: true,
      })),
      calendars: FORM_CALENDARS,
    },
    // `recurring-edit` with people on it, on Google: what the notify rule for
    // a Show as change has to weigh against the scope. "This and following"
    // splits the series, and the new tail goes out to every guest.
    'recurring-with-guests': {
      anchor: ANCHOR,
      initial: editing(detail({
        id: 18, title: 'Standup', is_recurring: true,
        recurrence: 'RRULE:FREQ=WEEKLY', repeat: 'weekly', can_edit: true,
        organizer_email: 'me@x.com',
        attendees: [
          attendee({ email: 'me@x.com', is_self: true }),
          attendee({ email: 'ana@x.com', display_name: 'Ana' }),
        ],
      })),
      calendars: FORM_CALENDARS,
    },
    // An edit whose account has a second writable calendar *and* a calendar
    // on another account — what the move picker has to tell apart.
    'edit-two-accounts': {
      anchor: ANCHOR,
      initial: editing(detail({ id: 16, title: 'Review', can_edit: true })),
      calendars: FORM_TWO_ACCOUNT_CALENDARS,
    },
    // The same series as `recurring-edit`, with somewhere else to move it to:
    // choosing another calendar has to settle the scope question, because a
    // series moves whole or not at all.
    'recurring-edit-two-accounts': {
      anchor: ANCHOR,
      initial: editing(detail({
        id: 17, title: 'Standup', is_recurring: true,
        recurrence: 'RRULE:FREQ=WEEKLY', repeat: 'weekly', can_edit: true,
      })),
      calendars: FORM_TWO_ACCOUNT_CALENDARS,
    },
    // An edit whose location is already filled — what used to fire Photon
    // 300 ms after open, before anyone typed. The value is a real place
    // (two characters or more) so a search-on-mount would have something
    // to send.
    'edit-with-place': {
      anchor: ANCHOR,
      initial: editing(detail({
        id: 19, title: 'Review', location: 'Room 4A', can_edit: true,
      })),
      calendars: FORM_CALENDARS,
    },
    // An edit on an account with exactly one writable calendar: there is
    // nowhere to move it, so the picker stays disabled and says why.
    'edit-only-one-calendar': {
      anchor: ANCHOR,
      initial: editing(detail({ id: 18, title: 'Solo', can_edit: true })),
      calendars: [
        cal({ id: 1, account_email: 'me@x.com', summary: 'Personal', is_primary: true }),
        cal({ id: 3, account_email: 'me@x.com', summary: 'Holidays in Bulgaria', access_role: 'reader' }),
      ],
    },
    // Three days, all day. See TRIP_START above for why the exclusive end is
    // the whole point of this one.
    'multi-day-all-day': {
      anchor: ANCHOR,
      initial: editing(
        detail({ id: 14, title: 'Berlin trip', is_all_day: true, can_edit: true,
                 start_ms: TRIP_START, end_ms: TRIP_END_EXCLUSIVE,
                 // Inclusive last day on `end_date` — Wednesday, not the
                 // Thursday `end_ms` names — which is the whole reason this
                 // scenario exists and now arrives already made rather than
                 // being worked out from an instant.
                 start_date: TRIP_FIRST_DAY, end_date: TRIP_LAST_DAY }),
        TRIP_START, TRIP_END_EXCLUSIVE,
      ),
      calendars: FORM_CALENDARS,
    },
  },
};
