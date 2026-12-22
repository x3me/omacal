import { expect, test } from '@playwright/test';
import { hiddenWhen, type HiddenEvent } from '../src/lib/hidden';
import { formatClock } from '../src/lib/timefmt';

/** How Settings' list of hidden events names when each one is (2026-12-22). */
const DAY: Intl.DateTimeFormatOptions = { weekday: 'short', month: 'short', day: 'numeric', year: 'numeric' };
const row = (o: Partial<HiddenEvent>): HiddenEvent => ({
  calendar_id: 1, gid: 'g', title: 'Masterclass', start_ms: Date.UTC(2026, 11, 22, 15, 0),
  is_all_day: false, start_date: null, repeats: false, organizer_email: null, calendar: 'Work', ...o,
});

test.describe('hiddenWhen', () => {
  /** The day Rust read in the calendar's zone, not the instant: an all-day
   *  instant is a foreign midnight. The instant here is on another day
   *  entirely, so reading it would show in any zone the suite runs in. */
  test('an all-day event is named by its calendar day', () => {
    const h = row({ is_all_day: true, start_date: '2027-01-01', start_ms: Date.UTC(2026, 11, 30, 12, 0) });
    expect(hiddenWhen(h, '24h')).toBe(new Date(2027, 0, 1).toLocaleDateString(undefined, DAY));
  });

  test('a timed event carries its time on the clock the user chose', () => {
    const h = row({});
    const date = new Date(h.start_ms).toLocaleDateString(undefined, DAY);
    expect(hiddenWhen(h, '12h')).toBe(`${date}, ${formatClock(h.start_ms, '12h')}`);
    expect(hiddenWhen(h, '24h')).toBe(`${date}, ${formatClock(h.start_ms, '24h')}`);
  });

  test('a repeating one says so', () => {
    const h = row({ repeats: true });
    expect(hiddenWhen(h, '24h')).toBe(`Repeats, from ${hiddenWhen(row({}), '24h')}`);
  });
});
