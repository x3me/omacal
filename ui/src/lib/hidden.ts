import { invoke } from '@tauri-apps/api/core';
import type { EventDetail } from './eventdetail';
import { formatClock, type TimeFormat } from './timefmt';

/**
 * Hiding an event without answering it (2026-12-22, from a spam invitation).
 *
 * On Google a guest cannot take an invitation off their calendar without
 * declining it, and the organizer is told; for spam that tells the sender the
 * address is read. Nothing in Google's Calendar API hides one quietly, so the
 * hide is OmaCal's own: kept on this machine, sent nowhere, and listed in
 * Settings → Appearance to be shown again.
 */

/** One hidden event as Settings lists it. `start_date` is an all-day
 *  event's day in its calendar's zone, worked out on the Rust side: never
 *  derive the day from `start_ms` (see `EventDetail.start_date`). */
export type HiddenEvent = {
  calendar_id: number;
  gid: string;
  title: string | null;
  start_ms: number;
  is_all_day: boolean;
  start_date: string | null;
  repeats: boolean;
  organizer_email: string | null;
  calendar: string;
};

/** What an event is hidden under, and so what shows it again. */
export type HiddenKey = Pick<HiddenEvent, 'calendar_id' | 'gid'>;

/** Hides the event `eventId` belongs to: the whole series, if it repeats.
 *  Answers the key that undoes it, `null` if the event was already gone. */
export const hideEvent = (eventId: number) => invoke<HiddenKey | null>('hide_event', { eventId });

export const unhideEvent = (h: HiddenKey) =>
  invoke<void>('unhide_event', { calendarId: h.calendar_id, gid: h.gid });

export const hiddenEvents = () => invoke<HiddenEvent[]>('hidden_events');

/** Whether Hide is offered: an invitation, meaning somebody else's meeting
 *  with the user on its guest list. The user's own meeting they can delete,
 *  and an event they are not invited to (a colleague's calendar, a feed) has
 *  nobody to not answer. */
export function canHide(detail: Pick<EventDetail, 'is_organizer' | 'attendees'>): boolean {
  return !detail.is_organizer && detail.attendees.some((a) => a.is_self);
}

/** When a hidden event is, enough to tell two apart in Settings' list. An
 *  all-day one is named by the day Rust read in its calendar's zone, never
 *  by its instant, which this browser could read as the day before. */
export function hiddenWhen(h: HiddenEvent, clock: TimeFormat): string {
  const day: Intl.DateTimeFormatOptions = { weekday: 'short', month: 'short', day: 'numeric', year: 'numeric' };
  let when: string;
  if (h.start_date) {
    const [y, m, d] = h.start_date.split('-').map(Number);
    when = new Date(y, m - 1, d).toLocaleDateString(undefined, day);
  } else {
    when = `${new Date(h.start_ms).toLocaleDateString(undefined, day)}, ${formatClock(h.start_ms, clock)}`;
  }
  return h.repeats ? `Repeats, from ${when}` : when;
}
