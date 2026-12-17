import { invoke } from '@tauri-apps/api/core';

/**
 * One row of the invitation tray — the in-app answer to a missed
 * notification. A toast evaporates (it did, live, 2026-08-17); this list is
 * where the debt stays visible until it is paid.
 *
 * The shape arrives ready to render. In particular `start_date`/`end_date`
 * are the all-day days in the **calendar's** zone, worked out on the Rust
 * side — never derive a day from `start_ms` here; `EventDetail.start_date`
 * documents the trap (an all-day instant is a foreign-zone midnight, and
 * this browser reads it as the neighbouring day).
 */
export type PendingInvite = {
  id: number;
  title: string | null;
  start_ms: number;
  end_ms: number;
  is_all_day: boolean;
  /** First and last day covered (`yyyy-mm-dd`, last day inclusive) for an
   *  all-day invite; `null` for a timed one. */
  start_date: string | null;
  end_date: string | null;
  organizer_email: string | null;
  color: string | null;
  /** Whether Yes/Maybe/No can actually be sent — the popover's own gate,
   *  decided on the Rust side. A CalDAV invitation lists without buttons. */
  can_respond: boolean;
  /** The occurrence the invitation is next about, where a click on its row
   *  lands (#247): for a series the next one ahead, **not** `start_ms`, the
   *  series' first, whose popover's "This event" would answer for it. Its
   *  `event_id` is an exception's when that occurrence was moved. `null`
   *  when the backend cannot read the rule. */
  next: NextOccurrence | null;
};

/** One occurrence, where a tray click lands. `date`/`end_date` are its
 *  calendar-zone first and last days (inclusive) for an all-day one. */
export type NextOccurrence = {
  event_id: number;
  start_ms: number;
  end_ms: number;
  date: string | null;
  end_date: string | null;
};

export const pendingInvites = () => invoke<PendingInvite[]>('pending_invites');

export const dismissInvite = (eventId: number) =>
  invoke<void>('dismiss_invite', { eventId });

/**
 * One guest who declined one of the user's own meetings — the organizer's
 * side of the tray, requested in-app only (no toast, no widget). Same date
 * conventions as `PendingInvite`; `calendar_id`/`gid`/`email` are the stable
 * ids the × records its acknowledgement under.
 */
/** Where a tray row takes the calendar when clicked: the row's own date,
 *  and its event's popover when there is an event left to open. `eventId`
 *  is null for a decline (the notice names a guest, not a local row) and for
 *  a cancellation (the event is gone); those land on the date alone.
 *  `allDayDate` is the calendar-zone `yyyy-mm-dd` for all-day rows, so the
 *  jump lands on the day the row says rather than whichever day the instant
 *  falls on here — the same rule search results follow. */
export type TrayJump = {
  eventId: number | null;
  startMs: number;
  endMs: number;
  allDayDate: string | null;
};

export type DeclineNotice = {
  calendar_id: number;
  gid: string;
  email: string;
  display_name: string | null;
  title: string | null;
  start_ms: number;
  end_ms: number;
  is_all_day: boolean;
  start_date: string | null;
  end_date: string | null;
  color: string | null;
};

export const declinedGuests = () => invoke<DeclineNotice[]>('declined_guests');

export const dismissDeclineNotice = (n: DeclineNotice) =>
  invoke<void>('dismiss_decline_notice', {
    calendarId: n.calendar_id, gid: n.gid, email: n.email,
  });

/** Every currently listed decline acknowledged in one stroke — the backend
 *  resolves "all" against the same query that fills the list, so the two
 *  cannot disagree. */
export const dismissAllDeclineNotices = () => invoke<number>('dismiss_all_decline_notices');

/**
 * One meeting the user attends that moved or was cancelled — the tray's
 * Rescheduled and Cancelled sections. `old_*` is the slot the user last
 * knew; `new_*` is where it stands now, absent for a cancellation. All-day
 * days arrive as calendar-zone strings, the same rule as everywhere else.
 */
export type ChangeNotice = {
  calendar_id: number;
  gid: string;
  kind: 'moved' | 'cancelled';
  title: string | null;
  is_all_day: boolean;
  old_start_ms: number;
  old_end_ms: number | null;
  new_start_ms: number | null;
  new_end_ms: number | null;
  old_start_date: string | null;
  new_start_date: string | null;
  color: string | null;
  /** The live row to answer, for a move — "can you still make the new
   *  time?" is an RSVP like any other. `null` for a cancellation. */
  event_id: number | null;
  /** `this` | `all`: a moved exception answers one occurrence, a moved
   *  master answers the series. */
  respond_scope: 'this' | 'all';
  respond_start_ms: number | null;
  /** Decided on the Rust side, same gate as the popover's buttons. */
  can_respond: boolean;
  /** Where a click on a move lands: for a moved series the next occurrence,
   *  **not** `new_start_ms`, the master's own start, which can be years
   *  back. `null` for a cancellation, and for a series whose rule the
   *  backend cannot read. */
  next: NextOccurrence | null;
};

export const changedMeetings = () => invoke<ChangeNotice[]>('changed_meetings');

export const dismissChangeNotice = (n: ChangeNotice) =>
  invoke<void>('dismiss_change_notice', { calendarId: n.calendar_id, gid: n.gid });

export const dismissAllChangeNotices = (kind: 'moved' | 'cancelled') =>
  invoke<number>('dismiss_all_change_notices', { kind });
