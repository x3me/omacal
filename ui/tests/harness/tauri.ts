// A stand-in for the Tauri IPC layer, so `App.svelte` — four `$effect`s, two
// event listeners, and every interaction the final review flagged — can be
// mounted and driven from a spec.
//
// Both halves of the app's Tauri surface bottom out in one object:
// `invoke()` is `window.__TAURI_INTERNALS__.invoke(...)`, and `listen()` is
// itself an `invoke('plugin:event|listen', …)` carrying a callback registered
// through `window.__TAURI_INTERNALS__.transformCallback`. Replacing that one
// object therefore stubs commands and events together, with no module mocking
// and no build-time aliasing — the app imports the real `@tauri-apps/api`.

import type { WeekPayload, MonthPayload, YearPayload, BigYearPayload, UiEvent } from '../../src/lib/api';
import type { Hit } from '../../src/lib/search';
import type { AppStatus } from '../../src/lib/status';
import type { Calendar } from '../../src/lib/calendars';
import type { PendingInvite, DeclineNotice, ChangeNotice } from '../../src/lib/invites';
import type { EventDetail } from '../../src/lib/eventdetail';
import type { TimeFormat } from '../../src/lib/timefmt';
import type { WeekStartDay } from '../../src/lib/weekstart';
import type { Appearance, HistorySpan, StartOnLogin, WeekViewDays, WindowFrame } from '../../src/lib/settings';
import type { View } from '../../src/lib/views';
import type { TaskSort } from '../../src/lib/tasks';
import type { EventCornerStyle } from '../../src/lib/appearance';
import type { Palette } from '../../src/lib/theme';
import type { TemperatureUnit } from '../../src/lib/temperature';
import { sliceWeek } from '../../src/lib/weekwindow';
import {
  labelledWeek, weekLabel, APP_FIVE_MIN_AGO, APP_NOW, APP_SERIES_ID, APP_SERIES_OCCURRENCE,
  LOCAL_TASK_LIST, TASK_LISTS, TASKS, VISIBILITY_TASKS, TIMED_TASK, MANY_OVERDUE, DONE_HISTORY, IMPORT_PLANS, PROPOSALS, PROPOSAL_REFUSED, REPEATING_TASK,
  APP_ONE_OFF_ID, APP_ONE_OFF_START, APP_GUESTS_ID, APP_SOLO_SERIES_ID,
  POPOVER_DETAILS, busyDayMonth,
  appWritableWeek, APP_WRITE_CALENDARS, APP_WEATHER, CREATED_DETAIL, crossZoneWeek,
  XZONE_WEEK_START, keyboardWeek,
} from '../fixtures';

/** What the real `get_palette` returns; the same fallback_dark values. */
const PALETTE = {
  bg: '#17171a', surface: '#1e1e22', text: '#e8e8ea',
  muted: '#8a8a90', accent: '#5b8def', is_dark: true,
};

/** `appearance_previews`, with the backend's own palettes
 *  (`theme::Palette::named` and the built-in two), and Auto as this stub's own
 *  `get_palette` resolves it. Also what `set_setting` sorts a theme onto a
 *  side of Auto by, as the backend reads `is_dark` off the same palettes. */
export const STUB_PREVIEWS: ReadonlyArray<[Appearance, Palette]> = [
  ['auto', PALETTE],
  ['light', { bg: '#fbfbfd', surface: '#f1f1f4', text: '#1b1b1f', muted: '#63636b', accent: '#3566d6', is_dark: false }],
  ['dark', { bg: '#17171a', surface: '#1e1e22', text: '#e8e8ea', muted: '#8a8a90', accent: '#5b8def', is_dark: true }],
  ['tokyo-night', { bg: '#1a1b26', surface: '#21222d', text: '#c0caf5', muted: '#a9b1d6', accent: '#7aa2f7', is_dark: true }],
  ['catppuccin-mocha', { bg: '#1e1e2e', surface: '#252535', text: '#cdd6f4', muted: '#a6adc8', accent: '#cba6f7', is_dark: true }],
  ['catppuccin-latte', { bg: '#eff1f5', surface: '#e9ebef', text: '#4c4f69', muted: '#5c5f77', accent: '#8839ef', is_dark: false }],
  ['rose-pine-dawn', { bg: '#faf4ed', surface: '#f5efe8', text: '#575279', muted: '#6e6a86', accent: '#286983', is_dark: false }],
  ['retro-bloom', { bg: '#282828', surface: '#2f2f2f', text: '#ebdbb2', muted: '#a89984', accent: '#fe8019', is_dark: true }],
  ['daylight', { bg: '#ffffff', surface: '#f4f6f9', text: '#14161a', muted: '#5a6270', accent: '#d32f3a', is_dark: false, style: { tint: 22, spine: 3, title_weight: 600, ink: 48, sub: 85, today: '#f2f2f4', heading_size: 24, heading_weight: 700 } }],
  ['daylight-dark', { bg: '#16171a', surface: '#1f2125', text: '#eceef1', muted: '#9aa1ab', accent: '#ef5350', is_dark: true, style: { tint: 10, spine: 3, title_weight: 600, ink: 42, sub: 85, today: '#1e2024', heading_size: 24, heading_weight: 700, tint_space: 'srgb-linear', accent_fill: '#d32f3a' } }],
];

/** The first-run failure a user is most likely to meet: no config file. */
export const NO_CONFIG_ERROR =
  'no config at /Users/someone/.config/omacal/config.toml: No such file or directory ' +
  '(os error 2). Create it with client_id and client_secret.';

type Deferred = { resolve: (w: WeekPayload) => void; reject: (e: unknown) => void };

export type Harness = {
  /**
   * Fire a Tauri event at the app, once it is actually listening.
   *
   * `listen()` is itself an async round trip, so an event fired the instant
   * after `goto` can land before the app has subscribed and simply vanish —
   * which showed up as a spec that passed under WebKit and failed under
   * Chromium. Waiting for the subscription makes the ordering a fact rather
   * than a hope; a missing subscriber is a real failure and throws.
   */
  emit(event: string, payload: unknown): Promise<void>;
  /** Park the *next* `get_week` for this week start instead of answering it. */
  hold(weekStartMs: number): void;
  /** How many `get_week` calls are currently parked. */
  held(): number;
  /** Answer a parked `get_week`, then let its `.then` chain run. */
  release(weekStartMs: number): Promise<void>;
  /** Make the next `get_week` reject, whoever asks for it. */
  failNextWeek(message: string): void;
  /** Makes the next `hide_event` reject with `message`. */
  failNextHide(message: string): void;
  /** Answers event `id`'s details as a repeating event's from here on. */
  makeRepeating(id: number): void;
  /** Start with no task lists and no tasks: the Google-only install, which
   *  has nowhere to put a task until `create_local_task_list` makes one. */
  noTaskLists(): void;
  /** Replace the done history with `n` tasks, done a day apart going back
   *  from yesterday — enough to need more than one page. */
  seedDoneHistory(n: number): void;
  /** Make the next `update_event` reject — what a drag spec uses to prove a
   *  failed write is reported rather than silently swallowed. */
  failNextUpdate(message: string): void;
  /** Park the next call to `cmd` until `releaseWrite` or `rejectWrite`: what a
   *  pending-changes spec uses to look at the screen while Google has not
   *  answered yet. */
  holdNextWrite(cmd: 'update_event' | 'delete_event_cmd' | 'create_event'): void;
  /** Answer a parked write as the real command would; `answer` replaces the
   *  detail it answers `update_event` with (the stored detail by default), for
   *  a spec that needs the row as the write left it. */
  releaseWrite(answer?: EventDetail): Promise<void>;
  /** Fail a parked write with `message`. */
  rejectWrite(message: string): Promise<void>;
  /** Make the next `create_event` reject — what the duplicate-create guard
   *  spec uses to stand in for "Google succeeded, the local half did not". */
  failNextCreate(message: string): void;
  /** Make the next `open_location` reject, as a map that would not open. */
  failNextOpenLocation(message: string): void;
  /** Change what `event_detail` answers for one event from now on: how an
   *  app-level spec reaches a field (a location) no app fixture carries
   *  without moving every golden that draws the fixture. */
  patchDetail(id: number, patch: Partial<EventDetail>): void;
  /** Make the next `set_setting` for this key reject, as a write the store
   *  could not make would: what the Settings specs use to reach a failed
   *  save that no refusal can produce. */
  failNextSetting(key: string, message: string): void;
  /** Makes every `set_setting` reject with `message`, until told `null`. */
  failEverySetting(message: string | null): void;
  /** Make the next call to `set_calendar_selected` or `set_calendar_sync` reject —
   *  what a CalendarPopover spec uses to drive the failed-toggle path. */
  failNextCalendarCall(cmd: 'set_calendar_selected' | 'set_calendars_shown' | 'set_calendar_sync' | 'set_task_completed' | 'add_google_calendar', message: string): void;
  /** Park the *next* call to this calendar command instead of answering it —
   *  what a CalendarPopover spec uses to prove a second row's toggle doesn't
   *  free up a first row whose own call is still pending. */
  holdNextCalendarCall(cmd: 'set_calendar_selected' | 'set_calendars_shown' | 'set_calendar_sync' | 'set_task_completed' | 'add_google_calendar'): void;
  /** Answer the parked call for this command, then let its `.then` chain run. */
  releaseCalendarCall(cmd: 'set_calendar_selected' | 'set_calendars_shown' | 'set_calendar_sync' | 'set_task_completed' | 'add_google_calendar', value: unknown): Promise<void>;
  /** Park the *next* `event_detail`, `refresh_event`, or `respond_to_event`
   *  call for this exact event id instead of answering it — what a
   *  `WeekGrid` spec uses to drive the supersession guard (open one block
   *  while another's detail is still loading), the after-paint refresh
   *  (control when it lands), and closing a popover while its own RSVP is
   *  still in flight (control when *that* lands). */
  /** Whether `toggle_fullscreen` currently has fullscreen on (#241). */
  isFullscreen(): boolean;
  /** Parks the next `search` call. What it is for is the race a
   *  search-as-you-type overlay has: a response to an *earlier* query arriving
   *  after a later one and overwriting it. Holding the first and letting the
   *  second answer immediately is the only way to produce that ordering
   *  deliberately. */
  holdNextSearch(): void;
  /** Releases the oldest parked search call. */
  releaseSearch(): Promise<void>;
  /** Parks the next `get_settings` call. What it is for is the race the
   *  filmstrip toggle has at startup: `F` works the instant the window is
   *  listening, and the startup read of the stored preference describes the
   *  world *before* that keystroke. Holding the read and pressing the key while
   *  it is parked is the only way to produce that ordering deliberately. */
  /** Park the next menu-bar write instead of answering it.
   *
   *  What the *Applying…* state needs: `menubarPreferences` rewrites the
   *  feed and then pokes the Omarchy widget over IPC, waiting up to two
   *  seconds for it, and the pane now says so while that happens. A stub that
   *  answers instantly cannot produce the pause the message exists for.
   *  Mirrors `holdNextCalendarCall`; it is not a second mechanism. */
  holdNextMenubarCall(key: 'menubarPreferences' | 'menubarLabelFormat' | 'menubarSections'): void;
  /** Answer the parked menu-bar write and let its `.then` chain run. */
  releaseMenubarCall(key: 'menubarPreferences' | 'menubarLabelFormat' | 'menubarSections'): Promise<void>;
  holdNextSettings(): void;
  /** Park the next full sync to observe the UI during reconciliation. */
  holdNextSync(): void;
  /** Complete the parked sync and let its follow-up refresh run. */
  releaseSync(): Promise<void>;
  /** Fail the parked sync while another reply asks for a refresh. */
  rejectSync(message: string): Promise<void>;
  /** Replace server snapshots for reply/reload handoff tests. */
  setResponseData(data: ResponseData): void;
  /** Releases the parked `get_settings` call, answering with the settings as
   *  the stub now holds them. */
  releaseSettings(): Promise<void>;
  holdNextEventCall(cmd: EventCmd, id: number): void;
  /** Answer the parked call for this command and id, then let its `.then`
   *  chain — including `WeekGrid`'s own `detail = fresh` — actually run. */
  releaseEventCall(
    cmd: EventCmd,
    id: number,
    value: EventDetail,
  ): Promise<void>;
  /** Make the next call to this command for this exact id reject — what a
   *  `WeekGrid` spec uses to drive the load-failure-closes path
   *  (`event_detail`) without disturbing every other id's fixture. */
  failNextEventCall(cmd: EventCmd, id: number, message: string): void;
  /** Reject the *parked* call for this command and id — the counterpart to
   *  `releaseEventCall`, for proving a *late failure* for a superseded
   *  click does not close a popover that opened successfully after it.
   *  `failNextEventCall` alone cannot drive that: it rejects immediately,
   *  before a second click could ever land. */
  rejectEventCall(cmd: EventCmd, id: number, message: string): Promise<void>;
  /** What the next `export_event` answers: a path, or `null` for a chooser
   *  the user dismissed. Set before the button is pressed. */
  exportAnswers(path: string | null): void;
  /** What the next `pick_ics_file` answers: a path, or `null` for a chooser
   *  the user dismissed (#180). */
  pickAnswers(path: string | null): void;
  /** What the stub's fontconfig names as the Omarchy font from now on —
   *  `omarchy font set`, played. `get_omarchy_font` answers it only while
   *  the setting is on and the desktop is Omarchy, as the backend does; the
   *  app hears of it on the next `font-changed`. */
  setOmarchyFont(name: string | null): void;
  /** Every command the app has invoked, in order. */
  calls: { cmd: string; args: unknown }[];
  /** The values `set_setting` was sent for one key, oldest first — what a
   *  spec reads where it once filtered `calls` by a per-setting command. */
  settingValues(key: string): any[];
  /** What "Check now" hears from GitHub: a newer release, `null` for already
   *  the latest (the default), or the backend's sentence for a failure. */
  updateCheckAnswers(answer: { version: string; url: string } | null | { error: string }): void;
};

/** What the `export_event` stub answers. A spec sets it through
 *  `window.__harness.exportAnswers(...)` before pressing the button. */
let exportAnswer: string | null = '/home/u/Documents/Board prep.ics';
/** What every `event_link` rejects with, if anything. Read from
 *  `sessionStorage` because the card asks as it mounts, before a spec could
 *  reach `window.__harness`: set it with `page.addInitScript`. */
const eventLinkError: string | null =
  typeof sessionStorage === 'undefined' ? null : sessionStorage.getItem('omacal-stub-event-link-error');
/** What the `pick_ics_file` stub answers; `pickAnswers(...)` sets it. */
let pickAnswer: string | null = '/home/u/Downloads/webinars.ics';
/** The stub's `fc-match monospace`; `setOmarchyFont(...)` changes it. A name
 *  no machine has, so a spec that finds it in a computed `font-family` knows
 *  it came from here and not from the stack the app already had. */
let omarchyFont: string | null = 'Fake Mono';

/** The id `add_google_calendar` gives a calendar it had not seen, clear of
 *  every fixture's. */
export const ADDED_CALENDAR_ID = 50;
/** What `set_calendar_sync(id, false)` reports removing, absent a forced failure. */
export const CALENDAR_SYNC_REMOVED = 143;

/** A well-shaped but otherwise unused `EventDetail`, returned by the
 *  `respond_to_event` stub — see the case below for why its content never
 *  matters to a spec. */
const RESPOND_STUB_DETAIL = {
  id: 0, title: null, description: null, location: null, conference_uri: null,
  start_ms: 0, end_ms: 0, is_all_day: false, is_recurring: false, color: null,
  recurrence: null, repeat: 'never', weekly_days: [], repeat_interval: 1, repeat_end: { kind: 'never' },
  organizer_email: null, self_response: null, can_respond: true, can_edit: false,
  attendees: [],
};

let quickAddPending = false;
let preferencesPending = false;
const listeners = new Map<string, Set<(e: unknown) => void>>();
const callbacks = new Map<number, (e: unknown) => void>();
const hold = new Set<number>();
const parked = new Map<number, Deferred>();

type CalendarDeferred = { resolve: (v: unknown) => void; reject: (e: unknown) => void };

let nextId = 1;
let failWeekOnce: string | null = null;
let failUpdateOnce: string | null = null;
let failCreateOnce: string | null = null;
let failOpenLocationOnce: string | null = null;
let failSettingOnce: { key: string; message: string } | null = null;
let failAllSettings: string | null = null;
let failCalendarOnce: { cmd: string; message: string } | null = null;
/** Held search calls, oldest first — see `holdNextSearch`. Module level, like
 *  the calendar and event parks beside it: the harness object that releases
 *  them is module level too. */
const parkedSearch: Array<{ query: string; resolve: () => void }> = [];
let holdSearchOnce = false;
/** A held `get_settings`, and the flag that arms one. Module level, like the
 *  parks beside it, because the harness object that releases them is. */
let holdSettingsOnce = false;
let holdSyncOnce = false;
let parkedSync: {resolve: () => void; reject: (error: string) => void} | null = null;
/** A held `update_event` / `delete_event_cmd`, and the flag that arms one. */
let holdWriteOnce: 'update_event' | 'delete_event_cmd' | 'create_event' | null = null;
let parkedWrite: { resolve: (answer?: EventDetail) => void; reject: (message: string) => void } | null = null;
type ResponseData = {year?: YearPayload; week?: WeekPayload; month?: MonthPayload; invites?: PendingInvite[]; declines?: DeclineNotice[]; changes?: ChangeNotice[];
  /** The calendar list as the store holds it after a sync — set it, then emit
   *  `sync-finished`, to stand in for collections made or deleted elsewhere. */
  calendars?: Calendar[]};
let responseData: ResponseData = {};

/** What `hide_event` has hidden (2026-12-22), by event id, as the store
 *  would list it. The week reads leave these out, as the backend's window
 *  query does, so an App spec sees the block go and come back. */
type HiddenRow = {
  calendar_id: number; gid: string; title: string | null; start_ms: number; is_all_day: boolean;
  start_date: string | null; repeats: boolean; organizer_email: string | null; calendar: string;
};
const hiddenRows = new Map<number, HiddenRow>();
let failHideOnce: string | null = null;

/** `events` without the hidden ones, and `placed` (indices into `events`)
 *  renumbered to match: dropping a block without its placement would point
 *  the grid at its neighbour. */
function keepShown<T extends { idx: number }>(events: UiEvent[], placed: T[]): [UiEvent[], T[]] {
  const at = new Map<number, number>();
  const kept: UiEvent[] = [];
  events.forEach((e, i) => { if (!hiddenRows.has(e.id)) { at.set(i, kept.length); kept.push(e); } });
  return [kept, placed.filter((p) => at.has(p.idx)).map((p) => ({ ...p, idx: at.get(p.idx)! }))];
}
function withoutHidden(w: WeekPayload): WeekPayload {
  if (hiddenRows.size === 0) return w;
  const [all_day_events, all_day] = keepShown(w.all_day_events, w.all_day);
  return {
    ...w,
    all_day_events,
    all_day,
    days: w.days.map((d) => { const [events, placed] = keepShown(d.events, d.placed); return { ...d, events, placed }; }),
  };
}
let parkedSettings: (() => void) | null = null;
let holdMenubarOnce: string | null = null;
const parkedMenubar = new Map<string, () => void>();
let holdCalendarOnce: string | null = null;
const parkedCalendar = new Map<string, CalendarDeferred>();

type EventDeferred = { resolve: (d: EventDetail) => void; reject: (e: unknown) => void };
export type EventCmd = 'event_detail' | 'refresh_event' | 'respond_to_event' | 'dismiss_invite';

// Keyed by `${cmd}:${id}`, not just `id`: a spec driving the after-paint
// refresh needs to hold `refresh_event` for an id while `event_detail` for
// that same id answers normally, and a single `id`-only key couldn't tell
// the two commands' holds apart.
function eventCallKey(cmd: EventCmd, id: number): string {
  return `${cmd}:${id}`;
}
const holdEventCallOnce = new Set<string>();
const parkedEventCall = new Map<string, EventDeferred>();
let failEventCallOnce: { key: string; message: string } | null = null;
let fullscreen = false;

/**
 * Resolves once something has subscribed to `event`; throws if none does.
 * Counts polls rather than watching the clock — the specs freeze `Date.now()`.
 */
async function whenListening(event: string, polls = 300): Promise<void> {
  for (let i = 0; i < polls; i++) {
    if (listeners.get(event)?.size) return;
    await new Promise((r) => setTimeout(r, 10));
  }
  throw new Error(`nothing is listening for "${event}"`);
}

let updateCheckAnswer: { version: string; url: string } | null | { error: string } = null;

const harness: Harness = {
  calls: [],
  updateCheckAnswers(answer) {
    updateCheckAnswer = answer;
  },
  isFullscreen() {
    return fullscreen;
  },
  settingValues(key) {
    return harness.calls
      .filter((c) => c.cmd === 'set_setting' && (c.args as any).setting.key === key)
      .map((c) => (c.args as any).setting.value);
  },
  exportAnswers(path) {
    exportAnswer = path;
  },
  pickAnswers(path) {
    pickAnswer = path;
  },
  setOmarchyFont(name) {
    omarchyFont = name;
  },
  async emit(event, payload) {
    if (event === 'preferences-requested') preferencesPending = true;
    if (event === 'quick-add-requested') quickAddPending = true;
    await whenListening(event);
    for (const fn of listeners.get(event) ?? []) fn({ event, id: 0, payload });
  },
  hold(weekStartMs) {
    hold.add(weekStartMs);
  },
  held() {
    return parked.size;
  },
  async release(weekStartMs) {
    parked.get(weekStartMs)?.resolve(structuredClone(responseData.week ?? labelledWeek(weekStartMs)));
    parked.delete(weekStartMs);
    // Let the resolution — and anything it schedules — actually run, so a
    // spec asserting "the stale response did not land" is asserting about a
    // response that has had its chance rather than one still in the queue.
    await new Promise((r) => setTimeout(r, 50));
  },
  failNextWeek(message) {
    failWeekOnce = message;
  },
  failNextHide(message) {
    failHideOnce = message;
  },
  makeRepeating(id) { POPOVER_DETAILS[id] = { ...POPOVER_DETAILS[id], is_recurring: true }; },
  noTaskLists() {
    taskLists = [];
    taskRows = [];
    doneHistory = [];
  },
  seedDoneHistory(n) {
    const midnight = new Date(Date.now()).setHours(0, 0, 0, 0);
    doneHistory = Array.from({ length: n }, (_, i) => ({
      id: 5000 + i, calendarId: 1, summary: `Old chore ${i + 1}`, notes: null, dueMs: null,
      dueAllDay: true, completed: true, status: 'completed', completedMs: midnight - (i + 1) * 86_400_000 + 3_600_000,
      calendar: 'Personal', color: '#5b8def', priority: 0, canWrite: true, repeats: false,
    }));
  },
  failNextCreate(message) {
    failCreateOnce = message;
  },
  failNextOpenLocation(message) {
    failOpenLocationOnce = message;
  },
  patchDetail(id, patch) {
    POPOVER_DETAILS[id] = { ...POPOVER_DETAILS[id]!, ...patch };
  },
  failNextSetting(key, message) {
    failSettingOnce = { key, message };
  },
  failEverySetting(message) {
    failAllSettings = message;
  },
  failNextUpdate(message) {
    failUpdateOnce = message;
  },
  failNextCalendarCall(cmd, message) {
    failCalendarOnce = { cmd, message };
  },
  holdNextCalendarCall(cmd) {
    holdCalendarOnce = cmd;
  },
  async releaseCalendarCall(cmd, value) {
    parkedCalendar.get(cmd)?.resolve(value);
    parkedCalendar.delete(cmd);
    // Same reasoning as `release` above: let the resolution's `.then` chain —
    // `onchange()`, `markBusy(id, false)`, the focus restore — actually run
    // before the spec asserts on it.
    await new Promise((r) => setTimeout(r, 50));
  },
  holdNextSearch() {
    holdSearchOnce = true;
  },
  async releaseSearch() {
    parkedSearch.shift()?.resolve();
    // Let the resolution's own `.then` run before a spec asserts on it, the
    // same reason `release` above waits.
    await new Promise((r) => setTimeout(r, 50));
  },
  holdNextMenubarCall(key) {
    holdMenubarOnce = key;
  },
  async releaseMenubarCall(key) {
    parkedMenubar.get(key)?.();
    parkedMenubar.delete(key);
    // `release`'s reasoning: let the resolution's own `.then` — the note
    // flipping from Applying… to Saved, `menubarBusy` clearing — actually
    // run before the spec asserts on it.
    await new Promise((r) => setTimeout(r, 50));
  },
  holdNextSettings() {
    holdSettingsOnce = true;
  },
  holdNextSync() { holdSyncOnce = true; },
  holdNextWrite(cmd) { holdWriteOnce = cmd; },
  async releaseWrite(answer) {
    parkedWrite?.resolve(answer);
    parkedWrite = null;
    await new Promise((r) => setTimeout(r, 50));
  },
  async rejectWrite(message) {
    parkedWrite?.reject(message);
    parkedWrite = null;
    await new Promise((r) => setTimeout(r, 50));
  },
  async releaseSync() {
    parkedSync?.resolve();
    parkedSync = null;
    await new Promise(r => setTimeout(r, 50));
  },
  async rejectSync(message) {
    parkedSync?.reject(message);
    parkedSync = null;
    await new Promise(r => setTimeout(r, 50));
  },
  setResponseData(data) { responseData = {...responseData, ...data}; },
  async releaseSettings() {
    parkedSettings?.();
    parkedSettings = null;
    // Same reason `release` above waits: let the `.then` that assigns
    // `listMode` actually run before the spec asserts about it.
    await new Promise((r) => setTimeout(r, 50));
  },
  holdNextEventCall(cmd, id) {
    holdEventCallOnce.add(eventCallKey(cmd, id));
  },
  async releaseEventCall(cmd, id, value) {
    const key = eventCallKey(cmd, id);
    parkedEventCall.get(key)?.resolve(value);
    parkedEventCall.delete(key);
    await new Promise((r) => setTimeout(r, 50));
  },
  failNextEventCall(cmd, id, message) {
    failEventCallOnce = { key: eventCallKey(cmd, id), message };
  },
  async rejectEventCall(cmd, id, message) {
    const key = eventCallKey(cmd, id);
    parkedEventCall.get(key)?.reject(message);
    parkedEventCall.delete(key);
    await new Promise((r) => setTimeout(r, 50));
  },
};

/** Checks whether a spec armed a hold or a forced failure for `(cmd, id)`
 *  and, if so, returns the promise to answer with. `null` means neither is
 *  armed — the caller falls through to its own default response. Shared by
 *  `event_detail`/`refresh_event` (via `eventCallResult` below) and
 *  `respond_to_event` (inline in the command switch), which otherwise have
 *  nothing else in common: their "not held" defaults come from entirely
 *  different places. */
function heldOrFailed(cmd: EventCmd, id: number): Promise<EventDetail> | null {
  const key = eventCallKey(cmd, id);
  if (failEventCallOnce?.key === key) {
    const { message } = failEventCallOnce;
    failEventCallOnce = null;
    return Promise.reject(message);
  }
  if (holdEventCallOnce.has(key)) {
    holdEventCallOnce.delete(key);
    return new Promise<EventDetail>((resolve, reject) => {
      parkedEventCall.set(key, { resolve, reject });
    });
  }
  return null;
}

/** Resolves against `POPOVER_DETAILS` unless a spec armed a failure or a
 *  hold for this exact command and id. Both `event_detail` and
 *  `refresh_event` default to the same, unchanged entry — the ordinary
 *  case, where nothing moved since the popover opened. A *different* value
 *  (e.g. `POPOVER_REFRESHED_DETAIL`) only ever reaches a spec through an
 *  explicit `releaseEventCall(cmd, id, thatValue)`, never through this
 *  default path. */
function eventCallResult(cmd: 'event_detail' | 'refresh_event', id: number): Promise<EventDetail> {
  const held = heldOrFailed(cmd, id);
  if (held) return held;
  const d = POPOVER_DETAILS[id];
  if (!d) throw new Error(`no ${cmd} fixture for event id ${id}`);
  return Promise.resolve(d);
}

/** Resolves normally unless a spec armed a failure or a hold for this exact command. */
function calendarResult<T>(cmd: string, ok: T): Promise<T> {
  if (failCalendarOnce?.cmd === cmd) {
    const { message } = failCalendarOnce;
    failCalendarOnce = null;
    return Promise.reject(message);
  }
  if (holdCalendarOnce === cmd) {
    holdCalendarOnce = null;
    return new Promise<T>((resolve, reject) => {
      parkedCalendar.set(cmd, { resolve, reject } as CalendarDeferred);
    });
  }
  return Promise.resolve(ok);
}

/** The value, or a promise parked until `releaseMenubarCall` — the write has
 *  already been applied to the stub's settings either way, exactly as the
 *  backend applies it before poking the widget. */
function heldMenubar<T>(key: string, value: T): T | Promise<T> {
  if (holdMenubarOnce !== key) return value;
  holdMenubarOnce = null;
  return new Promise<T>((resolve) => {
    parkedMenubar.set(key, () => resolve(value));
  });
}

/**
 * Command responses for a named scenario. `default` is a connected account on
 * a working backend; the rest exist to reach a failure the UI has to render.
 */
function statusFor(scenario: string): AppStatus {
  switch (scenario) {
    case 'no-config':
    case 'disconnected':
    // Starts with nobody connected, so `handleSignIn` runs the
    // "Connect Google Calendar" path rather than "Add account" — Task 7's
    // picker opens after either.
    case 'sign-in-adds-account':
      return {
        accounts: [], caldav_reauth: [], needs_reauth: [], update: null, system_tz_change: null, version: '9.9.9', last_sync_ms: null, demo: false,
        overlay_titlebar: false, self_update: false,
      };
    // A newer release, as the daily check would have left it on AppState.
    case 'update-available':
      return {
        accounts: ['me@x.com'], caldav_reauth: [], needs_reauth: [], version: '9.9.9', system_tz_change: null,
        update: { version: '0.2.0', url: 'https://github.com/x3me/omacal/releases/tag/v0.2.0' },
        last_sync_ms: APP_FIVE_MIN_AGO, demo: false, overlay_titlebar: false, self_update: false,
      };
    // A CalDAV install whose iCloud password the server rejected, beside a
    // generic CalDAV account: what the Header's `caldavreauth` props show,
    // and the rows `list_accounts` answers with (`account_rows`), carrying
    // what the Reconnect form fills in.
    case 'caldavreauth':
      return {
        accounts: ['me@icloud.com', 'ana'], caldav_reauth: ['me@icloud.com'], needs_reauth: [], update: null,
        system_tz_change: null, version: '9.9.9', last_sync_ms: APP_FIVE_MIN_AGO, demo: false,
        overlay_titlebar: false, self_update: false,
        account_rows: [
          { id: 1, email: 'me@icloud.com', provider: 'caldav', serverUrl: 'https://caldav.icloud.com/', username: null, needsReconnect: true },
          { id: 2, email: 'ana', provider: 'caldav', serverUrl: 'https://dav.example.com/', username: 'ana-login', needsReconnect: false },
        ],
      } as AppStatus;
    // A connected account the backend has stopped syncing: a dead refresh
    // token, discovered by a sync, waiting on a re-consent.
    case 'needs-reauth':
      return {
        accounts: ['me@x.com'], caldav_reauth: [], needs_reauth: ['me@x.com'], update: null, system_tz_change: null, version: '9.9.9',
        last_sync_ms: APP_FIVE_MIN_AGO, demo: false, overlay_titlebar: false, self_update: false,
      };
    // A macOS window whose controls are drawn over the webview. The default
    // below is the other platform — Omarchy, where they have a strip of their
    // own — which is also what every scenario that predates this one wants,
    // since none of them is about the title bar.
    case 'overlay-titlebar':
      return {
        accounts: ['me@x.com'], caldav_reauth: [], needs_reauth: [], update: null, system_tz_change: null, version: '9.9.9', last_sync_ms: APP_FIVE_MIN_AGO,
        demo: false, overlay_titlebar: true, self_update: false,
      };
    default:
      return {
        accounts: ['me@x.com'], caldav_reauth: [], needs_reauth: [], update: null, system_tz_change: null, version: '9.9.9', last_sync_ms: APP_FIVE_MIN_AGO,
        demo: false, overlay_titlebar: false, self_update: false,
      };
  }
}

/** What `get_calendars` returns for the `sign-in-adds-account` scenario, once
 *  `sign_in` has actually been called — one freshly imported account, all of
 *  it switched on by default, exactly as a real `sign_in` leaves it. */
const SIGNED_IN_CALENDARS: Calendar[] = [
  { id: 1, account_id: 1, account_email: 'new@x.com', summary: 'Personal',
    color_hex: '#5b8def', color_override: null, selected: true, sync_enabled: true, is_primary: true,
    access_role: 'owner', supports_events: true, provider: 'google' },
  // A subscribed holiday calendar really is a `reader`, and this is the one
  // fixture in the suite that stands in for a real `sign_in` import — so it
  // carries the role a real one would rather than a uniformly writable list.
  { id: 2, account_id: 1, account_email: 'new@x.com', summary: 'Holidays',
    color_hex: '#e2a03f', color_override: null, selected: true, sync_enabled: true, is_primary: false,
    access_role: 'reader', supports_events: true, provider: 'google' },
];

function getWeek(scenario: string, weekStartMs: number, dayCount = 7): Promise<WeekPayload> {
  if (failWeekOnce !== null) {
    const message = failWeekOnce;
    failWeekOnce = null;
    return Promise.reject(message);
  }
  if (hold.has(weekStartMs)) {
    hold.delete(weekStartMs);
    return new Promise<WeekPayload>((resolve, reject) => {
      parked.set(weekStartMs, { resolve, reject });
    });
  }
  // The `writable` scenario answers with the same two editable events whatever
  // week is asked for — same shortcut, and the same reasoning, as `getMonth`
  // below: its specs pin literal instants, and none of them needs the payload
  // to match the week it requested.
  if (responseData.week) return Promise.resolve(structuredClone(responseData.week));
  if (scenario === 'writable') return Promise.resolve(appWritableWeek());
  if (scenario === 'keyboard-navigation') {
    return Promise.resolve(keyboardWeek(weekStartMs));
  }
  // `cross-zone` is the one scenario where the week actually asked for is part
  // of the claim: its payload's columns are `Europe/Sofia` midnights, and it
  // only describes what is on screen if the app requested that same Monday.
  // Answering unconditionally would let a browser in the wrong zone — or an
  // `App` that opened on a different week — read this fixture's columns against
  // a header that had moved, with the agreement spec none the wiser. So it
  // refuses rather than substitutes, and the spec asserts the request too.
  if (scenario === 'cross-zone') {
    if (weekStartMs !== XZONE_WEEK_START) {
      return Promise.reject(
        `cross-zone: asked for week ${weekStartMs}, fixture is ${XZONE_WEEK_START}`,
      );
    }
    return Promise.resolve(crossZoneWeek());
  }
  return Promise.resolve(labelledWeek(weekStartMs, dayCount));
}

const DAY_MS = 24 * 3_600_000;

/** The padding the three day-grid fetches carry since 2026-09-03: `pad`
 *  days either side of the window asked for, in the same payload, for the
 *  grid to slide into. **Real days, not empty ones**: the backend's padding
 *  holds real events, and the app reads it as such — a keyboard move into
 *  the next week takes that week's first event straight from the padding —
 *  so an empty stand-in would have the app act on a world the backend never
 *  shows. Each scenario's own builder supplies its neighbours (`build`), by
 *  UTC arithmetic, the specs' zone; a scenario whose builder answers one
 *  fixed week whatever is asked (`null`) is not padded, and the app shows
 *  its seven days whole, exactly as before. */
type PadBuilder = (start: number, days: number) => WeekPayload;

function padBuilder(scenario: string): PadBuilder | null {
  if (scenario === 'writable' || scenario === 'cross-zone') return null;
  if (scenario === 'keyboard-navigation') return (start, n) => sliceWeek(keyboardWeek(start), 0, n);
  return (start, n) => labelledWeek(start, n);
}

function padded(w: WeekPayload, pad: unknown, build: PadBuilder | null): WeekPayload {
  const n = Number(pad ?? 0);
  if (!n || !build || w.days.length === 0) return w;
  const first = w.days[0].start_ms;
  const last = w.days[w.days.length - 1].end_ms;
  return stitched(build(first - n * DAY_MS, n), w, build(last, n));
}

/** Three payloads laid end to end as `assemble_days` would have assembled
 *  the span: lanes re-columned by where their payload starts and re-indexed
 *  into the joined event list; the middle's overflow, since that is the
 *  window's own. */
function stitched(left: WeekPayload, mid: WeekPayload, right: WeekPayload): WeekPayload {
  const lanes = (w: WeekPayload, colOff: number, idxOff: number) =>
    w.all_day.map((l) => ({
      ...l, start_col: l.start_col + colOff, end_col: l.end_col + colOff, idx: l.idx + idxOff,
    }));
  const midIdx = left.all_day_events.length;
  const rightIdx = midIdx + mid.all_day_events.length;
  return {
    days: [...left.days, ...mid.days, ...right.days],
    all_day: [
      ...lanes(left, 0, 0),
      ...lanes(mid, left.days.length, midIdx),
      ...lanes(right, left.days.length + mid.days.length, rightIdx),
    ],
    all_day_events: [...left.all_day_events, ...mid.all_day_events, ...right.all_day_events],
    overflow: mid.overflow.map((i) => i + midIdx),
  };
}

/** Day view's own `get_day` stub: a one-column `WeekPayload`, echoing back
 *  whatever `dayStartMs` was actually asked for — same reasoning as
 *  `getWeek`'s `labelledWeek` above, just with no events to label. No App
 *  spec needs a populated day, only that the column it renders carries the
 *  date that was actually requested. */
function getDay(dayStartMs: number): WeekPayload {
  return {
    days: [{ start_ms: dayStartMs, end_ms: dayStartMs + DAY_MS, events: [], placed: [] }],
    all_day: [],
    all_day_events: [],
    overflow: [],
  };
}

/** Month view's own `get_month` stub. Unlike `getWeek`/`getDay`, this
 *  deliberately ignores `year`/`month` and always returns the same fixed
 *  grid (`MonthGrid`'s own `busy-day` fixture) — the anchor-survival spec
 *  pins a literal cell (`1_786_320_000_000`, Mon 10 Aug) as the value a
 *  click has to carry through to Day view, and no App spec needs the grid to
 *  actually match the requested month (that's `assemble_month`'s own
 *  Rust-side coverage, and `MonthGrid`'s). */
function getMonth(): MonthPayload {
  // A spec that needs the App's own fixtures in Month sets its grid with
  // `setResponseData({ month })`.
  return structuredClone(responseData.month ?? busyDayMonth());
}

/** Year view's own `get_year` stub: twelve otherwise-empty months, echoing
 *  back whatever year was actually asked for — same reasoning as `getDay`'s
 *  `dayStartMs` above. No App spec needs a populated grid, only that it
 *  carries the year that was actually requested (`YearGrid`'s own `y2026`
 *  fixture already covers the populated case). */
function getYearStub(y: number): YearPayload {
  return {
    year: y,
    months: Array.from({ length: 12 }, (_, i) => ({ month: i + 1, lead_blanks: 0, days: [] })),
  };
}

/**
 * Big Year view's own `get_big_year` stub: fourteen otherwise-empty 28-day
 * rows, echoing back whatever year was actually asked for — same reasoning as
 * `getYearStub` above (`BigYearRibbon`'s own `y2026`/`crossing` fixtures
 * already cover the populated case).
 *
 * The days carry **real** `start_ms` values. They used to be `0` throughout,
 * on the reasoning that no App spec read them; Task 10 made a ribbon day
 * clickable, and a click through a day whose start is `0` opens an event form
 * dated 1 January 1970 — a fixture that would have made the create-from-Big-Year
 * witness assert the epoch and call it a pass. Anchored the way
 * `assemble_big_year` anchors: the Monday on or before 1 January of the year
 * asked for, then 28 days per row.
 */
function getBigYearStub(y: number): BigYearPayload {
  const jan1 = new Date(y, 0, 1);
  // `getDay()` is 0 for Sunday, so Sunday steps back six days, not none.
  const back = (jan1.getDay() + 6) % 7;
  const ribbonStart = new Date(y, 0, 1 - back).getTime();
  return {
    year: y,
    // The stub answers with the backend's `GRID_LANE_CAP`; the components
    // read it rather than a constant of their own.
    lane_cap: 3,
    rows: Array.from({ length: 14 }, (_, r) => ({
      days: Array.from({ length: 28 }, (_, c) => ({
        start_ms: ribbonStart + (r * 28 + c) * DAY_MS,
        in_year: true,
        unsynced: false,
      })),
      pills: [],
      pill_events: [],
      overflow: [],
    })),
  };
}

/**
 * The stub's stand-in for the `settings` table, **and it outlives a reload**.
 *
 * That is the whole reason it is not a plain object. The filmstrip toggle is a
 * stored preference (filmstrip spec §4), and the only way to tell a stored
 * preference from a session variable is to end the session: press the key,
 * reload, and see whether it is still on. A stub rebuilt from literals on every
 * page load answers "no" to that question regardless of what the app did, so
 * the spec would fail against a correct implementation — and a stub that
 * *seeded* the value instead would pass against one that never wrote anything.
 *
 * `sessionStorage`, not `localStorage`: Playwright gives each test its own
 * browser context, so both are already isolated per test, but sessionStorage is
 * scoped to the tab and cannot outlive one even by accident. Every value below
 * is the same default `read_settings` reports for an absent row — five minutes
 * and a one-minute floor are `sync_loop`'s own `DEFAULT_INTERVAL_MS` and
 * `MIN_INTERVAL_MS`; reminders are on; the calendar is a grid.
 */
type StubSettings = {
  syncIntervalMs: number;
  notificationsEnabled: boolean;
  taskNotificationsEnabled: boolean;
  keepRemindersOnScreen: boolean;
  minSyncIntervalMs: number;
  historySpan: HistorySpan;
  listMode: boolean;
  combineIdenticalEvents: boolean;
  showDeclinedEvents: boolean;
  calendarGroups: { name: string; calendarIds: number[] }[];
  showDate: boolean;
  trayIconWhite: boolean;
  menubarDayView?: boolean;
  menubarLabel?: boolean;
  menubarJoinMinutes?: number;
  menubarEarlier?: 'folded' | 'off';
  menubarTomorrow?: boolean;
  menubarDaysAhead?: number;
  menubarLabelHours?: number;
  quietTitles?: string[];
  quietMatch?: 'exact' | 'contains';
  quietMenubar?: boolean;
  quietReminders?: boolean;
  hourHeight: number;
  tasksWidth: number;
  fallbackReminderMinutes: number[];
  defaultCalendarId: number | null;
  defaultEventDurationMinutes: number;
  interfaceScalePercent: number;
  backgroundTransparency: number;
  inactiveBackgroundTransparency: number;
  eventTransparency: number;
  eventCornerStyle: EventCornerStyle;
  transparentWindow: boolean;
  timeFormat: TimeFormat;
  dateFormat: import('../../src/lib/datefmt').DateFormat;
  desktop: 'macos' | 'omarchy' | 'linux';
  defaultView: View;
  defaultViewFollowsLast: boolean;
  lastView: View;
  taskSort: TaskSort;
  menubarDateFormat: import('../../src/lib/settings').AppSettings['menubarDateFormat'];
  menubarDateCustom: string;
  menubarLabelFormat: string;
  weekStart: WeekStartDay;
  weekStartsToday: boolean;
  showWeekNumbers: boolean;
  weekViewDays: WeekViewDays;
  visibleStartHour: number;
  visibleEndHour: number;
  visibleHoursFit: boolean;
  hideWeekends: boolean;
  displayTimezone: string | null;
  /** What the backend names the zone the process runs in. `null` derives it
   *  the way the real one does — the display zone when one is set, the
   *  runtime's otherwise — and a spec sets it outright to reproduce a
   *  webview whose ICU disagrees with the database (#140). */
  effectiveTimezone: string | null;
  secondTimezone: string | null;
  weatherEnabled: boolean;
  weatherLocation: string | null;
  photonPlaces: boolean;
  updateCheck: boolean;
  temperatureUnit: TemperatureUnit;
  startOnLogin: StartOnLogin;
  startOnLoginAsked: boolean;
  quitOnClose: boolean;
  appearance: Appearance;
  autoLightTheme: Appearance;
  autoDarkTheme: Appearance;
  useOmarchyFont: boolean;
  // `WindowFrame | null` on the wire; the stub is Linux-shaped, so a spec
  // that wants the macOS answer seeds `null` explicitly.
  windowFrame: WindowFrame | null;
  locationClick: 'map-window' | 'map-app' | 'copy';
};

/** The stub's task rows, mutable for the life of the page. */
let taskRows: typeof TASKS = [...TASKS];
/** Done before `list_tasks`' week: reached only through the Done search. */
let doneHistory: typeof TASKS = [...DONE_HISTORY];
/** `tasks::tick_occurrence` (#145): a repeating task stays open a week on,
 *  and the occurrence done is a completed row of its own. False for any
 *  other task, which completes as before. */
function tickOccurrence(id: number): boolean {
  const series = taskRows.find((t) => t.id === id && t.repeats && !t.completed);
  if (!series) return false;
  const copy = {
    ...series, id: 9_000 + taskRows.length, repeats: false,
    completed: true, status: 'completed' as const, completedMs: Date.now(),
  };
  taskRows = [...taskRows.map((t) => (t === series ? { ...t, dueMs: t.dueMs! + 7 * 86_400_000 } : t)), copy];
  return true;
}
/** The stub's task lists. Mutable because an install can now make one
 *  (`create_local_task_list`), and `__harness.noTaskLists()` starts with
 *  none — the Google-only install the button exists for. */
let taskLists: typeof TASK_LISTS = [...TASK_LISTS];

const SETTINGS_KEY = 'omacal-stub-settings';

/** What `list_timezones` answers and `set_second_timezone` validates
 *  against — one list, so the stub cannot offer a zone it then refuses. */
const STUB_TIMEZONES = ['Asia/Kolkata', 'Europe/Kyiv', 'Europe/Sofia', 'UTC'];

const DEFAULT_SETTINGS: StubSettings = {
  syncIntervalMs: 5 * 60_000,
  notificationsEnabled: true,
  taskNotificationsEnabled: true,
  keepRemindersOnScreen: false,
  minSyncIntervalMs: 60_000,
  // Two years: the fresh-install default. Six months is what an install
  // already in use keeps, written by the migration rather than read here.
  historySpan: 24,
  // The backend's own shipped default (fallback spec §3).
  fallbackReminderMinutes: [60, 10],
  defaultCalendarId: null,
  defaultEventDurationMinutes: 60,
  interfaceScalePercent: 100,
  // The app now owns the old 4% Omarchy baseline so the ranges are absolute:
  // The stub is Linux off Omarchy: opaque until told otherwise, with a
  // window that can be seen through. A spec telling the Omarchy story seeds
  // 4; one wanting the macOS answer seeds `transparentWindow: false`.
  backgroundTransparency: 0,
  inactiveBackgroundTransparency: 0,
  eventTransparency: 0,
  eventCornerStyle: 'rounded',
  transparentWindow: true,
  listMode: false,
  combineIdenticalEvents: false,
  showDeclinedEvents: false,
  calendarGroups: [],
  // The mark, which is what the tray has always worn.
  showDate: false,
  trayIconWhite: false,
  // The grid's own 70, so every column golden holds.
  hourHeight: 70,
  tasksWidth: 288,
  // The clock the app has always drawn, so every existing spec and every
  // committed screenshot golden goes on describing the same pixels.
  timeFormat: '24h',
  dateFormat: 'locale',
  desktop: 'linux',
  // The view every existing install already opens on, so every App spec
  // that predates this setting keeps describing the same screen.
  defaultView: 'week',
  // Off until chosen — a fixed default, not "wherever I left off".
  defaultViewFollowsLast: false,
  // Nothing recorded yet reads as the same view the fixed default does.
  lastView: 'week',
  // The order the pane has always used, until chosen.
  taskSort: 'date',
  menubarDateFormat: 'general',
  menubarDateCustom: '%-d',
  menubarLabelFormat: '{title} @ {time}  {countdown}',
  // The glance defaults, so every existing popup spec keeps its shape.
  menubarEarlier: 'folded',
  menubarTomorrow: true,
  menubarDaysAhead: 0,
  menubarLabelHours: 24,
  // #216: nothing listed, both switches on, as `read_settings` reads a fresh store.
  quietTitles: [],
  quietMatch: 'exact',
  quietMenubar: true,
  quietReminders: true,
  // The week omacal has always drawn, so every golden holds.
  weekStart: 'monday',
  weekStartsToday: false,
  showWeekNumbers: false,
  weekViewDays: 7,
  visibleStartHour: 0,
  visibleEndHour: 24,
  visibleHoursFit: false,
  hideWeekends: false,
  displayTimezone: null,
  effectiveTimezone: null,
  // Off, the backend's fresh-install default — and what keeps every
  // committed gutter golden describing a 44px ruler with one clock.
  secondTimezone: null,
  // The backend's default: on unless somebody turned it off.
  weatherEnabled: true,
  weatherLocation: null,
  // Off until asked: typed locations do not leave the machine on a
  // fresh install, and Photon's public server asks for light use.
  photonPlaces: false,
  updateCheck: true,
  // The backend's default: Celsius, so no installed copy changes under its user.
  temperatureUnit: 'celsius',
  // The backend's default too, and for a reason the stub has to reproduce
  // rather than merely copy: every install that predates the setting has the
  // launch entry, so absent must land on `open` or the upgrade changes what
  // the machine does at the next login.
  startOnLogin: 'open',
  // Answered, so the first-run card stays out of every spec that predates it;
  // the card's own specs seed `false`.
  startOnLoginAsked: true,
  // The backend's default: closing hides the window, because a reminder can
  // only fire while the process is alive.
  quitOnClose: false,
  // The backend's default: whatever the desktop says, which off Omarchy is
  // the dark fallback — the behaviour every install already has.
  appearance: 'auto',
  // The backend's defaults: Auto wears Daylight and Daylight Dark.
  autoLightTheme: 'daylight',
  autoDarkTheme: 'daylight-dark',
  // The backend's default (#179): off, so every spec and golden keeps the
  // stack the app has always drawn.
  useOmarchyFont: false,
  // The backend's default, Linux-shaped: the row exists (macOS reports none)
  // and follows the desktop.
  windowFrame: 'auto',
  // The backend's default off Omarchy, which the stub's desktop is: the
  // default map. A spec on Omarchy seeds the map window with the desktop.
  locationClick: 'map-app',
};

/** The backend resolves `effective_timezone` before any settings object
 *  leaves it, and **every** command that answers with settings carries it —
 *  not just `get_settings`. Resolving here rather than on the way out is
 *  what makes that true of the ~20 setters too, each of which returns the
 *  stored object directly. A spec that stored a name keeps it; otherwise it
 *  is the display zone, or the runtime's.
 *
 *  It does not follow a later `set_display_timezone`, and the real one does
 *  not either: the zone a process runs in is fixed until it restarts. */
function resolveZone(s: StubSettings): StubSettings {
  return {
    ...s,
    effectiveTimezone: s.effectiveTimezone
      ?? s.displayTimezone
      ?? Intl.DateTimeFormat().resolvedOptions().timeZone,
  };
}

function loadSettings(): StubSettings {
  try {
    const raw = sessionStorage.getItem(SETTINGS_KEY);
    return resolveZone(raw ? { ...DEFAULT_SETTINGS, ...JSON.parse(raw) } : { ...DEFAULT_SETTINGS });
  } catch {
    // A storage that refuses to answer leaves the defaults, exactly as an
    // absent row does. Never a throw: this runs during the stub's own install.
    return resolveZone({ ...DEFAULT_SETTINGS });
  }
}

function saveSettings(s: StubSettings): StubSettings {
  try {
    sessionStorage.setItem(SETTINGS_KEY, JSON.stringify(s));
  } catch {
    // Nothing to do about it here; the in-memory copy still answers this
    // session, which is what every non-reloading spec reads.
  }
  return s;
}

/** Installs the stub. Call before mounting anything that talks to Tauri. */
/**
 * What `search` answers from, filtered by the query.
 *
 * Both sides of the app's frozen clock (`APP_NOW`, Mon 29 Jan 2024) on
 * purpose: with everything in the future, nearest-first and soonest-first are
 * the same order and the ordering assertion would say nothing. The Rust side
 * owns the real ordering; this exists so the overlay can be driven.
 */
const SEARCHABLE: Hit[] = [
  {
    eventId: APP_SERIES_ID, title: 'Standup',
    startMs: APP_SERIES_OCCURRENCE, endMs: APP_SERIES_OCCURRENCE + 30 * 60_000, allDayDate: null, location: null,
  },
  {
    eventId: APP_ONE_OFF_ID, title: 'Board prep',
    startMs: APP_ONE_OFF_START, endMs: APP_ONE_OFF_START + 60 * 60_000, allDayDate: null, location: null,
  },
  {
    eventId: APP_GUESTS_ID, title: 'Standup review',
    startMs: APP_NOW - 48 * 3_600_000, endMs: APP_NOW - 47 * 3_600_000, allDayDate: null, location: null,
  },
  // **A different month from the one the app opens on**, which is what makes
  // "the calendar moves to that date" witnessable at all: every other entry
  // here sits in the same January the anchor already starts in, so choosing
  // one moves nothing and a version that never moved would pass.
  {
    eventId: APP_SOLO_SERIES_ID, title: 'Dentist',
    startMs: APP_NOW + 45 * 24 * 3_600_000, endMs: APP_NOW + 45 * 24 * 3_600_000 + 3_600_000, allDayDate: null, location: null,
  },
  // An all-day event on an Auckland calendar: its 14 February is 13 February
  // 11:00 UTC, and the suite runs in UTC, so a result dated from `startMs`
  // reads the 13th. `allDayDate` is the backend's own reading of the day.
  {
    // Its own id: a query matching it and Dentist ("e") would otherwise
    // hand the overlay's keyed list two equal keys.
    eventId: 9_901, title: 'Valentines dinner',
    startMs: Date.UTC(2024, 1, 13, 11), endMs: Date.UTC(2024, 1, 14, 11), allDayDate: '2024-02-14', location: null,
  },
  // New Year's Day on a Sofia calendar: its midnight is 22:00 UTC on 31
  // December, the year before, so a year read off `startMs` in UTC is 2024.
  {
    eventId: 9_902, title: 'New Year party',
    startMs: Date.UTC(2024, 11, 31, 22), endMs: Date.UTC(2025, 0, 1, 22), allDayDate: '2025-01-01', location: null,
  },
  // One event at a place, and one with the place's name in its title and no
  // location at all: a search that looked in both would return the pair.
  {
    eventId: 9_903, title: 'Offsite',
    startMs: APP_NOW + 72 * 3_600_000, endMs: APP_NOW + 73 * 3_600_000, allDayDate: null,
    location: 'Harbour Hall\n12 Quay St',
  },
  {
    eventId: 9_904, title: 'Harbour cleanup',
    startMs: APP_NOW + 96 * 3_600_000, endMs: APP_NOW + 97 * 3_600_000, allDayDate: null,
    location: null,
  },
];

export function installTauriStub(scenario: string): Harness {
  quickAddPending = scenario === 'launched-with-quick-add';
  preferencesPending = scenario === 'launched-with-preferences';
  fullscreen = false;
  // The default week, with a task due at an hour beside its one meeting.
  if (scenario === 'timed-task') taskRows = [...TASKS, TIMED_TASK];
  if (scenario === 'many-tasks') taskRows = [...TASKS, ...MANY_OVERDUE];
  if (scenario === 'repeating-task') taskRows = [...TASKS, REPEATING_TASK];
  if (scenario === 'task-visibility') taskRows = [...VISIBILITY_TASKS];
  // Task lists from a CalDAV server that publishes no colour: `color_hex`
  // null on the calendar, the list and every task.
  if (scenario === 'uncoloured-lists') {
    taskLists = TASK_LISTS.map((l) => ({ ...l, color: null }));
    taskRows = TASKS.map((t) => ({ ...t, color: null }));
  }
  // Reassigned by `sign_in` for the `sign-in-adds-account` scenario: a real
  // `sign_in` leaves the account durably connected, so the next `get_status`
  // must reflect it too, not just `get_calendars`.
  let status = statusFor(scenario);
  let signedIn = false;
  /** The `task-visibility` scenario's calendars, whose `selected` flags
   *  `set_calendar_selected` moves, so that `list_tasks` can answer as the
   *  backend does. */
  const visibilityCalendars: Calendar[] = structuredClone(APP_WRITE_CALENDARS);
  /** The `calendar-groups` scenario's list, whose `selected` flags the two
   *  commands above move. Ends with a local task list (`sync_enabled` off, its
   *  checkbox disabled), which a group must neither capture nor hide. */
  const GROUP_LOCAL_LIST_ID = 40;
  const groupCalendars: Calendar[] = structuredClone([
    ...APP_WRITE_CALENDARS,
    { ...APP_WRITE_CALENDARS[1], id: GROUP_LOCAL_LIST_ID, summary: 'Chores', provider: 'local',
      sync_enabled: false, selected: true },
  ]);
  let cancelPendingSignIn: ((reason: string) => void) | undefined;
  /** Zoom is a separate OAuth connection. The writable app scenario and the
   * dedicated form fixture model it connected; every other fixture can drive
   * the Settings connect button from a configured-but-disconnected state. */
  let zoom = {
    configured: true,
    connected: scenario === 'writable' || scenario === 'create-zoom',
  };
  /** Whether `take_open_date` has answered — the real command clears on
   *  read, and a stub that kept answering would hide a remount replaying
   *  the date, which is exactly the defect `take` semantics exist to stop. */
  let openDateTaken = false;
  /** The settings modal's preferences, per page. Mutable for the reason the
   *  `get_settings` case gives: a stub answering the same thing forever cannot
   *  tell a saved setting from an ignored one. Five minutes and a one-minute
   *  floor are `sync_loop`'s own `DEFAULT_INTERVAL_MS`/`MIN_INTERVAL_MS`. */
  let settings = loadSettings();

  // Canned answers a page can arrive with, keyed by command — set before the
  // app mounts (`page.addInitScript`), since the app reads on mount. Used by
  // `ui/showcase` to render the website's screenshots from payloads the real
  // backend produced; no spec sets it.
  const canned: Record<string, unknown> = (window as any).__canned ?? {};

  const invoke = async (cmd: string, args: Record<string, any> = {}): Promise<unknown> => {
    harness.calls.push({ cmd, args });
    if (cmd in canned) return structuredClone(canned[cmd]);
    switch (cmd) {
      case 'plugin:event|listen': {
        const fn = callbacks.get(args.handler);
        if (!fn) throw new Error(`listen with an unknown handler ${args.handler}`);
        const set = listeners.get(args.event) ?? new Set();
        set.add(fn);
        listeners.set(args.event, set);
        return args.handler; // the real one returns an event id; the id works
      }
      case 'plugin:event|unlisten': {
        const fn = callbacks.get(args.eventId);
        if (fn) listeners.get(args.event)?.delete(fn);
        return null;
      }
      case 'get_palette':
        return PALETTE;
      // `font::current`, played: the font only while the setting is on and
      // the desktop is Omarchy, and nothing otherwise.
      case 'get_omarchy_font':
        return settings.useOmarchyFont && settings.desktop === 'omarchy' ? omarchyFont : null;
      // The theme picker's cards (`STUB_PREVIEWS`).
      case 'appearance_previews':
        return STUB_PREVIEWS.map(([appearance, palette]) => ({ appearance, palette }));
      // Recorded in `calls` like everything else; the real one opens a
      // browser, which a test can only assert was *asked for*.
      case 'open_latest_release':
        return null;
      // Same posture as `open_latest_release`: the real command replaces the
      // AppImage and restarts, which a test can only assert was *asked for*.
      case 'install_update':
        return null;
      // The browser-open again, one more remove: the backend resolves the
      // URL from its own store by id and spawns sanitized. The test's fact
      // is the call and its id, in `harness.calls`.
      case 'open_conference':
      case 'open_link':
        return null;
      case 'open_location': {
        if (failOpenLocationOnce !== null) {
          const m = failOpenLocationOnce;
          failOpenLocationOnce = null;
          throw new Error(m);
        }
        return null;
      }
      // The export's file chooser is the platform's, so a spec can only ever
      // assert the call and what the popover does with the answer. Both
      // answers matter and both are reachable: a path, and the `null` a
      // dismissed chooser returns — a title carrying `cancel` picks the
      // second, so the "says nothing for a cancel" rule has a way to fail.
      case 'export_event':
        return exportAnswer;
      // Not Google's encoding, which `omacal_google::link` owns and tests: a
      // link that spells out what it was asked for, so a spec can see the
      // occurrence the card asked about.
      case 'event_link': {
        if (eventLinkError !== null) throw new Error(eventLinkError);
        const { id, startMs } = args as { id: number; startMs: number };
        return `https://www.google.com/calendar/event?eid=test-${id}-${startMs}`;
      }
      // A browser opened, like `open_link`: a spec asserts it was asked for,
      // and for which occurrence.
      case 'open_event_link':
        if (eventLinkError !== null) throw new Error(eventLinkError);
        return null;
      case 'pick_ics_file':
        return pickAnswer;
      case 'get_status':
        return status;
      case 'zoom_status':
        return { ...zoom };
      case 'connect_zoom':
        zoom = { configured: true, connected: true };
        return { ...zoom };
      case 'disconnect_zoom':
        zoom = { ...zoom, connected: false };
        return { ...zoom };
      // The date a dated fresh launch parked on the backend. One scenario
      // carries one; everything else launched bare.
      case 'take_preferences': {
        const requested = preferencesPending; preferencesPending = false; return requested;
      }
      case 'take_quick_add': {
        const requested = quickAddPending;
        quickAddPending = false;
        return requested;
      }
      case 'take_open_date': {
        if (scenario === 'launched-with-date' && !openDateTaken) {
          openDateTaken = true;
          return '2024-03-14';
        }
        return null;
      }
      case 'list_accounts': {
        // The richer per-account shape the Accounts tab fetches: a scenario's
        // own rows when it gives them (CalDAV accounts, with what Reconnect
        // fills in), otherwise the same emails its status carries, as Google
        // accounts.
        const rows = (status as { account_rows?: unknown[] }).account_rows;
        if (rows) return rows;
        return (status as { accounts: string[] }).accounts.map((email, i) => ({
          id: i + 1, email, provider: 'google',
        }));
      }
      case 'sign_out':
        // Signing out the only fixture account leaves none.
        return [];
      // The Accounts tab's CalDAV connect. The real command resolves to the
      // account's display name, so echoing the identifier back is enough —
      // the fact a test wants is that the submit reached the backend at all,
      // and with what, in `harness.calls`.
      case 'connect_caldav':
        return args.email;
      case 'subscribe_webcal':
        // The real one answers with the calendar id the feed syncs into, and
        // refuses a URL that is not one before anything is written — the
        // refusal the form shows is the backend's, so the stub raises the
        // same sentence rather than inventing a shape of its own.
        if (!/^(webcal|webcals|https?):\/\/\S+/i.test(String(args.url ?? '').trim())) {
          return Promise.reject(
            'That is not a calendar address. It should look like https://example.com/calendar.ics',
          );
        }
        return 91;
      case 'get_week':
        return getWeek(scenario, args.weekStartMs).then(withoutHidden).then((w) => padded(w, args.pad, padBuilder(scenario)));
      case 'get_range':
        return getWeek(scenario, args.dayStartMs, args.dayCount).then(withoutHidden)
          .then((w) => padded(w, args.pad, padBuilder(scenario)));
      case 'get_day':
        return padded(getDay(args.dayStartMs), args.pad, (start, n) => ({
          days: Array.from({ length: n }, (_, i) => getDay(start + i * DAY_MS).days[0]),
          all_day: [], all_day_events: [], overflow: [],
        }));
      case 'get_month':
        return getMonth();
      case 'get_year':
        return structuredClone(responseData.year ?? getYearStub(args.year));
      case 'get_big_year':
        return getBigYearStub(args.year);
      // App's own effect fetches calendars alongside status on mount. None of
      // the App specs exercise the popover, and Header only renders it once
      // `calendars.length > 0`, so an empty list keeps every existing
      // assertion undisturbed. CalendarPopover specs never take this path —
      // they mount the component directly with fixture props instead.
      case 'get_calendars':
        if (responseData.calendars) return structuredClone(responseData.calendars);
        // `cross-zone` needs a writable list for the same reason `writable`
        // does: without one the form's calendar select has nothing to seed
        // from and Save refuses, so the edit half of its agreement spec could
        // never run.
        if (scenario === 'writable' || scenario === 'cross-zone') return APP_WRITE_CALENDARS;
        // Stateful, so a spec can hide a calendar and see what is drawn after.
        if (scenario === 'task-visibility') return structuredClone(visibilityCalendars);
        if (scenario === 'uncoloured-lists') {
          return [
            { ...APP_WRITE_CALENDARS[2], id: 1, summary: 'Personal', provider: 'caldav', color_hex: null },
            { ...APP_WRITE_CALENDARS[2], id: 2, summary: 'Work', provider: 'caldav', color_hex: null,
              is_primary: false },
          ] as Calendar[];
        }
        // Stateful, so a spec can watch a group switch change what is shown.
        if (scenario === 'calendar-groups') return structuredClone(groupCalendars);
        return scenario === 'sign-in-adds-account' && signedIn
          ? SIGNED_IN_CALENDARS
          : ([] as Calendar[]);
      // The settings modal's three. Held in one mutable object rather than
      // returned as constants, because half of what its specs assert is that a
      // value **came back changed** — a stub answering the same thing forever
      // cannot tell a saved setting from an ignored one.
      // Search. Results come from the scenario's own events so a spec can
      // assert on titles it seeded, and the *query* is honoured here rather
      // than in the app — a stub that answered the same list for every query
      // could not tell a superseded response from a current one.
      case 'search': {
        // `omacal_core::search::parse`: a prefix names the field.
        const [, prefix, rest] = /^(title:|location:)?(.*)$/s
          .exec(String(args.query ?? '').trim().toLowerCase())!;
        const field = prefix === 'location:' ? 'location' as const : 'title' as const;
        const q = rest.trim();
        const events = q === ''
          ? []
          : SEARCHABLE.filter((h) => h[field]?.toLowerCase().includes(q));
        // Open tasks only, title only, and none for a place — the backend's
        // own rules, so an overlay spec drives the real contract and not a
        // looser stub.
        const tasks = q === '' || field === 'location'
          ? []
          : taskRows
              .filter((t) => !t.completed && t.summary.toLowerCase().includes(q))
              .map((t) => ({
                id: t.id, summary: t.summary, notes: t.notes,
                due: t.dueMs === null ? null : new Date(t.dueMs).toISOString(),
                dueMs: t.dueMs, dueAllDay: t.dueAllDay,
                overdue: false, completed: t.completed,
                list: t.calendar, listId: t.calendarId, canWrite: t.canWrite, repeats: t.repeats,
              }));
        const results = { field, term: q, events, tasks };
        if (holdSearchOnce) {
          holdSearchOnce = false;
          return new Promise((resolve) => {
            parkedSearch.push({ query: q, resolve: () => resolve(results) });
          });
        }
        return results;
      }
      case 'get_settings': {
        // `__holdSettings` as well as the harness flag, because the one read
        // worth holding is the one `App` issues **on mount** — before
        // `window.__harness` exists for a spec to call `holdNextSettings` on.
        // A spec arms it through `page.addInitScript`, which runs before the
        // harness module does.
        const held = holdSettingsOnce || (window as any).__holdSettings === true;
        if (held) {
          holdSettingsOnce = false;
          (window as any).__holdSettings = false;
          // **Snapshotted at the park, not read again at the release**, and
          // that is what makes the race reproducible: a slow read answers the
          // question it was asked, which describes the world before whatever
          // the user has done since. Resolving with the current object instead
          // would answer with the value the keystroke had already written, and
          // a missing supersession guard would look correct.
          const asOfTheQuestion = { ...settings };
          return new Promise((resolve) => {
            parkedSettings = () => resolve(asOfTheQuestion);
          });
        }
        return { ...settings };
      }
      // A short list, not the real ~600: the spec's premise is that choosing
      // one and applying sends it, not that jiff's database is complete.
      case 'list_timezones':
        return [...STUB_TIMEZONES];
      case 'set_display_timezone':
        settings = saveSettings({ ...settings, displayTimezone: (args.tz as string | null) ?? null });
        // The real command restarts the app after replying; the stub only
        // replies, which is exactly what lets a spec see the "Restarting…"
        // state the window would otherwise take with it.
        return null;
      // Empty on purpose: App-level scenarios stay weatherless, so no
      // existing spec or screenshot grows a sky it never asked for. The
      // rendering itself is proven component-side, where the fixture hands
      // the map in as a prop — except the `weather` scenario, which needs a
      // real forecast for the day header's own live-repaint spec to have
      // something to convert.
      case 'get_weather': {
        if (scenario !== 'weather') return { days: [], place: null };
        // A spec asking for an old forecast gets the same report with its
        // fetch stamp pushed back — the one field staleness turns on.
        const stale = JSON.parse(sessionStorage.getItem('omacal-stub-weather') ?? '{}').staleFetch;
        return stale
          ? { ...APP_WEATHER, fetched_at: (APP_WEATHER.fetched_at ?? Date.now()) - 3 * 24 * 3600_000 }
          : APP_WEATHER;
      }
      // The geocoder, played: one name it cannot find, and every other name
      // resolved to itself with a capital, as Open-Meteo answers.
      case 'set_weather_location': {
        const name = ((args.name as string | null) ?? '').trim();
        if (name.toLowerCase() === 'nowhereville') {
          throw new Error(`No place called “${name}” was found. Try the city's name in English.`);
        }
        const resolved = name ? name[0].toUpperCase() + name.slice(1) : null;
        settings = saveSettings({ ...settings, weatherLocation: resolved });
        return { ...settings };
      }
      case 'open_date_format_guide': return null;
      case 'open_notification_settings': return null;
      case 'toggle_fullscreen':
        fullscreen = !fullscreen;
        return fullscreen;
      // The backend resolves the address; the stub only records which was asked for.
      case 'open_project_link': return null;
      case 'check_for_update':
        if (updateCheckAnswer && 'error' in updateCheckAnswer) throw updateCheckAnswer.error;
        return updateCheckAnswer;
      // `settings::set_setting`, played: one case, keyed as the backend's
      // `Setting` enum is. The refusals are the backend's own, mirrored so a
      // spec can watch the form surface them — a stub that accepted anything
      // would let a form which forgot its own guard pass every spec.
      case 'set_setting': {
        const { key, value } = args.setting as { key: string; value: any };
        if (failAllSettings !== null) throw new Error(failAllSettings);
        if (failSettingOnce?.key === key) {
          const { message } = failSettingOnce;
          failSettingOnce = null;
          throw new Error(message);
        }
        switch (key) {
          case 'historySpan':
            if (![6, 24, 60, 0].includes(value)) {
              throw new Error('Choose 6 months, 2 years, 5 years, or everything.');
            }
            break;
          case 'syncIntervalMs':
            if ((value as number) < settings.minSyncIntervalMs) {
              throw new Error(
                "omacal will not sync more often than once a minute — Google's quota is finite " +
                'and a desktop app has no business polling faster than that',
              );
            }
            break;
          case 'secondTimezone':
            // Mirrored against the stub's short list; the real validator
            // asks jiff the same question of the same name.
            if (value !== null && !STUB_TIMEZONES.includes(value)) {
              throw new Error(`omacal does not know the time zone "${value}"`);
            }
            break;
          case 'interfaceScalePercent':
            // The range, and the stored value the snapshot then carries. The
            // zoom itself is the backend's.
            if (value < 75 || value > 200) throw new Error('the interface scale must be between 75 and 200 percent');
            break;
          case 'fallbackReminderMinutes':
            // 5 rows, four weeks, nothing negative.
            if (value.length > 5) throw new Error('an event can carry at most 5 reminders');
            if (value.some((m: number) => m < 0 || m > 40_320)) {
              throw new Error('a reminder must be 0 to 40320 minutes (four weeks) ahead');
            }
            break;
          case 'appearancePreferences': {
            const { backgroundTransparency: bg, eventTransparency: ev, eventCornerStyle } = value;
            const inactive = value.inactiveBackgroundTransparency ?? bg;
            if (!Number.isFinite(bg) || bg < 0 || bg > 50 || !Number.isFinite(inactive) || inactive < 0
                || inactive > 50 || ev < 0 || ev > 25) {
              throw new Error('background transparency must be between 0 and 50 percent; event transparency between 0 and 25 percent');
            }
            settings = saveSettings({ ...settings, backgroundTransparency: bg,
              inactiveBackgroundTransparency: inactive, eventTransparency: ev, eventCornerStyle });
            return { ...settings };
          }
          // The grouped keys land in the fields they are grouped from.
          case 'menubarPreferences':
            settings = saveSettings({ ...settings, menubarDayView: value.dayView,
              menubarLabel: value.label, menubarJoinMinutes: value.joinMinutes, menubarLabelHours: value.labelHours });
            return heldMenubar(key, { ...settings });
          case 'menubarSections':
            settings = saveSettings({ ...settings, menubarEarlier: value.earlier,
              menubarTomorrow: value.tomorrow, menubarDaysAhead: value.daysAhead });
            return heldMenubar(key, { ...settings });
          case 'quietEvents': {
            // `settings::store`'s refusals, in its words.
            const titles = value.titles as string[];
            if (titles.length > 50) throw new Error('Keep to 50 quiet titles or fewer.');
            if (titles.some((t) => t.trim() === '')) throw new Error('A quiet title cannot be blank.');
            if (titles.some((t) => [...t].length > 200)) {
              throw new Error('Keep each quiet title to 200 characters or fewer.');
            }
            settings = saveSettings({ ...settings, quietTitles: titles, quietMatch: value.match,
              quietMenubar: value.menubar, quietReminders: value.reminders });
            return { ...settings };
          }
          // `settings::format_menu_label`'s placeholder refusals, in its words.
          case 'menubarLabelFormat': {
            const known = ['title', 'time', 'end_time', 'countdown', 'calendar'];
            for (const [, inner, close] of (value as string).matchAll(/\{([^}]*)(\}|$)/g)) {
              if (close !== '}') throw new Error('Close each placeholder with }.');
              if (!known.includes(inner)) throw new Error('Use {title}, {time}, {end_time}, {countdown}, or {calendar}.');
            }
            settings = saveSettings({ ...settings, menubarLabelFormat: value });
            return heldMenubar(key, { ...settings });
          }
          case 'menubarDateFormat':
            settings = saveSettings({ ...settings, menubarDateFormat: value.format, menubarDateCustom: value.custom });
            return { ...settings };
          case 'visibleHours':
            settings = saveSettings({ ...settings, visibleStartHour: value.start, visibleEndHour: value.end });
            return { ...settings };
          // A fixed choice leaves its mode, in the same write.
          case 'weekStart':
            settings = saveSettings({ ...settings, weekStart: value, weekStartsToday: false });
            return { ...settings };
          case 'defaultView':
            settings = saveSettings({ ...settings, defaultView: value, defaultViewFollowsLast: false });
            return { ...settings };
          // `Appearance::suits`, mirrored on the stub's own previews: a theme
          // of the other side is refused, as the backend refuses it.
          case 'autoLightTheme':
          case 'autoDarkTheme': {
            const dark = key === 'autoDarkTheme';
            if (value === 'auto' || STUB_PREVIEWS.find(([a]) => a === value)?.[1].is_dark !== dark) {
              throw new Error(dark ? 'dark mode needs a dark theme' : 'light mode needs a light theme');
            }
            settings = saveSettings({ ...settings, [key]: value });
            return { ...settings };
          }
          // Any answer is an answer: the backend writes the mode and "asked"
          // together, so the first-run card does not come back.
          case 'startOnLogin':
            settings = saveSettings({ ...settings, startOnLogin: value, startOnLoginAsked: true });
            return { ...settings };
        }
        if (!(key in settings)) throw new Error(`the stub has no setting called ${key}`);
        // The backend clamps the hour height and the tasks width; the stub
        // stores what it was told, so a spec reads back exactly the value the
        // app asked to keep.
        settings = saveSettings({ ...settings, [key]: value });
        return heldMenubar(key, { ...settings });
      }
      case 'set_calendar_label':
        return calendarResult(cmd, undefined);
      case 'set_calendar_color':
        return calendarResult(cmd, undefined);
      case 'set_calendar_selected':
        if (scenario === 'task-visibility') {
          const c = visibilityCalendars.find((c) => c.id === args.id);
          if (c) c.selected = Boolean(args.on);
        }
        if (scenario === 'calendar-groups') {
          const c = groupCalendars.find((c) => c.id === args.id);
          if (c) c.selected = Boolean(args.on);
        }
        return calendarResult(cmd, undefined);
      // The bulk apply: exactly these shown, every other hidden.
      case 'set_calendars_shown':
        // Mirrors `set_selected_exactly`: only sync-enabled rows move, and a
        // named id switches on only if it is one. A call told to fail moves
        // nothing, as the real transaction would not.
        if (failCalendarOnce?.cmd !== cmd) {
          for (const c of groupCalendars) if (c.sync_enabled) c.selected = (args.ids as number[]).includes(c.id);
        }
        return calendarResult(cmd, undefined);
      // Mirrors `add_by_address`: afterwards the calendar is in the list,
      // shown and syncing, under the name Google gives a person's calendar
      // (their address), and adding it again finds that row. A call told to
      // fail adds nothing, as a refusal by Google would not.
      case 'add_google_calendar': {
        const address = String(args.address);
        let added = groupCalendars.find((c) => c.account_id === args.accountId && c.provider_summary === address);
        if (failCalendarOnce?.cmd !== cmd) {
          if (!added) {
            added = {
              ...APP_WRITE_CALENDARS[1], id: ADDED_CALENDAR_ID, account_id: Number(args.accountId),
              summary: address, provider_summary: address, access_role: 'freeBusyReader', color_hex: '#9fc6e7',
            };
            groupCalendars.push(added);
          }
          added.selected = true;
          added.sync_enabled = true;
        }
        return calendarResult(cmd, added?.id ?? ADDED_CALENDAR_ID);
      }
      case 'set_calendar_sync':
        return calendarResult(cmd, CALENDAR_SYNC_REMOVED);
      case 'sync_now':
        if (holdSyncOnce) {
          holdSyncOnce = false;
          return new Promise<void>((resolve, reject) => { parkedSync = {resolve, reject}; });
        }
        return 0;
      // The header's invitation tray. Empty by default so every App spec that
      // predates it keeps describing a header without a badge; Header specs
      // that want rows mount the component with fixture props instead.
      case 'pending_invites':
        return structuredClone(responseData.invites ?? []);
      case 'dismiss_invite': {
        const held = heldOrFailed('dismiss_invite', args.eventId);
        if (held) return held;
        responseData.invites = (responseData.invites ?? []).filter((inv: { id: number }) => inv.id !== args.eventId);
        return null;
      }
      case 'hide_event': {
        if (failHideOnce !== null) {
          const message = failHideOnce;
          failHideOnce = null;
          return Promise.reject(message);
        }
        const d = POPOVER_DETAILS[args.eventId];
        hiddenRows.set(args.eventId, {
          calendar_id: d?.calendar_id ?? 1, gid: `g${args.eventId}`, title: d?.title ?? null,
          start_ms: d?.start_ms ?? 0, is_all_day: d?.is_all_day ?? false, start_date: d?.start_date ?? null,
          repeats: d?.is_recurring ?? false, organizer_email: d?.organizer_email ?? null, calendar: 'Work',
        });
        responseData.invites = (responseData.invites ?? []).filter((inv: { id: number }) => inv.id !== args.eventId);
        const { calendar_id, gid } = hiddenRows.get(args.eventId)!;
        return { calendar_id, gid };
      }
      case 'unhide_event':
        if (sessionStorage.getItem('omacal-stub-unhide-error')) {
          return Promise.reject(sessionStorage.getItem('omacal-stub-unhide-error'));
        }
        for (const [id, row] of hiddenRows) {
          if (row.calendar_id === args.calendarId && row.gid === args.gid) hiddenRows.delete(id);
        }
        return null;
      case 'hidden_events':
        return structuredClone([...hiddenRows.values()]);
      case 'declined_guests':
        return structuredClone(responseData.declines ?? []);
      // Recorded in `calls` like everything else; the row's disappearance is
      // the component's own optimistic hide, so nothing needs answering.
      case 'dismiss_decline_notice':
        return null;
      case 'dismiss_all_decline_notices':
        return 0;
      case 'changed_meetings':
        return structuredClone(responseData.changes ?? []);
      // The guest field's autocomplete corpus. A small fixed cast, present in
      // every scenario: the addresses are chosen to collide with nothing any
      // other spec types, so the dropdown only ever appears when a spec asks
      // for it by typing a matching fragment.
      case 'known_guests':
        return [
          { email: 'iskren.h@x3me.net', display_name: 'Iskren Hadzhinedev', met: 12 },
          { email: 'eva.m@x3me.net', display_name: null, met: 5 },
        ];
      // Location autocomplete. Banbury / Room 4A collide with nothing other
      // specs type into Location (empty or Zoom URLs in quick-add).
      case 'search_places': {
        const q = String(args.query ?? '').trim().toLowerCase();
        if (q.length < 2) return [];
        const corpus = [
          { label: 'Banbury Golf Course, 2626 South Marypost Place, Eagle, Idaho 83616, United States',
            lat: 43.67, lon: -116.36, source: 'search' },
          { label: 'Room 4A', lat: null, lon: null, source: 'history' },
        ];
        return corpus.filter((h) => h.label.toLowerCase().includes(q));
      }
      case 'dismiss_change_notice':
        return null;
      case 'dismiss_all_change_notices':
        return 0;
      case 'event_detail':
        return eventCallResult('event_detail', args.id);
      case 'refresh_event':
        return eventCallResult('refresh_event', args.id);
      case 'respond_to_event': {
        // Exposed so a spec can assert on exactly what `EventPopover` sent —
        // in particular, that the fourth argument is the clicked block's own
        // `start_ms` and never `detail.start_ms` (the task brief's trap).
        (window as any).__lastRespondCall = args;
        // Held/rejected the same way as event_detail/refresh_event — what a
        // WeekGrid spec uses to prove closing the popover mid-RSVP still
        // restyles the block once the response actually lands.
        const held = heldOrFailed('respond_to_event', args.id);
        if (held) return held;
        if (scenario === 'respond-fails') return Promise.reject('could not reach Google right now.');
        // Only the `writes-back` scenario simulates a real write-back (what
        // the backend actually returns for every non-recurring event, and
        // for `scope: 'all'`) — an attendee list carrying the new response,
        // so a spec can assert the guest list's own "you" row catches up to
        // it. Every other scenario's stand-in is never read by EventPopover
        // at all (see below), so its content doesn't matter.
        if (scenario === 'writes-back') {
          return {
            ...RESPOND_STUB_DETAIL,
            attendees: [
              { email: 'me@x.com', display_name: null, response_status: args.response,
                optional: false, is_self: true },
            ],
          };
        }
        // The resolved detail is deliberately never read by EventPopover: a
        // "this one" RSVP against a bare master leaves the backend's own
        // detail unchanged (see respond_to_event's doc comment), so the
        // popover shows the choice optimistically rather than trust this
        // return value. Any well-shaped stand-in satisfies its type.
        return RESPOND_STUB_DETAIL;
      }
      // The three write commands. None of them needs a hold, a forced failure
      // or a per-scenario answer: what every spec asserts on is the *arguments*
      // they were given — above all `occurrenceStartMs`, which must be the
      // clicked block's own `start_ms` and never `detail.start_ms` — and
      // `harness.calls` above already records those for every command, in
      // order. A second capture on `window` would be a second thing to keep in
      // step with it.
      case 'create_event':
        if (holdWriteOnce === 'create_event') {
          holdWriteOnce = null;
          return new Promise((resolve, reject) => {
            parkedWrite = { resolve: (given) => resolve(given ?? CREATED_DETAIL), reject: (m) => reject(new Error(m)) };
          });
        }
        if (failCreateOnce !== null) {
          const m = failCreateOnce;
          failCreateOnce = null;
          // A bare string, exactly as Tauri rejects a `Result<_, String>` —
          // an `Error` wrapper would prefix "Error: " and defeat the exact
          // sentence-matching the duplicate-create guard rides on.
          return Promise.reject(m);
        }
        return CREATED_DETAIL;
      case 'update_event':
        if (holdWriteOnce === 'update_event') {
          holdWriteOnce = null;
          const answer = POPOVER_DETAILS[args.id] ?? CREATED_DETAIL;
          return new Promise((resolve, reject) => {
            parkedWrite = { resolve: (given) => resolve(given ?? answer), reject: (m) => reject(new Error(m)) };
          });
        }
        if (failUpdateOnce !== null) {
          const m = failUpdateOnce;
          failUpdateOnce = null;
          throw new Error(m);
        }
        // What the real command answers with: the freshly written detail. `App`
        // never reads it (it reloads the grid instead), so the unchanged
        // fixture is a truthful enough stand-in.
        return POPOVER_DETAILS[args.id] ?? CREATED_DETAIL;
      case 'delete_event_cmd':
        if (holdWriteOnce === 'delete_event_cmd') {
          holdWriteOnce = null;
          return new Promise((resolve, reject) => {
            parkedWrite = { resolve: () => resolve(null), reject: (m) => reject(new Error(m)) };
          });
        }
        // Returns nothing, exactly as the Rust command does: the event the
        // popover was showing is gone, and reading it back would fail on the
        // runs that succeeded.
        return null;
      case 'cancel_sign_in':
        cancelPendingSignIn?.('Sign-in cancelled.');
        cancelPendingSignIn = undefined;
        return null;
      case 'sign_in':
        if (scenario === 'abandoned-sign-in') {
          return new Promise((_resolve, reject) => { cancelPendingSignIn = reject; });
        }
        // Tauri rejects a `Result<_, String>` with the bare string, so the
        // app sees exactly the sentence Rust produced.
        if (scenario === 'no-config') return Promise.reject(NO_CONFIG_ERROR);
        if (scenario === 'sign-in-adds-account') {
          signedIn = true;
          // Spread, not a fresh literal: signing in changes who is connected,
          // and nothing about the window it is connected from. Rebuilding the
          // object from scratch would quietly reset `overlay_titlebar` to
          // whatever this line happened to say.
          status = { ...status, accounts: ['new@x.com'], last_sync_ms: null };
          return 'new@x.com';
        }
        if (scenario === 'needs-reauth') {
          // A real sign_in clears the account's reauth mark
          // (`forget_stale_credentials`), so the next get_status stops asking.
          status = { ...status, needs_reauth: [] };
          return 'me@x.com';
        }
        return 'me@x.com';
      // The tasks panel reads and writes its own rows; the stub keeps them
      // in memory for the life of the page, so a create is visible to the
      // next `list_tasks` exactly as the backend's would be.
      // Asked of every calendar file first. By name, like the plan below:
      // one of `PROPOSALS`, a proposal that is refused, or not a proposal.
      case 'read_ics_proposal': {
        const name = (args.path as string).split('/').pop()!;
        if (name === 'elsewhere.ics') throw PROPOSAL_REFUSED;
        return PROPOSALS[name.replace(/\.ics$/, '')] ?? null;
      }
      // The import panel's two calls. The plan is fixed per path, so a
      // spec picks a shape by the name it drops.
      case 'plan_ics_import': {
        const path = args.path as string;
        if (path.includes('bad')) throw new Error('that file is not an iCalendar file');
        const plan = ['nothing', 'allday'].find((k) => path.includes(k)) ?? 'mixed';
        return IMPORT_PLANS[plan];
      }
      // A path with `partial` in it is a run the server turned one event of
      // down, for the app's report of a loss.
      case 'run_ics_import': {
        const skipped = IMPORT_PLANS.mixed.filter((p) => p.kind === 'skip');
        if ((args.path as string).includes('partial')) {
          return { imported: 1, skipped, failed: [IMPORT_PLANS.mixed.find((p) => p.summary === 'Standup')] };
        }
        return { imported: 2, skipped, failed: [] };
      }
      case 'list_tasks':
        // Like `tasks_for_ui`, which joins on `c.selected = 1`: in this
        // scenario a task on a hidden calendar is not in the answer.
        if (scenario === 'task-visibility') {
          return taskRows.filter((t) => visibilityCalendars.find((c) => c.id === t.calendarId)?.selected);
        }
        return taskRows;
      case 'task_lists':
        return taskLists;
      case 'create_local_task_list':
        // Idempotent, as the backend's own `ensure_local_task_list` is.
        if (!taskLists.some((l) => l.calendarId === LOCAL_TASK_LIST.calendarId)) {
          taskLists = [...taskLists, LOCAL_TASK_LIST];
        }
        return taskLists;
      // `tasks::list_name`'s rules, and a new list gets the next id.
      case 'create_task_list':
      case 'rename_task_list': {
        const name = String(args.name).trim();
        const except = cmd === 'rename_task_list' ? (args.id as number) : null;
        if (!name) throw new Error('a list needs a name');
        if (taskLists.some((l) => l.calendarId !== except && l.name.toLowerCase() === name.toLowerCase())) {
          throw new Error(`there is already a list called ${name}`);
        }
        if (except === null) {
          const id = Math.max(100, ...taskLists.map((l) => l.calendarId)) + 1;
          taskLists = [...taskLists, { calendarId: id, name, color: '#5aa84f', local: true }];
        } else {
          if (!taskLists.find((l) => l.calendarId === except)?.local) {
            throw new Error('only a list on this device can be renamed here');
          }
          taskLists = taskLists.map((l) => (l.calendarId === except ? { ...l, name } : l));
          taskRows = taskRows.map((t) => (t.calendarId === except ? { ...t, calendar: name } : t));
        }
        return taskLists;
      }
      case 'delete_task_list': {
        const id = args.id as number;
        if (!taskLists.find((l) => l.calendarId === id)?.local) {
          throw new Error('only a list on this device can be deleted here');
        }
        taskLists = taskLists.filter((l) => l.calendarId !== id);
        taskRows = taskRows.filter((t) => t.calendarId !== id);
        doneHistory = doneHistory.filter((t) => t.calendarId !== id);
        return taskLists;
      }
      case 'create_task': {
        const listId = args.calendarId as number;
        const list = taskLists.find((l) => l.calendarId === listId)!;
        taskRows = [...taskRows, {
          id: 900 + taskRows.length, calendarId: listId, summary: args.summary as string,
          notes: null, dueMs: (args.dueMs as number | null) ?? null, dueAllDay: args.dueAllDay !== false,
          completed: false, status: 'needs-action', completedMs: null,
          calendar: list.name, color: list.color,
          priority: (args.priority as number) ?? 0, canWrite: true, repeats: false,
        }];
        return taskRows;
      }
      case 'set_task_completed': {
        // A spec can make this one write fail, or park it: the grid's
        // checkbox has to untick after a failure and wait out a slow one.
        if (failCalendarOnce?.cmd === cmd || holdCalendarOnce === cmd) return calendarResult(cmd, taskRows);
        const on = args.on as boolean;
        const stamp = (t: (typeof TASKS)[number]) =>
          ({ ...t, completed: on, status: on ? 'completed' as const : 'needs-action' as const, completedMs: on ? Date.now() : null });
        // Reopening an old one brings it back into the list, as the
        // backend's does: it is open again, and open tasks are all listed.
        const old = doneHistory.find((t) => t.id === args.id);
        // `tasks::tick_occurrence` (#145): a repeating task stays open a week
        // on, and the occurrence done is a completed row of its own.
        if (on && tickOccurrence(args.id as number)) return taskRows;
        if (old) {
          doneHistory = doneHistory.filter((t) => t.id !== args.id);
          taskRows = [...taskRows, stamp(old)];
        } else {
          taskRows = taskRows.map((t) => (t.id === args.id ? stamp(t) : t));
        }
        return taskRows;
      }
      // `tasks::set_status_impl` (#222): the four statuses, and the backend's
      // refusal to cancel a repeating task, played by the title "Weekly".
      case 'set_task_status': {
        const status = args.status as import('../../src/lib/tasks').TaskStatus;
        const task = taskRows.find((t) => t.id === args.id);
        if (status === 'cancelled' && task?.summary.startsWith('Weekly')) {
          throw new Error('This task repeats, and OmaCal cannot cancel a single occurrence yet — cancelling it here would cancel the whole series, so nothing was changed.');
        }
        taskRows = taskRows.map((t) => (t.id === args.id
          ? { ...t, status, completed: status === 'completed', completedMs: status === 'completed' ? Date.now() : null }
          : t));
        return taskRows;
      }
      // `tasks::done_page`: completed before the cutoff, newest first with
      // the undated last, every word of the query in the title or note.
      case 'search_done_tasks': {
        const before = args.beforeMs as number | null;
        const words = String(args.query).toLowerCase().split(/\s+/).filter(Boolean);
        const hits = [...taskRows.filter((t) => t.completed), ...doneHistory]
          .filter((t) => before === null || t.completedMs === null || t.completedMs < before)
          .filter((t) => words.every((w) => `${t.summary}\n${t.notes ?? ''}`.toLowerCase().includes(w)))
          .sort((a, b) => (b.completedMs ?? -Infinity) - (a.completedMs ?? -Infinity));
        const offset = args.offset as number;
        const limit = args.limit as number;
        return { tasks: hits.slice(offset, offset + limit), more: hits.length > offset + limit };
      }
      // A `calendarId` moves the row to that list, as the backend's move
      // does: same id, the new list's name and colour.
      case 'update_task': {
        const to = taskLists.find((l) => l.calendarId === args.calendarId);
        if (args.calendarId != null && !to) {
          throw new Error('that is not a task list you can add to');
        }
        taskRows = taskRows.map((t) => t.id === args.id ? {
          ...t,
          summary: args.summary as string,
          dueMs: (args.dueMs as number | null) ?? null,
          dueAllDay: args.dueAllDay as boolean,
          notes: (args.notes as string | null) ?? null,
          // Whole-state on the backend too: the window always sends the raw
          // value, 0 for none.
          priority: (args.priority as number) ?? 0,
          ...(to ? { calendarId: to.calendarId, calendar: to.name, color: to.color } : {}),
        } : t);
        return taskRows;
      }
      case 'delete_task_cmd':
        taskRows = taskRows.filter((t) => t.id !== args.id);
        return taskRows;
      default:
        throw new Error(`unstubbed command: ${cmd}`);
    }
  };

  (window as any).__TAURI_INTERNALS__ = {
    invoke,
    transformCallback(cb: (e: unknown) => void) {
      const id = nextId++;
      callbacks.set(id, cb);
      return id;
    },
  };
  // The event plugin's own global, which `unlisten` calls before it asks for
  // `plugin:event|unlisten`. Without it every unmount threw, late enough to
  // land in whichever spec was collecting page errors by then, and the
  // listener stayed.
  (window as any).__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
  (window as any).__harness = harness;
  return harness;
}

export { weekLabel };
