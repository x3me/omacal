import { test, expect, type Page } from '@playwright/test';
import { APP_ALLDAY_ID, APP_MON, APP_NOW, APP_ONE_OFF_ID, APP_SERIES_DTSTART, APP_SERIES_ID } from './fixtures';

// The tray's half — which destination each kind of row hands up — is in
// `components.spec.ts`. This is App's half: the calendar actually goes there,
// and the popover that opens is about the occurrence the row was about.

const H = 3_600_000;
const DAY = 24 * H;
// Five weeks out: a different month from the fixture week's, so the title
// moving is the witness that the anchor did.
const LATER = APP_MON + 35 * DAY + 10 * H;
const calls = (page: Page, cmd: string) =>
  page.evaluate(c => window.__harness.calls.filter(x => x.cmd === c).length, cmd);
const tray = (page: Page) => page.getByRole('group', { name: 'Pending invitations' });

const invite = (o: Record<string, unknown>) => ({
  is_all_day: false, start_date: null, end_date: null,
  organizer_email: 'host@example.com', color: '#5b8def', can_respond: true, ...o,
});

async function open(page: Page, data: Record<string, unknown>) {
  await page.clock.setFixedTime(APP_NOW);
  await page.goto('/tests/harness/index.html?c=App&f=writable');
  await expect(page.locator('.ev').first()).toBeVisible();
  await page.evaluate(async d => { window.__harness.setResponseData(d); await window.__harness.emit('sync-finished', null); }, data);
  await page.getByRole('button', { name: /pending invitation|decline/ }).click();
}

test('an invitation takes the calendar to its date and its popover shows', async ({ page }) => {
  await open(page, { invites: [invite({
    id: APP_ONE_OFF_ID, title: 'Board prep', start_ms: LATER, end_ms: LATER + H,
    next: { event_id: APP_ONE_OFF_ID, start_ms: LATER, end_ms: LATER + H, date: null, end_date: null },
  })] });
  const before = await page.locator('h1').textContent();
  await page.getByRole('button', { name: 'Show Board prep on the calendar' }).click();

  await expect(page.locator('h1')).not.toHaveText(before ?? '');
  await expect(page.locator('h1')).toContainText('Mar');
  await expect(page.getByRole('dialog', { name: 'Board prep' })).toBeVisible();
  await expect(tray(page)).toHaveCount(0);
});

/**
 * #248's review: a weekly series created a year ago. Its row's `start_ms` is
 * the series' first occurrence; landing there opened a popover whose
 * **This one** answered for that year-old meeting and mailed the
 * organizer about it. The click lands on `next`, and the answer is for it.
 */
test('a repeating invitation lands on its next occurrence, and This one answers for it', async ({ page }) => {
  const firstEver = APP_SERIES_DTSTART - 52 * 7 * DAY;
  await open(page, { invites: [invite({
    id: APP_SERIES_ID, title: 'Standup', start_ms: firstEver, end_ms: firstEver + H / 2,
    next: { event_id: APP_SERIES_ID, start_ms: LATER, end_ms: LATER + H / 2, date: null, end_date: null },
  })] });
  await page.getByRole('button', { name: 'Show Standup on the calendar' }).click();

  await expect(page.locator('h1')).toContainText('Mar');
  const popover = page.getByRole('dialog', { name: 'Standup' });
  await expect(popover).toBeVisible();
  // Maybe, not No: this fixture is a meeting you organise, where No asks a
  // different question first. The scope choice after it is the same one.
  await expect(popover).toContainText('Mon, Mar 4');
  await popover.getByRole('button', { name: 'Maybe', exact: true }).click();
  await popover.getByRole('button', { name: 'This one' }).click();
  await expect.poll(() => page.evaluate(() => (window as any).__lastRespondCall)).toMatchObject({
    id: APP_SERIES_ID, response: 'tentative', scope: 'this', occurrenceStartMs: LATER,
  });
});

test('an all-day invitation lands on its calendar-zone day and its popover shows', async ({ page }) => {
  // UTC midnight of Monday 4 March: the day the row names whatever zone this
  // browser runs in, so the anchor is the date string's, not the instant's.
  const mar4 = APP_MON + 35 * DAY;
  await open(page, { invites: [invite({
    id: APP_ALLDAY_ID, title: 'Diwali', is_all_day: true,
    start_ms: mar4, end_ms: mar4 + DAY, start_date: '2024-03-04', end_date: '2024-03-04',
    next: { event_id: APP_ALLDAY_ID, start_ms: mar4, end_ms: mar4 + DAY, date: '2024-03-04', end_date: '2024-03-04' },
  })] });
  await page.getByRole('button', { name: 'Show Diwali on the calendar' }).click();

  await expect(page.locator('h1')).toContainText('Mar');
  await expect(page.getByRole('dialog', { name: 'Diwali' })).toBeVisible();
});

test('a series with no known next occurrence lands on its row\'s date and opens nothing', async ({ page }) => {
  await open(page, { invites: [invite({
    id: APP_SERIES_ID, title: 'Standup', start_ms: LATER, end_ms: LATER + H / 2, next: null,
  })] });
  await page.getByRole('button', { name: 'Show Standup on the calendar' }).click();

  await expect(page.locator('h1')).toContainText('Mar');
  expect(await calls(page, 'event_detail')).toBe(0);
  await expect(page.getByRole('dialog', { name: 'Standup' })).toHaveCount(0);
});

test('a decline takes the calendar to its date, with nothing to open', async ({ page }) => {
  await open(page, { declines: [{
    calendar_id: 1, gid: 'g', email: 'v@x.com', display_name: 'Victor', title: 'Weekly ops',
    start_ms: LATER, end_ms: LATER + H,
    is_all_day: false, start_date: null, end_date: null, color: '#e2a03f',
  }] });
  await page.getByRole('button', { name: 'Show Weekly ops on the calendar' }).click();

  await expect(page.locator('h1')).toContainText('Mar');
  expect(await calls(page, 'event_detail')).toBe(0);
});
