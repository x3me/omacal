import { expect, test } from '@playwright/test';
import type { Calendar } from '../src/lib/calendars';
import {
  parseQuickEvent, quickPreviewRows, type QuickEventContext,
} from '../src/lib/quickevent';
import { toEventInput } from '../src/lib/eventform';

/** The zone `toEventInput` stamps on its payload. The runner's own, so these
 *  cases read exactly as they did when it took the zone from `Intl` itself;
 *  the spelling it carries is `timezone-label.spec.ts`'s business (#140). */
const TZ = Intl.DateTimeFormat().resolvedOptions().timeZone;

const at = (y: number, m: number, d: number, h = 0, minute = 0) =>
  new Date(y, m - 1, d, h, minute).getTime();

const calendar = (
  id: number,
  summary: string,
  provider = 'google',
  account = 'me@example.com',
): Calendar => ({
  id, account_id: id, account_email: account, summary,
  color_hex: null, color_override: null, selected: true, sync_enabled: true,
  is_primary: id === 1, access_role: 'owner', supports_events: true, provider,
});

const calendars = [
  calendar(1, 'Personal'),
  calendar(2, 'Work', 'google', 'work@example.com'),
  calendar(3, 'Home', 'caldav', 'home@example.com'),
];

const context = (overrides: Partial<QuickEventContext> = {}): QuickEventContext => ({
  nowMs: at(2026, 8, 25, 10, 10), // Tuesday
  anchorDayMs: at(2026, 8, 25),
  calendarId: 1,
  defaultDurationMinutes: 60,
  calendars,
  zoomCanCreate: true,
  dateOrder: 'mdy',
  ...overrides,
});

function permutations<T>(items: T[]): T[][] {
  if (items.length < 2) return [items];
  return items.flatMap((item, i) =>
    permutations([...items.slice(0, i), ...items.slice(i + 1)]).map((tail) => [item, ...tail]));
}

test.describe('quick event natural language', () => {
  test('extracts duration, start, title and guest in every ordering', () => {
    const parts = ['30 min', 'at 2pm', 'Meet with Tim', 'invite tim@example.com'];
    for (const words of permutations(parts)) {
      const parsed = parseQuickEvent(words.join(' '), context());
      expect(parsed.errors, words.join(' | ')).toEqual([]);
      expect(parsed.value.title, words.join(' | ')).toBe('Meet with Tim');
      expect(parsed.value.date).toBe('2026-08-25');
      expect(parsed.value.start).toBe('14:00');
      expect(parsed.value.end).toBe('14:30');
      expect(parsed.value.guests).toEqual([{ email: 'tim@example.com', optional: false }]);
    }
  });

  test('accepts compact clocks, duration abbreviations and flexible spacing', () => {
    for (const line of [
      '30m@2p Meet Tim',
      'Meet Tim 30min at2pm',
      'Meet Tim at 2 p.m. for .5h',
      '2:00pm Meet Tim 30 mins',
      'Meet Tim @ 1400 for 30m',
    ]) {
      const parsed = parseQuickEvent(line, context());
      expect(parsed.errors, line).toEqual([]);
      expect(parsed.value.start, line).toBe('14:00');
      expect(parsed.value.end, line).toBe('14:30');
      expect(parsed.value.title, line).toBe('Meet Tim');
    }
  });

  test('supports time ranges and propagates a meridiem across the range', () => {
    const afternoon = parseQuickEvent('Review 2-3:30pm tomorrow', context());
    expect(afternoon.errors).toEqual([]);
    expect(afternoon.value.date).toBe('2026-08-26');
    expect(afternoon.value.start).toBe('14:00');
    expect(afternoon.value.end).toBe('15:30');
    expect(afternoon.warnings).toEqual([]);

    const twentyFour = parseQuickEvent('Review from 14:00 to 15:30', context());
    expect(twentyFour.value.start).toBe('14:00');
    expect(twentyFour.value.end).toBe('15:30');

    const overnight = parseQuickEvent('Deploy 11pm–1am', context());
    expect(overnight.value.start).toBe('23:00');
    expect(overnight.value.end).toBe('01:00');
    expect(overnight.value.endDate).toBe('2026-08-26');
  });

  test('chooses the conventional short span for compact ambiguous ranges', () => {
    const cases: Array<[string, string, string, string]> = [
      ['Review 11-1pm', '11:00', '13:00', '2026-08-25'],
      ['Deploy 11pm-1', '23:00', '01:00', '2026-08-26'],
      ['Workout 6-7', '18:00', '19:00', '2026-08-25'],
    ];
    for (const [line, start, end, endDate] of cases) {
      const parsed = parseQuickEvent(line, context());
      expect(parsed.errors, line).toEqual([]);
      expect(parsed.value.start, line).toBe(start);
      expect(parsed.value.end, line).toBe(end);
      expect(parsed.value.endDate, line).toBe(endDate);
    }
    expect(parseQuickEvent('Workout 6-7', context()).warnings.join(' '))
      .toContain('Add am/pm');
  });

  test('keeps claims aligned when emoji precede parsed facts', () => {
    const parsed = parseQuickEvent(
      '🗓️ Meet Tim 30m at 2p invite tim@example.com', context(),
    );
    expect(parsed.errors).toEqual([]);
    expect(parsed.value.title).toBe('🗓️ Meet Tim');
    expect(parsed.value.start).toBe('14:00');
    expect(parsed.value.end).toBe('14:30');
    expect(parsed.value.guests).toEqual([
      { email: 'tim@example.com', optional: false },
    ]);
  });

  test('understands relative, weekday, named, ISO, numeric and ordinal dates', () => {
    const cases: Array<[string, string]> = [
      ['tomorrow 2p Call', '2026-08-26'],
      ['Fri 2p Call', '2026-08-28'],
      ['next Tue 2p Call', '2026-09-01'],
      ['2026-09-04 2p Call', '2026-09-04'],
      ['Sep 4 2p Call', '2026-09-04'],
      ['4 Sept 2026 2p Call', '2026-09-04'],
      ['9/4 2p Call', '2026-09-04'],
      ['on the 4th 2p Call', '2026-09-04'],
    ];
    for (const [line, wanted] of cases) {
      const parsed = parseQuickEvent(line, context());
      expect(parsed.errors, line).toEqual([]);
      expect(parsed.value.date, line).toBe(wanted);
      expect(parsed.value.title, line).toBe('Call');
    }
  });

  test('uses the viewed day and normal default duration when omitted', () => {
    const parsed = parseQuickEvent('Write release notes', context({
      anchorDayMs: at(2026, 9, 10), defaultDurationMinutes: 45,
    }));
    expect(parsed.ready).toBe(true);
    expect(parsed.explicitDate).toBe(false);
    expect(parsed.explicitTime).toBe(false);
    expect(parsed.value.date).toBe('2026-09-10');
    expect(at(2026, 9, 10, Number(parsed.value.end.slice(0, 2)), Number(parsed.value.end.slice(3)))
      - at(2026, 9, 10, Number(parsed.value.start.slice(0, 2)), Number(parsed.value.start.slice(3))))
      .toBe(45 * 60_000);
  });

  test('calls out an inferred bare clock rather than hiding the guess', () => {
    const parsed = parseQuickEvent('at 2 Call Tim', context());
    expect(parsed.value.start).toBe('14:00');
    expect(parsed.warnings.join(' ')).toContain('Add am/pm');
  });

  test('extracts, deduplicates and marks optional email guests', () => {
    const parsed = parseQuickEvent(
      'Review invite ANA@example.com optional:bob@example.com ana@example.com 2p', context(),
    );
    expect(parsed.value.title).toBe('Review');
    expect(parsed.value.guests).toEqual([
      { email: 'ANA@example.com', optional: false },
      { email: 'bob@example.com', optional: true },
    ]);
    const wire = toEventInput(parsed.value, parsed.baseline, TZ);
    expect(wire.guests).toEqual(parsed.value.guests);
  });

  test('does not leave invitation connectors behind in the title', () => {
    const parsed = parseQuickEvent(
      'Meet with ana@example.com and bo@example.com tomorrow at 2p', context(),
    );
    expect(parsed.value.title).toBe('Meet');
    expect(parsed.value.guests.map((g) => g.email)).toEqual([
      'ana@example.com', 'bo@example.com',
    ]);
  });

  test('recognises recurrence without confusing the title word Meet for Google Meet', () => {
    const parsed = parseQuickEvent('weekly Tue 9a Meet with Tim', context());
    expect(parsed.value.repeat).toBe('weekly');
    expect(parsed.value.weeklyDays).toEqual(['TU']);
    expect(parsed.value.date).toBe('2026-08-25');
    expect(parsed.value.title).toBe('Meet with Tim');
    expect(parsed.value.videoCall).toBeNull();
    expect(toEventInput(parsed.value, parsed.baseline, TZ).repeat).toBe('weekly');
    expect(toEventInput(parsed.value, parsed.baseline, TZ).weeklyDays).toEqual(['TU']);
  });

  test('turns the SMTWRFS shorthand into a custom weekly cadence', () => {
    const parsed = parseQuickEvent('MWF at 9am', context());
    expect(parsed.errors).toEqual([]);
    expect(parsed.value.title).toBe('');
    expect(parsed.value.repeat).toBe('weekly');
    expect(parsed.value.weeklyDays).toEqual(['MO', 'WE', 'FR']);
    // Tuesday is not in MWF, so DTSTART advances to the next real occurrence.
    expect(parsed.value.date).toBe('2026-08-26');
    expect(parsed.value.start).toBe('09:00');
    expect(toEventInput(parsed.value, parsed.baseline, TZ)).toMatchObject({
      repeat: 'weekly', weeklyDays: ['MO', 'WE', 'FR'],
    });
  });

  test('accepts common compact, spaced and named weekday patterns', () => {
    const cases: Array<[string, string[]]> = [
      ['TTh 9am Sync', ['TU', 'TH']],
      ['TuTh 9am Sync', ['TU', 'TH']],
      ['TR 9am Sync', ['TU', 'TH']],
      ['M/W/F 9am Sync', ['MO', 'WE', 'FR']],
      ['M W F 9am Sync', ['MO', 'WE', 'FR']],
      ['Mon Wed Fri 9am Sync', ['MO', 'WE', 'FR']],
      ['every Fri, Mon, Wed 9am Sync', ['MO', 'WE', 'FR']],
      ['SMTWRFS 9am Sync', ['SU', 'MO', 'TU', 'WE', 'TH', 'FR', 'SA']],
    ];
    for (const [line, days] of cases) {
      const parsed = parseQuickEvent(line, context());
      expect(parsed.errors, line).toEqual([]);
      expect(parsed.value.repeat, line).toBe('weekly');
      expect(parsed.value.weeklyDays, line).toEqual(days);
      expect(parsed.value.title, line).toBe('Sync');
    }
  });

  test('finds a weekly pattern in every ordering of the other facts', () => {
    const parts = ['MWF', 'at 9am', 'Team sync', 'invite team@example.com'];
    for (const words of permutations(parts)) {
      const parsed = parseQuickEvent(words.join(' '), context());
      expect(parsed.errors, words.join(' | ')).toEqual([]);
      expect(parsed.value.title, words.join(' | ')).toBe('Team sync');
      expect(parsed.value.weeklyDays, words.join(' | ')).toEqual(['MO', 'WE', 'FR']);
      expect(parsed.value.guests, words.join(' | ')).toEqual([
        { email: 'team@example.com', optional: false },
      ]);
    }
  });

  test('understands end-on and end-after recurrence phrases in any position', () => {
    for (const words of permutations(['MWF', '9am', 'Team sync', 'until Sep 30'])) {
      const parsed = parseQuickEvent(words.join(' '), context());
      expect(parsed.errors, words.join(' | ')).toEqual([]);
      expect(parsed.value.title, words.join(' | ')).toBe('Team sync');
      expect(parsed.value.repeatEnd, words.join(' | ')).toEqual({
        kind: 'on', date: '2026-09-30',
      });
      expect(toEventInput(parsed.value, parsed.baseline, TZ).repeatEnd).toEqual({
        kind: 'on', date: '2026-09-30',
      });
    }

    for (const phrase of ['for 8 times', 'for 8 occurrences', 'ends after 8 events']) {
      const parsed = parseQuickEvent(`TTh 10am Office hours ${phrase}`, context());
      expect(parsed.errors, phrase).toEqual([]);
      expect(parsed.value.repeatEnd, phrase).toEqual({ kind: 'after', count: 8 });
      expect(parsed.value.title, phrase).toBe('Office hours');
    }
  });

  test('a repeat ending requires a cadence and validates its boundary', () => {
    expect(parseQuickEvent('9am Sync until Sep 30', context()).errors.join(' '))
      .toContain('repeat pattern');
    expect(parseQuickEvent('MWF 9am Sync end after 0 occurrences', context()).errors.join(' '))
      .toContain('valid repeat ending');
    expect(parseQuickEvent('MWF next Fri 9am Sync until tomorrow', context()).errors.join(' '))
      .toContain('cannot be before');
  });

  test('keeps non-cadence acronyms as titles and explains an ambiguous lone S', () => {
    const title = parseQuickEvent('WTF planning at 9am', context());
    expect(title.value.repeat).toBe('never');
    expect(title.value.title).toBe('WTF planning');

    const ambiguous = parseQuickEvent('every S at 9am Sync', context());
    expect(ambiguous.ready).toBe(false);
    expect(ambiguous.errors.join(' ')).toContain('Su or Sa');
  });

  test('understands video commands and real meeting URLs', () => {
    const meet = parseQuickEvent('30m 2p Meet Tim +meet', context());
    expect(meet.value.videoCall).toEqual({ provider: 'googleMeet', uri: null, source: 'new' });
    expect(toEventInput(meet.value, meet.baseline, TZ).conference).toBe('googleMeet');

    const zoom = parseQuickEvent(
      '30m 2p Meet Tim https://us02web.zoom.us/j/123456?pwd=x', context(),
    );
    expect(zoom.errors).toEqual([]);
    expect(zoom.value.videoCall?.provider).toBe('zoom');
    expect(toEventInput(zoom.value, zoom.baseline, TZ).location)
      .toBe('Zoom: https://us02web.zoom.us/j/123456?pwd=x');

    const createsZoom = parseQuickEvent('30m 2p Meet Tim +zoom', context());
    expect(createsZoom.errors).toEqual([]);
    expect(createsZoom.ready).toBe(true);
    expect(createsZoom.value.videoCall).toEqual({ provider: 'zoom', uri: null, source: 'new' });
    expect(toEventInput(createsZoom.value, createsZoom.baseline, TZ)).toMatchObject({
      conference: 'zoom', location: null,
    });

    const disconnected = parseQuickEvent(
      '30m 2p Meet Tim +zoom', context({ zoomCanCreate: false }),
    );
    expect(disconnected.ready).toBe(false);
    expect(disconnected.errors.join(' ')).toContain('Connect Zoom');

    const pastedWhileDisconnected = parseQuickEvent(
      '30m 2p Meet Tim https://zoom.us/j/42', context({ zoomCanCreate: false }),
    );
    expect(pastedWhileDisconnected.errors).toEqual([]);
    expect(pastedWhileDisconnected.ready).toBe(true);
  });

  test('supports quoted location and notes plus a named calendar', () => {
    const parsed = parseQuickEvent(
      '2p 45m Project kickoff loc:"Room 4 West" note:"Bring the draft" cal:Work', context(),
    );
    expect(parsed.errors).toEqual([]);
    expect(parsed.value.title).toBe('Project kickoff');
    expect(parsed.value.location).toBe('Room 4 West');
    expect(parsed.value.description).toBe('Bring the draft');
    expect(parsed.value.calendarId).toBe(2);
  });

  // “at” is a time when a clock follows it and a place otherwise. A bare
  // number after it (“at 2”, “at 2029”) is a clock only when nothing else in
  // the line names the start and it does not begin a street address. Reported
  // 2026-12-19: a house number after “located at” was read as 20:29 beside
  // the line's own 9am, and the line was refused for naming two starts.
  test('an address after “at” is the place, beside the time the line names (the reported line)', () => {
    for (const line of [
      'hockey tomorrow 9am for 90 min located at 2029 E Example Ridge Anytown, WI 53000',
      'hockey tomorrow 9am for 90 min at 2029 E Example Ridge Anytown, WI 53000',
    ]) {
      const parsed = parseQuickEvent(line, context());
      expect(parsed.errors, line).toEqual([]);
      expect(parsed.value.title, line).toBe('hockey');
      expect(parsed.value.date, line).toBe('2026-08-26');
      expect([parsed.value.start, parsed.value.end], line).toEqual(['09:00', '10:30']);
      expect(parsed.value.location, line).toBe('2029 E Example Ridge Anytown, WI 53000');
    }
  });

  test('“at” a clock is the time, and “at” anything else the place', () => {
    for (const [line, start] of [
      ['Lunch at noon at Cafe Central', '12:00'],
      ['Lunch at Cafe Central at 12:30', '12:30'],
      ['Lunch Fri noon at Cafe Central', '12:00'],
    ]) {
      const parsed = parseQuickEvent(line, context());
      expect(parsed.errors, line).toEqual([]);
      expect(parsed.value.title, line).toBe('Lunch');
      expect(parsed.value.start, line).toBe(start);
      expect(parsed.value.location, line).toBe('Cafe Central');
    }
  });

  test('a bare number after “at” is the time only while nothing else names one', () => {
    const alone = parseQuickEvent('Standup at 930', context());
    expect(alone.errors).toEqual([]);
    expect(alone.value.start).toBe('09:30');
    expect(alone.value.location).toBe('');

    const beside = parseQuickEvent('Practice 9am at 2029 Rink', context());
    expect(beside.errors).toEqual([]);
    expect(beside.value.start).toBe('09:00');
    expect(beside.value.location).toBe('2029 Rink');
    expect(beside.value.title).toBe('Practice');
  });

  test('a bare number that begins a street address is the place, even with no other time', () => {
    for (const [line, place, title] of [
      ['Pickup tomorrow at 100 Main St', '100 Main St', 'Pickup'],
      ['Drop off at 2029 E Example Ridge', '2029 E Example Ridge', 'Drop off'],
    ]) {
      const parsed = parseQuickEvent(line, context());
      expect(parsed.errors, line).toEqual([]);
      expect(parsed.explicitTime, line).toBe(false);
      expect(parsed.value.location, line).toBe(place);
      expect(parsed.value.title, line).toBe(title);
    }
    // A lowercase letter is not a compass point: “w/” is “with”.
    const clock = parseQuickEvent('Call at 9 w/ Ana', context());
    expect(clock.value.start).toBe('09:00');
    expect(clock.value.location).toBe('');
  });

  test('“located at” is a place whatever follows it', () => {
    const parsed = parseQuickEvent('Skate located at 2029 Ice Rink', context());
    expect(parsed.errors).toEqual([]);
    expect(parsed.explicitTime).toBe(false);
    expect(parsed.value.location).toBe('2029 Ice Rink');
    expect(parsed.value.title).toBe('Skate');
  });

  test('the place ends at the next fact, without the connector before it', () => {
    const dated = parseQuickEvent('Lunch at Cafe Central on Fri for 45 min', context());
    expect(dated.errors).toEqual([]);
    expect(dated.value.location).toBe('Cafe Central');
    expect(dated.value.title).toBe('Lunch');
    expect(dated.value.date).toBe('2026-08-28');

    const invited = parseQuickEvent('Coffee 3pm at Blue Bottle with ana@example.com', context());
    expect(invited.errors).toEqual([]);
    expect(invited.value.location).toBe('Blue Bottle');
    expect(invited.value.title).toBe('Coffee');
    expect(invited.value.guests).toEqual([{ email: 'ana@example.com', optional: false }]);
  });

  test('the last “at” is the place', () => {
    const parsed = parseQuickEvent('Look at the budget at HQ', context());
    expect(parsed.value.title).toBe('Look at the budget');
    expect(parsed.value.location).toBe('HQ');
  });

  // Told by the words either side of it: “look at” takes a thing, “lunch at”
  // a place, and “at least” is neither.
  test('an “at” that belongs to the words around it stays in the title', () => {
    for (const line of [
      'Look at the budget', 'Take a quick look at the Q3 numbers', 'Looking at new laptops',
      'Glance at Ana’s draft', 'Have a stab at the crossword', 'Get better at chess',
      'Be the best at darts', 'Get amazed at magic', 'Act surprised at the cake', 'Poke at the prototype',
      'Chip away at the backlog', 'Staring at the ceiling',
      'Bring at least 5 chairs', 'Review accounts at risk', 'Call mom at lunch', 'Dinner at Dawn',
      'Tidy up at the end of the day',
    ]) {
      const parsed = parseQuickEvent(`${line} 3pm`, context());
      expect(parsed.errors, line).toEqual([]);
      expect(parsed.value.title, line).toBe(line);
      expect(parsed.value.location, line).toBe('');
      expect(parsed.value.start, line).toBe('15:00');
    }
  });

  test('a place beside such an “at” is still the place, on either side of it', () => {
    for (const [line, title, place] of [
      ['Look at the budget at HQ', 'Look at the budget', 'HQ'],
      ['Meet at HQ to look at the budget', 'Meet to look at the budget', 'HQ'],
      ['Meet at HQ and take a look at the budget', 'Meet and take a look at the budget', 'HQ'],
      ['Drinks at Blue Bottle at sunset', 'Drinks at sunset', 'Blue Bottle'],
    ]) {
      const parsed = parseQuickEvent(`${line} 3pm`, context());
      expect(parsed.errors, line).toEqual([]);
      expect(parsed.value.title, line).toBe(title);
      expect(parsed.value.location, line).toBe(place);
    }
  });

  test('words like those do not hide a real place', () => {
    for (const [line, title, place] of [
      ['Work at the library', 'Work', 'the library'],
      ['Market outlook at HQ', 'Market outlook', 'HQ'],
      ['Final look, at HQ', 'Final look', 'HQ'],
      ['Dinner with the stars at HQ', 'Dinner with the stars', 'HQ'],
      ['Review action points at HQ', 'Review action points', 'HQ'],
      ['Snack at lunch counter', 'Snack', 'lunch counter'],
      ['Picnic at the end of the pier', 'Picnic', 'the end of the pier'],
      ['Open house look at 100 Main St', 'Open house look', '100 Main St'],
      ['Final look located at HQ', 'Final look', 'HQ'],
    ]) {
      const parsed = parseQuickEvent(`${line} 3pm`, context());
      expect(parsed.errors, line).toEqual([]);
      expect(parsed.value.title, line).toBe(title);
      expect(parsed.value.location, line).toBe(place);
    }
  });

  // Whether “at 8 …” is a time or a house number is told by the number and by
  // the words after it, and never by capitals: each line reads the same as
  // typed, in lowercase and in capitals. [line, start or null, place]
  const asTyped = [(l: string) => l, (l: string) => l.toLowerCase(), (l: string) => l.toUpperCase()];
  const readsAs = (rows: [string, string | null, string][]) => {
    for (const [typed, start, place] of rows) {
      for (const recase of asTyped) {
        const line = recase(typed);
        const parsed = parseQuickEvent(line, context());
        expect(parsed.errors, line).toEqual([]);
        expect(parsed.explicitTime ? parsed.value.start : null, line).toBe(start);
        expect(parsed.value.location, line).toBe(recase(place));
      }
    }
  };

  test('an hour with a street word somewhere after it is still the hour', () => {
    readsAs([
      ['Dinner at 8 road trip planning', '08:00', ''],
      ['Call at 4 with Court clerk', '16:00', ''],
      ['Meeting at 3 in court', '15:00', ''],
      ['Pickup at 5 from the terrace', '17:00', ''],
      ['Call Ana at 5 about the new road', '17:00', ''],
      ['Training at 9 Drive safely', '09:00', ''],
      ['Call at 5 Ana about Main Street', '17:00', ''],
      ['Call at 4 West Coast sync', '16:00', ''],
      ['Demo at 9 North Star launch', '09:00', ''],
      ['Prep at 4 Supreme Court brief', '16:00', ''],
      ['Call at 11 Market Place team', '11:00', ''],
      ['Standup at 930 road map review', '09:30', ''],
      ['Sync at 930 w Ana', '09:30', ''],
      ['Podcast at 2 long road ahead', '14:00', ''],
      ['Train at 1447 to Denver', '14:47', ''],
      ['Meet at 5 and drive to Main Street', '17:00', ''],
      ['Lunch at 8ish Main Street', '08:00', ''],
    ]);
  });

  test('a house number is the place, however it is typed', () => {
    readsAs([
      ['Tour at 10 Downing Street', null, '10 Downing Street'],
      ['Pickup at 100 Main St', null, '100 Main St'],
      ['Dinner at 8 Court St', null, '8 Court St'],
      ['Dinner at 8 Old Court St', null, '8 Old Court St'],
      ['Meeting at 10 Main Street Boston, MA 02110', null, '10 Main Street Boston, MA 02110'],
      ['Closing at 88 Pine Street Suite 200', null, '88 Pine Street Suite 200'],
      ['Meeting at 12 Oak Ave Apt 4', null, '12 Oak Ave Apt 4'],
      ['Meeting at 100 Main St Springfield', null, '100 Main St Springfield'],
      ['Meeting at 9 Main Place, Springfield, IL 62701', null, '9 Main Place, Springfield, IL 62701'],
      ['Visit at 1 Hacker Way, Menlo Park', null, '1 Hacker Way, Menlo Park'],
      ['Meeting at 500 W Madison', null, '500 W Madison'],
      ['Checkup at 450 Sutter Dr', null, '450 Sutter Dr'],
      ['Open house at 742 Evergreen Terrace', null, '742 Evergreen Terrace'],
      ['Dinner at 1234 Broadway', null, '1234 Broadway'],
      ['Pickup at 10 Main St tomorrow 3pm', '15:00', '10 Main St'],
      ['Tour 2pm at 1 Hacker Way', '14:00', '1 Hacker Way'],
    ]);
  });

  test('with two bare numbers, the likelier clock is the start', () => {
    readsAs([
      ['Dinner at 8 at 100 Main St', '08:00', '100 Main St'],
      ['Dinner at 100 Main Street at 8', '08:00', '100 Main Street'],
      ['Dinner at 100 Main at 6', '18:00', '100 Main'],
      ['Dentist at 742 Evergreen Terrace at 3', '15:00', '742 Evergreen Terrace'],
    ]);
  });

  test('a street named with an ordinal or “ST” is not a date or a pair of days', () => {
    readsAs([
      ['Dinner at 230 5th Ave', null, '230 5th Ave'],
      ['Appraisal at 915 N 5th Street', null, '915 N 5th Street'],
    ]);
    for (const line of ['Dinner at 230 5th Ave', 'DINNER AT 100 MAIN ST']) {
      const parsed = parseQuickEvent(line, context());
      expect(parsed.explicitDate, line).toBe(false);
      expect(parsed.value.repeat, line).toBe('never');
    }
    // Which both still are anywhere else.
    expect(parseQuickEvent('Dinner on the 5th 7pm', context()).explicitDate).toBe(true);
    expect(parseQuickEvent('Yoga ST at 9am', context()).value.weeklyDays).toEqual(['SU', 'TU']);
  });

  test('a number that could have been either says how it was read', () => {
    const notes = (line: string) => parseQuickEvent(line, context()).warnings;
    // “Drive”, “Court” and “Way” are everyday words, so this is a time.
    expect(notes('Party at 4 Privet Drive'))
      .toEqual(['Read “at 4” as 16:00. If it is an address, say the time as well.']);
    expect(notes('Tour at 10 Downing Street'))
      .toEqual(['Read “10 Downing Street” as the place, so no start time is set.']);
    // Nothing to say once the line has a time, or where only one reading fits.
    expect(notes('Party 6pm at 4 Privet Drive')).toEqual([]);
    expect(notes('Tour 3pm at 10 Downing Street')).toEqual([]);
    expect(notes('Dinner at 2029 Rink')).toEqual([]);
    expect(notes('Tour located at 10 Downing Street')).toEqual([]);
  });

  test('“with” ends a place, and who is coming stays in the title', () => {
    for (const [line, title, place] of [
      ['Lunch at Nopa with Sam Fri noon', 'Lunch with Sam', 'Nopa'],
      ['Lunch at Nopa w/ Sam Fri noon', 'Lunch w/ Sam', 'Nopa'],
      ['Party 6pm at 4 Privet Drive with Ana', 'Party with Ana', '4 Privet Drive'],
    ]) {
      const parsed = parseQuickEvent(line, context());
      expect(parsed.errors, line).toEqual([]);
      expect(parsed.value.title, line).toBe(title);
      expect(parsed.value.location, line).toBe(place);
    }
  });

  test('a clock with “-ish” after “at” is that clock, not a place', () => {
    for (const [line, start] of [
      ['Lunch at noon-ish', '12:00'], ['Lunch at noonish', '12:00'], ['Lunch at 1pm-ish', '13:00'], ['Lunch at 11:15ish', '11:15'],
    ]) {
      const parsed = parseQuickEvent(`${line} at HQ`, context());
      expect(parsed.errors, line).toEqual([]);
      expect(parsed.value.title, line).toBe('Lunch');
      expect(parsed.value.start, line).toBe(start);
      expect(parsed.value.location, line).toBe('HQ');
    }
  });

  test('loc: outranks “at”, and “at” never takes the whole title', () => {
    const named = parseQuickEvent('Look at the budget loc:HQ', context());
    expect(named.value.title).toBe('Look at the budget');
    expect(named.value.location).toBe('HQ');

    const whole = parseQuickEvent('At the dentist 3pm', context());
    expect(whole.errors).toEqual([]);
    expect(whole.value.title).toBe('At the dentist');
    expect(whole.value.location).toBe('');
    expect(whole.value.start).toBe('15:00');
  });

  test('requires an account qualifier for duplicate calendar names', () => {
    const duplicates = [
      calendar(1, 'Work', 'google', 'one@example.com'),
      calendar(2, 'Work', 'google', 'two@example.com'),
    ];
    const ambiguous = parseQuickEvent('2p Call cal:Work', context({ calendars: duplicates }));
    expect(ambiguous.ready).toBe(false);
    expect(ambiguous.errors.join(' ')).toContain('More than one calendar');

    const qualified = parseQuickEvent(
      '2p Call calendar:"Work@two@example.com"', context({ calendars: duplicates }),
    );
    expect(qualified.errors).toEqual([]);
    expect(qualified.value.calendarId).toBe(2);
  });

  test('a task list of the same name does not make a calendar ambiguous', () => {
    // One iCloud account, a calendar and a Reminders list both called Family:
    // no account qualifier can tell them apart, and only one takes events.
    const icloud = [
      calendar(1, 'Personal'),
      { ...calendar(2, 'Family', 'caldav', 'me@icloud.com'), account_id: 3, supports_events: false },
      calendar(3, 'Family', 'caldav', 'me@icloud.com'),
    ];
    const parsed = parseQuickEvent('2p Call cal:Family', context({ calendars: icloud }));
    expect(parsed.errors).toEqual([]);
    expect(parsed.value.calendarId).toBe(3);
  });

  test('blocks conflicting facts and provider-incompatible actions', () => {
    expect(parseQuickEvent('today tomorrow 2p Call', context()).errors.join(' '))
      .toContain('more than one date');
    expect(parseQuickEvent('2p 3p Call', context()).errors.join(' '))
      .toContain('more than one start time');
    expect(parseQuickEvent('2p Call +meet +zoom', context()).errors.join(' '))
      .toContain('both Zoom and Google Meet');
    expect(parseQuickEvent('2p Call invite a@example.com cal:Home', context()).errors.join(' '))
      .toContain('Email invitations require a Google calendar');
    expect(parseQuickEvent('2p Call +meet cal:Home', context()).errors.join(' '))
      .toContain('Google Meet can only be added');
  });

  test('preview rows state the non-editable interpretation and invite effect', () => {
    const parsed = parseQuickEvent('30m 2p Review invite tim@example.com +meet', context());
    const rows = quickPreviewRows(parsed, calendars);
    expect(rows.find((r) => r.label === 'Title')?.value).toBe('Review');
    expect(rows.find((r) => r.label === 'Video')?.value).toBe('Google Meet');
    expect(rows.find((r) => r.label === 'Guests')?.value).toContain('invitations will be emailed');
  });

  test('preview says a bare Zoom command will create a new meeting', () => {
    const parsed = parseQuickEvent('30m 2p Review +zoom', context());
    expect(quickPreviewRows(parsed, calendars).find((row) => row.label === 'Video')?.value)
      .toBe('Zoom · Create new meeting');
  });

  test('preview names the weekly days instead of only saying Weekly', () => {
    const parsed = parseQuickEvent('MWF 9am Team sync for 8 occurrences', context());
    expect(quickPreviewRows(parsed, calendars).find((row) => row.label === 'Repeats')?.value)
      .toBe('Weekly · Mon, Wed, Fri');
    expect(quickPreviewRows(parsed, calendars).find((row) => row.label === 'Ends')?.value)
      .toBe('After 8 occurrences');
  });
});
