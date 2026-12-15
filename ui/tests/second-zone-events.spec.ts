import { expect, test, type Page } from '@playwright/test';
import { secondClock } from '../src/lib/timefmt';

/** An event's time on the second zone's clock. The browser runs in UTC here
 *  and Kolkata is +05:30 with no DST, so each reading is a constant. What the
 *  engine calls Kolkata varies by ICU, so the name is matched as a family. */
const IST = /GMT\+5:30|IST/;

test.describe('secondClock', () => {
  // These run in Node, on whatever zone the machine is in; the main clock
  // must be a fixed one for "another day" and "the same clock" to mean much.
  const machine = process.env.TZ;
  test.beforeAll(() => { process.env.TZ = 'UTC'; });
  test.afterAll(() => {
    if (machine === undefined) delete process.env.TZ;
    else process.env.TZ = machine;
  });

  const at = (iso: string) => Date.parse(iso);

  test('reads both ends on the second clock, in the chosen format', () => {
    const start = at('2026-12-15T12:30:00Z');
    const end = at('2026-12-15T14:00:00Z');
    expect(secondClock(start, end, 'Asia/Kolkata', '24h')).toMatchObject({ start: '18:00', end: '19:30' });
    expect(secondClock(start, end, 'Asia/Kolkata', '12h')).toMatchObject({ start: '6:00 PM', end: '7:30 PM' });
  });

  test('names the weekday when the event starts on another day there', () => {
    // 20:00 on Tuesday in UTC is 01:30 on Wednesday in India.
    expect(secondClock(at('2026-12-15T20:00:00Z'), at('2026-12-15T21:00:00Z'), 'Asia/Kolkata', '24h'))
      .toMatchObject({ start: 'Wed 01:30', end: '02:30' });
  });

  test('adds nothing when it is off, unknown, or the same clock', () => {
    const start = at('2026-12-15T12:30:00Z');
    const end = at('2026-12-15T14:00:00Z');
    expect(secondClock(start, end, null, '24h')).toBeNull();
    expect(secondClock(start, end, 'Mars/Olympus_Mons', '24h')).toBeNull();
    // London is on UTC in December and an hour ahead of it in July.
    expect(secondClock(start, end, 'Europe/London', '24h')).toBeNull();
    expect(secondClock(at('2026-07-15T12:30:00Z'), at('2026-07-15T14:00:00Z'), 'Europe/London', '24h'))
      .toMatchObject({ start: '13:30', end: '15:00' });
  });

  test('names the zone as it is on the day of the event, not today', () => {
    const label = (iso: string) => secondClock(at(iso), at(iso) + 3_600_000, 'America/New_York', '24h')?.label;
    expect(label('2026-01-15T12:00:00Z')).toBe('EST');
    expect(label('2026-07-15T12:00:00Z')).toBe('EDT');
  });
});

const show = (c: string, f: string) => `/tests/harness/index.html?c=${c}&f=${f}`;
const setZone = (page: Page, zone: string | null) =>
  page.evaluate((z) => (window as any).__setSecondZone(z), zone);

test.describe('an event on two clocks', () => {
  test('a block prints its start on the second clock beside its own time', async ({ page }) => {
    await page.goto(show('EventBlock', 'ladder-120'));
    const time = page.locator('.ev em').first();
    await expect(time).toHaveText('09:00 – 11:00');

    await setZone(page, 'Asia/Kolkata');
    await expect(time).toHaveText(/^09:00 – 11:00 \(14:30 (GMT\+5:30|IST)\)$/);
    await expect(page.locator('button.ev')).toHaveAccessibleName(/09:00 to 11:00, 14:30 (GMT\+5:30|IST), Room 4A/);

    await setZone(page, null);
    await expect(time).toHaveText('09:00 – 11:00');
  });

  test('a narrow block gives the second clock its own line rather than cutting it', async ({ page }) => {
    await page.goto(show('EventBlock', 'ladder-120'));
    await setZone(page, 'Asia/Kolkata');
    const [own, second] = [page.locator('.zoned > span').first(), page.locator('.zoned > .second')];
    const tops = async () => [(await own.boundingBox())!.y, (await second.boundingBox())!.y];

    let [a, b] = await tops();
    expect(Math.abs(a - b)).toBeLessThanOrEqual(1);

    await page.locator('button.ev').evaluate((el) => {
      ((el as HTMLElement).offsetParent as HTMLElement).style.width = '120px';
    });
    [a, b] = await tops();
    expect(b - a).toBeGreaterThan(8);
    expect(await second.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  });

  test('a short block says it in its hover card, both ends', async ({ page }) => {
    await page.goto(show('EventBlock', 'ladder-60'));
    await setZone(page, 'Asia/Kolkata');
    await page.locator('button.ev').hover();
    await expect(page.locator('.tip .tw').first())
      .toHaveText(/^09:00 – 10:00 \(14:30 – 15:30 (GMT\+5:30|IST)\) · Room 4A$/);
  });

  test('the event card gives both ends, and copying the date still copies one clock', async ({ page }) => {
    await page.goto(show('EventPopover', 'room-calendar'));
    const line = page.getByTestId('popover-second-zone');
    await expect(line).toHaveCount(0);

    await setZone(page, 'Asia/Kolkata');
    await expect(line).toContainText('19:30–23:30');
    await expect(line).toContainText(IST);
    await expect(page.getByRole('button', { name: 'Copy date and time' }))
      .toHaveAttribute('data-copy-value', 'Mon, Jan 1 · 14:00–18:00');
  });

  test('an all-day event has no second clock', async ({ page }) => {
    await page.goto(show('EventPopover', 'all-day-trip'));
    await setZone(page, 'Asia/Kolkata');
    await expect(page.locator('.when')).toHaveText('Tue, Nov 24 – Sat, Dec 12 · 19 days');
    await expect(page.getByTestId('popover-second-zone')).toHaveCount(0);
  });
});
