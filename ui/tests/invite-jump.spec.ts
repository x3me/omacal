import { test, expect, type Page } from '@playwright/test';
import { APP_MON, APP_NOW, APP_SERIES_ID } from './fixtures';

// The tray's half — which destination each kind of row hands up — is in
// `components.spec.ts`. This is App's half: the calendar actually goes there.

const DAY = 86_400_000;
// Five weeks out: a different month from the fixture week's, so the title
// moving is the witness that the anchor did.
const LATER = APP_MON + 35 * DAY + 10 * 3_600_000;
const calls = (page: Page, cmd: string) =>
  page.evaluate(c => window.__harness.calls.filter(x => x.cmd === c).length, cmd);

async function open(page: Page, data: Record<string, unknown>) {
  await page.clock.setFixedTime(APP_NOW);
  await page.goto('/tests/harness/index.html?c=App&f=writable');
  await expect(page.locator('.ev').first()).toBeVisible();
  await page.evaluate(async d => { window.__harness.setResponseData(d); await window.__harness.emit('sync-finished', null); }, data);
  await page.getByRole('button', { name: /pending invitation|decline/ }).click();
}

test('clicking an invitation takes the calendar to its date and opens it', async ({ page }) => {
  await open(page, { invites: [{
    id: APP_SERIES_ID, title: 'Planning', start_ms: LATER, end_ms: LATER + 3_600_000,
    is_all_day: false, start_date: null, end_date: null,
    organizer_email: 'host@example.com', color: '#5b8def', can_respond: true,
  }] });
  const before = await page.locator('h1').textContent();
  await page.getByRole('button', { name: 'Show Planning on the calendar' }).click();

  await expect(page.locator('h1')).not.toHaveText(before ?? '');
  await expect(page.locator('h1')).toContainText('Mar');
  await expect.poll(() => calls(page, 'event_detail')).toBe(1);
  await expect(page.getByRole('group', { name: 'Pending invitations' })).toHaveCount(0);
});

test('clicking a decline takes the calendar to its date, with nothing to open', async ({ page }) => {
  await open(page, { declines: [{
    calendar_id: 1, gid: 'g', email: 'v@x.com', display_name: 'Victor', title: 'Weekly ops',
    start_ms: LATER, end_ms: LATER + 3_600_000,
    is_all_day: false, start_date: null, end_date: null, color: '#e2a03f',
  }] });
  await page.getByRole('button', { name: 'Show Weekly ops on the calendar' }).click();

  await expect(page.locator('h1')).toContainText('Mar');
  expect(await calls(page, 'event_detail')).toBe(0);
});
