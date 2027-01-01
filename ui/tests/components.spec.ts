import { test, expect, type Locator, type Page } from '@playwright/test';
import {
  APP_PRIMARY_CALENDAR_ID, EXPORT_OCCURRENCE_START,
  FIXED_NOW, FORM_FALLBACK_ID, FORM_NOW, FORM_OTHER_ACCOUNT_NAME, FORM_UNWRITABLE_ID,
  FORM_UNWRITABLE_NAMES, LONG_ICS,
  MON, MONTH_2026_NOW, POPOVER_DETAILS, POPOVER_REFRESHED_DETAIL, SHARE_OCCURRENCE_START,
  TRIP_END_DATE, TRIP_FIRST_DAY, TRIP_LAST_DAY, popoverWeekWithResponse, UNBREAKABLE,
  WEEK_NOW, WEEK_NOW_INSIDE, YEAR_2026_NOW,
  APP_NOW,
} from './fixtures';
import { CALENDAR_SYNC_REMOVED, STUB_PREVIEWS } from './harness/tauri';

const show = (c: string, f: string) => `/tests/harness/index.html?c=${c}&f=${f}`;

const colourAlpha = (css: string): number => {
  const fn = css.match(/^color\([^/)]*(?:\/\s*([0-9.]+))?\)$/);
  if (fn) return fn[1] === undefined ? 1 : parseFloat(fn[1]);
  const rgb = css.match(/^rgba?\(([^)]+)\)$/);
  if (rgb) {
    const parts = rgb[1].split(/[,\s/]+/).filter(Boolean).map(parseFloat);
    return parts.length < 4 ? 1 : parts[3];
  }
  throw new Error(`unrecognised colour format, cannot assess opacity: ${css}`);
};

test.describe('WeekGrid', () => {
  test('midnight and a wake move today off yesterday', async ({ page }) => {
    // `todayStart` was a const computed at mount, so an app left running
    // overnight kept yesterday ringed while the now-line — whose column that
    // const chooses — ran off the bottom of yesterday and vanished (seen
    // live, 2026-08-19, after a night of suspend with the app open). The
    // premise that makes this assertable at all: the suite runs in UTC and
    // the fixture's days are UTC midnights, so a fake clock inside the week
    // really is "today" to the component.
    const DAY = 24 * 3_600_000;
    await page.clock.install({ time: MON + DAY + 14 * 3_600_000 }); // Tue 14:00
    await page.goto(show('WeekGrid', 'empty'));

    const ringed = page.locator('.head.today');
    await expect(ringed).toHaveCount(1);
    await expect(ringed).toContainText('TUE');
    await expect(page.locator('.col.today .now')).toBeVisible();

    // The laptop sleeps past midnight; the first thing after waking is the
    // window taking focus — the snap the fix listens for.
    await page.clock.setSystemTime(MON + 2 * DAY + 9 * 3_600_000); // Wed 09:00
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));

    await expect(page.locator('.head.today')).toHaveCount(1);
    await expect(page.locator('.head.today')).toContainText('WED');
    await expect(page.locator('.col.today .now')).toBeVisible();
  });

  test('the hour ruler grows a second clock only when settings name one', async ({ page }) => {
    await page.goto(show('WeekGrid', 'empty'));

    // Off is the default, and off is byte-for-byte the ruler the committed
    // goldens hold: one label per hour, no zone captions, 44px of gutter.
    const ruler = page.getByTestId('week-body').locator('.gutter');
    await expect(ruler.locator('span.z2')).toHaveCount(0);
    await expect(page.locator('.zl')).toHaveCount(0);

    // App's one line, played by the spec (see mount.svelte.ts). The suite
    // runs in UTC and Kolkata is +05:30 with no DST, so every conversion is
    // a constant — and the half-hour offset is the interesting case, where
    // the second clock cannot just repeat the primary's digits.
    await page.evaluate(() => (window as any).__setSecondZone('Asia/Kolkata'));

    // The ruler's own spans, not the head's caption — which wears `.z2`
    // too, for the same lane.
    const z2 = ruler.locator('span.z2');
    await expect(z2).toHaveCount(24);
    await expect(z2.first()).toHaveText('05:30'); // the 00:00 UTC rule
    await expect(z2.nth(9)).toHaveText('14:30');  // the 09:00 UTC rule

    // Both clocks are captioned once there are two — the convenience zone
    // in the outer lane, the grid's own beside its columns. What the
    // engine calls Kolkata varies by ICU ("GMT+5:30" here, "IST" in an
    // Indian locale), so the assertion accepts the family, not one string.
    await expect(page.locator('.zl.z2')).toHaveText(/GMT\+5:30|IST/);
    await expect(page.locator('.zl.z1')).toHaveText(/UTC|GMT/);
  });

  // `WeekGrid` reads the real clock three times — `todayStart` at mount (the
  // accent day-number pill and the `.col.today` tint), `nowMs` for the
  // current-time line, and `Date.now()` again for where the grid opens
  // scrolled to. Every fixture here is anchored on `MON`, a Monday in 2024, so
  // none of those marks rendered into the two committed baselines — but only
  // because the *run date* fell outside that week, which nothing asserted.
  //
  // Freezing it makes that a property of the suite rather than of the calendar.
  // Before `page.goto`, because the component reads the clock at mount; same
  // mechanism as `MonthGrid`'s `MONTH_2026_NOW` and `YearGrid`'s
  // `YEAR_2026_NOW` above.
  test.beforeEach(async ({ page }) => {
    await page.clock.setFixedTime(WEEK_NOW);
  });

  test('renders an empty week', async ({ page }) => {
    await page.goto(show('WeekGrid', 'empty'));
    await expect(page.locator('.col')).toHaveCount(7);
    await expect(page).toHaveScreenshot('weekgrid-empty.png');
  });

  /** The forecast in the day headers: each covered day draws its *own* sky
   *  and high — three distinct buckets, so a map read off by one would
   *  redden — and a day past the horizon draws nothing rather than a guess.
   *  Absence is the other half of the contract: without the prop (every
   *  other fixture) no header ever grows a sky. */
  test('a day header carries the forecast for its own day, and only then', async ({ page }) => {
    await page.goto(show('WeekGrid', 'weather'));
    const wx = page.locator('.head .wx');
    await expect(wx).toHaveCount(3);
    await expect(wx.nth(0)).toHaveText('31°');
    // No `title=`: the native tooltip is unstylable and ghosts on
    // translucent compositors (EventBlock's doctrine, applied here).
    await expect(wx.nth(0)).not.toHaveAttribute('title', /./);
    await expect(wx.nth(2)).toHaveText('2°');
    // Thursday is past the horizon: same header, no sky.
    await expect(page.locator('.head').nth(4).locator('.wx')).toHaveCount(0);

    await page.goto(show('WeekGrid', 'empty'));
    await expect(page.locator('.head .wx')).toHaveCount(0);
  });

  // The same fixture as the test above, read through the Fahrenheit rune —
  // 31°C → 87.8°F → 88°, 2°C → 35.6°F → 36°. Pins the conversion reaching
  // the header, not just `temperature.ts`'s own arithmetic (`temperature.spec.ts`
  // covers that directly).
  test('a day header converts to Fahrenheit when that unit is chosen', async ({ page }) => {
    await page.goto(show('WeekGrid', 'weather'));
    await page.evaluate(() => (window as any).__setTemperatureUnit('fahrenheit'));
    const wx = page.locator('.head .wx');
    await expect(wx.nth(0)).toHaveText('88°');
    await expect(wx.nth(2)).toHaveText('36°');
  });

  // Without this, `WEEK_NOW` is unfalsifiable: a `WeekGrid` that had lost the
  // today-highlight and the current-time line entirely would satisfy every
  // other spec in this block and both baselines, because none of them ever
  // renders a week containing today. Moving the clock *into* `MON`'s week is
  // what makes "the goldens show no today marks" a statement about the clock
  // rather than about the component being incapable of drawing them.
  test('the today-highlight and the current-time line appear when today is on screen', async ({ page }) => {
    await page.clock.setFixedTime(WEEK_NOW_INSIDE);
    await page.goto(show('WeekGrid', 'empty'));
    await expect(page.locator('.col')).toHaveCount(7);

    // Wednesday, and *only* Wednesday: a component that flagged every column
    // would pass a check aimed at one of them.
    const flagged: number[] = [];
    for (let i = 0; i < 7; i++) {
      if ((await page.locator('.col').nth(i).getAttribute('class'))?.includes('today')) flagged.push(i);
    }
    expect(flagged, 'exactly the third column is today').toEqual([2]);

    // And the line is drawn at the hour it is, not merely present: 10:30 of a
    // 24-hour day is 43.75% down the column.
    const line = page.locator('.now');
    await expect(line).toHaveCount(1);
    const pct = await line.evaluate((el) => parseFloat((el as HTMLElement).style.top));
    expect(pct).toBeCloseTo(100 * (10.5 / 24), 1);
  });

  /**
   * The current-time line reads `--now`, and `--error` cannot touch it.
   *
   * This is the whole reason task #52 was not a `sed`. `#e2564a` was written
   * literally in six places, and two of them were this line and its dot —
   * the same hex meaning something completely different from "something went
   * wrong". Collapsing all six onto one `--error` would have coupled them:
   * a theme wanting a calmer "now" indicator would have silently restyled
   * every error message in the app, and nothing would have failed.
   *
   * So the assertion is not that the line is red. It is that moving `--error`
   * leaves it alone and moving `--now` does not.
   */
  test('the current-time line follows --now and is untouched by --error', async ({ page }) => {
    await page.clock.setFixedTime(WEEK_NOW_INSIDE);
    await page.goto(show('WeekGrid', 'empty'));
    const line = page.locator('.now');
    await expect(line).toHaveCount(1);

    const lineColour = () =>
      line.evaluate((el) => getComputedStyle(el).getPropertyValue('border-top-color'));
    // `::before` is the 7px dot, and it takes the same variable — read
    // separately, because a rule that moved the line and left the dot behind
    // is exactly the kind of half-done change this is here to catch.
    const dotColour = () =>
      line.evaluate((el) => getComputedStyle(el, '::before').getPropertyValue('background-color'));
    const setVar = (name: string, value: string) =>
      page.evaluate(([n, v]) => document.documentElement.style.setProperty(n, v), [name, value]);

    // Same reasoning as the header's: no golden renders this line, because
    // every fixture here is a week that does not contain today. Without this
    // assertion `--now` could be published as any colour at all and the whole
    // suite would stay green.
    expect(await lineColour(), 'the current-time colour changed value').toBe('rgb(226, 86, 74)');

    const before = await lineColour();
    const dotBefore = await dotColour();

    await setVar('--error', 'rgb(0, 255, 0)');
    expect(await lineColour(), '--error reached the current-time line').toBe(before);
    expect(await dotColour(), '--error reached the current-time dot').toBe(dotBefore);

    await setVar('--now', 'rgb(0, 0, 255)');
    expect(await lineColour(), 'the line does not read --now').toBe('rgb(0, 0, 255)');
    expect(await dotColour(), 'the dot does not read --now').toBe('rgb(0, 0, 255)');
  });

  // The other half of the pair, and the one the baselines rest on.
  test('neither mark is drawn for a week that does not contain today', async ({ page }) => {
    await page.goto(show('WeekGrid', 'empty'));
    await expect(page.locator('.col')).toHaveCount(7);
    await expect(page.locator('.col.today')).toHaveCount(0);
    await expect(page.locator('.now')).toHaveCount(0);
  });

  // Task 10. Exactly on the 10:00 line, which is where somebody aims to make a
  // 10:00 meeting — and the one place the empty-space target does not receive
  // the click unless the hour rules are made transparent to the pointer. They
  // are positioned after it in the column, so a point within half a pixel of a
  // line returns `.rule` from `elementFromPoint` without
  // `pointer-events: none`; measured in both engines. A 1px dead band every
  // two hours is not something a user would ever report as a bug, only as the
  // app "sometimes not doing anything".
  test('clicking exactly on an hour line still asks for a new event there', async ({ page }) => {
    await page.goto(show('WeekGrid', 'empty'));
    const col = page.locator('.col').first();
    const box = (await col.boundingBox())!;
    await col.click({ position: { x: box.width / 2, y: box.height * (10 / 24) } });
    expect(await page.evaluate(() => (window as any).__lastCreate)).toMatchObject({
      startMs: MON + 10 * 3_600_000,
    });
  });

  // The same guard for the current-time line, which is the worse of the two:
  // it is 1.5px plus a 7px dot, and it crawls down today's column all day, so
  // the dead band it makes is both bigger and moving.
  //
  // I first left this unspec'd on the grounds that reaching `.now` needed a
  // fixture whose week moves with the calendar. That was wrong, and the fix is
  // the pattern this suite already uses for `YearGrid`'s today-highlight: the
  // fixture stays fixed in the past and the *clock* moves to it. Frozen at
  // 10:20 on `MON` itself, the first column becomes today, `.now` renders at
  // 10:20 — and the click at 10:00 lands on the hour line while the dot sits
  // 20 minutes below, so this covers `.rule` and `.now` at once without
  // needing to know exactly where the dot fell.
  test('the current-time line does not swallow a click either', async ({ page }) => {
    await page.clock.setFixedTime(MON + 10 * 3_600_000 + 20 * 60_000);
    await page.goto(show('WeekGrid', 'empty'));
    await expect(page.locator('.col.today .now')).toHaveCount(1);

    const col = page.locator('.col').first();
    const box = (await col.boundingBox())!;
    // Straight through the dot: it is drawn by `.now::before` at the line's
    // own left edge, so this is the pixel most likely to be intercepted.
    await col.click({ position: { x: 3, y: box.height * (10 + 20 / 60) / 24 } });
    expect(await page.evaluate(() => (window as any).__lastCreate)).toMatchObject({
      startMs: MON + 10 * 3_600_000,
    });
  });

  test('renders overlaps side by side', async ({ page }) => {
    await page.goto(show('WeekGrid', 'populated'));
    // Thursday's two identical-time meetings must not sit on top of each other.
    const blocks = page.locator('.col').nth(3).locator('.ev');
    await expect(blocks).toHaveCount(2);
    const a = await blocks.nth(0).boundingBox();
    const b = await blocks.nth(1).boundingBox();
    expect(a && b).toBeTruthy();
    expect(a!.x + a!.width).toBeLessThanOrEqual(b!.x + 1);
    await expect(page).toHaveScreenshot('weekgrid-populated.png');
  });

  /** #77: the resize existed and its cursor was correct, but the band is 6px
   *  of a ~68px block with nothing marking it — so it read as missing rather
   *  than hidden, against a Google Calendar comparison where the handle is
   *  drawn. Probed on the real grid before changing anything: the top 0-5px
   *  and the bottom 5px already answered `ns-resize`, the middle `grab`.
   *
   *  So the fix is something to aim at, not a wider target — widening the
   *  band to 8 would put the no-edges threshold at 24px, which is exactly a
   *  half-hour block at the zoom floor, and short blocks would have lost
   *  their edges to buy discoverability for long ones. */
  test('an event grows a handle where it can be resized, only while hovered', async ({ page }) => {
    await page.goto('/tests/harness/index.html?c=WeekGrid&f=populated');
    const block = page.locator('.ev').first();
    await expect(block).toBeVisible();
    const grip = block.locator('.grip').first();

    // At rest it is a cursor and nothing more — which is what keeps the
    // committed screenshots honest, since they never hover.
    const bare = await grip.evaluate((el) =>
      getComputedStyle(el, '::after').getPropertyValue('content'));
    expect(bare, 'a block at rest drew a handle').toBe('none');

    await block.hover();
    const shown = await grip.evaluate((el) => {
      const s = getComputedStyle(el, '::after');
      return { content: s.content, width: s.width, background: s.backgroundColor };
    });
    expect(shown.content, 'hovering drew no handle').not.toBe('none');
    expect(parseFloat(shown.width)).toBeGreaterThan(8);
    expect(shown.background).not.toBe('rgba(0, 0, 0, 0)');
  });

  test('a one-day grid renders a single column', async ({ page }) => {
    await page.goto('/tests/harness/index.html?c=WeekGrid&f=single-day');
    await expect(page.locator('.col')).toHaveCount(1);
  });

  // Whole-branch review, finding 4: `.col` counting alone never noticed that
  // `--cols` had gone back to a hard-coded 7 — the single column still
  // existed, it was just drawn in the first seventh of the grid (172px of
  // 1248) with six-sevenths of the screen blank beside it. `--cols` exists to
  // produce this geometry, so the geometry is what has to be asserted.
  test('a one-day grid gives the day the whole width', async ({ page }) => {
    await page.goto('/tests/harness/index.html?c=WeekGrid&f=single-day');
    const col = page.locator('.col');
    await expect(col).toHaveCount(1);
    const colBox = (await col.boundingBox())!;
    const gridBox = (await page.getByTestId('week-body').boundingBox())!;
    // Everything but the 44px hour gutter. 0.9 sits well clear of both
    // outcomes — ~0.965 correct, ~0.138 with the column stuck at one seventh.
    expect(colBox.width / gridBox.width).toBeGreaterThan(0.9);
  });

  test("a drag rewrites the card's own clock as it goes", async ({ page }) => {
    // Moving a block used to move the pixels and leave the label lying — the
    // card kept saying 11:00 while sitting on 12:00, and the truth arrived
    // only after the drop's confirm-and-reload (2026-08-21, by request).
    // The label reads the drag's own `landed`, the exact span a drop would
    // write, so mid-drag is when this must already be true.
    await page.goto(show('WeekGrid', 'populated'));
    const b = page.getByRole('button', { name: /^Excitel weekly,/ });
    const box = (await b.boundingBox())!;
    const col = (await page.locator('.col').first().boundingBox())!;
    const hour = col.height / 24;

    // Move down one hour: the whole span slides, 11:00–12:00 → 12:00–13:00,
    // and the accessible name says so before anything is released.
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2 + hour, { steps: 4 });
    await expect(page.getByRole('button', { name: /^Excitel weekly, 12:00 to 13:00/ }))
      .toBeVisible();
    // Escape puts it back — the label with it.
    await page.keyboard.press('Escape');
    await page.mouse.up();
    await expect(page.getByRole('button', { name: /^Excitel weekly, 11:00 to 12:00/ }))
      .toBeVisible();

    // Resize by the bottom edge to two hours: past the 90-minute rung of the
    // density ladder, so the card's own time line *appears* mid-drag — and
    // reads the stretched span, not the stored one.
    await page.mouse.move(box.x + box.width / 2, box.y + box.height - 3);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height - 3 + hour, { steps: 4 });
    await expect(b.locator('em').first()).toHaveText('11:00 – 13:00');
    await page.keyboard.press('Escape');
    await page.mouse.up();
    // Back to an hour: the time line is gone again, leaving only the meta
    // line — the ladder stepped back down with the cancelled span.
    await expect(b.locator('em')).toHaveText(['Meet']);
  });

  test('overlapping events fan out fully in a one-day grid', async ({ page }) => {
    // Spec §4: Day always fans out rather than stacking into columns — there is
    // width to spare and no reason to compress.
    await page.goto('/tests/harness/index.html?c=WeekGrid&f=single-day-overlap');
    const blocks = page.locator('.col .ev');
    await expect(blocks).toHaveCount(2);
    const a = await blocks.nth(0).boundingBox();
    const b = await blocks.nth(1).boundingBox();
    expect(a!.x).not.toBe(b!.x);
    // 80 is not a day/week boundary — a day-wide half renders around 600px,
    // a week-wide one around 82px. It is only a sanity floor against "fanned
    // but squeezed to nothing"; do not tune it as if it separated the two.
    expect(Math.min(a!.width, b!.width)).toBeGreaterThan(80);
  });
});

// Fix round 1: `EventPopover`'s own specs mount it standalone against a
// fixture that already carries the right `occurrenceStartMs` — they can only
// prove the popover honours its own prop, never that `WeekGrid` computed
// that prop correctly from the clicked block in the first place. These
// specs click a real block in a real `WeekGrid` instead, exercising
// `openPopover` end to end: the trap itself, the supersession guard, the
// load-failure close, the after-paint refresh, and the optimistic restyle.
test.describe('WeekGrid popover flow', () => {
  const show = (f: string) => `/tests/harness/index.html?c=WeekGrid&f=${f}`;

  test('a queued RSVP restyles immediately, survives reopening, and rolls back after closing', async ({ page }) => {
    await page.goto(show('popover'));
    await page.evaluate(() => window.__harness.holdNextEventCall('respond_to_event', 42));
    const block = page.getByRole('button', { name: 'Standup' });
    await block.click();
    await page.getByRole('button', { name: 'Yes', exact: true }).click();
    await page.getByRole('button', { name: 'This one' }).click();
    await expect(block).toHaveClass(/accepted/);
    await page.locator('.scrim').click();
    await block.click();
    await expect(page.getByRole('button', { name: 'Yes', exact: true })).toHaveClass(/chosen/);
    await expect(page.getByRole('button', { name: 'Yes', exact: true })).toBeDisabled();
    await page.locator('.scrim').click();
    await page.evaluate(() => window.__harness.rejectEventCall('respond_to_event', 42, 'Could not save response.'));
    await expect(block).toHaveClass(/needsAction/);
  });

  test("responding sends the clicked block's own start, not the series DTSTART", async ({ page }) => {
    await page.goto(show('popover'));
    await page.getByRole('button', { name: 'Standup' }).click();
    await expect(page.locator('.pop')).toBeVisible();
    await page.getByRole('button', { name: 'No' }).click();
    await page.getByRole('button', { name: 'This one' }).click();
    const call = await page.evaluate(() => (window as any).__lastRespondCall);
    // POPOVER_DETAILS[42].start_ms (the series DTSTART) vs the block's own
    // start_ms (POPOVER_RECURRING's, the fourth occurrence) — see fixtures.ts.
    expect(call.occurrenceStartMs).toBe(POPOVER_DETAILS[42].start_ms + 3 * 24 * 3_600_000);
    expect(call.occurrenceStartMs).not.toBe(POPOVER_DETAILS[42].start_ms);
  });

  // Task 10, and the same property as the spec above through a different code
  // path: Edit and Delete hand the caller an `Occurrence`, and its `startMs`
  // must be the clicked block's, never `detail.start_ms`. Both controls in one
  // spec, because they are the same relay called twice — and the popover has
  // to be gone by the time either lands, or the form would open behind a scrim
  // that is still there.
  test('edit and delete hand up the clicked block, and close the popover', async ({ page }) => {
    const seriesStart = POPOVER_DETAILS[42].start_ms;
    const blockStart = seriesStart + 3 * 24 * 3_600_000;

    await page.goto(show('popover'));
    await page.getByRole('button', { name: 'Standup' }).click();
    await expect(page.locator('.pop')).toBeVisible();
    await page.getByRole('button', { name: 'Edit' }).click();
    await expect(page.locator('.pop')).toHaveCount(0);
    const edit = await page.evaluate(() => (window as any).__lastEdit);
    expect(edit.occurrence.startMs).toBe(blockStart);
    expect(edit.occurrence.startMs).not.toBe(seriesStart);
    expect(edit.occurrence.endMs).toBe(blockStart + 30 * 60_000);

    await page.getByRole('button', { name: 'Standup' }).click();
    await expect(page.locator('.pop')).toBeVisible();
    await page.getByRole('button', { name: 'Delete' }).click();
    await expect(page.locator('.pop')).toHaveCount(0);
    const del = await page.evaluate(() => (window as any).__lastDelete);
    expect(del.occurrence.startMs).toBe(blockStart);
    expect(del.occurrence.startMs).not.toBe(seriesStart);
  });

  test('Ctrl+C hands up the clicked block, closes the popover and says so', async ({ page }) => {
    const seriesStart = POPOVER_DETAILS[42].start_ms;
    const blockStart = seriesStart + 3 * 24 * 3_600_000;

    await page.goto(show('popover'));
    await page.getByRole('button', { name: 'Standup' }).click();
    await expect(page.locator('.pop')).toBeVisible();
    await page.keyboard.press('Control+c');
    // The same occurrence discipline as Edit and Delete: the clicked block's
    // own start, never the series DTSTART.
    const copy = await page.evaluate(() => (window as any).__lastCopy);
    expect(copy.occurrence.startMs).toBe(blockStart);
    expect(copy.occurrence.startMs).not.toBe(seriesStart);
    // The paste lands on the grid behind the card, so the card goes.
    await expect(page.locator('.pop')).toHaveCount(0);
    expect(await page.evaluate(() => (window as any).__lastDone)).toBe('Event copied, Ctrl+V to paste');
  });

  test('Ctrl+C over selected text stays native copy, not an event copy', async ({ page }) => {
    await page.goto(show('popover'));
    await page.getByRole('button', { name: 'Standup' }).click();
    await expect(page.locator('.pop')).toBeVisible();
    // A real selection inside the panel — the chord must keep its older
    // meaning for it.
    await page.evaluate(() => {
      const h = document.querySelector('.pop h2, .pop h3, .pop [class*=title]') ??
        document.querySelector('.pop');
      const range = document.createRange();
      range.selectNodeContents(h!);
      const sel = window.getSelection()!;
      sel.removeAllRanges();
      sel.addRange(range);
    });
    await page.keyboard.press('Control+c');
    expect(await page.evaluate(() => (window as any).__lastCopy)).toBeNull();
  });

  test('a successful response restyles the clicked block without a refetch', async ({ page }) => {
    await page.goto(show('popover'));
    const block = page.getByRole('button', { name: 'Standup' });
    await expect(block).toHaveClass(/needsAction/);
    await block.click();
    await page.getByRole('button', { name: 'No' }).click();
    await page.getByRole('button', { name: 'This one' }).click();
    await expect(block).toHaveClass(/declined/);
  });

  test('closing the popover mid-RSVP still restyles the block once the response lands', async ({ page }) => {
    // `detail` inside EventPopover is a live prop, not a snapshot: closing
    // the popover (the scrim, here) while `respondToEvent` is still in
    // flight sets WeekGrid's own `detail` to null, and `respond()`'s
    // closure keeps running regardless — exactly the case `onresponded`'s
    // restyle exists to still get right.
    await page.goto(show('popover'));
    await page.evaluate(() => window.__harness.holdNextEventCall('respond_to_event', 42));
    const block = page.getByRole('button', { name: 'Standup' });
    await block.click();
    await expect(page.locator('.pop')).toBeVisible();
    await page.getByRole('button', { name: 'No' }).click();
    await page.getByRole('button', { name: 'This one' }).click(); // parked mid-flight
    await page.locator('.scrim').click(); // close before the response lands
    await expect(page.locator('.pop')).toHaveCount(0);
    await page.evaluate(
      (detail) => window.__harness.releaseEventCall('respond_to_event', 42, detail),
      POPOVER_DETAILS[42],
    );
    await expect(block).toHaveClass(/declined/);
  });

  test('the popover updates in place once the after-paint refresh lands', async ({ page }) => {
    await page.goto(show('popover'));
    await page.evaluate(() => window.__harness.holdNextEventCall('refresh_event', 50));
    await page.getByRole('button', { name: 'Sync' }).click();
    await expect(page.locator('.loc')).toHaveText('Room A');
    await page.evaluate(
      (detail) => window.__harness.releaseEventCall('refresh_event', 50, detail),
      POPOVER_REFRESHED_DETAIL,
    );
    await expect(page.locator('.loc')).toHaveText('Room B');
  });

  test('a failed load never shows an empty popover, and never shows nothing either', async ({ page }) => {
    await page.goto(show('popover'));
    await page.evaluate(() => window.__harness.failNextEventCall('event_detail', 60, 'offline'));
    await page.getByRole('button', { name: 'Event A' }).click();
    await expect(page.locator('.pop')).toHaveCount(0);
    // Closing in silence made a failed fetch look exactly like a dead
    // control — reported 2026-09-04 as "I press an all-day event and
    // nothing happens". The grid has no error line of its own, so it hands
    // the failure to App, which has one.
    await expect.poll(() => page.evaluate(() => (window as any).__lastGridError))
      .toContain('offline');
  });

  test('a late failure for a superseded click does not close a popover that opened after it', async ({ page }) => {
    // The failure counterpart to the "stale detail" spec below: block A's
    // load is still in flight when B is opened and succeeds; A's load then
    // fails. Without the `isSelected` guard on the catch branch, that late
    // failure would call `closePopover()` unconditionally and tear down
    // B's already-open, already-successful popover.
    await page.goto(show('popover'));
    await page.evaluate(() => window.__harness.holdNextEventCall('event_detail', 60));
    await page.getByRole('button', { name: 'Event A' }).click(); // parked
    await page.getByRole('button', { name: 'Event B' }).click(); // succeeds
    await expect(page.locator('.pop h2')).toHaveText('Event B');
    await page.evaluate(() => window.__harness.rejectEventCall('event_detail', 60, 'offline'));
    await expect(page.locator('.pop')).toBeVisible();
    await expect(page.locator('.pop h2')).toHaveText('Event B');
  });

  test('a stale detail arriving after a second block was opened is ignored', async ({ page }) => {
    await page.goto(show('popover'));
    await page.evaluate(() => window.__harness.holdNextEventCall('event_detail', 60));
    await page.getByRole('button', { name: 'Event A' }).click(); // parked
    await page.getByRole('button', { name: 'Event B' }).click(); // answers immediately
    await expect(page.locator('.pop h2')).toHaveText('Event B');
    await page.evaluate(
      (detail) => window.__harness.releaseEventCall('event_detail', 60, detail),
      POPOVER_DETAILS[60],
    );
    // Still B — the late arrival for A must not clobber what's on screen.
    await expect(page.locator('.pop h2')).toHaveText('Event B');
  });

  test('an override survives a payload that still disagrees with the baseline it was recorded against', async ({ page }) => {
    await page.goto(show('popover'));
    const block = page.getByRole('button', { name: 'Standup' });
    await block.click();
    await page.getByRole('button', { name: 'No' }).click();
    await page.getByRole('button', { name: 'This one' }).click();
    await expect(block).toHaveClass(/declined/);

    // A fresh sync lands (what App.svelte's loadWeek does after a real
    // sync — replaces `week` wholesale), but Standup's own response in it
    // still reads 'needsAction', exactly what it was when the override was
    // recorded. Nothing has actually caught up yet, so the override must
    // still win.
    await page.evaluate((week) => (window as any).__setWeek(week), popoverWeekWithResponse(42, 'needsAction'));
    await expect(block).toHaveClass(/declined/);
  });

  test('an override clears once the payload moves off the baseline it was recorded against', async ({ page }) => {
    await page.goto(show('popover'));
    const block = page.getByRole('button', { name: 'Standup' });
    await block.click();
    await page.getByRole('button', { name: 'No' }).click();
    await page.getByRole('button', { name: 'This one' }).click();
    await expect(block).toHaveClass(/declined/);

    // A fresh sync lands with a response that differs from the baseline —
    // accepted from another device, or anything else. Without eviction, the
    // override would keep masking every future payload for the rest of the
    // session; the payload must win once it actually disagrees.
    await page.evaluate((week) => (window as any).__setWeek(week), popoverWeekWithResponse(42, 'accepted'));
    await expect(block).toHaveClass(/accepted/);
    await expect(block).not.toHaveClass(/declined/);
  });

  test('a late failure for one occurrence does not close a popover open for a different occurrence sharing the same id', async ({ page }) => {
    // Coverage gap: every other fixture here has at most one occurrence per
    // store row id, so dropping `start_ms` from `isSelected` (leaving only
    // `id`) still passed every other spec in this file. Two occurrences of
    // one series, sharing an id, close it.
    await page.goto(show('popover-two-occurrences'));
    await page.evaluate(() => window.__harness.holdNextEventCall('event_detail', 70));
    await page.getByRole('button', { name: 'Daily sync 1' }).click(); // parked
    await page.getByRole('button', { name: 'Daily sync 2' }).click(); // same id, different start_ms — succeeds
    await expect(page.locator('.pop')).toBeVisible();
    await page.evaluate(() => window.__harness.rejectEventCall('event_detail', 70, 'offline'));
    // Occurrence 1's late failure must not close occurrence 2's popover —
    // it would, if `isSelected` compared `id` alone.
    await expect(page.locator('.pop')).toBeVisible();
  });

  // `commands::assemble_week` routes every `is_all_day` event into
  // `all_day_events` and never into a day column, so a band chip is the only
  // representation one ever gets. The chips were plain `<div>`s carrying a
  // `title` and nothing else — no click, no role, no tab stop — which meant
  // an all-day off-site with a guest list simply could not be opened.
  test('an all-day chip opens the popover with its guest list', async ({ page }) => {
    await page.goto(show('popover-all-day'));
    await page.getByRole('button', { name: 'Team off-site' }).click();
    await expect(page.locator('.pop h2')).toHaveText('Team off-site');
    const guests = page.locator('.pop .guest');
    await expect(guests).toHaveCount(2);
    // `.who` rather than the row: the row also carries the status glyph and a
    // visually-hidden status word, and asserting on the whole row would break
    // every time either changes while proving nothing extra about who is here.
    await expect(guests.nth(0).locator('.who')).toHaveText('Ana');
    await expect(guests.nth(1).locator('.who')).toContainText('(you)');
  });

  test('an all-day chip opens from the keyboard, not only the mouse', async ({ page }) => {
    // Free with a real `<button>`, and only with one: a `<div role="button">`
    // would need its own keydown handler, and a bare `<div>` — what this was
    // — is not reachable by Tab at all. Following `EventBlock`'s element
    // choice is what makes this pass with no key handling in `AllDayBand`.
    await page.goto(show('popover-all-day'));
    await page.getByRole('button', { name: 'Team off-site' }).focus();
    await page.keyboard.press('Enter');
    await expect(page.locator('.pop h2')).toHaveText('Team off-site');
  });

  // The one that matters. All-day occurrences are contiguous by construction
  // — each ends exactly where the next begins — which is the shape the
  // backend's instance lookup resolves most delicately, and why the bracket
  // fix and the body-provenance fix had to land before this path was opened
  // at all. If the chip passed anything but its own `start_ms`, the RSVP
  // would land on the series' first day with `sendUpdates=all`.
  test("an all-day recurring RSVP sends the clicked day, not the series start", async ({ page }) => {
    await page.goto(show('popover-all-day'));
    await page.getByRole('button', { name: 'Diwali' }).click();
    await expect(page.locator('.pop')).toBeVisible();
    await page.getByRole('button', { name: 'No' }).click();
    await page.getByRole('button', { name: 'This one' }).click();
    const call = await page.evaluate(() => (window as any).__lastRespondCall);
    // POPOVER_DETAILS[81].start_ms is the series DTSTART; the clicked chip is
    // the third day of the series — see fixtures.ts.
    expect(call.occurrenceStartMs).toBe(POPOVER_DETAILS[81].start_ms + 2 * 24 * 3_600_000);
    expect(call.occurrenceStartMs).not.toBe(POPOVER_DETAILS[81].start_ms);
    expect(call.scope).toBe('this');
  });
});

test.describe('EventBlock duration ladder', () => {
  test('cards leave one pixel of grid at each vertical edge', async ({ page }) => {
    await page.goto(show('EventBlock', 'ladder-60'));
    const frame = (await page.locator('#app').boundingBox())!;
    const event = page.locator('.ev');
    const card = (await event.boundingBox())!;
    // The fixture's nominal geometry is 20% down a 480px frame and one hour
    // (1/24) tall: 96px and 20px. The painted card gives one pixel back at
    // each edge without changing the event's calendar-time geometry.
    expect(card.y - frame.y).toBeCloseTo(97, 1);
    expect(card.height).toBeCloseTo(18, 1);

    // The exposed strip crosses an hourly rule for some meetings but not
    // others. A one-pixel background mask above and below the card keeps those
    // two cases the same weight instead of alternating thick and thin gaps.
    const shadow = await event.evaluate((el) => getComputedStyle(el).boxShadow);
    expect(shadow).toMatch(/0px -1px 0px/);
    expect(shadow).toMatch(/0px 1px 0px/);
  });

  test('15 minutes shows title only', async ({ page }) => {
    await page.goto(show('EventBlock', 'ladder-15'));
    await expect(page.locator('.ev b')).toHaveText('Sync w/ Ivan');
    await expect(page.locator('.ev em')).toHaveCount(0);
  });

  test('60 minutes adds one meta line', async ({ page }) => {
    await page.goto(show('EventBlock', 'ladder-60'));
    await expect(page.locator('.ev em')).toHaveCount(1);
  });

  test('120 minutes gives the time its own line', async ({ page }) => {
    await page.goto(show('EventBlock', 'ladder-120'));
    await expect(page.locator('.ev em')).toHaveCount(2);
  });

  test('the ends wear the resize cursor, exactly where a press would resize', async ({ page }) => {
    // The resize itself has worked since 856406b; what was missing was any
    // way to know it was there — the block's only cursor was `grab`, so the
    // feature shipped invisible (reported 2026-08-26 as a request for the
    // feature that already existed). The grips carry `ns-resize` over
    // `edgeAt`'s own bands — same constant, same short-block rule — and this
    // asserts the promise matches the behaviour on both sides of that rule.
    await page.goto(show('EventBlock', 'ladder-60'));
    const grips = page.locator('.grip');
    await expect(grips).toHaveCount(2);
    for (const g of await grips.all()) {
      expect(await g.evaluate((el) => getComputedStyle(el).cursor)).toBe('ns-resize');
    }

    // A 15-minute block has no edges at all — `edgeAt` answers null there,
    // so every press stays the move gesture — and it must therefore make
    // no resize promise either.
    await page.goto(show('EventBlock', 'ladder-15'));
    await expect(page.locator('.ev')).toBeVisible();
    await expect(page.locator('.grip')).toHaveCount(0);
  });
});

// The frame is `.ev`, not `#app`, and that is the whole point of these four.
//
// `#app` here is the 220x480 box `mount.svelte.ts` gives an absolutely
// positioned block. The block itself is `placed(0.2, 15 / 1440)` — 1.042% of
// that height, so **1,100 of the golden's 105,600 pixels**. Against the
// `maxDiffPixelRatio: 0.01` this suite used to run, the allowance was 1,056:
// the entire subject of the screenshot could be erased and the assertion came
// within 44 pixels of still passing. A golden that cannot notice its subject
// disappearing is not witnessing anything.
//
// Framing the element instead makes every pixel in the image a pixel of the
// thing under test, which is what `AllDayBand chip corners` below already does
// and for the same reason. What these four witness is unchanged and is stated
// by `EventBlock.svelte` itself: "State is carried by the fill, so it survives
// at 15 minutes tall." At this size there is no room for the title or the meta
// line, so the fill, the dashed ring and the spine are the whole of it.
test.describe('EventBlock RSVP states at 15 minutes', () => {
  for (const state of ['accepted', 'needsAction', 'tentative', 'declined']) {
    test(`${state} is visually distinct`, async ({ page }) => {
      await page.goto(show('EventBlock', `rsvp-${state}-15`));
      await expect(page.locator('.ev')).toHaveClass(new RegExp(state));
      await expect(page.locator('.ev')).toHaveScreenshot(`rsvp-${state}-15.png`);
    });
  }

  // `?` means maybe here too — one language across the grid and the popover.
  // Both halves asserted, because a marker that moved to the wrong state
  // passes either test alone.
  test('a maybe carries its marker', async ({ page }) => {
    await page.goto(show('EventBlock', 'rsvp-tentative-15'));
    await expect(page.locator('.ev .rs')).toHaveText('?');
  });

  test('an unanswered invite carries no letter, only its dashed ring', async ({ page }) => {
    await page.goto(show('EventBlock', 'rsvp-needsAction-15'));
    await expect(page.locator('.ev .rs')).toHaveCount(0);
  });
});

// The hover tooltip. Ours, not the webview's: `title=` renders as the
// engine's native tooltip, which no stylesheet can reach — engine-grey on
// engine-black, invisible on a dark theme — and it named the event without
// answering *when*, the one thing a block too short for its time line
// cannot say (fixture: 60 minutes, below the 90-minute time-line rung).
test.describe('EventBlock tooltip', () => {
  test('hovering says the whole story: title, times, place', async ({ page }) => {
    await page.goto(show('EventBlock', 'ladder-60'));
    const ev = page.locator('.ev');

    // The native tooltip is gone — leaving it would show two.
    expect(await ev.getAttribute('title')).toBeNull();
    // A screen reader hears what the card shows, from the button itself.
    await expect(ev).toHaveAttribute(
      'aria-label', 'Excitel weekly, 09:00 to 10:00, Room 4A');

    await ev.hover();
    const tip = page.locator('.tip');
    await expect(tip).toContainText('Excitel weekly');
    await expect(tip).toContainText('09:00 – 10:00');
    await expect(tip).toContainText('Room 4A');
    // It genuinely appears: the 300ms mount delay is opacity, which Playwright
    // counts as visible, so visibility is asserted on the computed style.
    await expect.poll(() => tip.evaluate((el) => getComputedStyle(el).opacity)).toBe('1');

    // And leaves with the pointer.
    await page.mouse.move(0, 0);
    await expect(tip).toHaveCount(0);
  });

  test('hover outranks the inline column z-index', async ({ page }) => {
    // The block carries an inline `z-index: column+1`, and an inline style
    // beats a plain hover rule — which left a hovered block (tooltip and
    // all, `position: fixed` notwithstanding: the tooltip lives inside the
    // block's stacking context) UNDER its higher-column neighbours in any
    // dense week. The fix is `!important`, same as the hover rule's own
    // `left`/`width` and the `.dragging` rule always had; this pins the
    // computed value so the inline style can never quietly win again.
    await page.goto(show('EventBlock', 'ladder-60'));
    const ev = page.locator('.ev');
    await ev.hover();
    await expect.poll(() => ev.evaluate((el) => getComputedStyle(el).zIndex)).toBe('20');
  });
});

// A hovered block widens over its neighbours. The resting fills are near-
// transparent by design, so if hover does not also make the block opaque, the
// covered block's title reads straight through it — two labels on top of each
// other, which is worse than the squeeze hover exists to relieve.
test.describe('EventBlock hover occludes what it covers', () => {
  // Chromium reports color-mix() results as `color(srgb r g b / a)` and plain
  // colours as `rgb(...)`/`rgba(...)`. Anything else THROWS rather than
  // defaulting to opaque: a parser that assumes the good case on an
  // unrecognised format silently passes the exact test it exists to fail.
  const alpha = (css: string): number => {
    const fn = css.match(/^color\([^/)]*(?:\/\s*([0-9.]+))?\)$/);
    if (fn) return fn[1] === undefined ? 1 : parseFloat(fn[1]);
    const rgb = css.match(/^rgba?\(([^)]+)\)$/);
    if (rgb) {
      const parts = rgb[1].split(/[,\s/]+/).filter(Boolean).map(parseFloat);
      return parts.length < 4 ? 1 : parts[3];
    }
    throw new Error(`unrecognised colour format, cannot assess opacity: ${css}`);
  };

  for (const state of ['accepted', 'needsAction', 'tentative', 'declined']) {
    // Blocks overlap constantly, and every state must occlude the one behind it
    // — at rest, not only under the cursor. A translucent block lets the covered
    // event's title read through it and its rounded corners poke past, which is
    // what "ugly corners" turned out to be.
    test(`${state} is opaque at rest and on hover`, async ({ page }) => {
      await page.goto(show('EventBlock', `rsvp-${state}-15`));
      const ev = page.locator('.ev');

      const read = async () => ({
        bg: await ev.evaluate((el) => getComputedStyle(el).backgroundColor),
        op: await ev.evaluate((el) => parseFloat(getComputedStyle(el).opacity)),
      });

      const rest = await read();
      expect(alpha(rest.bg), `resting ${state} background must be opaque, got ${rest.bg}`).toBe(1);
      // Element opacity makes a block see-through regardless of its background,
      // so fading must be done with colours instead.
      expect(rest.op, `resting ${state} element opacity must be 1`).toBe(1);

      await ev.hover();
      const hov = await read();
      expect(alpha(hov.bg), `hovered ${state} background must be opaque, got ${hov.bg}`).toBe(1);
      expect(hov.op, `hovered ${state} element opacity must be 1`).toBe(1);
    });
  }

  // Element opacity used to do the fading. Colour has to carry it now, or
  // removing the transparency would quietly turn "declined" into "accepted".
  test('a declined block still reads as declined', async ({ page }) => {
    await page.goto(show('EventBlock', 'rsvp-declined-15'));
    await expect(page.locator('.ev b')).toHaveCSS('text-decoration-line', 'line-through');
    const declined = await page.locator('.ev').evaluate((el) => getComputedStyle(el).color);

    await page.goto(show('EventBlock', 'rsvp-accepted-15'));
    const accepted = await page.locator('.ev').evaluate((el) => getComputedStyle(el).color);

    expect(declined, 'declined must not render the same text colour as accepted')
      .not.toBe(accepted);
  });

  /** A declined block keeps one coloured edge, its spine at 45% of the
   *  calendar's colour. A theme with a deeper hover fill (Daylight's 31%)
   *  drew that fill nearly as strong as the spine, and the edge vanished
   *  under the pointer, so a declined block hovers to the stock 16% in every
   *  theme. Asserted as the fill it lands on and as the edge it leaves. */
  test('a declined block keeps its spine on hover in a themed tint', async ({ page }) => {
    await page.goto(show('EventBlock', 'rsvp-declined-15'));
    const themes = {
      daylight: { bg: '#ffffff', surface: '#f4f6f9', text: '#14161a', muted: '#5a6270',
                  accent: '#d32f3a', is_dark: false,
                  style: { tint: 22, spine: 3, title_weight: 600, ink: 48, sub: 85,
                           today: '#f2f2f4', heading_size: 24, heading_weight: 700 } },
      'daylight-dark': { bg: '#16171a', surface: '#1f2125', text: '#eceef1', muted: '#9aa1ab',
                         accent: '#ef5350', is_dark: true,
                         style: { tint: 10, spine: 3, title_weight: 600, ink: 42, sub: 85,
                                  today: '#1e2024', heading_size: 24, heading_weight: 700,
                                  tint_space: 'srgb-linear', accent_fill: '#d32f3a' } },
    };
    const ev = page.locator('.ev');
    for (const [name, palette] of Object.entries(themes)) {
      await page.evaluate((p) => (window as any).__setPalette(p), palette);
      await ev.hover();
      const got = await ev.evaluate((el) => {
        const probe = (css: string) => {
          const s = document.createElement('span');
          s.style.color = css;
          document.body.append(s);
          const c = getComputedStyle(s).color;
          s.remove();
          return c;
        };
        const cs = getComputedStyle(el);
        const spine = cs.boxShadow.match(/^(rgba?\([^)]*\)|color\([^)]*\))/)![1];
        return {
          fill: probe(cs.backgroundColor), spine: probe(spine),
          stock: probe('color-mix(in srgb, #5b8def 16%, var(--bg))'),
        };
      });
      expect(got.fill, `${name}: hovered fill`).toBe(got.stock);
      // Channels to WCAG relative luminance, in either serialisation.
      const lum = (css: string) => {
        const fn = /^color\(srgb ([\d.]+) ([\d.]+) ([\d.]+)/.exec(css);
        const ch = fn ? fn.slice(1, 4).map(Number) : css.match(/[\d.]+/g)!.slice(0, 3).map((v) => Number(v) / 255);
        const [r, g, b] = ch.map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
        return 0.2126 * r + 0.7152 * g + 0.0722 * b;
      };
      const [hi, lo] = [lum(got.spine), lum(got.fill)].sort((a, b) => b - a);
      expect((hi + 0.05) / (lo + 0.05), `${name}: spine against the hovered fill`).toBeGreaterThan(1.25);
      await page.mouse.move(0, 0);
    }
  });
});

/**
 * A Big Year pill is the one place a calendar's own colour is the fill, so
 * its ink is chosen per event from that colour's luminance (`ink.ts`). 1.9.0
 * replaced that ink, whenever the transparency attribute was present — which
 * is always — with the calendar colour mixed into the theme text: on a pale
 * calendar, pale on pale, and a Mac user read the pills by their tooltips.
 * The property that matters is contrast, so that is what is asserted, from
 * the computed colours composited the way the screen does it.
 */
test.describe('Big Year pill ink', () => {
  type RGBA = [number, number, number, number];
  /** A computed colour in either serialisation an engine uses: legacy
   *  `rgb()`/`rgba()`, or `color(srgb r g b / a)` for a `color-mix()`. */
  const rgba = (css: string): RGBA => {
    let m = /^rgba?\(([^)]+)\)$/.exec(css.trim());
    if (m) {
      const [r, g, b, a = '1'] = m[1].split(/[\s,/]+/).filter(Boolean);
      return [Number(r), Number(g), Number(b), Number(a)];
    }
    m = /^color\(srgb\s+([^)]+)\)$/.exec(css.trim());
    if (m) {
      const [r, g, b, a = '1'] = m[1].split(/[\s/]+/).filter(Boolean);
      return [Number(r) * 255, Number(g) * 255, Number(b) * 255, Number(a)];
    }
    throw new Error(`not a computed colour: ${css}`);
  };
  const over = (fg: RGBA, bg: RGBA): RGBA => [
    fg[0] * fg[3] + bg[0] * (1 - fg[3]),
    fg[1] * fg[3] + bg[1] * (1 - fg[3]),
    fg[2] * fg[3] + bg[2] * (1 - fg[3]),
    1,
  ];
  const luminance = ([r, g, b]: RGBA): number => {
    const lin = (v: number) => { const s = v / 255; return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4; };
    return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
  };
  const contrast = (a: RGBA, b: RGBA): number => {
    const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
    return (hi + 0.05) / (lo + 0.05);
  };

  for (const [name, transparency, fill] of [
    ['solid', '0', '100%'],
    ["Omarchy's default", '4', '96%'],
    ['half faded', '50', '50%'],
    ['faded away', '100', '0%'],
  ] as const) {
    test(`a pale calendar's pill stays readable on a ${name} fill`, async ({ page }) => {
      await page.goto(show('BigYearRibbon', 'two-pills'));
      const pill = page.getByRole('button', { name: 'Team offsite' });  // #2dd4bf, needs dark ink
      await expect(pill).toBeVisible();
      await page.evaluate(([t, f]) => {
        const root = document.documentElement;
        root.dataset.eventTransparency = t;
        root.style.setProperty('--event-fill-opacity', f);
      }, [transparency, fill]);
      const { ink, pillFill, canvas } = await pill.evaluate((el) => {
        const cs = getComputedStyle(el);
        const canvasEl = el.closest('.ribbon') ?? document.body;
        return {
          ink: cs.color,
          pillFill: cs.backgroundColor,
          canvas: getComputedStyle(canvasEl).backgroundColor,
        };
      });
      // What the eye meets: the fill over the canvas, then the ink over that.
      let ground = rgba(canvas);
      if (ground[3] === 0) ground = [24, 24, 24, 1];  // the harness's dark canvas when unset
      const surface = over(rgba(pillFill), ground);
      const text = over(rgba(ink), surface);
      expect(contrast(text, surface), `${name}: ink ${ink} on ${pillFill} over ${canvas}`)
        .toBeGreaterThanOrEqual(3);
    });
  }
});

test.describe('event appearance reaches every calendar representation', () => {
  const cases = [
    ['timed block', show('EventBlock', 'rsvp-accepted-15'), '.ev', true],
    ['all-day chip', show('AllDayBand', 'populated'), '.chip', true],
    ['month bar', show('MonthGrid', 'two-bars'), '.bar', true],
    ['Big Year pill', show('BigYearRibbon', 'two-pills'), '.pill', true],
    // List rows intentionally have no resting fill; the event shape still
    // applies to their hover surface and colour spine.
    ['list row', show('Filmstrip', 'week'), '.srow', false],
  ] as const;

  for (const [name, route, selector, hasFill] of cases) {
    test(`${name} becomes square without fading its contents`, async ({ page }) => {
      await page.goto(route);
      const event = page.locator(selector).first();
      await expect(event).toBeVisible();

      if (hasFill) {
        await page.evaluate(() => {
          const root = document.documentElement;
          root.dataset.eventTransparency = '0';
          root.style.setProperty('--event-fill-opacity', '100%');
        });
        expect(colourAlpha(
          await event.evaluate((el) => getComputedStyle(el).backgroundColor),
        ), `${name} must be genuinely opaque at 0%`).toBe(1);
      }

      await page.evaluate(() => {
        const root = document.documentElement;
        root.dataset.eventTransparency = '70';
        root.dataset.eventCorners = 'square';
        root.style.setProperty('--event-fill-opacity', '30%');
        root.style.setProperty('--event-card-radius', '0px');
        root.style.setProperty('--event-chip-radius', '0px');
        root.style.setProperty('--event-pill-radius', '0px');
      });

      await expect.poll(() => event.evaluate((el) => getComputedStyle(el).borderRadius))
        .toBe('0px');
      await expect.poll(() => event.evaluate((el) => getComputedStyle(el).opacity))
        .toBe('1');
      if (hasFill) {
        const after = colourAlpha(
          await event.evaluate((el) => getComputedStyle(el).backgroundColor),
        );
        expect(after, `${name} fill should follow the absolute 70% setting`)
          .toBeCloseTo(0.3, 2);
      }
    });
  }
});

test.describe('AllDayBand', () => {
  test('spans the right columns and flags a continuation', async ({ page }) => {
    await page.goto(show('AllDayBand', 'populated'));
    const chips = page.locator('.chip');
    await expect(chips).toHaveCount(2);
    // The span arriving from last week gets the flat dashed edge.
    await expect(chips.nth(1)).toHaveClass(/cl/);
    await expect(chips.nth(1)).toContainText('‹');
    await expect(page.locator('#app')).toHaveScreenshot('allday-populated.png');
  });

  test('reports overflow', async ({ page }) => {
    await page.goto(show('AllDayBand', 'overflow'));
    await expect(page.locator('.more')).toHaveText('+2 more');
  });

  test('uses the rolling range column count', async ({ page }) => {
    await page.goto(show('AllDayBand', 'three-days'));
    const rows = await page.locator('.rows').boundingBox();
    const spanning = await page.locator('.chip').first().boundingBox();
    expect(rows).not.toBeNull();
    expect(spanning).not.toBeNull();
    // The first fixture chip spans all three days. A band still hard-coded to
    // seven columns gives it only 3/7 of the row; the real range fills it.
    expect(spanning!.width / rows!.width).toBeGreaterThan(0.9);
  });

  test('renders nothing when there is nothing to show', async ({ page }) => {
    await page.goto(show('AllDayBand', 'empty'));
    await expect(page.locator('.band')).toHaveCount(0);
  });
});

// The chip's colour spine is a border on one side only, meeting a
// border-radius. That is the exact geometry behind the artifact
// `EventBlock.svelte` documents: WebKit derives each corner's curve from the
// two border widths meeting there, and in macOS WKWebView the corners away
// from the border rendered square. `EventBlock` removed the cause by
// replacing its spine with an inset shadow; a chip cannot, because `.cl` has
// to draw that spine *dashed*, which no shadow can do. So the chip keeps the
// shape and this guards it instead.
//
// Per chip and at zero tolerance, neither of which is incidental. The band's
// own `allday-populated.png` is 1280x42 under the config's
// `maxDiffPixelRatio: 0.01` — about 537 pixels of slack, against roughly 3-4
// pixels per corner. That snapshot would not notice this artifact returning;
// it has ~5% of its budget to spare on it. A chip-sized frame at
// `maxDiffPixels: 0` has none.
//
// `threshold: 0` is load-bearing, and not obviously so. `maxDiffPixels: 0`
// alone does nothing here: `threshold` is the *per-pixel* tolerance pixelmatch
// applies before a pixel counts as differing at all, and at its default of 0.2
// a squared-off corner is invisible. The chip's fill is
// `color-mix(… 16%, transparent)`, so a corner pixel flipping from page
// background to chip fill moves (23,23,26) to about (55,45,32) — a YIQ delta
// of ~314 against the 1409 that threshold 0.2 permits. Being nearly
// transparent is exactly what makes this artifact cheap to miss. Even
// threshold 0.1 (1409 -> 352) still ignores it; anything at or above ~0.095
// does. Verified by mutation, not by reading: squaring the two corners away
// from the border passes at the default and fails at 0.
//
// Zero costs nothing in stability here — the four baselines below were
// produced by a different element type on a different run and match byte for
// byte — because the frame holds no antialiased text edges that move between
// runs on a fixed platform.
//
// These four baselines were generated from the pre-change `<div>` markup
// (`git show 6d278b8:ui/src/lib/AllDayBand.svelte`) and are committed
// unmodified: the `<button>` this became reproduces them pixel for pixel in
// both engines, which is the evidence that the swap cost nothing. From here
// they guard against the artifact appearing, in either direction.
test.describe('AllDayBand chip corners', () => {
  const CHIPS = ['plain', 'cont-left', 'cont-right', 'cont-both'];
  for (const [i, name] of CHIPS.entries()) {
    test(`a ${name} chip renders pixel for pixel`, async ({ page }) => {
      await page.goto(show('AllDayBand', 'corners'));
      await expect(page.locator('.chip').nth(i)).toHaveScreenshot(
        `allday-chip-${name}.png`,
        { maxDiffPixels: 0, maxDiffPixelRatio: 0, threshold: 0 },
      );
    });
  }
});

test.describe('Header', () => {
  /** Opens the hamburger. Everything rare lives behind it now (spec §1), so
   *  most of the specs below have to get there first — which is itself the
   *  behaviour being asserted. */
  const openMenu = (page: import('@playwright/test').Page) =>
    page.getByRole('button', { name: 'Menu' }).click();

  /** The status light, by what it *says* rather than by what colour it is —
   *  spec §5. Reading a computed colour would prove the stylesheet resolved a
   *  variable, which is a fact about CSS and not about sync. */
  const lightName = async (page: import('@playwright/test').Page) =>
    page.locator('.light').getAttribute('aria-label');

  test('disconnected state offers to connect', async ({ page }) => {
    await page.goto(show('Header', 'disconnected'));
    await expect(page.getByRole('button', { name: 'Connect calendar…' })).toBeVisible();
    await expect(page.locator('header')).toHaveScreenshot('header-disconnected.png');
  });

  /** A new user is offered every kind of calendar the app connects, not only
   *  Google's: the site pitches Google, iCloud and any CalDAV server alike,
   *  and the other three used to wait behind ☰ → Settings → Accounts.
   *  Google starts its sign-in; the others open Accounts with their own
   *  form already open. */
  test('the empty state offers every kind of calendar, each to its own form', async ({ page }) => {
    await page.goto(show('Header', 'disconnected'));
    await page.getByRole('button', { name: 'Connect calendar…' }).click();
    const menu = page.getByRole('menu', { name: 'Connect a calendar' });
    await expect(menu.getByRole('menuitem')).toHaveText(['Google Calendar', 'iCloud', 'CalDAV server', 'WebCal feed']);

    await menu.getByRole('menuitem', { name: 'iCloud' }).click();
    await expect(page.getByRole('tab', { name: 'Accounts' })).toHaveAttribute('aria-selected', 'true');
    await expect(page.getByRole('textbox', { name: 'Apple ID' })).toBeVisible();

    await page.goto(show('Header', 'disconnected'));
    await page.getByRole('button', { name: 'Connect calendar…' }).click();
    await page.getByRole('menuitem', { name: 'WebCal feed' }).click();
    await expect(page.getByRole('group', { name: 'Subscribe to a calendar URL' }).getByRole('textbox').first()).toBeVisible();
  });

  /**
   * **The sentence moved into the light** (spec §2). `Synced 5 min ago` used to
   * be text in the header; it is now the dot's accessible name and its `title`,
   * so hovering still answers *when* precisely while the header stays quiet.
   *
   * The clock is frozen for the reason it always was: `relativeTime` reads the
   * real wall clock, so "N min ago" drifts with the run date otherwise.
   */
  test('connected state carries the sync time in the light, not in words', async ({ page }) => {
    await page.clock.setFixedTime(FIXED_NOW);
    await page.goto(show('Header', 'connected'));

    expect(await lightName(page)).toBe('Synced 5 min ago');
    await expect(page.locator('.light')).toHaveAttribute('title', 'Synced 5 min ago');
    await expect(page.locator('.light')).toHaveClass(/\bsynced\b/);
    // And nothing in the header says it out loud any more.
    await expect(page.locator('header')).not.toContainText('Synced');
    await expect(page.locator('header')).toHaveScreenshot('header-connected.png');
  });

  /** The reconnect banner, from the fixture side: it names the account (with
   *  two connected, "an account" is a guessing game) and carries the button.
   *  The absence check runs over `connected` — same account, healthy — so
   *  what is asserted is the field gating it, not the fixture existing. */
  test('a dead account is named, and offered a reconnect', async ({ page }) => {
    await page.goto(show('Header', 'reauth'));
    const banner = page.getByTestId('reauth-banner');
    await expect(banner).toContainText('Google sign-in for me@x.com is no longer valid');
    await expect(banner.getByRole('button', { name: 'Reconnect' })).toBeEnabled();

    await page.goto(show('Header', 'connected'));
    await expect(page.getByTestId('reauth-banner')).toHaveCount(0);
  });

  /** A CalDAV account whose server rejects its password is named in words
   *  that say so, and its Reconnect opens Settings on Accounts, where the
   *  password is entered again. Google's banner, whose button starts a
   *  Google sign-in, stays away: that was the wrong fix for this account. */
  test('a CalDAV account with a rejected password is sent to Accounts, not to Google', async ({ page }) => {
    await page.goto(show('Header', 'caldavreauth'));
    const banner = page.getByTestId('caldav-reauth-banner');
    await expect(banner).toContainText('The calendar server rejected the password for me@icloud.com');
    await expect(page.getByTestId('reauth-banner')).toHaveCount(0);

    await banner.getByRole('button', { name: 'Reconnect' }).click();

    await expect(page.getByRole('dialog')).toBeVisible();
    await expect(page.getByRole('tab', { name: 'Accounts' })).toHaveAttribute('aria-selected', 'true');

    await page.goto(show('Header', 'connected'));
    await expect(page.getByTestId('caldav-reauth-banner')).toHaveCount(0);
  });

  /** The arguments of every call the page made to `cmd`, in order. */
  const callsTo = (page: Page, cmd: string): Promise<any[]> =>
    page.evaluate((cmd) => (window as any).__harness.calls.filter((c: any) => c.cmd === cmd).map((c: any) => c.args), cmd);

  /** Reconnecting was re-adding the account, which nothing said (2026-11-23).
   *  The banner's Reconnect now opens that account's form filled in, iCloud-
   *  worded for an iCloud account, with only the password to type; the
   *  address is read-only, because changing it would connect another account. */
  test('the banner\'s Reconnect opens that account\'s form, waiting for the password', async ({ page }) => {
    await page.goto(show('Header', 'caldavreauth'));
    await page.getByTestId('caldav-reauth-banner').getByRole('button', { name: 'Reconnect' }).click();
    const form = page.getByRole('group', { name: 'Connect a CalDAV account' });
    const appleId = form.getByRole('textbox', { name: 'Apple ID' });
    await expect(appleId).toHaveValue('me@icloud.com');
    await expect(appleId).toHaveAttribute('readonly', '');
    await expect(form.getByRole('textbox', { name: 'Server address' })).toHaveCount(0);
    await expect(form).toContainText('Enter the password again for me@icloud.com');
    await expect(form.getByLabel('Password')).toBeFocused();

    await page.keyboard.type('abcd-efgh-ijkl-mnop');
    await form.getByRole('button', { name: 'Reconnect' }).click();
    await expect.poll(() => callsTo(page, 'connect_caldav')).toHaveLength(1);
    const [args] = await callsTo(page, 'connect_caldav');
    expect(args).toMatchObject({ kind: 'icloud', email: 'me@icloud.com', password: 'abcd-efgh-ijkl-mnop' });
    await expect(page.getByRole('dialog')).toContainText('me@icloud.com reconnected');
  });

  /** Every iCloud and CalDAV row offers Reconnect, the one whose password
   *  was rejected first; a generic server's form comes back with its address
   *  and login name. A Google account has none: its banner signs in again. */
  test('a CalDAV row reconnects with its server and login name filled in', async ({ page }) => {
    await page.goto(show('Header', 'caldavreauth'));
    await page.getByTestId('caldav-reauth-banner').getByRole('button', { name: 'Reconnect' }).click();
    const dialog = page.getByRole('dialog');
    await dialog.getByRole('button', { name: 'Cancel' }).click();

    await expect(dialog.getByRole('button', { name: 'Reconnect me@icloud.com' })).toHaveClass(/\bprimary\b/);
    const ana = dialog.getByRole('button', { name: 'Reconnect ana' });
    await expect(ana).not.toHaveClass(/\bprimary\b/);
    await ana.click();
    const form = page.getByRole('group', { name: 'Connect a CalDAV account' });
    await expect(form.getByRole('textbox', { name: 'Server address' })).toHaveValue('https://dav.example.com/');
    await expect(form.getByRole('textbox', { name: 'Email or account name' })).toHaveValue('ana');
    await expect(form.getByRole('textbox', { name: 'Username' })).toHaveValue('ana-login');
    await form.getByLabel('Password').fill('secret');
    await form.getByRole('button', { name: 'Reconnect' }).click();
    await expect.poll(() => callsTo(page, 'connect_caldav')).toHaveLength(1);
    const [args] = await callsTo(page, 'connect_caldav');
    expect(args).toMatchObject({ kind: 'caldav', serverUrl: 'https://dav.example.com/', email: 'ana', username: 'ana-login' });

    await page.goto(show('Header', 'connected'));
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    await page.getByRole('tab', { name: 'Accounts' }).click();
    await expect(page.getByRole('dialog').getByRole('button', { name: /^Reconnect/ })).toHaveCount(0);
  });

  /** There is one CalDAV account per email, so connecting a known one to
   *  another server takes the first server's calendars out of OmaCal. The
   *  form says so, and names the server, while that can still be avoided. */
  test('connecting a known email to another server says what it replaces', async ({ page }) => {
    await page.goto(show('Header', 'caldavreauth'));
    await page.getByTestId('caldav-reauth-banner').getByRole('button', { name: 'Reconnect' }).click();
    const dialog = page.getByRole('dialog');
    const form = page.getByRole('group', { name: 'Connect a CalDAV account' });
    const replaces = page.getByTestId('caldav-replaces');
    const server = form.getByRole('textbox', { name: 'Server address' });
    const email = form.getByRole('textbox', { name: 'Email or account name' });
    await expect(form.getByLabel('Password')).toBeVisible();
    await expect(replaces).toHaveCount(0);

    await form.getByRole('button', { name: 'Cancel' }).click();
    await dialog.getByRole('button', { name: 'Add CalDAV account' }).click();
    await email.fill('ana');
    await expect(replaces).toHaveCount(0);
    await server.fill('https://cloud.other.example/dav/');
    await expect(replaces).toHaveText(
      'ana is connected to dav.example.com now. This replaces it: calendars that are only there leave OmaCal. '
      + 'Nothing is deleted on that server. To keep both, use another account name here.');

    // Another name is another account; the same site is the same server.
    await email.fill('ana-2');
    await expect(replaces).toHaveCount(0);
    await email.fill(' ana ');
    await expect(replaces).toHaveCount(1);
    await server.fill('https://calendar.example.com/');
    await expect(replaces).toHaveCount(0);

    // Reconnecting can change the server too. The name is fixed there, so the
    // way to keep both is not offered.
    await form.getByRole('button', { name: 'Cancel' }).click();
    await dialog.getByRole('button', { name: 'Reconnect ana' }).click();
    await expect(replaces).toHaveCount(0);
    await server.fill('https://cloud.other.example/dav/');
    await expect(replaces).toContainText('ana is connected to dav.example.com now.');
    await expect(replaces).not.toContainText('To keep both');

    // An Apple ID that is already the login of another server.
    await form.getByRole('button', { name: 'Cancel' }).click();
    await dialog.getByRole('button', { name: 'Add iCloud account' }).click();
    await form.getByRole('textbox', { name: 'Apple ID' }).fill('ana');
    await expect(replaces).toContainText('ana is connected to dav.example.com now.');
    await expect(replaces).not.toContainText('To keep both');
  });

  /** The update notice: present when status carries one, absent otherwise
   *  (the absence over `connected` is what pins the field as the gate), calm
   *  rather than alarming (not `.err` — teaching users to ignore red is the
   *  one thing a status surface must not do), and dismissible for the
   *  session. */
  test('a newer release is offered quietly, and can be waved away', async ({ page }) => {
    await page.goto(show('Header', 'update'));
    const banner = page.getByTestId('update-banner');
    await expect(banner).toContainText('OmaCal 0.2.0 is available');
    await expect(banner).not.toHaveClass(/\berr\b/);
    await expect(banner.getByRole('button', { name: "What's new" })).toBeEnabled();

    await banner.getByRole('button', { name: 'Dismiss update notice' }).click();
    await expect(page.getByTestId('update-banner')).toHaveCount(0);

    await page.goto(show('Header', 'connected'));
    await expect(page.getByTestId('update-banner')).toHaveCount(0);

    // The packaged shape, pinned from the same fixture: no "Update" button
    // where a package manager owns the files — the sentence is the action.
    await page.goto(show('Header', 'update'));
    await expect(page.getByTestId('update-banner')).toContainText('Re-run the install command');
    await expect(page.getByTestId('update-banner').getByRole('button', { name: 'Update', exact: true })).toHaveCount(0);
  });

  /** The AppImage's shape of the same notice: `self_update` turns the
   *  sentence into an "Update" button. Clicking it asks the backend once and
   *  acknowledges in place — the process is about to restart out from under
   *  the button, so "Updating…" is the last thing this window ever says. */
  test('an AppImage offers Update, and the click is acknowledged', async ({ page }) => {
    await page.goto(show('Header', 'updatable'));
    const banner = page.getByTestId('update-banner');
    await expect(banner).toContainText('OmaCal 0.2.0 is available');
    await expect(banner).not.toContainText('Re-run the install command');

    const button = banner.getByRole('button', { name: 'Update', exact: true });
    await button.click();
    await expect(banner.getByRole('button', { name: 'Updating…' })).toBeDisabled();
  });

  /** The failed attempt reports in place and the offer stands back up: the
   *  running copy is untouched — the updater writes aside and renames — so
   *  trying again is always legitimate, and a dead button would turn one
   *  network hiccup into a permanently spent banner. */
  test('a failed update says what happened and offers again', async ({ page }) => {
    await page.goto(show('Header', 'updatefails'));
    const banner = page.getByTestId('update-banner');

    await banner.getByRole('button', { name: 'Update', exact: true }).click();
    await expect(banner).toContainText('Could not reach the release server');
    await expect(banner.getByRole('button', { name: 'Update', exact: true })).toBeEnabled();
  });

  /** The moved-zone banner: present when status says the system zone left
   *  this process behind, absent over the same account healthy (the field is
   *  the gate), red unlike the update notice (every hour on the grid is
   *  currently wrong data, not a pending option), naming where the machine
   *  went, and carrying the restart that is its only real fix — which
   *  acknowledges the click, because the re-exec takes a beat to arrive. */
  test('a system zone that moved is named, offered a restart, dismissible', async ({ page }) => {
    await page.goto(show('Header', 'tzchange'));
    const banner = page.getByTestId('tz-banner');
    await expect(banner).toContainText('This machine moved to Asia/Kolkata');
    await expect(banner).toHaveClass(/\berr\b/);

    const restart = banner.getByRole('button', { name: 'Restart' });
    await restart.click();
    await expect(banner.getByRole('button', { name: 'Restarting…' })).toBeDisabled();

    await banner.getByRole('button', { name: 'Dismiss time zone notice' }).click();
    await expect(page.getByTestId('tz-banner')).toHaveCount(0);

    await page.goto(show('Header', 'connected'));
    await expect(page.getByTestId('tz-banner')).toHaveCount(0);
  });

  /** The Settings colophon: the one place the app says what version it is —
   *  which a bug report needs findable, and the update notice's "0.2.0 is
   *  available" needs comparable against. '9.9.9' is the fixture default,
   *  nothing a real build would carry, so this fails when the wiring breaks
   *  rather than riding along on a hardcoded string. */
  test('Settings names the running version', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    await openMenu(page);
    await page.getByRole('button', { name: 'Settings…' }).click();
    await expect(page.getByTestId('app-version')).toHaveText('OmaCal 9.9.9');
  });

  /** §1: the three rare controls are gone from the header itself. Asserted as
   *  an absence *before* the menu is opened, which is the half that says they
   *  moved rather than merely that they exist somewhere. */
  test('the header itself carries none of the three moved controls', async ({ page }) => {
    await page.clock.setFixedTime(FIXED_NOW);
    await page.goto(show('Header', 'connected'));

    await expect(page.getByRole('button', { name: 'Sync now' })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Add Google account' })).toHaveCount(0);
    await expect(page.getByRole('button', { name: /^Calendars/ })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Menu' })).toBeVisible();
  });

  test('the hamburger holds all three', async ({ page }) => {
    await page.clock.setFixedTime(FIXED_NOW);
    await page.goto(show('Header', 'connected'));
    await openMenu(page);

    await expect(page.getByRole('button', { name: 'Sync now' })).toBeEnabled();
    await expect(page.getByRole('button', { name: 'Add Google account' })).toBeVisible();
    await expect(page.getByRole('button', { name: /^Calendars/ })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Settings…' })).toBeVisible();
  });

  test('Escape closes the menu', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    await openMenu(page);
    await expect(page.getByRole('button', { name: 'Settings…' })).toBeVisible();

    await page.keyboard.press('Escape');
    await expect(page.getByRole('button', { name: 'Settings…' })).toHaveCount(0);
  });

  test('choosing something from the menu closes it', async ({ page }) => {
    // A menu left standing over the thing it just did has to be dismissed
    // before the user can see what happened.
    await page.clock.setFixedTime(FIXED_NOW);
    await page.goto(show('Header', 'connected'));
    await openMenu(page);
    await page.getByRole('button', { name: 'Sync now' }).click();

    await expect(page.getByRole('button', { name: 'Settings…' })).toHaveCount(0);
  });

  test('the DEMO DATA badge appears when demo is true', async ({ page }) => {
    await page.goto(show('Header', 'demo'));
    await expect(page.locator('.demo')).toHaveText('DEMO DATA');
  });

  test('a connected demo account shows the badge but never offers Sync now', async ({ page }) => {
    // The real demo account is a seeded `accounts` row (connected), but was
    // never through OAuth — sync_now refuses it server-side, so the button
    // must not appear at all rather than invite a click that only errors.
    await page.clock.setFixedTime(FIXED_NOW);
    await page.goto(show('Header', 'connected-demo'));
    await expect(page.locator('.demo')).toHaveText('DEMO DATA');
    expect(await lightName(page)).toBe('Synced 5 min ago');
    await openMenu(page);
    await expect(page.getByRole('button', { name: 'Sync now' })).toHaveCount(0);
  });

  test('busy disables the connect button while signing in', async ({ page }) => {
    await page.goto(show('Header', 'busy-disconnected'));
    const btn = page.getByRole('button', { name: 'Connecting…' });
    await expect(btn).toBeVisible();
    await expect(btn).toBeDisabled();
  });

  test('busy shows the light as syncing, and disables the sync button', async ({ page }) => {
    await page.clock.setFixedTime(FIXED_NOW);
    await page.goto(show('Header', 'busy-connected'));
    expect(await lightName(page)).toBe('Syncing now');
    await expect(page.locator('.light')).toHaveClass(/\bsyncing\b/);

    await openMenu(page);
    await expect(page.getByRole('button', { name: 'Sync now' })).toBeDisabled();
  });

  test('busy disables the add account button while syncing', async ({ page }) => {
    await page.clock.setFixedTime(FIXED_NOW);
    await page.goto(show('Header', 'busy-connected'));
    await openMenu(page);
    await expect(page.getByRole('button', { name: 'Add Google account' })).toBeDisabled();
  });

  test('a connected account can add another', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    await openMenu(page);
    await expect(page.getByRole('button', { name: 'Add Google account' })).toBeVisible();
  });

  test('a disconnected user is asked to connect, not to add', async ({ page }) => {
    await page.goto(show('Header', 'disconnected'));
    // Connect stays in the header rather than moving behind the hamburger: the
    // three controls §1 moves are all rare, and this is the one thing a new
    // user has to find.
    await expect(page.getByRole('button', { name: 'Connect calendar…' })).toBeVisible();
    await openMenu(page);
    await expect(page.getByRole('button', { name: 'Add Google account' })).toHaveCount(0);
  });

  test('a signed-out light is muted, and says so rather than reading as broken', async ({ page }) => {
    // A red dot on a fresh install would be the app telling a new user it is
    // broken. Nothing has gone wrong; there is nothing to sync.
    await page.goto(show('Header', 'disconnected'));
    expect(await lightName(page)).toBe('Not signed in');
    await expect(page.locator('.light')).toHaveClass(/\bnever\b/);
  });

  test('an error turns the light to failed, and the banner still says why', async ({ page }) => {
    // Both halves: a colour alone is not a status, so the words are on the dot
    // *and* the failure keeps its own readable banner.
    await page.goto(show('Header', 'error'));
    expect(await lightName(page)).toBe('Something went wrong: network unreachable');
    await expect(page.locator('.light')).toHaveClass(/\bfailed\b/);
    await expect(page.locator('.err')).toContainText('network unreachable');
  });

  test('demo mode offers neither', async ({ page }) => {
    await page.goto(show('Header', 'demo'));
    await openMenu(page);
    await expect(page.getByRole('button', { name: 'Add Google account' })).toHaveCount(0);
    await expect(page.getByRole('button', { name: /Connect/ })).toHaveCount(0);
  });

  test('the hamburger opens the settings modal, and Escape closes it', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    await openMenu(page);
    await page.getByRole('button', { name: 'Settings…' }).click();

    const modal = page.getByRole('dialog', { name: 'Settings' });
    await expect(modal).toBeVisible();
    await expect(modal.getByRole('tab')).toHaveCount(7);

    await page.keyboard.press('Escape');
    await expect(modal).toHaveCount(0);
  });

  /** Opens the modal on `tab`. Every spec below needs the same three clicks. */
  const openSettings = async (page: import('@playwright/test').Page, tab?: string) => {
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await expect(modal).toBeVisible();
    if (tab) await modal.getByRole('tab', { name: tab }).click();
    return modal;
  };

  /**
   * The macOS half of #21's follow-up: that window has no transparent
   * backing store, so a background slider there would move nothing. Seeded
   * as the stub's answer about the window, not as a platform name, the way
   * the frame row's absence is (#36).
   */
  test('where the window cannot be seen through, the background slider is not offered', async ({ page }) => {
    await page.addInitScript(() => {
      sessionStorage.setItem('omacal-stub-settings', JSON.stringify({ transparentWindow: false }));
    });
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'Appearance');
    // Neither slider: the event fade goes toward `transparent` too, and over
    // an opaque `--bg` the Day/Week fill's 7% tint has nowhere visible to go
    // (reported from macOS 2026-09-12 as "not doing anything"). The rest of
    // the tab is still there — corner shape is not about transparency.
    await expect(modal.getByRole('slider', { name: 'Event transparency' })).toHaveCount(0);
    await expect(modal.getByRole('slider', { name: 'Active background transparency', exact: true })).toHaveCount(0);
    await expect(modal.getByRole('radio', { name: 'Rounded' })).toHaveCount(1);
    await expect(modal.getByRole('heading', { name: 'Event styling' })).toHaveCount(1);
  });

  test('Appearance starts opaque off Omarchy and persists absolute values', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    let modal = await openSettings(page, 'Appearance');
    const background = modal.getByRole('slider', { name: 'Active background transparency', exact: true });
    const events = modal.getByRole('slider', { name: 'Event transparency' });

    await expect(background).toHaveValue('0');
    await expect(events).toHaveValue('0');
    await expect(modal.getByRole('radio', { name: 'Rounded' })).toBeChecked();
    await expect(modal).toContainText('0% is opaque');
    expect(await page.evaluate(() => ({
      data: document.documentElement.dataset.backgroundTransparency,
      fill: document.documentElement.style.getPropertyValue('--background-fill-opacity'),
      eventData: document.documentElement.dataset.eventTransparency,
      eventFill: document.documentElement.style.getPropertyValue('--event-fill-opacity'),
    }))).toEqual({ data: '0', fill: '100%', eventData: '0', eventFill: '100%' });

    // `input` is the live preview and deliberately makes no database call.
    await background.evaluate((el) => {
      (el as HTMLInputElement).value = '40';
      el.dispatchEvent(new Event('input', { bubbles: true }));
    });
    await expect(background).toHaveValue('40');
    expect(await page.evaluate(() => ({
      data: document.documentElement.dataset.backgroundTransparency,
      fill: document.documentElement.style.getPropertyValue('--background-fill-opacity'),
      calls: (window as any).__harness.settingValues('appearancePreferences').length,
    }))).toEqual({ data: '40', fill: '60%', calls: 0 });

    // Releasing/committing stores the whole appearance tuple once.
    await background.evaluate((el) => el.dispatchEvent(new Event('change', { bubbles: true })));
    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.settingValues('appearancePreferences').length,
    )).toBe(1);

    await events.evaluate((el) => {
      (el as HTMLInputElement).value = '25';
      el.dispatchEvent(new Event('input', { bubbles: true }));
      el.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.settingValues('appearancePreferences').length,
    )).toBe(2);
    await modal.getByRole('radio', { name: 'Square' }).check();
    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.settingValues('appearancePreferences').length,
    )).toBe(3);

    const last = await page.evaluate(() =>
      (window as any).__harness.settingValues('appearancePreferences').pop());
    expect(last).toEqual({
      backgroundTransparency: 40,
      inactiveBackgroundTransparency: 0,
      eventTransparency: 25,
      eventCornerStyle: 'square',
    });
    expect(await page.evaluate(() => ({
      data: document.documentElement.dataset.eventTransparency,
      fill: document.documentElement.style.getPropertyValue('--event-fill-opacity'),
      corners: document.documentElement.dataset.eventCorners,
      radius: document.documentElement.style.getPropertyValue('--event-card-radius'),
    }))).toEqual({ data: '25', fill: '75%', corners: 'square', radius: '0px' });

    // A reopen fetches the stub's stored object; it cannot pass merely because
    // the range element kept the value typed into it.
    await page.keyboard.press('Escape');
    modal = await openSettings(page, 'Appearance');
    await expect(modal.getByRole('slider', { name: 'Active background transparency', exact: true })).toHaveValue('40');
    await expect(modal.getByRole('slider', { name: 'Event transparency' })).toHaveValue('25');
    await expect(modal.getByRole('radio', { name: 'Square' })).toBeChecked();
  });

  /**
   * The fallback rows (fallback spec §3): shown in the units a person would
   * say — the shipped 60 reads "1 hours", not "60 minutes" — and every edit
   * saves through the command, because a settings row nobody wrote survives
   * nothing.
   */
  /** The weather knob (General): checked by default — the backend ships it
   *  on — and unchecking is a write through the command, not a redraw. */
  test('Appearance carries the weather toggle, on by default and saved off', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'Appearance');

    const toggle = modal.getByRole('checkbox', { name: 'Weather in the day headers' });
    await expect(toggle).toBeChecked();
    await toggle.uncheck();
    await expect(toggle).not.toBeChecked();

    const values = await page.evaluate(() => (window as any).__harness.settingValues('weatherEnabled'));
    expect(values[0]).toBe(false);
  });

  /** Photon (PR #125 review): off until asked, because the query leaves
   *  the machine, and Photon's public server asks for light personal use.
   *  History suggestions do not go through this switch. */
  test('Appearance carries Photon place suggestions, off by default and saved on', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'Appearance');

    const toggle = modal.getByRole('checkbox', {
      name: 'Suggest places from OpenStreetMap (Photon)',
    });
    await expect(toggle).not.toBeChecked();
    await toggle.check();
    await expect(toggle).toBeChecked();

    const values = await page.evaluate(() => (window as any).__harness.settingValues('photonPlaces'));
    expect(values[0]).toBe(true);
  });

  /** The daily update check asks GitHub, a third party, so turning it off is
   *  the user's to do. On by default (the backend starts it off inside a
   *  Flatpak, whose package manager brings the updates). */
  test('About carries the update check, on by default and saved off', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'About');
    const toggle = modal.getByRole('checkbox', { name: 'Check for updates' });
    await expect(toggle).toBeChecked();
    await toggle.uncheck();
    await expect(toggle).not.toBeChecked();
    const values = await page.evaluate(() => (window as any).__harness.settingValues('updateCheck'));
    expect(values[0]).toBe(false);
  });

  /** "Check now" (#259). Each answer says which one it is: the failure above
   *  all, which must not read as being up to date. */
  test('Check now says you have the latest, with the daily check off too', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'About');
    const answer = modal.getByTestId('update-answer');
    await expect(answer).toHaveText('');
    await modal.getByRole('checkbox', { name: 'Check for updates' }).uncheck();

    await modal.getByRole('button', { name: 'Check now' }).click();
    await expect(answer).toHaveText('You have the latest version.');
    await expect(modal.getByRole('button', { name: 'Check now' })).toBeEnabled();
    const asked = await page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'check_for_update').length);
    expect(asked).toBe(1);
  });

  test('Check now that cannot find out says so, and a later one can succeed', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'About');
    const answer = modal.getByTestId('update-answer');
    await page.evaluate(() => (window as any).__harness
      .updateCheckAnswers({ error: 'Could not check for updates. Try again later.' }));
    await modal.getByRole('button', { name: 'Check now' }).click();
    await expect(answer).toHaveText('Could not check for updates. Try again later.');

    await page.evaluate(() => (window as any).__harness.updateCheckAnswers(null));
    await modal.getByRole('button', { name: 'Check now' }).click();
    await expect(answer).toHaveText('You have the latest version.');
  });

  test('a packaged install hears of a newer version, with no Update button', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'About');
    await page.evaluate(() => (window as any).__harness
      .updateCheckAnswers({ version: '0.3.0', url: 'https://example.com' }));
    await modal.getByRole('button', { name: 'Check now' }).click();
    const answer = modal.getByTestId('update-answer');
    await expect(answer).toContainText('OmaCal 0.3.0 is available. Re-run the install command to update.');
    await expect(answer.getByRole('button', { name: "What's new" })).toBeVisible();
    await expect(answer.getByRole('button', { name: 'Update' })).toHaveCount(0);
  });

  /** The banner may have been dismissed, so the offer has to be here, and the
   *  banner comes back. This fixture's update fails, which shows the pane
   *  sharing the header's one update: its error, and the button standing up
   *  again. */
  test('Check now offers the update itself and brings a dismissed banner back', async ({ page }) => {
    await page.goto(show('Header', 'updatefails'));
    const banner = page.getByTestId('update-banner');
    await banner.getByRole('button', { name: 'Dismiss update notice' }).click();
    await expect(banner).toHaveCount(0);

    const modal = await openSettings(page, 'About');
    await page.evaluate(() => (window as any).__harness
      .updateCheckAnswers({ version: '0.2.0', url: 'https://example.com' }));
    await modal.getByRole('button', { name: 'Check now' }).click();
    const answer = modal.getByTestId('update-answer');
    await expect(answer).toContainText('OmaCal 0.2.0 is available.');
    await expect(banner).toHaveCount(1);

    await answer.getByRole('button', { name: 'Update' }).click();
    await expect(answer).toContainText('Could not reach the release server. Try again later.');
    await expect(answer.getByRole('button', { name: 'Update' })).toBeEnabled();
  });

  /**
   * Start-on-login (issue #22, and the background mode asked for alongside
   * it): the app used to register its launch entry on every single start, so
   * deleting the entry by hand achieved nothing — it was written straight
   * back. Three states rather than a switch, because "do not start" and
   * "start without a window" are answers to one question.
   *
   * The default is the row that matters most: every install that predates
   * this control already has the launch entry, so anything but `open` would
   * change what somebody's machine does at the next login without being
   * asked.
   */
  test('General carries the login choice, defaulting to open and saving each mode', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page);

    const pick = modal.locator('#start-on-login');
    await expect(pick).toHaveValue('open');
    // All three offered, in least-to-most-running order.
    await expect(pick.locator('option')).toHaveText([
      "Don't start OmaCal", 'Start OmaCal', 'Start OmaCal in the background',
    ]);

    await pick.selectOption('background');
    await expect(pick).toHaveValue('background');
    await pick.selectOption('off');
    await expect(pick).toHaveValue('off');

    // Each choice written through the command, in order, and the select's
    // value is what the backend answered rather than what the browser
    // painted — the same rule every other control here follows.
    expect(await page.evaluate(() => (window as any).__harness.settingValues('startOnLogin')))
      .toEqual(['background', 'off']);
  });

  test('Notifications shows the fallback rows in speakable units', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'Notifications');

    const amounts = modal.getByLabel('Fallback amount');
    const units = modal.getByLabel('Fallback unit');
    await expect(amounts).toHaveCount(2);
    await expect(amounts.nth(0)).toHaveValue('1');
    await expect(units.nth(0)).toHaveValue('hours');
    await expect(amounts.nth(1)).toHaveValue('10');
    await expect(units.nth(1)).toHaveValue('minutes');

    // The platform-widget rule is global now (fix/56): the event form was
    // fixed and this tab shipped the same light-on-light select the same
    // day. Asserted here on the second surface, so a rule quietly moved back
    // into one component's scope reddens.
    const appearance = await units
      .first()
      .evaluate((el) => getComputedStyle(el).appearance);
    expect(appearance, 'a select must never wear the platform widget style').toBe('none');
  });

  test('removing a fallback row is a write, not a redraw', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'Notifications');

    await modal.getByLabel('Remove fallback reminder').first().click();
    await expect(modal.getByLabel('Fallback amount')).toHaveCount(1);
    const calls = await page.evaluate(
      () => (window as any).__harness.settingValues('fallbackReminderMinutes'),
    );
    expect(calls).toEqual([[10]]);
  });

  test('adding a fallback row appends and saves it', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'Notifications');

    await modal.getByRole('button', { name: '+ Add notification' }).click();
    await expect(modal.getByLabel('Fallback amount')).toHaveCount(3);
    const calls = await page.evaluate(
      () => (window as any).__harness.settingValues('fallbackReminderMinutes'),
    );
    expect(calls[calls.length - 1]).toEqual([60, 10, 15]);
  });

  test('General offers the default calendar, writable ones only', async ({ page }) => {
    // The reader calendar must not be offered: choosing it would promise a
    // default that every create silently repairs away.
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page);
    const pick = modal.locator('#default-cal');
    // The unmade choice is named — 'your primary' alone is a fact the user
    // would have to go look up.
    await expect(pick.locator('option')).toHaveText(['Your primary — Personal', 'Personal', 'Team']);

    await pick.selectOption({ label: 'Team' });
    const calls = await page.evaluate(
      () => (window as any).__harness.settingValues('defaultCalendarId'),
    );
    expect(calls).toEqual([2]);
  });

  test('General saves a manually entered default meeting duration', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page);
    const duration = modal.getByRole('spinbutton', { name: 'Default meeting duration' });
    await expect(duration).toHaveValue('60');

    await duration.fill('45');
    await modal.getByRole('button', { name: 'Save default meeting duration' }).click();

    const calls = await page.evaluate(
      () => (window as any).__harness.settingValues('defaultEventDurationMinutes'),
    );
    expect(calls).toEqual([45]);

    await page.keyboard.press('Escape');
    const again = await openSettings(page);
    await expect(
      again.getByRole('spinbutton', { name: 'Default meeting duration' }),
    ).toHaveValue('45');
  });

  test('General shows the stored sync interval, in minutes', async ({ page }) => {
    // Until now this was settable only by running `sqlite3` against the
    // database by hand, and both platform guides documented it that way.
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page);
    await expect(modal.getByLabel('Sync every')).toHaveValue('5');
  });

  test('a longer interval is saved', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page);
    await modal.getByLabel('Sync every').fill('15');
    await modal.getByRole('button', { name: 'Save sync interval' }).click();

    // **Beside the button, not the modal-bottom note.** The shared note sits
    // below every tab's content in a modal that scrolls, so "Saved." landed
    // off-screen exactly when the tab was full — reported live (2026-08-17)
    // as "no visual clue it saved". The row itself is where the eye is.
    const row = modal.locator('.inline', { has: page.getByLabel('Sync every') });
    await expect(row.getByTestId('interval-note')).toHaveText('Saved.');

    // Typing again retires the stale confirmation: "Saved." next to a value
    // that has not been must not survive the first keystroke.
    await modal.getByLabel('Sync every').fill('16');
    await expect(row.getByTestId('interval-note')).toHaveCount(0);
    await modal.getByLabel('Sync every').fill('15');

    // **Reopened, not read off the box.** The box holds what was typed whether
    // or not anything was stored, so asserting it here would pass against a
    // Save that did nothing. Closing and reopening re-fetches, which is the
    // only thing that can say the value survived.
    await page.keyboard.press('Escape');
    const again = await openSettings(page);
    await expect(again.getByLabel('Sync every')).toHaveValue('15');
  });

  /**
   * **§3: the floor applies and the UI says so.** A value accepted and then
   * quietly clamped is worse than one refused — the user types ten seconds, the
   * form says nothing, and the app polls every minute while they believe
   * otherwise.
   */
  test('an interval below the floor is refused, with a reason', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page);
    await modal.getByLabel('Sync every').fill('0');
    await modal.getByRole('button', { name: 'Save sync interval' }).click();

    await expect(page.getByTestId('interval-note')).toContainText('will not sync more often');
    // And nothing was stored: reopening shows what was there before.
    await page.keyboard.press('Escape');
    const again = await openSettings(page);
    await expect(again.getByLabel('Sync every')).toHaveValue('5');
  });

  test('the time zone picker applies with an explicit restart', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page);

    // Defaults to the system zone; Apply is dead until something changes —
    // a restart button that is live with nothing to apply invites misclicks.
    const box = modal.getByLabel('Time zone', { exact: true });
    await expect(box).toHaveValue('System default');
    const apply = modal.getByRole('button', { name: 'Apply & restart' });
    await expect(apply).toBeDisabled();

    // Search within the dropdown choices by city; searching itself does not
    // change the selection or enable Apply.
    await box.fill('sofa');
    await expect(apply).toBeDisabled();
    await page.getByRole('option', { name: 'Europe/Sofia', exact: true }).click();
    await expect(box).toHaveValue('Europe/Sofia');
    await expect(apply).toBeEnabled();
    await apply.click();

    // The zone went out under the command's own name, and the form says
    // what happens next — the real app's window is gone a breath later.
    await expect(page.getByTestId('tz-note')).toHaveText('Restarting…');
    const call = await page.evaluate(() =>
      (window as any).__harness.calls.find((c: { cmd: string }) => c.cmd === 'set_display_timezone')?.args);
    expect(call).toEqual({ tz: 'Europe/Sofia' });

    // Clearing back to System default sends null, not '' — the backend's
    // vocabulary.
    await page.keyboard.press('Escape');
    const again = await openSettings(page);
    await expect(again.getByLabel('Time zone', { exact: true })).toHaveValue('Europe/Sofia');
    await again.getByLabel('Time zone', { exact: true }).fill('System');
    await page.getByRole('listbox', { name: 'Time zone options', exact: true }).getByRole('option', { name: 'System default', exact: true }).click();
    await again.getByRole('button', { name: 'Apply & restart' }).click();
    const second = await page.evaluate(() =>
      (window as any).__harness.calls.filter((c: { cmd: string }) => c.cmd === 'set_display_timezone').pop()?.args);
    expect(second).toEqual({ tz: null });
  });

  test('the second zone applies without a restart and clears to off', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page);

    // Same combo pattern as the display zone above it, same substring
    // search — and the same dead-until-valid Apply, though this one costs
    // no restart and says so by not being labelled with one.
    const box = modal.getByLabel('Second time zone', { exact: true });
    await expect(box).toHaveValue('Off');
    const apply = modal.getByRole('button', { name: 'Apply', exact: true });
    await expect(apply).toBeDisabled();

    await box.fill('kolkta');
    await expect(apply).toBeDisabled();
    await box.press('Enter');
    await expect(apply).toBeEnabled();
    await apply.click();

    // Stored under the command's own name — and no restart note appears,
    // because none is coming.
    const call = await page.evaluate(() =>
      (window as any).__harness.settingValues('secondTimezone')[0]);
    expect(call).toBe('Asia/Kolkata');
    await expect(page.getByTestId('tz-note')).toHaveCount(0);

    // The stored choice survives a reopen, and clearing sends null — the
    // backend's vocabulary for off, exactly as the display zone clears.
    await page.keyboard.press('Escape');
    const again = await openSettings(page);
    await expect(again.getByLabel('Second time zone', { exact: true })).toHaveValue('Asia/Kolkata');
    await again.getByLabel('Second time zone', { exact: true }).fill('Off');
    await page.getByRole('option', { name: 'Off', exact: true }).click();
    await again.getByRole('button', { name: 'Apply', exact: true }).click();
    const second = await page.evaluate(() =>
      (window as any).__harness.settingValues('secondTimezone').pop());
    expect(second).toBeNull();
  });

  test('time-zone combobox cancels invalid text and supports keyboard navigation', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page);
    const box = modal.getByRole('combobox', { name: 'Second time zone', exact: true });
    await box.fill('zzzzzzzz');
    await expect(page.getByRole('status')).toContainText('No matching time zones');
    await box.press('Enter');
    await expect(modal.getByRole('button', { name: 'Apply', exact: true })).toBeDisabled();
    await box.press('Escape');
    await expect(modal).toBeVisible();
    await expect(box).toHaveValue('Off');
    await box.fill('kolktta');
    await expect(page.getByRole('option', { name: 'Asia/Kolkata', exact: true })).toBeVisible();
    await box.press('Enter');
    await expect(box).toHaveValue('Asia/Kolkata');
    await box.press('ArrowDown');
    await expect(box).toHaveAttribute('aria-expanded', 'true');
    await box.press('ArrowUp');
    await box.press('Enter');
    await expect(box).not.toHaveValue('Asia/Kolkata');
    await box.fill('invalid');
    await box.press('Tab');
    await expect(box).not.toHaveValue('invalid');
    await expect(box).toHaveAttribute('aria-expanded', 'false');
  });

  test('the floor is stated before anybody trips over it', async ({ page }) => {
    // Said up front, not only on refusal. A rule you can only discover by
    // breaking it is a rule the form kept to itself.
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page);
    await expect(modal).toContainText('Not less than 1 minute');
  });

  /**
   * **The rows in the tab are the same rows as in the popover** — the same
   * component, not a second implementation. What makes that checkable is one
   * file up: `CalendarPopover`'s own thirteen specs pass unchanged, because
   * everything they assert is `CalendarList` now.
   */
  test('Calendars shows the calendar rows, grouped by account', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'Calendars');

    await expect(modal.locator('.acct')).toHaveText(['Google · me@x.com']);
    await expect(modal.getByRole('tabpanel').locator('.row')).toHaveCount(3);
    await expect(modal.getByRole('tabpanel').locator('.name')).toHaveText(['Personal', 'Team', 'Holidays in Bulgaria']);
  });

  /**
   * **The header names the zone the grid is drawn in.** Every time on screen
   * is rendered in the browser's zone, and nothing else said which one that
   * was. The config pins `timezoneId: 'UTC'` for every test, so the label's
   * text is known exactly rather than sniffed off the host.
   */
  test('the header names the zone the grid is drawn in', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    await expect(page.locator('.tz')).toHaveText('UTC');
  });

  /**
   * **The colour swatches form a column.** With `space-between` laying the row
   * out, each swatch's x trailed its calendar's name and four rows gave four
   * columns (seen on Omarchy, 2026-08-10). 'Personal' and 'Team' differ in
   * width, which is what makes two rows enough to catch it.
   */
  test('the colour swatches sit at one x, whatever the names', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'Calendars');
    await expect(modal.locator('.swatch')).toHaveCount(3);
    const xs = await modal
      .locator('.swatch')
      .evaluateAll((els) => els.map((el) => el.getBoundingClientRect().left));
    expect(new Set(xs).size, 'every swatch shares the same left edge').toBe(1);
  });

  /**
   * §4's first invariant, asserted in the new host: **`selected` and
   * `sync_enabled` are separate switches.** Unticking hides a calendar and
   * keeps its events; Remove stops syncing it and deletes them. A tab that
   * collapsed the two would make "not today" delete a year of history.
   */
  test('the tab keeps show and sync as two separate controls', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'Calendars');
    const row = modal.getByRole('tabpanel').locator('.row').first();

    await expect(row.locator('input[type=checkbox]')).toBeVisible();
    await expect(row.getByRole('button', { name: 'Remove' })).toBeVisible();
    await expect(modal).toContainText('Unticking hides a calendar');
  });

  test('a calendar can be hidden from the tab, and the app is told', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'Calendars');
    await modal.getByRole('tabpanel').locator('.row input[type=checkbox]').first().uncheck();

    // Through to the command, not just the checkbox: the tab is a second host
    // for these rows and a host that rendered them without wiring them would
    // look identical.
    const calls = await page.evaluate(
      () => (window as any).__harness.calls.filter((c: any) => c.cmd === 'set_calendar_selected'),
    );
    expect(calls).toHaveLength(1);
    expect(calls[0].args.on, 'unticking asks for selected: false').toBe(false);
  });

  test('changing a calendar from the tab tells the app to reload', async ({ page }) => {
    // A different fact from the command having been sent, and the one a second
    // host for these rows can silently drop: the rows call Google themselves,
    // but only the host can ask `App` to reload the grid afterwards.
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'Calendars');
    await modal.getByRole('tabpanel').locator('.row input[type=checkbox]').first().uncheck();

    await expect
      .poll(() => page.evaluate(() => (window as any).__calendarChanges))
      .toBeGreaterThan(0);
  });

  test('Notifications turns reminders off and on', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'Notifications');
    const box = modal.getByLabel('Show reminders');
    await expect(box, 'reminders are on until turned off').toBeChecked();

    await box.uncheck();
    await page.keyboard.press('Escape');
    const again = await openSettings(page, 'Notifications');
    await expect(again.getByLabel('Show reminders')).not.toBeChecked();
  });

  /** #137: the task half of the switch, stored apart from the events one. */
  test('Notifications turns task announcements off on their own', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'Notifications');
    const tasks = modal.getByLabel('Announce tasks when they are due');
    await expect(tasks, 'on until turned off').toBeChecked();
    await expect(modal).toContainText('when its own alarm asks, for one made on a phone');

    await tasks.uncheck();
    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.settingValues('taskNotificationsEnabled').pop(),
    )).toBe(false);
    await page.keyboard.press('Escape');
    const again = await openSettings(page, 'Notifications');
    await expect(again.getByLabel('Announce tasks when they are due')).not.toBeChecked();
    await expect(again.getByLabel('Show reminders')).toBeChecked();
  });

  /** #150: reminders that stay until dismissed, off until asked for. */
  test('Notifications can keep reminders on screen until dismissed', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'Notifications');
    const keep = modal.getByLabel('Keep reminders on screen until dismissed');
    await expect(keep, 'off until turned on').not.toBeChecked();
    await expect(modal).toContainText('Do not disturb still holds them back');

    await keep.check();
    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.settingValues('keepRemindersOnScreen').pop(),
    )).toBe(true);
    await page.keyboard.press('Escape');
    const again = await openSettings(page, 'Notifications');
    await expect(again.getByLabel('Keep reminders on screen until dismissed')).toBeChecked();
  });

  /** macOS decides banner-or-alert itself, per app, in System Settings — a
   *  checkbox there would move nothing, so there is none. */
  test('Notifications offers no keep-on-screen switch on macOS', async ({ page }) => {
    await page.addInitScript(([k, d]) => sessionStorage.setItem(k, JSON.stringify({ desktop: d })), ['omacal-stub-settings', 'macos'] as const);
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'Notifications');
    await expect(modal.getByLabel('Show reminders')).toBeVisible();
    await expect(modal.getByLabel('Keep reminders on screen until dismissed')).toHaveCount(0);
  });

  test('Notifications points macOS installs at System Settings Alerts and stays hidden off macOS', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const linuxModal = await openSettings(page, 'Notifications');
    await expect(linuxModal.getByLabel('Keep reminders on screen until dismissed')).toBeVisible();
    await expect(linuxModal.getByTestId('macos-notifications-hint')).toHaveCount(0);
    await expect(linuxModal).not.toContainText('System Settings > Notifications');

    await page.evaluate(() => sessionStorage.setItem('omacal-stub-settings', JSON.stringify({ desktop: 'macos' })));
    await page.goto(show('Header', 'connected'));
    const macModal = await openSettings(page, 'Notifications');
    const hint = macModal.getByTestId('macos-notifications-hint');
    await expect(hint).toBeVisible();
    await expect(hint).toContainText(
      'To keep notifications on screen until you act, choose Alerts for OmaCal in System Settings > Notifications.',
    );

    await hint.getByRole('button', { name: 'Open', exact: true }).click();
    const calls = await page.evaluate(() =>
      (window as any).__harness.calls.filter((c: { cmd: string }) => c.cmd === 'open_notification_settings').length,
    );
    expect(calls).toBe(1);
  });

  test('Notifications says when the fallback speaks, and when it never does', async ({ page }) => {
    // The tab used to promise "no policy of omacal's own"; the fallback is
    // exactly such a policy, adopted deliberately (fallback spec §1), so the
    // promise changed to naming its bounds instead: only where Google is
    // silent, and clearable.
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'Notifications');
    await expect(modal).toContainText('no reminders of its own and its calendar offers no');
    await expect(modal).toContainText('clear the list to turn this off');
  });

  test('Accounts lists the connected account and offers to add another', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'Accounts');
    await expect(modal.getByRole('listitem')).toContainText(['me@x.com']);
    await expect(modal.getByRole('button', { name: 'Add Google account' })).toBeVisible();
  });

  test('Zoom connects independently and can be disconnected without changing calendar accounts', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'Accounts');
    await modal.getByRole('button', { name: 'Connect Zoom' }).click();
    await expect(modal.getByRole('button', { name: 'Disconnect' })).toBeVisible();
    await expect(modal).toContainText('Zoom connected');

    await modal.getByRole('button', { name: 'Disconnect' }).click();
    await expect(modal.getByRole('button', { name: 'Connect Zoom' })).toBeVisible();
    await expect(modal).toContainText('Existing meeting links are unchanged');
    await expect(modal.getByRole('listitem')).toContainText(['me@x.com']);

    const commands = await page.evaluate(() =>
      (window as any).__harness.calls.map((call: any) => call.cmd));
    expect(commands).toContain('connect_zoom');
    expect(commands).toContain('disconnect_zoom');
  });

  test('signing an account out asks first, then empties the list', async ({ page }) => {
    // Two clicks by design: the first arms, the second is worded as the
    // destructive thing it is. The harness's sign_out answers with no
    // accounts left, and the tab must say so rather than show stale rows.
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'Accounts');
    await modal.getByRole('button', { name: 'Sign out…' }).click();
    await expect(modal.getByRole('button', { name: 'Keep' })).toBeVisible();
    await modal.getByRole('button', { name: 'Really sign out' }).click();
    await expect(modal).toContainText('No account is connected');
    await expect(modal).toContainText('signed out');
  });

  test('switching tabs inside the open modal reaches each tab in turn', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    const modal = await openSettings(page, 'Accounts');
    await expect(modal).toContainText('Signing out removes the account');

    // Switching tabs inside the open modal, not reopening it: the scrim covers
    // the hamburger, so a second `openSettings` would be clicking a button
    // nothing can reach.
    await modal.getByRole('tab', { name: 'Notifications' }).click();
    await expect(modal.getByRole('checkbox', { name: 'Show reminders' })).toBeVisible();
  });

  test('the settings modal does not close on a click inside it', async ({ page }) => {
    // Spec §5. A modal that dismisses when you click its own tabs is a modal
    // nobody can use.
    await page.goto(show('Header', 'connected'));
    await openMenu(page);
    await page.getByRole('button', { name: 'Settings…' }).click();

    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Calendars' }).click();
    await expect(modal).toBeVisible();
    await expect(modal.getByRole('tab', { name: 'Calendars' }))
      .toHaveAttribute('aria-selected', 'true');
  });

  /**
   * The error banner and the DEMO DATA badge read their colours from
   * `--error` and `--demo`, and not from anywhere else.
   *
   * Overriding the variable at runtime, rather than comparing the rendered
   * colour against a known hex. The comparison is what a first pass at this
   * did, and it is worthless here: `#e2564a` written literally in the
   * stylesheet produces exactly the same `rgb(226, 86, 74)` as
   * `var(--error)` resolving to it, so the assertion passes just as happily
   * against the code this replaced. Only moving the variable and watching the
   * element follow can tell the two apart.
   */
  test('the error banner and the demo badge follow their own variables', async ({ page }) => {
    await page.goto(show('Header', 'error-and-demo'));
    const err = page.locator('.err');
    const demo = page.locator('.demo');
    await expect(err).toHaveText('Sync failed.');
    await expect(demo).toHaveText('DEMO DATA');

    const colour = (l: typeof err, prop: string) =>
      l.evaluate((el, p) => getComputedStyle(el).getPropertyValue(p), prop);
    const setVar = (name: string, value: string) =>
      page.evaluate(([n, v]) => document.documentElement.style.setProperty(n, v), [name, value]);

    // The value, before the wiring. Neither of these elements appears in any
    // screenshot golden — every `header-*` fixture has `error: null`, so `.err`
    // is never rendered into one — which means nothing else in the suite would
    // notice `setPalette` publishing the wrong colour. The override below
    // cannot: it proves where the colour comes from, and passes whatever the
    // resolved value is.
    expect(await colour(err, 'color'), 'the error colour changed value').toBe('rgb(226, 86, 74)');
    expect(await colour(demo, 'color'), 'the demo badge colour changed value')
      .toBe('rgb(226, 160, 63)');

    const demoBefore = await colour(demo, 'color');
    const tintBefore = await colour(err, 'background-color');

    await setVar('--error', 'rgb(0, 255, 0)');
    expect(await colour(err, 'color'), 'the banner does not read --error').toBe('rgb(0, 255, 0)');
    // The 9% wash is `color-mix`ed from the same variable rather than carried
    // as a second one, so it has to move too — and it is the half a colour
    // assertion on the text alone would miss.
    expect(await colour(err, 'background-color'), 'the banner tint does not follow --error')
      .not.toBe(tintBefore);
    expect(await colour(demo, 'color'), '--error reached the DEMO DATA badge').toBe(demoBefore);

    await setVar('--demo', 'rgb(0, 0, 255)');
    expect(await colour(demo, 'color'), 'the badge does not read --demo').toBe('rgb(0, 0, 255)');
  });

  // --- The filmstrip toggle ---------------------------------------------
  //
  // Filmstrip spec §1: it sits *beside* the view switcher and is orthogonal to
  // it — a rendering of the period, not a sixth period to be in.

  test('the toggle sits beside the switcher and reports which mode is on', async ({ page }) => {
    await page.clock.setFixedTime(FIXED_NOW);
    await page.goto(show('Header', 'connected'));

    const toggle = page.getByRole('button', { name: 'List view' });
    await expect(toggle).toBeVisible();
    // A toggle, not a link to a sixth view: the name stays put and the state is
    // the state, so a screen reader is never told the control has become a
    // different control.
    await expect(toggle).toHaveAttribute('aria-pressed', 'false');
    await expect(toggle).toHaveText('▦');
    await expect(toggle).toHaveAttribute('title', 'List view (F)');
    // Beside the switcher, not inside it — five slots, still five.
    await expect(page.locator('.vswitch button')).toHaveCount(5);
    await expect(page.locator('.vswitch .filmstrip')).toHaveCount(0);
  });

  test('with list mode on it says so, and shows the other glyph', async ({ page }) => {
    await page.clock.setFixedTime(FIXED_NOW);
    await page.goto(show('Header', 'list-on'));
    const toggle = page.getByRole('button', { name: 'List view' });
    await expect(toggle).toHaveAttribute('aria-pressed', 'true');
    await expect(toggle).toHaveText('☰');
  });

  test('clicking it asks the parent rather than flipping anything itself', async ({ page }) => {
    // The value is a stored preference; `App` owns every write in this app, and
    // this header only reports what it was given. So the glyph must **not**
    // change on its own — a header that flipped its own copy would show a list
    // that was never turned on if the write failed.
    await page.clock.setFixedTime(FIXED_NOW);
    await page.goto(show('Header', 'connected'));
    const toggle = page.getByRole('button', { name: 'List view' });
    await toggle.click();
    await expect(toggle).toHaveAttribute('aria-pressed', 'false');
    await expect(toggle).toHaveText('▦');
  });

  // Filmstrip spec §2: **absent**, not present and inert. Both views, because a
  // whole-feature rule has as many places to be false as it has code paths —
  // §8 of the testing standard — and one `{#if}` covering both is not a reason
  // to test one and assume the other.
  //
  // The honest probe here **adds** rather than deletes (testing standard §3):
  // the rule is enforced by markup that is not there, so the mutation is
  // `'year'` and `'bigyear'` appended to `LISTABLE_VIEWS` in `filmstrip.ts`,
  // which makes the button appear and reddens both of these.
  for (const view of ['year', 'bigyear'] as const) {
    test(`the toggle is absent in ${view} view, not disabled`, async ({ page }) => {
      await page.clock.setFixedTime(FIXED_NOW);
      await page.goto(show('Header', view));
      // The switcher is still there, so this is a header that rendered — an
      // empty page would satisfy the absence on its own.
      await expect(page.locator('.vswitch button')).toHaveCount(5);
      await expect(page.getByRole('button', { name: 'List view' })).toHaveCount(0);
      await expect(page.locator('.filmstrip')).toHaveCount(0);
    });
  }
});

test.describe('CalendarPopover', () => {
  const show = (f: string) => `/tests/harness/index.html?c=CalendarPopover&f=${f}`;

  test('opens and groups by account', async ({ page }) => {
    await page.goto(show('two-accounts'));
    await page.getByRole('button', { name: /Calendars/ }).click();
    await expect(page.locator('.acct')).toHaveCount(2);
  });

  // Task 7: a parent (`App`, right after sign-in) can drive the panel open
  // through the bindable `open` prop, without going through the trigger.
  test('a parent can open the picker', async ({ page }) => {
    await page.goto(show('open-on-mount'));
    await expect(page.locator('.panel')).toBeVisible();
  });

  test('it still starts closed by default', async ({ page }) => {
    await page.goto(show('two-accounts'));
    await expect(page.locator('.panel')).toHaveCount(0);
  });

  /**
   * **The `each_key_duplicate` hazard §4 names**, and the reason the rows are
   * keyed on `c.id` rather than on the summary.
   *
   * **Two calendars with the same name in one account**, and the account is
   * the part that took a mutation to get right: the key is on the *inner*
   * loop, which iterates within a single group, so the same name under two
   * different accounts is two `{#each}` instances and never collides. The
   * hazard as previously recorded named that shape, and it is not the one that
   * throws.
   *
   * Google lets you create two calendars with the same name, so one account
   * holding two is reachable — and Svelte throws on the duplicate key rather
   * than rendering one row where two belong, taking the whole panel with it.
   */
  test('two calendars with the same name in one account both render', async ({ page }) => {
    await page.goto(show('same-summary-one-account'));
    await page.getByRole('button', { name: /Calendars/ }).click();

    await expect(page.locator('.acct')).toHaveText(['Google · me@x.com']);
    await expect(page.locator('.name')).toHaveText(['UK Holidays', 'UK Holidays']);
  });

  // --- Per-calendar colour ------------------------------------------------

  const openColours = async (page: import('@playwright/test').Page, name: string) => {
    await page.getByRole('button', { name: /Calendars/ }).click();
    await page.getByRole('button', { name: `Colour for ${name}` }).click();
  };

  test('a calendar offers the curated set, and no free picker', async ({ page }) => {
    // Curated because omacal draws on both a light and a dark Omarchy theme,
    // and a colour chosen against one can be unreadable on the other.
    await page.goto(show('colours'));
    await openColours(page, 'Work');

    await expect(page.locator('.swatches .pick')).toHaveCount(10);
    await expect(page.locator('input[type=color]'), 'no free picker').toHaveCount(0);
    // Named, not just coloured: a swatch a screen reader calls "button" is one
    // nobody can choose deliberately.
    await expect(page.getByRole('button', { name: 'Amber' })).toBeVisible();
  });

  test('a calendar label saves locally', async ({ page }) => {
    await page.goto(show('colours'));
    await page.getByRole('button', { name: /Calendars/ }).click();
    await page.getByRole('button', { name: 'Label for Work', exact: true }).click();
    await page.getByLabel('Calendar label', { exact: true }).fill('Jon Kinney');
    await page.getByRole('button', { name: 'Save label', exact: true }).click();
    await expect(page.getByLabel('Calendar label', { exact: true })).toHaveCount(0);
    const calls = await page.evaluate(() => window.__harness.calls.filter(c => c.cmd === 'set_calendar_label'));
    expect(calls.map(c => c.args)).toEqual([{ id: 1, label: 'Jon Kinney' }]);
  });

  test('choosing a colour asks for it, locally', async ({ page }) => {
    await page.goto(show('colours'));
    await openColours(page, 'Work');
    await page.getByRole('button', { name: 'Amber' }).click();

    const calls = await page.evaluate(() => window.__harness.calls);
    const set = calls.filter((c) => c.cmd === 'set_calendar_color');
    expect(set).toHaveLength(1);
    expect(set[0].args).toEqual({ id: 1, hex: '#e2a03f' });
    // **Nothing reaches Google.** The whole design is a column beside Google's
    // colour rather than a `calendarList.patch`, so an event write here would
    // be the defect rather than a detail.
    expect(calls.filter((c) => c.cmd === 'update_event')).toHaveLength(0);
  });

  test('the chosen swatch is marked, and only on the calendar that chose it', async ({ page }) => {
    await page.goto(show('colours'));
    await openColours(page, 'Personal');
    await expect(page.getByRole('button', { name: 'Amber' })).toHaveAttribute('aria-pressed', 'true');
    await expect(page.getByRole('button', { name: 'Blue' })).toHaveAttribute('aria-pressed', 'false');
  });

  /**
   * **Clearing is its own action, not a swatch** — and the offer is only live
   * where there is something to clear. Choosing the colour Google happens to
   * use today would look identical on screen and stop following it the moment
   * Google changed.
   */
  test('clearing an override is offered only where there is one', async ({ page }) => {
    await page.goto(show('colours'));
    await openColours(page, 'Work');
    await expect(page.getByRole('button', { name: /Use Google/ })).toBeDisabled();

    await page.keyboard.press('Escape');
    await openColours(page, 'Personal');
    await expect(page.getByRole('button', { name: /Use Google/ })).toBeEnabled();
  });

  test('clearing asks for null, not for a colour', async ({ page }) => {
    // The half a stored-copy implementation gets wrong: it would send the hex
    // Google currently uses, which reads identically until Google changes it.
    await page.goto(show('colours'));
    await openColours(page, 'Personal');
    await page.getByRole('button', { name: /Use Google/ }).click();

    const [call] = await page.evaluate(() =>
      window.__harness.calls.filter((c) => c.cmd === 'set_calendar_color'),
    );
    expect(call.args).toEqual({ id: 2, hex: null });
  });

  test('the row dot shows the colour the calendar is actually drawn in', async ({ page }) => {
    // The override, where there is one — the same `COALESCE` the grid reads,
    // so the row and the events can never disagree.
    await page.goto(show('colours'));
    await page.getByRole('button', { name: /Calendars/ }).click();
    // The computed fill, not the inline attribute: Svelte may normalise the
    // style string, and what matters is what is painted.
    const fill = await page.locator('.row .dot').nth(1).evaluate(
      (el) => getComputedStyle(el).backgroundColor,
    );
    expect(fill).toBe('rgb(226, 160, 63)'); // #e2a03f
  });

  test('counts only calendars that are both synced and shown', async ({ page }) => {
    await page.goto(show('mixed'));
    // 3 calendars: one hidden, one removed, one visible.
    await expect(page.locator('.trigger .count')).toHaveText('1');
  });

  test('a removed calendar cannot be ticked', async ({ page }) => {
    await page.goto(show('mixed'));
    await page.getByRole('button', { name: /Calendars/ }).click();
    const off = page.locator('.row.off').first();
    await expect(off.locator('input[type=checkbox]')).toBeDisabled();
    await expect(off.locator('.sync')).toHaveText('Add');
  });

  test('clicking away closes it', async ({ page }) => {
    await page.goto(show('two-accounts'));
    await page.getByRole('button', { name: /Calendars/ }).click();
    await expect(page.locator('.panel')).toBeVisible();
    await page.locator('.scrim').click();
    await expect(page.locator('.panel')).toHaveCount(0);
  });

  test('Escape closes it', async ({ page }) => {
    await page.goto(show('two-accounts'));
    await page.getByRole('button', { name: /Calendars/ }).click();
    await expect(page.locator('.panel')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.locator('.panel')).toHaveCount(0);
  });

  // Fix round 1, finding 1a: Tab once from the trigger and focus lands on
  // `.scrim` — a sibling of `.panel`, not a descendant of either element the
  // old per-element keydown handlers were attached to. Only a window-level
  // listener hears Escape from there.
  test('Escape closes it when focus is on the scrim', async ({ page }) => {
    await page.goto(show('two-accounts'));
    await page.getByRole('button', { name: /Calendars/ }).click();
    await page.locator('.scrim').focus();
    await page.keyboard.press('Escape');
    await expect(page.locator('.panel')).toHaveCount(0);
  });

  // Fix round 1, finding 1b: disabling a focused checkbox mid-toggle drops
  // focus to <body> (browser default, both engines) — nowhere a listener on
  // the trigger or the panel could ever hear from. Holds the call open so the
  // checkbox is still disabled, hence still stuck on <body>, when Escape
  // is pressed.
  test('Escape closes it once a toggle has moved focus to <body>', async ({ page }) => {
    await page.goto(show('single'));
    await page.evaluate(() => window.__harness.holdNextCalendarCall('set_calendar_selected'));
    await page.getByRole('button', { name: /Calendars/ }).click();

    const box = page.locator('input[type=checkbox]');
    await box.focus();
    await box.click(); // parked — the checkbox disables and focus falls to <body>
    await expect(box).toBeDisabled();

    await page.keyboard.press('Escape');
    await expect(page.locator('.panel')).toHaveCount(0);
  });

  // Resolution 4: the browser flips a checkbox's `checked` property on click,
  // before any handler runs. If `set_calendar_selected` then fails, the box
  // is left showing a state the store never actually reached until the
  // component explicitly snaps it back.
  test('a failed toggle snaps the checkbox back and reports the error', async ({ page }) => {
    await page.goto(show('single'));
    await page.evaluate(() =>
      window.__harness.failNextCalendarCall('set_calendar_selected', 'database is locked'),
    );
    await page.getByRole('button', { name: /Calendars/ }).click();

    const box = page.locator('input[type=checkbox]');
    await expect(box).toBeChecked(); // fixture calendar starts selected
    await box.click();

    // Fix round 1, finding 3: attributed to the calendar it's about — "Work"
    // is the `single` fixture's one calendar — so a note can't be misread as
    // belonging to some other row that settled around the same time.
    await expect(page.locator('.note.err')).toHaveText('Work · database is locked');
    // The click already flipped it once; a naive implementation stops here.
    await expect(box).toBeChecked();
  });

  // Fix round 1 (Task 7), finding 1: the `message = null` reset moved from
  // `toggle()` into an `$effect` keyed on `open`, so a parent-driven open
  // clears a stale note too. Nothing exercised that effect at all — a mutant
  // that drops the `open` read (runs the reset once, at mount, and never
  // again) left every existing test green. `message` is component state, not
  // DOM: it survives the panel unmounting on close, so a stale error from
  // before Escape must not still be showing after the panel reopens.
  test('reopening the panel clears a stale error message', async ({ page }) => {
    await page.goto(show('single'));
    await page.evaluate(() =>
      window.__harness.failNextCalendarCall('set_calendar_selected', 'database is locked'),
    );
    await page.getByRole('button', { name: /Calendars/ }).click();
    await page.locator('input[type=checkbox]').click();
    await expect(page.locator('.note.err')).toHaveText('Work · database is locked');

    await page.keyboard.press('Escape');
    await expect(page.locator('.panel')).toHaveCount(0);

    await page.getByRole('button', { name: /Calendars/ }).click();
    await expect(page.locator('.note')).toHaveCount(0);
  });

  // Fix round 1, finding 2: `busy` used to be a single id, so toggling a
  // second row while the first was still in flight pointed `busy` at the
  // second id and silently re-enabled the first — a real double-submit.
  // Holds the first row's call open and toggles the second immediately after,
  // so the two are genuinely concurrent rather than sequential.
  test('a row stays disabled until its own call resolves, even if another row toggles meanwhile', async ({ page }) => {
    await page.goto(show('mixed'));
    await page.evaluate(() => window.__harness.holdNextCalendarCall('set_calendar_selected'));
    await page.getByRole('button', { name: /Calendars/ }).click();

    // `mixed` has 3 calendars, one of them `sync_enabled: false` (`.row.off`,
    // permanently disabled); the other two are the rows this test toggles.
    const rows = page.locator('.row:not(.off) input[type=checkbox]');
    await rows.nth(0).click(); // consumes the hold — parked
    await rows.nth(1).click(); // no hold armed for it — resolves right away

    await expect(rows.nth(0)).toBeDisabled();
    await expect(rows.nth(1)).toBeEnabled();

    await page.evaluate(() => window.__harness.releaseCalendarCall('set_calendar_selected', undefined));
    await expect(rows.nth(0)).toBeEnabled();
  });

  // Resolution 1: `setCalendarSync` resolves with the number of events the
  // removal deleted specifically so the UI can report it — throwing that
  // count away would make the removal look like it did nothing. Fix round 1,
  // finding 3: also names the calendar, for the same reason as the failed-
  // toggle note above.
  test('removing a calendar reports how many events were deleted, naming the calendar', async ({ page }) => {
    await page.goto(show('single'));
    await page.getByRole('button', { name: /Calendars/ }).click();
    await page.getByRole('button', { name: 'Remove' }).click();
    await expect(page.locator('.note')).toHaveText(`Work · ${CALENDAR_SYNC_REMOVED} events deleted`);
  });
});

test.describe('EventPopover', () => {
  const show = (f: string) => `/tests/harness/index.html?c=EventPopover&f=${f}`;

  for (const [fixture, url] of [
    ['readonly-conference', 'https://teams.microsoft.com/l/meetup-join/test?context=sample'],
    ['location-holds-a-real-zoom-link', 'https://us02web.zoom.us/j/123456?pwd=x'],
    ['description-holds-an-html-zoom-link', 'https://us02web.zoom.us/j/123456?pwd=x'],
    ['location-and-description-both-hold-a-meeting-link', 'https://meet.google.com/abc-defg-hij'],
  ]) {
    test(`copy meeting link from event details: ${fixture}`, async ({ page }) => {
      await page.goto(show(fixture));
      await page.evaluate(() => {
        Object.defineProperty(navigator, 'clipboard', {
          configurable: true,
          value: { writeText: async (value: string) => { (window as any).__fieldCopy = value; } },
        });
      });
      const copy = page.getByRole('button', { name: 'Copy link to the video call' });
      await copy.click();
      await expect.poll(() => page.evaluate(() => (window as any).__fieldCopy)).toBe(url);
      await expect(page.locator('.pop .note')).toHaveText('Copied meeting link');
      await expect(page.getByRole('link', { name: 'Join video call' })).toHaveAttribute('href', url);

      // Enter on this button must copy, not trigger the popover's Join shortcut.
      await page.evaluate(() => { (window as any).__fieldCopy = null; });
      await copy.focus();
      await page.keyboard.press('Enter');
      await expect.poll(() => page.evaluate(() => (window as any).__fieldCopy)).toBe(url);
      expect(await page.evaluate(() => (window as any).__lastEdit)).toBeNull();
      expect(await page.evaluate(() => (window as any).__lastCopy)).toBeNull();
      const calls = await page.evaluate(() => (window as any).__harness.calls);
      expect(calls.filter((c: any) => c.cmd === 'open_conference')).toHaveLength(0);
    });
  }

  test('copy meeting link reports clipboard failure and lets the user retry', async ({ page }) => {
    await page.goto(show('readonly-conference'));
    await page.evaluate(() => {
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true,
        value: { writeText: async () => { throw new Error('denied'); } },
      });
    });
    await page.getByRole('button', { name: 'Copy link to the video call' }).click();
    await expect(page.locator('.pop .note.err')).toHaveText('Could not copy meeting link. Try again.');
    await page.evaluate(() => {
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true, value: { writeText: async () => {} },
      });
    });
    await page.getByRole('button', { name: 'Copy link to the video call' }).click();
    await expect(page.locator('.pop .note')).toHaveText('Copied meeting link');
  });

  for (const [how, act] of [
    ['its button', (_: Page, b: Locator) => b.click()],
    ['l', async (p: Page) => { await p.locator('.pop').focus(); await p.keyboard.press('l'); }],
    ['Ctrl+C on its button', async (p: Page, b: Locator) => { await b.focus(); await p.keyboard.press('Control+c'); }],
  ] as [string, (p: Page, b: Locator) => Promise<void>][]) {
  test(`Copy link by ${how} copies Google's link to the occurrence clicked, and closes the card`, async ({ page }) => {
    await page.goto(show('shareable'));
    await page.evaluate(() => {
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true,
        value: { writeText: async (value: string) => { (window as any).__fieldCopy = value; } },
      });
    });
    const link = `https://www.google.com/calendar/event?eid=test-91-${SHARE_OCCURRENCE_START}`;
    const copy = page.getByRole('button', { name: 'Copy link to this event' });
    await expect(copy).toBeEnabled();
    await act(page, copy);
    await expect(page.locator('.pop')).toHaveCount(0);
    expect(await page.evaluate(() => (window as any).__fieldCopy)).toBe(link);
    expect(await page.evaluate(() => (window as any).__lastDone)).toBe('Event link copied');
    // Copying is not the event-wide copy that Ctrl+V pastes as a new event.
    expect(await page.evaluate(() => (window as any).__lastCopy)).toBeNull();

    // Asked once, as the card opened, for the occurrence and not the series.
    const calls = await page.evaluate(() => (window as any).__harness.calls);
    expect(calls.filter((c: any) => c.cmd === 'event_link').map((c: any) => c.args))
      .toEqual([{ id: 91, startMs: SHARE_OCCURRENCE_START }]);
  });
  }

  test('a link the clipboard refused keeps the card, and says so there', async ({ page }) => {
    await page.goto(show('shareable'));
    await page.evaluate(() => {
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true, value: { writeText: async () => { throw new Error('denied'); } },
      });
    });
    await page.getByRole('button', { name: 'Copy link to this event' }).click();
    await expect(page.locator('.pop .note.err')).toHaveText('Could not copy event link. Try again.');
    expect(await page.evaluate(() => (window as any).__lastDone ?? null)).toBeNull();
  });

  test('an event Google has no page for offers no Copy link, and l does nothing', async ({ page }) => {
    await page.goto(show('standup'));
    await page.evaluate(() => {
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true,
        value: { writeText: async (value: string) => { (window as any).__fieldCopy = value; } },
      });
    });
    await expect(page.locator('.pop')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Copy link to this event' })).toHaveCount(0);
    await page.locator('.pop').focus();
    await page.keyboard.press('l');
    await expect(page.locator('.pop .note')).toHaveCount(0);
    expect(await page.evaluate(() => (window as any).__fieldCopy ?? null)).toBeNull();
    const calls = await page.evaluate(() => (window as any).__harness.calls);
    expect(calls.filter((c: any) => c.cmd === 'event_link')).toHaveLength(0);
  });

  test('a link that could not be had says why when asked for', async ({ page }) => {
    await page.addInitScript(() => sessionStorage.setItem('omacal-stub-event-link-error', 'That event is no longer here.'));
    await page.goto(show('shareable'));
    await page.evaluate(() => {
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true,
        value: { writeText: async (value: string) => { (window as any).__fieldCopy = value; } },
      });
    });
    const copy = page.getByRole('button', { name: 'Copy link to this event' });
    await expect(copy).toBeEnabled();
    await copy.click();
    await expect(page.locator('.pop .note.err')).toContainText('That event is no longer here.');
    expect(await page.evaluate(() => (window as any).__fieldCopy ?? null)).toBeNull();
  });

  /** What Google shows on its own page and tells nobody else, a guest's
   *  proposed time above all, is one button away: the occurrence that was
   *  clicked, with the card left as it was. */
  test('Open in Google opens the clicked occurrence and keeps the card', async ({ page }) => {
    await page.goto(show('shareable'));
    await page.getByRole('button', { name: 'Open in Google Calendar' }).click();
    const calls = await page.evaluate(() => (window as any).__harness.calls);
    expect(calls.filter((c: any) => c.cmd === 'open_event_link').map((c: any) => c.args))
      .toEqual([{ id: 91, startMs: SHARE_OCCURRENCE_START }]);
    await expect(page.locator('.pop')).toBeVisible();
    await expect(page.locator('.pop .note')).toHaveCount(0);
  });

  test('a page that would not open says why on the card', async ({ page }) => {
    await page.addInitScript(() => sessionStorage.setItem('omacal-stub-event-link-error', 'The browser could not be opened.'));
    await page.goto(show('shareable'));
    await page.getByRole('button', { name: 'Open in Google Calendar' }).click();
    await expect(page.locator('.pop .note.err')).toContainText('The browser could not be opened.');
  });

  test('an event Google has no page for offers no Open in Google', async ({ page }) => {
    await page.goto(show('standup'));
    await expect(page.locator('.pop')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Open in Google Calendar' })).toHaveCount(0);
  });

  test('copy meeting link is absent when there is no video call', async ({ page }) => {
    await page.goto(show('standup'));
    await expect(page.locator('.pop')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Copy link to the video call' })).toHaveCount(0);
  });

  test('the panel never scrolls sideways, whatever a field holds', async ({ page }) => {
    // Reported from Plamen's calendar: a full-width horizontal scrollbar along
    // the bottom of the popover. It came from an organizer address —
    // `c_<40 hex>@group.calendar.google.com` — but the organizer field is not
    // what this asserts, on purpose. Suppressing that one address fixes the
    // case that was reported and leaves the panel just as fragile: a title, a
    // location, a conference URI or an attendee address can each be one long
    // unbroken token. This is the spec for the panel, and it is the one that
    // has to hold when the next such field is added.
    //
    // `.pop` is 320px wide with `overflow-y: auto`, which makes the other axis
    // `auto` as well rather than `visible` — so overflowing content does not
    // spill, it grows a scroller. `scrollWidth > clientWidth` is exactly that
    // scroller, and is the thing the user saw.
    await page.goto(show('unbreakable'));
    const pop = page.locator('.pop');
    await expect(pop).toBeVisible();

    // The fixture's own premise: the token really is far longer than the panel
    // can lay out on one line. Asserted rather than assumed, so shortening
    // `UNBREAKABLE` cannot quietly leave this test measuring nothing.
    expect(UNBREAKABLE.length).toBeGreaterThan(150);
    const width = (await pop.boundingBox())!.width;
    expect(width).toBeLessThan(400);

    // The three fields that actually drive the panel's overflow, measured with
    // the guard removed: the title (1994px on its own), the location (1589px)
    // and the organizer (1658px). More than one, deliberately — a fix applied
    // to whichever selector was reported would pass a single-field version of
    // this test and still ship the bug.
    //
    // `.desc`, `.conf` and `.who` are *not* on this list and it is worth
    // saying why, so nobody adds them thinking the list was an oversight:
    // `.desc` carries its own `word-break: break-word`, `.conf`'s text is the
    // fixed label "Join video call" (its long URI never leaves the `href`),
    // and `.who` clips itself with an ellipsis so its own overflow never
    // reaches the panel.
    for (const sel of ['h2', '.loc']) {
      await expect(pop.locator(sel), sel).toBeVisible();
      await expect(pop.locator(sel), sel).toContainText(UNBREAKABLE);
    }
    await expect(pop.locator('.guest .who')).toContainText(UNBREAKABLE);

    const scroll = await pop.evaluate((el) => ({
      scrollWidth: el.scrollWidth, clientWidth: el.clientWidth,
    }));
    expect(scroll.scrollWidth).toBeLessThanOrEqual(scroll.clientWidth);
  });

  /**
   * The Join control, from either of the two places a meeting can hide.
   *
   * Google's structured conference data has always driven this button, which
   * meant an invitation minted by an Outlook or Zoom shop — where the link
   * lives in `location` and nowhere else — showed the provider's name with
   * nothing to click. These three cover the rule: the link is offered, an
   * unrecognised link is not, and Google's own field still wins.
   */
  test('a meeting link in the location becomes a Join button', async ({ page }) => {
    await page.goto(show('location-holds-a-real-zoom-link'));
    const conf = page.locator('.pop .conf');
    await expect(conf).toBeVisible();
    await expect(conf).toHaveText('Join video call');
    await expect(conf).toHaveAttribute('href', 'https://us02web.zoom.us/j/123456?pwd=x');
    // And the raw link is not *also* printed underneath its own button.
    await expect(page.locator('.pop .loc')).toHaveCount(0);
  });

  test('a meeting link only in the description still becomes a Join button', async ({ page }) => {
    // Not every provider's invite puts its link in `location` — plenty put it
    // only in the description, and until now nothing looked there at all.
    await page.goto(show('description-holds-a-real-zoom-link'));
    const conf = page.locator('.pop .conf');
    await expect(conf).toBeVisible();
    await expect(conf).toHaveText('Join video call');
    await expect(conf).toHaveAttribute('href', 'https://us02web.zoom.us/j/123456?pwd=x');
    // The location is an ordinary room, not the link, so it is still shown.
    await expect(page.locator('.pop .loc')).toHaveText('Room 4A');
  });

  // Clicking never sends the displayed `href` anywhere — `open_conference`
  // re-resolves the URL server-side by id, so a button that merely *looks*
  // right (asserted by `href` alone) can still error on click if the two
  // disagree. This is the case that broke that way once already: the join
  // link lived only in the description, which the click path had to be
  // taught to read too.
  test('clicking a description-only Join button asks the backend for that event', async ({ page }) => {
    await page.goto(show('description-holds-a-real-zoom-link'));
    await page.locator('.pop .conf').click();
    const calls = await page.evaluate(() => (window as any).__harness.calls);
    expect(calls.filter((c: any) => c.cmd === 'open_conference')).toEqual([
      expect.objectContaining({ args: { id: 69 } }),
    ]);
  });

  // Real Google descriptions are HTML. The join link sits inside an anchor's
  // `href`, and a scan that does not stop at the closing quote runs into the
  // link text and reports a URL that looks plausible and 404s
  // (`…pwd=x">Join`) — proven red against the code before this fix.
  test('a meeting link inside an html description becomes a Join button', async ({ page }) => {
    await page.goto(show('description-holds-an-html-zoom-link'));
    const conf = page.locator('.pop .conf');
    await expect(conf).toBeVisible();
    await expect(conf).toHaveAttribute('href', 'https://us02web.zoom.us/j/123456?pwd=x');
  });

  test('a meeting link in the location wins over a different one in the description', async ({ page }) => {
    await page.goto(show('location-and-description-both-hold-a-meeting-link'));
    const conf = page.locator('.pop .conf');
    await expect(conf).toBeVisible();
    await expect(conf).toHaveAttribute('href', 'https://meet.google.com/abc-defg-hij');
  });

  test('a map link in the location is not offered as a meeting', async ({ page }) => {
    await page.goto(show('location-holds-a-map-link'));
    // The popover rendered — otherwise the absence below proves nothing.
    await expect(page.locator('.pop')).toBeVisible();
    await expect(page.locator('.pop .conf')).toHaveCount(0);
    // It is still shown as a place; it just is not a meeting.
    await expect(page.locator('.pop .loc')).toBeVisible();
  });

  test('a generated calendar address is not shown as the organizer', async ({ page }) => {
    // Shared-calendar and room addresses name no person: neither added as an
    // organizer row when there are no guests nor prepended above a guest list.
    await page.goto(show('machine-organizer'));
    await expect(page.locator('.pop')).toBeVisible();
    await expect(page.locator('.organizer')).toHaveCount(0);
    await expect(page.locator('.guest')).toHaveCount(0);

    await page.goto(show('machine-organizer-with-guests'));
    await expect(page.locator('.guest')).toHaveCount(1);
    await expect(page.locator('.guest .who')).toHaveText('me@x.com (you)');
  });

  test('marks the organizer in the guest list, or prepends them without a response ring', async ({ page }) => {
    // Organizer not in the guest list (empty guest list): added as first row, no ring.
    await page.goto(show('human-organizer'));
    await expect(page.locator('.organizer')).toHaveCount(0);
    await expect(page.locator('.guest')).toHaveCount(1);
    await expect(page.locator('.guest .who')).toHaveText('plamen@excitel.com (organizer)');
    await expect(page.locator('.guest .mark')).toHaveCount(0);

    // Organizer not in a non-empty guest list: prepended first without a ring,
    // while invited guests keep their rings and the declined tally.
    await page.goto(show('organizer-outside-guests'));
    await expect(page.locator('.guest')).toHaveCount(3);
    await expect(page.locator('.guest').nth(0).locator('.who')).toHaveText('ana@x.com (organizer)');
    await expect(page.locator('.guest').nth(0).locator('.mark')).toHaveCount(0);
    await expect(page.locator('.guest').nth(1).locator('.who')).toHaveText('me@x.com (you)');
    await expect(page.locator('.guest').nth(1).locator('.mark')).toHaveCount(1);
    await expect(page.locator('.guest').nth(2).locator('.who')).toHaveText('petya@x.com');
    await expect(page.locator('.guest').nth(2).locator('.mark')).toHaveText('✕');
    await expect(page.locator('.tally')).toHaveText('The other guest declined');

    // Organizer already in the guest list: marked in place, keeps their ring.
    await page.goto(show('standup'));
    await expect(page.locator('.organizer')).toHaveCount(0);
    await expect(page.locator('.guest')).toHaveCount(3);
    await expect(page.locator('.guest').nth(0).locator('.who')).toHaveText('Ana (organizer)');
    await expect(page.locator('.guest').nth(0).locator('.mark')).toHaveText('✓');
    await expect(page.locator('.guest').nth(1).locator('.who')).toHaveText('me@x.com (you)');

    // Your own event with no guests: no guest list, not a list of just you.
    await page.goto(show('own-solo'));
    await expect(page.locator('.guest')).toHaveCount(0);

    // Organizer is also the signed-in user: '(you, organizer)'.
    await page.goto(show('own-one-on-one'));
    await expect(page.locator('.guest')).toHaveCount(2);
    await expect(page.locator('.guest').nth(0).locator('.who')).toHaveText('me@x.com (you, organizer)');
    await expect(page.locator('.guest').nth(1).locator('.who')).toHaveText('Teodor');
  });

  test('shows the guest list with each response', async ({ page }) => {
    await page.goto(show('standup'));
    await expect(page.locator('.guest')).toHaveCount(3);
    await expect(page.locator('.guest.accepted')).toHaveCount(1);
    await expect(page.locator('.guest.declined')).toHaveCount(1);
  });

  test('each guest carries a status glyph, and a different one per status', async ({ page }) => {
    // The whole point of the glyph is that "coming" and "hasn't replied" are
    // told apart at a glance. Asserting each mark's own character is what
    // catches a table that has gone uniform — a count of `.mark` would pass
    // even if every guest showed the same symbol.
    await page.goto(show('standup'));
    await expect(page.locator('.guest.accepted .mark')).toHaveText('✓');
    await expect(page.locator('.guest.declined .mark')).toHaveText('✕');
    // `?` means maybe, the letter Google and Outlook use for it; an
    // unanswered guest is the empty ring — nothing there, honestly. The ring
    // itself still renders (the count above includes this row), so empty text
    // is a statement, not a missing element.
    await expect(page.locator('.guest.needsAction .mark')).toHaveText('');
  });

  test('the status is said on hover, not only drawn', async ({ page }) => {
    // The glyphs are one keystroke tall and the tilde in particular was read
    // as "no idea what that is" (Omarchy, 2026-08-10). `.sr` serves screen
    // readers; `title` is the sighted reader's version of the same word.
    await page.goto(show('standup'));
    await expect(page.locator('.guest.accepted')).toHaveAttribute('title', 'accepted');
    await expect(page.locator('.guest.needsAction')).toHaveAttribute('title', 'no reply yet');
  });

  test('the status is announced, not only drawn', async ({ page }) => {
    // The ring is aria-hidden, so without the visually-hidden word a screen
    // reader would hear a name and nothing about whether they are coming.
    await page.goto(show('standup'));
    await expect(page.locator('.guest.accepted .sr')).toHaveText('accepted');
    await expect(page.locator('.guest.needsAction .sr')).toHaveText('no reply yet');
  });

  test('the panel claims to be modal and takes focus on open', async ({ page }) => {
    // The scrim already makes the grid behind unclickable. Without
    // `aria-modal` and the focus move, the tab order still begins wherever
    // the click left it — outside the panel, walking through a week of blocks
    // a mouse can no longer reach.
    //
    // Deliberately asserts where focus *starts*, not where Tab goes next:
    // WebKit only tabs to buttons and links when Full Keyboard Access is on,
    // so a Tab assertion here would be testing a browser preference. Focus
    // containment proper (wrapping Tab at the last control) is not
    // implemented — starting inside is what this covers.
    await page.goto(show('standup'));
    await expect(page.locator('.pop')).toHaveAttribute('aria-modal', 'true');
    await expect(page.locator('.pop')).toBeFocused();
  });

  // Reported from Plamen's calendar (2026-09-08): an organizer moved one
  // occurrence of a weekly meeting, and accepting it cost two clicks — Yes,
  // then "This one" — for a question with only one possible answer. The
  // invite tray's Rescheduled row had decided this for itself since August
  // (`respond_all`), so the same reschedule asked from the grid and did not
  // from the tray.
  test('a moved occurrence answers in one click, and its scope is this one', async ({ page }) => {
    await page.goto(show('moved-occurrence-answers-itself'));
    await page.getByRole('button', { name: 'Yes', exact: true }).click();

    // No scope question at all — not merely a preselected one.
    await expect(page.getByRole('button', { name: 'This one' })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'All of them' })).toHaveCount(0);
    await expect.poll(() => page.evaluate(() => (window as any).__lastRespondCall?.scope))
      .toBe('this');
  });

  // The other arm, and the reason the field is not just `!is_recurring`:
  // from a master both answers are real, so the question stays.
  test('a series master still asks which occurrences the answer covers', async ({ page }) => {
    await page.goto(show('series-master-asks-the-scope'));
    await page.getByRole('button', { name: 'Yes', exact: true }).click();

    await expect(page.getByRole('button', { name: 'This one' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'All of them' })).toBeVisible();
    expect(await page.evaluate(() => (window as any).__lastRespondCall ?? null)).toBeNull();

    await page.getByRole('button', { name: 'All of them' }).click();
    await expect.poll(() => page.evaluate(() => (window as any).__lastRespondCall?.scope))
      .toBe('all');
  });

  test('a recurring RSVP focuses its first scope and arrows before Enter accepts', async ({ page }) => {
    await page.goto(show('recurring'));
    await page.getByRole('button', { name: 'No', exact: true }).click();

    await expect(page.getByRole('button', { name: 'This one' })).toBeFocused();
    expect(await page.evaluate(() => (window as any).__lastRespondCall ?? null)).toBeNull();

    await page.keyboard.press('ArrowRight');
    await expect(page.getByRole('button', { name: 'All of them' })).toBeFocused();
    await page.keyboard.press('Enter');
    await expect.poll(() => page.evaluate(() => (window as any).__lastRespondCall?.scope))
      .toBe('all');
  });

  test('e edits and d deletes an event the user can change', async ({ page }) => {
    await page.goto(show('editable'));
    await expect(page.locator('.pop')).toBeFocused();

    await page.keyboard.press('e');
    expect(await page.evaluate(() => (window as any).__lastEdit)).toEqual({ edited: true });
    expect(await page.evaluate(() => (window as any).__lastDelete)).toBeNull();

    await page.keyboard.press('d');
    expect(await page.evaluate(() => (window as any).__lastDelete)).toEqual({ deleted: true });
  });

  test('edit and delete keys do nothing when the event is read-only', async ({ page }) => {
    await page.goto(show('standup'));
    await expect(page.locator('.pop')).toBeFocused();

    await page.keyboard.press('e');
    await page.keyboard.press('d');
    expect(await page.evaluate(() => (window as any).__lastEdit)).toBeNull();
    expect(await page.evaluate(() => (window as any).__lastDelete)).toBeNull();
  });

  /** Hide (2026-12-22): an invitation can be taken off OmaCal without
   *  answering it. Offered where Delete is not, too — `standup` is on a
   *  calendar the user cannot edit — since a hide writes nothing to the
   *  calendar. `i` does what the button does, once. */
  test('an invitation offers Hide, by button and by i, even where it cannot be deleted', async ({ page }) => {
    await page.goto(show('standup'));
    const own = page.locator('.own');
    await expect(own.getByRole('button', { name: 'Delete' })).toHaveCount(0);
    await own.getByRole('button', { name: 'Hide', exact: true }).click();
    expect(await page.evaluate(() => (window as any).__hides)).toBe(1);

    await page.goto(show('standup'));
    await expect(page.locator('.pop')).toBeFocused();
    await page.keyboard.press('i');
    expect(await page.evaluate(() => (window as any).__hides)).toBe(1);
  });

  /** Nobody to not answer: the user's own meeting they can delete, and one
   *  they are not on asked them nothing. Neither offers Hide, and `i` does
   *  nothing on either. */
  test('the user\'s own meeting and one they are not invited to offer no Hide', async ({ page }) => {
    for (const fixture of ['own-one-on-one', 'not-invited']) {
      await page.goto(show(fixture));
      await expect(page.locator('.pop')).toBeFocused();
      await expect(page.getByRole('button', { name: 'Hide', exact: true })).toHaveCount(0);
      await page.keyboard.press('i');
      expect(await page.evaluate(() => (window as any).__hides)).toBe(0);
    }
  });

  test('y, m and n answer Yes, Maybe and No', async ({ page }) => {
    for (const [key, response] of [
      ['y', 'accepted'],
      ['m', 'tentative'],
      ['n', 'declined'],
    ] as const) {
      await page.goto(show('standup'));
      await expect(page.locator('.pop')).toBeFocused();
      await page.keyboard.press(key);
      await expect.poll(() => page.evaluate(() => (window as any).__lastRespondCall?.response))
        .toBe(response);
    }
  });

  test('an RSVP key on a recurring event opens the existing scope choice', async ({ page }) => {
    await page.goto(show('recurring'));
    await expect(page.locator('.pop')).toBeFocused();

    await page.keyboard.press('n');
    await expect(page.locator('.scope')).toBeVisible();
    expect(await page.evaluate(() => (window as any).__lastRespondCall ?? null)).toBeNull();
  });

  test('RSVP keys do nothing when the event cannot be answered', async ({ page }) => {
    await page.goto(show('readonly'));
    await expect(page.locator('.pop')).toBeFocused();

    await page.keyboard.press('y');
    await page.keyboard.press('m');
    await page.keyboard.press('n');
    expect(await page.evaluate(() => (window as any).__lastRespondCall ?? null)).toBeNull();
  });

  test('Enter joins the meeting when the panel itself has focus', async ({ page }) => {
    await page.goto(show('location-holds-a-real-zoom-link'));
    await expect(page.locator('.pop')).toBeFocused();

    await page.keyboard.press('Enter');
    const calls = await page.evaluate(() => (window as any).__harness.calls);
    expect(calls.filter((c: any) => c.cmd === 'open_conference')).toEqual([
      expect.objectContaining({ args: { id: 64 } }),
    ]);
  });

  test('Enter keeps the focused control native instead of joining twice', async ({ page }) => {
    await page.goto(show('location-holds-a-real-zoom-link'));
    const join = page.getByRole('link', { name: 'Join video call' });
    await join.focus();

    await page.keyboard.press('Enter');
    const calls = await page.evaluate(() => (window as any).__harness.calls);
    expect(calls.filter((c: any) => c.cmd === 'open_conference')).toHaveLength(1);
  });

  test('Enter does nothing when the event has no meeting', async ({ page }) => {
    await page.goto(show('standup'));
    await expect(page.locator('.pop')).toBeFocused();

    await page.keyboard.press('Enter');
    const calls = await page.evaluate(() => (window as any).__harness.calls);
    expect(calls.filter((c: any) => c.cmd === 'open_conference')).toHaveLength(0);
  });

  test('clicking a detail field copies that field rather than the whole event', async ({ page }) => {
    await page.goto(show('standup'));
    await page.evaluate(() => {
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true,
        value: { writeText: async (value: string) => { (window as any).__fieldCopy = value; } },
      });
    });

    const title = page.getByRole('button', { name: 'Copy title' });
    const titleValue = await title.getAttribute('data-copy-value');
    await title.click();
    await expect.poll(() => page.evaluate(() => (window as any).__fieldCopy)).toBe(titleValue);
    await expect(page.locator('.pop .note')).toHaveText('Copied title');
    expect(await page.evaluate(() => (window as any).__lastCopy)).toBeNull();

    const guest = page.getByRole('button', { name: /Copy guest email for/ }).first();
    const guestValue = await guest.getAttribute('data-copy-value');
    await guest.click();
    await expect.poll(() => page.evaluate(() => (window as any).__fieldCopy)).toBe(guestValue);
    await expect(page.locator('.pop .note')).toHaveText('Copied guest email');
  });

  test('Ctrl+C copies the focused detail field and keeps text selection native', async ({ page }) => {
    await page.goto(show('human-organizer'));
    await page.evaluate(() => {
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true,
        value: { writeText: async (value: string) => { (window as any).__fieldCopy = value; } },
      });
    });

    const organizer = page.getByRole('button', { name: 'Copy organizer email' });
    await organizer.focus();
    await page.keyboard.press('Control+c');
    await expect.poll(() => page.evaluate(() => (window as any).__fieldCopy))
      .toBe('plamen@excitel.com');
    await expect(page.locator('.pop .note')).toHaveText('Copied organizer email');

    await page.evaluate(() => {
      (window as any).__fieldCopy = null;
      const text = document.querySelector('.guest .who')!.firstChild!;
      const range = document.createRange();
      range.selectNodeContents(text);
      const selection = document.getSelection()!;
      selection.removeAllRanges();
      selection.addRange(range);
    });
    await page.keyboard.press('Control+c');
    expect(await page.evaluate(() => (window as any).__fieldCopy)).toBeNull();
  });

  test('description copy preserves the original description value', async ({ page }) => {
    await page.goto(show('nasty-description'));
    await page.evaluate(() => {
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true,
        value: { writeText: async (value: string) => { (window as any).__fieldCopy = value; } },
      });
    });

    const copy = page.getByRole('button', { name: 'Copy description' });
    const original = await copy.getAttribute('data-copy-value');
    await copy.click();
    await expect.poll(() => page.evaluate(() => (window as any).__fieldCopy)).toBe(original);
    await expect(page.locator('.pop .note')).toHaveText('Copied description');
  });

  /** A click on the location opens it on a map when Settings says to, by the
   *  event's id (`open_conference`'s rule: the backend reads the location),
   *  and Ctrl+C on it still copies it. The popover asks once per click and
   *  never copies on the way. */
  test('a location click opens a map by the event id, and Ctrl+C still copies it', async ({ page }) => {
    await page.goto(show('location-room-in-description'));
    await page.evaluate(() => {
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true,
        value: { writeText: async (value: string) => { (window as any).__fieldCopy = value; } },
      });
    });
    const asked = () => page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'open_location').map((c: any) => c.args));

    for (const [i, choice] of (['map-window', 'map-app'] as const).entries()) {
      await page.evaluate((c) => (window as any).__setLocationClick(c), choice);
      const place = page.getByRole('button', { name: 'Open location on a map' });
      await expect(place).toHaveText('Room 4A');
      await place.click();
      await expect.poll(asked).toHaveLength(i + 1);
      expect((await asked())[i]).toEqual({ id: 63 });
    }
    expect(await page.evaluate(() => (window as any).__fieldCopy ?? null)).toBeNull();
    await expect(page.locator('.pop .note')).toHaveCount(0);

    await page.getByRole('button', { name: 'Open location on a map' }).focus();
    await page.keyboard.press('Control+c');
    await expect.poll(() => page.evaluate(() => (window as any).__fieldCopy)).toBe('Room 4A');
    await expect(page.locator('.pop .note')).toHaveText('Copied location');
    expect(await asked()).toHaveLength(2);
  });

  /** Copy is still a choice, and a location that is a link is a meeting's:
   *  both copy, as the click always did, and no map is asked. */
  test('set to copy, or with a link for a location, the click copies and asks no map', async ({ page }) => {
    for (const [fixture, choice, value] of [
      ['location-room-in-description', 'copy', 'Room 4A'],
      ['location-url-not-in-description', 'map-window', 'https://zoom.example/j/123?pwd=abc'],
    ] as const) {
      await page.goto(show(fixture));
      await page.evaluate((c) => {
        (window as any).__setLocationClick(c);
        Object.defineProperty(navigator, 'clipboard', {
          configurable: true,
          value: { writeText: async (v: string) => { (window as any).__fieldCopy = v; } },
        });
      }, choice);
      await expect(page.getByRole('button', { name: 'Open location on a map' })).toHaveCount(0);
      await page.getByRole('button', { name: 'Copy location' }).click();
      await expect.poll(() => page.evaluate(() => (window as any).__fieldCopy)).toBe(value);
      await expect(page.locator('.pop .note')).toHaveText('Copied location');
      expect(await page.evaluate(() =>
        (window as any).__harness.calls.filter((c: any) => c.cmd === 'open_location').length)).toBe(0);
    }
  });

  /** The backend's refusal reaches the panel in its own words, as an error,
   *  rather than a click that did nothing. */
  test('a map that would not open says so in the panel', async ({ page }) => {
    await page.goto(show('location-room-in-description'));
    await page.evaluate(() => {
      (window as any).__setLocationClick('map-window');
      (window as any).__harness.failNextOpenLocation('Could not open the map. Try again, or copy the location with Ctrl+C.');
    });
    await page.getByRole('button', { name: 'Open location on a map' }).click();
    const note = page.locator('.pop .note');
    await expect(note).toContainText('Could not open the map. Try again, or copy the location with Ctrl+C.');
    await expect(note).toHaveClass(/err/);
  });

  /** Right-click offers both, whatever the click does, and each item does
   *  what it says: the map by the event's id, the copy with its note. The
   *  menu goes once an item is chosen. */
  test('a right-click on a location offers both, and each does what it says', async ({ page }) => {
    await page.goto(show('location-room-in-description'));
    await page.evaluate(() => {
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true,
        value: { writeText: async (value: string) => { (window as any).__fieldCopy = value; } },
      });
    });
    const asked = () => page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'open_location').map((c: any) => c.args));
    const menu = page.getByRole('menu', { name: 'Location' });

    for (const choice of ['copy', 'map-window'] as const) {
      await page.evaluate((c) => (window as any).__setLocationClick(c), choice);
      await page.locator('.pop .loc button').click({ button: 'right' });
      await expect(menu.getByRole('menuitem')).toHaveText(['Open on a map', 'Copy location']);
      await expect(menu.getByRole('menuitem', { name: 'Open on a map' })).toBeFocused();
      await menu.getByRole('menuitem', { name: 'Open on a map' }).click();
      await expect(menu).toHaveCount(0);
    }
    await expect.poll(asked).toEqual([{ id: 63 }, { id: 63 }]);
    expect(await page.evaluate(() => (window as any).__fieldCopy ?? null)).toBeNull();

    await page.locator('.pop .loc button').click({ button: 'right' });
    await menu.getByRole('menuitem', { name: 'Copy location' }).click();
    await expect.poll(() => page.evaluate(() => (window as any).__fieldCopy)).toBe('Room 4A');
    await expect(page.locator('.pop .note')).toHaveText('Copied location');
    await expect(menu).toHaveCount(0);
    expect(await asked()).toHaveLength(2);
  });

  /** The keyboard reaches both items, and Escape, Tab or a press elsewhere
   *  closes the menu alone: the panel stays open under it, and Escape and Tab
   *  hand focus back to the location. A bare key in the menu is not the
   *  panel's shortcut. */
  test('the location menu answers the keyboard, and closing it leaves the panel open', async ({ page }) => {
    await page.goto(show('location-room-in-description'));
    await page.evaluate(() => (window as any).__setLocationClick('map-window'));
    const place = page.locator('.pop .loc button');
    const menu = page.getByRole('menu', { name: 'Location' });
    const item = (name: string) => menu.getByRole('menuitem', { name });

    await place.click({ button: 'right' });
    await page.keyboard.press('ArrowDown');
    await expect(item('Copy location')).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(item('Open on a map')).toBeFocused();
    await page.keyboard.press('ArrowUp');
    await expect(item('Copy location')).toBeFocused();
    await page.keyboard.press('Home');
    await expect(item('Open on a map')).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(menu).toHaveCount(0);
    await expect(page.locator('.pop')).toBeVisible();
    await expect(place).toBeFocused();

    await place.click({ button: 'right' });
    await page.keyboard.press('Tab');
    await expect(menu).toHaveCount(0);
    await expect(place).toBeFocused();

    await place.click({ button: 'right' });
    await page.locator('.pop h2').click();
    await expect(menu).toHaveCount(0);
    await expect(page.locator('.pop')).toBeVisible();

    // Focus somewhere else in the panel while the menu is open: Escape still
    // closes the menu alone.
    await place.click({ button: 'right' });
    await page.locator('.pop').focus();
    await page.keyboard.press('Escape');
    await expect(menu).toHaveCount(0);
    await expect(page.locator('.pop')).toBeVisible();
    expect(await page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'open_location').length)).toBe(0);
  });

  /** A link for a location is a meeting's: no map to open, so no menu. */
  test('a link for a location has no right-click menu', async ({ page }) => {
    await page.goto(show('location-url-not-in-description'));
    await page.evaluate(() => (window as any).__setLocationClick('map-window'));
    await page.locator('.pop .loc button').click({ button: 'right' });
    await expect(page.getByRole('menu', { name: 'Location' })).toHaveCount(0);
  });

  /** Kept inside the window: opened near the right and bottom edges, it
   *  flips left of the point and above it rather than running off. */
  test('the location menu stays inside the window near its edges', async ({ page }) => {
    await page.goto(show('location-room-in-description'));
    const place = page.locator('.pop .loc button');
    const box = (await place.boundingBox())!;
    const viewport = page.viewportSize()!;
    // The point is on the location, as a real right-click is; the window is
    // then made just big enough to hold that point.
    const x = box.x + box.width - 2, y = box.y + box.height - 2;
    await page.setViewportSize({ width: Math.ceil(x + 20), height: Math.ceil(y + 20) });
    await page.mouse.click(x, y, { button: 'right' });
    const menu = page.getByRole('menu', { name: 'Location' });
    await expect(menu).toBeVisible();
    const m = (await menu.boundingBox())!;
    const now = page.viewportSize()!;
    expect(m.x + m.width).toBeLessThanOrEqual(now.width);
    expect(m.y + m.height).toBeLessThanOrEqual(now.height);
    expect(m.x).toBeGreaterThanOrEqual(0);
    expect(m.y).toBeGreaterThanOrEqual(0);
    await page.setViewportSize(viewport);
  });

  /** Copy floated alone above the text's right edge, tiny, on a line of its
   *  own: "this COPY button is somehow not well placed" (Plamen, 2026-11-20).
   *  It now sits on a Notes heading's line, at the right, over the text. */
  test('the description has a Notes heading, with Copy on its line', async ({ page }) => {
    await page.goto(show('labelled-link-description'));
    const label = page.locator('.desc .desclabel');
    await expect(label).toHaveText('Notes');
    const copy = page.getByRole('button', { name: 'Copy description' });
    const text = page.locator('.desc p');
    const [l, c, t] = await Promise.all([label.boundingBox(), copy.boundingBox(), text.boundingBox()]);
    if (!l || !c || !t) throw new Error('not laid out');
    expect(Math.abs((l.y + l.height / 2) - (c.y + c.height / 2)), 'one line').toBeLessThan(3);
    expect(c.x, 'Copy after the heading').toBeGreaterThan(l.x + l.width);
    expect(c.y + c.height, 'above the text, not beside it').toBeLessThanOrEqual(t.y + 1);
    expect(t.y - (l.y + l.height), 'the text right under its heading, no empty line between').toBeLessThan(8);
    expect(Math.abs((c.x + c.width) - (t.x + t.width)), 'at the text column\'s right edge').toBeLessThan(6);
  });

  test('a description containing markup is shown as text', async ({ page }) => {
    await page.goto(show('nasty-description'));
    await expect(page.locator('.desc')).toContainText('<script>alert(1)</script>');
    await expect(page.locator('.desc script')).toHaveCount(0);
  });

  test('a link written with words keeps the words and the destination', async ({ page }) => {
    // Issue #19. The popover is where this is finally true or not: the
    // segment carries label and href separately, and the anchor renders the
    // first with the second behind it. Both halves asserted, because showing
    // the URL as the text would "fix" the link and lose the sentence.
    await page.goto(show('labelled-link-description'));
    const link = page.locator('.desc a');
    await expect(link).toHaveText('the pre-read');
    await expect(link).toHaveAttribute('href', 'https://docs.example.com/pre-read');
    // The paragraph, not `.desc` — that also holds the Copy button.
    await expect(page.locator('.desc p')).toHaveText('Please read the pre-read first.');
    // Copying a link copies where it goes, not what it is called.
    await expect(link).toHaveAttribute('data-copy-value', 'https://docs.example.com/pre-read');
  });

  /** A click on a description's link is opened by the backend, as Join is,
   *  never by the webview: the webview's own spawn hands the browser this
   *  process's AppImage environment (issue #1), and the backend is where a
   *  link is checked for being a web link at all. */
  test('a link in the description is opened by the backend', async ({ page }) => {
    await page.goto(show('labelled-link-description'));
    await page.locator('.desc a').click();
    const calls = await page.evaluate(() => (window as any).__harness.calls);
    expect(calls.filter((c: any) => c.cmd === 'open_link')).toEqual([
      expect.objectContaining({ args: { url: 'https://docs.example.com/pre-read' } }),
    ]);
  });

  test('a one-off event offers no scope choice', async ({ page }) => {
    await page.goto(show('standup'));
    await expect(page.locator('.rsvp')).toBeVisible();
    await expect(page.locator('.scope')).toHaveCount(0);
  });

  test('a location that only repeats the description’s URL is said once', async ({ page }) => {
    await page.goto(show('location-echoes-description'));
    await expect(page.locator('.desc a')).toHaveText('https://zoom.example/j/123?pwd=abc');
    await expect(page.locator('.loc')).toHaveCount(0);
  });

  test('a URL the description lacks still shows, and so does a room', async ({ page }) => {
    // The two controls, or the suppression above is satisfiable by never
    // rendering a location at all.
    await page.goto(show('location-url-not-in-description'));
    await expect(page.locator('.loc')).toHaveText('https://zoom.example/j/123?pwd=abc');

    await page.goto(show('location-room-in-description'));
    await expect(page.locator('.loc')).toHaveText('Room 4A');
  });

  test('a recurring event says its cadence, and asks nothing at rest', async ({ page }) => {
    // The scope question is only relevant once the user touches something
    // (2026-08-11, by request); a reader gets the fact that matters instead.
    await page.goto(show('recurring'));
    await expect(page.locator('.cadence')).toHaveText('Repeats daily');
    await expect(page.locator('.scope')).toHaveCount(0);
  });

  test('a fortnightly series says every 2 weeks, not weekly', async ({ page }) => {
    // Since #181 the backend answers `weekly` with an interval of 2 for this
    // rule, and the preset's word alone — "Repeats weekly" — would tell the
    // reader the meeting is twice as often as it is.
    await page.goto(show('fortnightly'));
    await expect(page.locator('.cadence')).toHaveText('Every 2 weeks on Tuesday and Thursday');
  });

  test('the scope is asked when a response is chosen, and Cancel withdraws it', async ({ page }) => {
    await page.goto(show('recurring'));
    await page.getByRole('button', { name: 'No' }).click();
    await expect(page.locator('.scope')).toBeVisible();
    // Nothing sent yet: the question is open, not answered by default.
    expect(await page.evaluate(() => (window as any).__lastRespondCall ?? null)).toBeNull();
    await page.getByRole('button', { name: 'Cancel' }).click();
    await expect(page.locator('.scope')).toHaveCount(0);
    expect(await page.evaluate(() => (window as any).__lastRespondCall ?? null)).toBeNull();
  });

  test('a read-only calendar offers no rsvp at all', async ({ page }) => {
    await page.goto(show('readonly'));
    await expect(page.locator('.guest')).toHaveCount(3);
    await expect(page.locator('.rsvp')).toHaveCount(0);
  });

  test('a failed response rolls the choice back and says why', async ({ page }) => {
    await page.goto(show('respond-fails'));
    await page.getByRole('button', { name: 'No' }).click();
    await expect(page.locator('.note.err')).toBeVisible();
    await expect(page.getByRole('button', { name: 'No' })).not.toHaveClass(/chosen/);
  });

  test('responding to a later occurrence sends that occurrence, not the series start', async ({ page }) => {
    // The trap named in the Interfaces block: `detail.start_ms` is the series
    // DTSTART for a master row, and passing it silently patches occurrence #0
    // for everyone. Assert the fourth argument is the clicked block's own start.
    await page.goto(show('recurring-fourth-occurrence'));
    await page.getByRole('button', { name: 'No' }).click();
    await page.getByRole('button', { name: 'This one' }).click();
    const call = await page.evaluate(() => (window as any).__lastRespondCall);
    expect(call.occurrenceStartMs).toBe(1786600800000); // Thu 13 Aug, the clicked block
    expect(call.occurrenceStartMs).not.toBe(1786341600000); // Mon 10 Aug, the series start
    expect(call.scope).toBe('this');
  });

  test('choosing "All of them" sends that scope, not the default', async ({ page }) => {
    await page.goto(show('recurring-fourth-occurrence'));
    await page.getByRole('button', { name: 'No' }).click();
    await page.getByRole('button', { name: 'All of them' }).click();
    const call = await page.evaluate(() => (window as any).__lastRespondCall);
    expect(call.scope).toBe('all');
  });

  test('a successful response shows immediately, without waiting for a sync', async ({ page }) => {
    // The backend deliberately returns the master's unchanged detail after a
    // "this one" RSVP, so nothing moves on screen unless the UI reflects the
    // choice itself. Five minutes of a dead button reads as a failure.
    await page.goto(show('recurring-fourth-occurrence'));
    await page.getByRole('button', { name: 'No' }).click();
    await page.getByRole('button', { name: 'This one' }).click();
    await expect(page.getByRole('button', { name: 'No' })).toHaveClass(/chosen/);
  });

  test('a successful non-recurring response also updates the guest list, not just the buttons', async ({ page }) => {
    // Unlike the bare-master "this one" case above, the backend really does
    // write back here (every non-recurring event, and `scope: 'all'`) — the
    // guest list's own "you" row must catch up too, or the buttons would say
    // "No" while the row right below them still reads needsAction.
    await page.goto(show('writes-back'));
    await page.getByRole('button', { name: 'No' }).click();
    await expect(page.locator('.guest')).toHaveClass(/declined/);
  });

  // Reported from Plamen's calendar (2026-10-26): he answered No to his own
  // 1:1 and Teodor still expected it. Google mails a guest's No to the
  // organizer; an organizer's own No goes nowhere, and the meeting stays on
  // everyone else's calendar. So on your own meeting, No asks first.
  test.describe('No on your own meeting', () => {
    const lastRespond = (page: import('@playwright/test').Page) =>
      page.evaluate(() => (window as any).__lastRespondCall ?? null);
    const lastDelete = (page: import('@playwright/test').Page) =>
      page.evaluate(() => (window as any).__lastDelete ?? null);

    test('asks first, says who is not told, and sends nothing yet', async ({ page }) => {
      await page.goto(show('own-one-on-one'));
      await page.getByRole('button', { name: 'No', exact: true }).click();
      const ask = page.getByTestId('own-decline');
      await expect(ask).toContainText('You organise this');
      await expect(ask).toContainText('Teodor isn’t told');
      expect(await lastRespond(page)).toBeNull();
      // One other person: calling it off is what No almost always means.
      await expect(page.getByRole('button', { name: 'Cancel the meeting' })).toBeFocused();
    });

    test('"Cancel the meeting" hands over to the delete confirmation and answers nothing', async ({ page }) => {
      await page.goto(show('own-one-on-one'));
      await page.getByRole('button', { name: 'No', exact: true }).click();
      await page.getByRole('button', { name: 'Cancel the meeting' }).click();
      expect(await lastDelete(page)).toEqual({ deleted: true });
      expect(await lastRespond(page)).toBeNull();
      await expect(page.getByTestId('own-decline')).toHaveCount(0);
    });

    test('"Just mark me out" answers No as before', async ({ page }) => {
      await page.goto(show('own-one-on-one'));
      await page.getByRole('button', { name: 'No', exact: true }).click();
      await page.getByRole('button', { name: 'Just mark me out' }).click();
      const call = await lastRespond(page);
      expect(call.response).toBe('declined');
      expect(call.scope).toBe('this');
      expect(await lastDelete(page)).toBeNull();
      await expect(page.getByRole('button', { name: 'No', exact: true })).toHaveClass(/chosen/);
    });

    test('the close button withdraws the question and changes nothing', async ({ page }) => {
      await page.goto(show('own-one-on-one'));
      await page.getByRole('button', { name: 'No', exact: true }).click();
      await page.getByRole('button', { name: 'Keep my answer' }).click();
      await expect(page.getByTestId('own-decline')).toHaveCount(0);
      expect(await lastRespond(page)).toBeNull();
      expect(await lastDelete(page)).toBeNull();
      await expect(page.getByRole('button', { name: 'No', exact: true })).not.toHaveClass(/chosen/);
    });

    test('a team meeting counts the people still expecting it, and marking out comes first', async ({ page }) => {
      await page.goto(show('own-weekly-team'));
      await page.getByRole('button', { name: 'No', exact: true }).click();
      await expect(page.getByTestId('own-decline')).toContainText('your 3 guests aren’t told');
      await expect(page.getByRole('button', { name: 'Just mark me out' })).toBeFocused();
      // Marking out of a series still asks which occurrences, as any answer does.
      await page.getByRole('button', { name: 'Just mark me out' }).click();
      expect(await lastRespond(page)).toBeNull();
      await page.getByRole('button', { name: 'This one' }).click();
      const call = await lastRespond(page);
      expect(call.response).toBe('declined');
      expect(call.scope).toBe('this');
    });

    test('Yes and Maybe answer straight away, since nobody is left waiting', async ({ page }) => {
      await page.goto(show('own-one-on-one'));
      await page.getByRole('button', { name: 'Maybe', exact: true }).click();
      await expect(page.getByTestId('own-decline')).toHaveCount(0);
      expect((await lastRespond(page)).response).toBe('tentative');
    });

    for (const fixture of ['own-caldav-meeting', 'own-meeting-with-a-room']) {
      test(`No answers straight away when nobody would be left out: ${fixture}`, async ({ page }) => {
        await page.goto(show(fixture));
        await page.getByRole('button', { name: 'No', exact: true }).click();
        await expect(page.getByTestId('own-decline')).toHaveCount(0);
        expect((await lastRespond(page)).response).toBe('declined');
      });
    }
  });

  test('escape closes it even when focus has fallen to the body', async ({ page }) => {
    // Plan 1c shipped this bug once: a keydown handler on the panel misses
    // Escape entirely once a disabled control drops focus to <body>, and a
    // test that only presses Escape with the trigger focused cannot see it.
    await page.goto(show('standup'));
    await expect(page.locator('.pop')).toBeVisible();
    await page.evaluate(() => (document.activeElement as HTMLElement)?.blur());
    expect(await page.evaluate(() => document.activeElement?.tagName)).toBe('BODY');
    await page.keyboard.press('Escape');
    await expect(page.locator('.pop')).toHaveCount(0);
  });

  // Task 10. A pair, deliberately: `detail()`'s own default is
  // `can_edit: false`, so the "shown" half fails until its fixture opts in
  // explicitly, and the "hidden" half is the one that could pass vacuously —
  // which is the safe way round, since an absent control ships nothing to
  // somebody who may not use it. Together they discriminate both ways.
  test('an event the user can write to offers Edit and Delete', async ({ page }) => {
    await page.goto(show('editable'));
    await expect(page.getByRole('button', { name: 'Edit' })).toHaveCount(1);
    await expect(page.getByRole('button', { name: 'Delete' })).toHaveCount(1);
  });

  test('an event the user cannot write to offers neither', async ({ page }) => {
    // Offering either on a calendar this account only reads would produce a
    // Save — or a Delete confirmation with no undo behind it — that
    // `update_impl`'s own writability check could only refuse, after the user
    // had already decided to go through with it.
    await page.goto(show('standup'));
    await expect(page.locator('.pop')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Edit' })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Delete' })).toHaveCount(0);
  });

  test('clicking a guest list does not close it', async ({ page }) => {
    // The scrim must sit behind the panel, not over it.
    await page.goto(show('standup'));
    await page.locator('.guest').first().click();
    await expect(page.locator('.pop')).toBeVisible();
  });

  // Task 6's sweep. The `when` line rendered `detail.start_ms` through
  // `toLocaleDateString`/`toLocaleTimeString` in the browser's zone, and no
  // spec asserted on it at all — five plans, and the two fixtures below are
  // the first that could ever have caught it, because every other one here
  // has `occurrenceStartMs === detail.start_ms`.
  //
  // For a series `detail.start_ms` is the **master's** DTSTART. The block on
  // the grid beside this panel is drawn from the occurrence's own `start_ms`,
  // so the two disagreeing puts a popover on screen contradicting the thing it
  // was opened from.
  test('a later occurrence shows its own day and clock, not the master’s', async ({ page }) => {
    await page.goto(show('recurring-across-a-fall-back'));

    // The fixture's own premise, asserted rather than described: seven days
    // and **one hour** apart, because Sofia's clocks go back between them. A
    // fixture that stopped straddling would still separate the two dates but
    // could no longer separate the two clocks, and half of this spec would
    // pass vacuously.
    const gapHours = await page.evaluate(() => {
      const f = (window as any).__fixtureProps;
      return (f.occurrenceStartMs - f.detail.start_ms) / 3_600_000;
    });
    expect(gapHours).toBe(169);

    const when = page.locator('.when');
    await expect(when).toContainText('Mon, Oct 26');
    await expect(when).toContainText('07:00');
    await expect(when).toContainText('07:30');
    // The master's own day and clock, which is what this used to show.
    await expect(when).not.toContainText('Oct 19');
    await expect(when).not.toContainText('06:00');
  });
});

// The all-day arm of the same line, in a browser **west** of UTC.
//
// Three separate ways to get this wrong, and the zone above is what makes the
// third visible: an all-day day rebuilt from a `yyyy-mm-dd` through `Date.UTC`
// and then formatted without `timeZone: 'UTC'` is put straight back through the
// browser's zone, which east of the reader is the previous day. From the
// project's default UTC browser that mistake is invisible.
test.describe('EventPopover on an all-day series east of the browser', () => {
  test.use({ timezoneId: 'America/New_York' });

  test('shows the clicked day, in the calendar’s zone, not a reading of an instant', async ({ page }) => {
    await page.goto('/tests/harness/index.html?c=EventPopover&f=all-day-series-east-of-the-browser');

    // Both premises, in the page so they are read in the browser's own zone.
    // Unless this browser reads the stored instants as *different* days from
    // the ones the calendar keeps them on, every assertion below is satisfied
    // by the fixture rather than by the component.
    const premise = await page.evaluate(() => {
      const f = (window as any).__fixtureProps;
      const day = (ms: number) =>
        new Date(ms).toLocaleDateString([], { weekday: 'short', month: 'short', day: 'numeric' });
      return {
        browserReadsRow: day(f.detail.start_ms),
        browserReadsOccurrence: day(f.occurrenceStartMs),
        rowDate: f.detail.start_date,
        shiftDays: (f.occurrenceStartMs - f.detail.start_ms) / 86_400_000,
      };
    });
    // The calendar keeps the master on the 10th; this browser reads that same
    // instant as the 9th, and the clicked chip's as the 12th. The right answer
    // — the 13th — is a date neither reading produces.
    expect(premise.rowDate).toBe('2026-08-10');
    expect(premise.browserReadsRow).toBe('Sun, Aug 9');
    expect(premise.browserReadsOccurrence).toBe('Wed, Aug 12');
    expect(premise.shiftDays).toBe(3);

    await expect(page.locator('.when')).toHaveText('Thu, Aug 13');
  });

  test('an all-day event shows no clock at all', async ({ page }) => {
    // The `{#if !detail.is_all_day}` guard, which is the reason the times may
    // be read off instants on the other arm without this one having to care.
    await page.goto('/tests/harness/index.html?c=EventPopover&f=all-day-series-east-of-the-browser');
    await expect(page.locator('.when')).not.toContainText(':');
  });
});

/** A multi-day event says where it starts, where it ends and how long it is:
 *  the line showed the first day alone (Plamen, 2026-11-20). Every view opens
 *  this one popover, so this is the fix for Week, Month and both Year views. */
test.describe('EventPopover: an event of more than one day', () => {
  test.use({ timezoneId: 'UTC' });
  const open = (f: string) => `/tests/harness/index.html?c=EventPopover&f=${f}`;

  test('a trip names its first and last day and counts them', async ({ page }) => {
    await page.goto(open('all-day-trip'));
    await expect(page.locator('.when')).toHaveText('Tue, Nov 24 – Sat, Dec 12 · 19 days');
  });

  test('across New Year both ends carry their year', async ({ page }) => {
    await page.goto(open('all-day-over-new-year'));
    await expect(page.locator('.when')).toHaveText('Wed, Dec 30, 2026 – Sat, Jan 2, 2027 · 4 days');
  });

  test('an occurrence of a series shows its own range', async ({ page }) => {
    await page.goto(open('all-day-series-of-three-days'));
    await expect(page.locator('.when')).toHaveText('Sat, Jul 10 – Mon, Jul 12 · 3 days');
  });

  test('a one-day all-day event is still just its day', async ({ page }) => {
    await page.goto(open('all-day-series-east-of-the-browser'));
    await expect(page.locator('.when')).toHaveText('Thu, Aug 13');
  });

  test('a timed event that lands the next day names both days', async ({ page }) => {
    await page.goto(open('timed-overnight'));
    await expect(page.locator('.when')).toHaveText('Mon, Nov 9 22:00 – Tue, Nov 10 06:00');
  });

  test('a timed event ending at midnight stays one evening', async ({ page }) => {
    await page.goto(open('timed-to-midnight'));
    await expect(page.locator('.when')).toHaveText('Mon, Nov 9 · 22:00–00:00');
  });

  test('the date line copies as it reads', async ({ page }) => {
    await page.goto(open('all-day-trip'));
    await expect(page.getByRole('button', { name: 'Copy date and time' }))
      .toHaveAttribute('data-copy-value', 'Tue, Nov 24 – Sat, Dec 12 · 19 days');
  });
});

test.describe('MonthGrid', () => {
  const show = (f: string) => `/tests/harness/index.html?c=MonthGrid&f=${f}`;

  // `MonthGrid` computes `todayStart` from `new Date()` while every fixture
  // here is a fixed August 2026, so the clock is frozen ahead of *every*
  // navigation in this block, not only the today-highlight spec below. Two
  // separate reasons, and only the first is about the new spec: an unfrozen
  // clock leaves the highlight untestable, and it also leaves the rest of the
  // block quietly reading wall-clock time in a suite that otherwise controls
  // it. Same mechanism as `App`'s own `beforeEach` and `YearGrid`'s
  // `YEAR_2026_NOW`; it has to run before `page.goto`, since the component
  // reads the clock once, at mount.
  test.beforeEach(async ({ page }) => {
    await page.clock.setFixedTime(MONTH_2026_NOW);
  });

  test('renders six rows of seven, with out-of-month days dimmed', async ({ page }) => {
    await page.goto(show('august'));
    await expect(page.locator('.mrow')).toHaveCount(6);
    await expect(page.locator('.mcell')).toHaveCount(42);
    await expect(page.locator('.mcell.out')).toHaveCount(11); // 5 leading + 6 trailing
  });

  test('exactly one cell is today, and it is the day the clock is on', async ({ page }) => {
    // Both halves of the claim, because either alone is satisfied by a real
    // defect. `toHaveCount(1)` on `.mcell.today` says nothing about *which*
    // cell; asserting the 10th carries the class passes just as happily while
    // the 9th carries it too — turning the `===` into a `<=` highlights every
    // day up to today and would still find the 10th among them. So the whole
    // 42-cell vector is compared at once, the way the ribbon's weekend-stripe
    // spec compares all 28 of its columns rather than sampling one.
    await page.goto(show('august'));
    const cells = page.locator('.mcell');
    // Retried, so it also establishes that the component actually mounted —
    // and it is what makes the fixed loop bound below cover every cell there
    // is, rather than the first 42 of however many exist.
    await expect(cells).toHaveCount(42);

    const flagged: number[] = [];
    for (let i = 0; i < 42; i++) {
      if ((await cells.nth(i).getAttribute('class'))?.includes('today')) flagged.push(i);
    }
    // Row 2, column 0 — Mon 10 Aug 2026, the day `MONTH_2026_NOW` is 14:00 on.
    expect(flagged).toEqual([14]);
    // Not implied by the vector above, and not a restatement of it: that one
    // says which *cell* carries the class, this one says that cell is the one
    // showing the 10th. They read different things — a class attribute and a
    // rendered date — so a day number computed one day out leaves the vector
    // untouched and fails here alone.
    await expect(cells.nth(14).locator('.num')).toHaveText('10');
  });

  /** Today's number is on the accent's badge, as Week's header and Year's
   *  grid draw it. Accent ink was all Month had beyond `--today-tint`, a
   *  neutral that is faint on purpose (reported 2026-12-19, on Omarchy's Nord:
   *  the cell 1.09:1 against its neighbour, the number 4.27:1 on it). So the
   *  badge has to stand apart from its cell (3:1, the bar WCAG sets a control's
   *  shape), carry a number that reads (4.5:1), and do it without moving
   *  anything: its line keeps the height of every other day's, and it stays
   *  inside the cell that clips it. The cell itself takes the tint twice: at
   *  least 1.10:1 against the next cell, which one coat misses in every theme
   *  that leaves the fill to the app, while a theme that names its own fill
   *  (Daylight's two) gets that fill and no other. All of that in a month's
   *  own cell and in a neighbouring month's spill-over row, which `.out` dims,
   *  and in every theme. Nord is not a built-in, so it is stated as
   *  `theme::parse_colors` makes it from Omarchy's `colors.toml`. */
  test("today's number is on a badge, its cell tinted twice, in every theme, moving nothing", async ({ page }) => {
    const days = [
      { label: 'in its month', now: MONTH_2026_NOW, num: '10' },
      // Wed 2 Sep, 23 days on: the grid's last row, after the 31st.
      { label: 'in the spill-over row', now: MONTH_2026_NOW + 23 * 86_400_000, num: '2' },
    ];
    for (const day of days) {
      await page.clock.setFixedTime(day.now);
      await page.goto(show('august'));
      await expect(page.locator('.mcell')).toHaveCount(42);
      const today = page.locator('.mcell.today');
      await expect(today).toHaveCount(1);
      await expect(today.locator('.num')).toHaveText(day.num);
      // The spill-over case is only that if the cell is dimmed as one.
      expect(await today.evaluate((el) => el.classList.contains('out')), day.label).toBe(day.num === '2');
      // The harness paints the page in its fallback's background, once; the
      // app paints it in the theme's, which is what a light theme's cells sit on.
      await page.evaluate(() => { document.body.style.background = 'var(--bg)'; });

      // The theme picker's palettes, as the backend's `appearance_previews`
      // sends them; a component mounted alone has no Tauri to ask.
      const themes = [
        { appearance: 'nord', palette: { bg: '#2e3440', surface: '#353b47', text: '#d8dee9',
                                         muted: '#adb5c4', accent: '#81a1c1', is_dark: true } },
        ...STUB_PREVIEWS.map(([appearance, palette]) => ({ appearance, palette })),
      ];
      // A list that came back empty would pass the loop without looking.
      expect(themes.length).toBeGreaterThan(8);
      for (const { appearance, palette } of themes) {
        await page.evaluate((p) => (window as any).__setPalette(p), palette);
        const got = await today.evaluate((cell) => {
          // Bytes and an alpha, from either form an engine computes a colour
          // in: `rgb()`/`rgba()`, or `color(srgb r g b / a)`.
          const parse = (css: string) => {
            const n = (css.match(/[\d.]+/g) ?? []).map(Number);
            const scale = css.startsWith('color(') ? 255 : 1;
            return [n[0] * scale, n[1] * scale, n[2] * scale, n[3] ?? 1];
          };
          const over = (fg: number[], bg: number[]) =>
            [...[0, 1, 2].map((i) => fg[i] * fg[3] + bg[i] * (1 - fg[3])), 1];
          const lum = (c: number[]) => {
            const [r, g, b] = c.slice(0, 3).map((v) => { v /= 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; });
            return 0.2126 * r + 0.7152 * g + 0.0722 * b;
          };
          const ratio = (a: number[], b: number[]) => {
            const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x);
            return (hi + 0.05) / (lo + 0.05);
          };
          // A one-colour gradient, the way a stylesheet lays a second coat
          // (`background` takes one colour); anything else is not a fill
          // this can stand for, and says so.
          const flat = (layer: string) => {
            const stops = layer.match(/(?:rgba?|color)\([^)]*\)/g) ?? [];
            const [first] = stops;
            if (!layer.includes('gradient(') || first === undefined || stops.some((s) => s !== first)) {
              throw new Error(`not a flat layer: ${layer}`);
            }
            return first;
          };
          // The fills from the page down to `el`, each through its own alpha:
          // an element's colour, then its image layers, the bottom one first.
          // A layer with no image computes as `none` (`A, <colour>` is two
          // layers, the colour's imageless), and paints nothing of its own.
          const ground = (el: Element) => {
            const chain: Element[] = [];
            for (let e: Element | null = el; e; e = e.parentElement) chain.unshift(e);
            return chain.reduce((g, e) => {
              const s = getComputedStyle(e);
              const layers = s.backgroundImage.split(/,\s*(?=none\b|url\(|[a-z-]*gradient\()/)
                .filter((l) => l !== 'none').reverse().map(flat);
              return [s.backgroundColor, ...layers].reduce((acc, c) => over(parse(c), acc), g);
            }, [0, 0, 0, 1]);
          };
          // What the screen shows of `el`'s own fill and ink: each through
          // `el`'s opacity, over what lies under it.
          const num = cell.querySelector('.num')!;
          const style = getComputedStyle(num);
          const under = ground(cell);
          const fill = parse(style.backgroundColor);
          fill[3] *= Number(style.opacity);
          const badge = over(fill, under);
          const ink = parse(style.color);
          ink[3] *= Number(style.opacity);

          const plain = [...document.querySelectorAll('.mcell:not(.today) .num')][0];
          const box = num.getBoundingClientRect();
          const line = box.height + parseFloat(style.marginTop) + parseFloat(style.marginBottom);
          const c = cell.getBoundingClientRect();
          const coats = getComputedStyle(cell);
          return {
            cell: ratio(under, ground(plain.closest('.mcell')!)),
            cellBytes: under.slice(0, 3).map(Math.round),
            coats: `${coats.backgroundImage} over ${coats.backgroundColor}`,
            badge: ratio(badge, under), number: ratio(over(ink, badge), badge),
            drawn: `${style.color} on ${style.backgroundColor} at ${style.opacity}`,
            line, plainLine: plain.getBoundingClientRect().height,
            inside: box.left >= c.left && box.top >= c.top && box.right <= c.right && box.bottom <= c.bottom,
          };
        });
        const own = 'style' in palette ? palette.style?.today : undefined;
        const coated = `${appearance}, ${day.label}: ${got.coats}`;
        if (own) {
          const bytes = [1, 3, 5].map((i) => parseInt(own.slice(i, i + 2), 16));
          expect(got.cellBytes, `${coated}: today's cell in the fill the theme names`).toEqual(bytes);
        } else {
          expect(got.cell, `${coated}: today's cell against the next one`).toBeGreaterThanOrEqual(1.1);
        }
        const at = `${appearance}, ${day.label}: ${got.drawn}`;
        expect(got.badge, `${at}: the badge against its cell`).toBeGreaterThanOrEqual(3);
        expect(got.number, `${at}: the number on its badge`).toBeGreaterThanOrEqual(4.5);
        expect(got.line, `${at}: the height of the number's line`).toBeCloseTo(got.plainLine, 1);
        expect(got.inside, `${at}: the badge inside its cell`).toBe(true);
      }
    }
  });

  test('a multi-day event is one bar, not one chip per day', async ({ page }) => {
    await page.goto(show('august'));
    await expect(page.locator('.bar', { hasText: 'Berlin trip' })).toHaveCount(1);
  });

  test('two co-existing bars in one row each keep their own title', async ({ page }) => {
    // `august` never packs more than one bar per row, so `idx` and `lane`
    // never diverge there — a `bar_events[lane.idx]` / `bar_events[lane.lane]`
    // mix-up would still pass every other spec in this file.
    await page.goto(show('two-bars'));
    const bars = page.locator('.bar');
    await expect(bars).toHaveCount(2);
    await expect(bars.nth(0)).toContainText('Berlin trip');
    await expect(bars.nth(1)).toContainText('Team offsite');
  });

  test('a timed event shows a dot and a title, and no time', async ({ page }) => {
    // Spec §2: a time prefix costs about a third of a narrow cell.
    await page.goto(show('august'));
    const line = page.locator('.mcell .timed').first();
    await expect(line).toContainText('Standup');
    await expect(line).not.toContainText(':');
  });

  test('+N more asks the parent for that day', async ({ page }) => {
    await page.goto(show('busy-day'));
    await page.locator('.more').first().click();
    const picked = await page.evaluate(() => (window as any).__lastDayPick);
    expect(picked).toBe(1786320000000); // Mon 10 Aug 2026 00:00 UTC, the busy cell's own start
  });

  test('clicking the day number asks the parent for that day too', async ({ page }) => {
    await page.goto(show('august'));
    await page.locator('.mcell .num').nth(14).click();
    expect(await page.evaluate(() => (window as any).__lastDayPick)).toBeTruthy();
  });

  // Task 10. Both halves in one spec, because the risk is precisely that they
  // become the same click: the empty-space target covers the whole cell, and
  // the day number keeps its own click only by sitting above it. Invert the
  // `z-index` pair in `MonthGrid`'s styles and the second half fails — the
  // target swallows the number.
  test('empty cell space asks for a new event on that day, and the day number still does not', async ({ page }) => {
    // The grid's first cell, Mon 27 Jul, which carries nothing but its own
    // number — so a click on the middle of it is genuinely empty space and
    // nothing else could have answered.
    await page.goto(show('august'));
    const cell = page.locator('.mcell').first();

    await cell.locator('.newhere').click();
    expect(await page.evaluate(() => (window as any).__lastCreate)).toMatchObject({
      startMs: Date.UTC(2026, 6, 27),
    });
    expect(await page.evaluate(() => (window as any).__lastDayPick)).toBeFalsy();

    await cell.locator('.num').click();
    expect(await page.evaluate(() => (window as any).__lastDayPick)).toBe(Date.UTC(2026, 6, 27));
  });

  test('clicking an event opens the popover, not the day', async ({ page }) => {
    await page.goto(show('august'));
    await page.locator('.mcell .timed').first().click();
    expect(await page.evaluate(() => (window as any).__lastOpen)).toBeTruthy();
    expect(await page.evaluate(() => (window as any).__lastDayPick)).toBeFalsy();
  });

  test('a timed line keeps a real, readable height', async ({ page }) => {
    // The cell's reading budget and the line's non-shrinking flex basis are
    // separate guards. Healthy is ~10px; 4px sits with margin on both sides
    // of the old near-zero collapse without pinning to an engine's exact
    // font metrics.
    await page.goto(show('busy-day'));
    const line = page.locator('.mcell .timed').first();
    expect((await line.boundingBox())!.height).toBeGreaterThan(4);
  });

  test('a short month scrolls before timed lines collapse', async ({ page }) => {
    await page.goto(show('busy-day'));
    await page.locator('#app').evaluate((app) => {
      app.style.height = '320px';
    });

    const grid = page.locator('.grid');
    await expect.poll(() => grid.evaluate((el) => el.scrollHeight > el.clientHeight)).toBe(true);

    const line = page.locator('.mcell .timed').first();
    expect((await line.boundingBox())!.height).toBeGreaterThan(10);
  });

  test('the cell overflow label stays compact', async ({ page }) => {
    await page.goto(show('busy-day'));
    const more = page.locator('button.more');
    await expect(more).toHaveText('+1 more');
    expect(await more.evaluate((el) => getComputedStyle(el).fontSize)).toBe('10px');
  });
});

test.describe('YearGrid', () => {
  const show = (f: string) => `/tests/harness/index.html?c=YearGrid&f=${f}`;

  // Lifted out of the today-highlight spec below, which used to be the only
  // one here that froze the clock — the other four still read the run date
  // through `YearGrid`'s own `todayStart`. Nothing they assert can observe it
  // today (the `today` class is independent of `dotted` and `unsynced`, and
  // this block takes no screenshots), so this changes no result; it removes a
  // wall-clock read from four more spec paths, which is the same thing being
  // done for `MonthGrid` above.
  test.beforeEach(async ({ page }) => {
    await page.clock.setFixedTime(YEAR_2026_NOW);
  });

  test('renders twelve months', async ({ page }) => {
    await page.goto(show('y2026'));
    await expect(page.locator('.ymonth')).toHaveCount(12);
  });

  test('a day with an all-day event gets a dot', async ({ page }) => {
    await page.goto(show('y2026'));
    await expect(page.locator('.yday.dotted')).toHaveCount(1);
  });

  test('today is a filled disc, on the right day and no other', async ({ page }) => {
    // `YearGrid` reads the real wall clock; `y2026` is a fixed calendar year,
    // so the clock must be frozen to an instant inside it — same pattern as
    // `FIXED_NOW` for the Header specs above — or this becomes a permanent
    // failure the moment the real date rolls past 2026. That freeze is the
    // `beforeEach` at the top of this block.
    //
    // This was `expect('.yday.today').toHaveCount(1)`, which pinned *how many*
    // discs and not *which day*: shift the highlight a day and the count is
    // still exactly 1, so the spec passed while the grid marked the wrong
    // date. The month-by-month vector below pins both at once — the same
    // treatment `MonthGrid`'s today spec gets, in the shape this grid has.
    //
    // Read per month rather than as one flat 365-long list because that is the
    // claim worth making: *no other month* has a disc, and June's is the 10th.
    // A flat day-of-year index would say the same thing in a number nobody can
    // check by eye.
    await page.goto(show('y2026'));
    const months = page.locator('.ymonth');
    // Retried, so it also establishes the component mounted — and it is what
    // makes the fixed loop bound below cover every month there is. `YearGrid`
    // takes its payload as a prop and renders in one pass, so once the twelve
    // months are here, so is every `.yday` inside them.
    await expect(months).toHaveCount(12);

    const flagged: string[][] = [];
    for (let i = 0; i < 12; i++) {
      flagged.push(await months.nth(i).locator('.yday.today').allTextContents());
    }
    // `YEAR_2026_NOW` is Wed 10 Jun 2026, so June — index 5 — and nothing else.
    expect(flagged).toEqual([[], [], [], [], [], ['10'], [], [], [], [], [], []]);
  });

  test('unsynced days are distinct from empty ones', async ({ page }) => {
    // §6: an empty January must not read as a free January.
    await page.goto(show('y2026'));
    const unsynced = page.locator('.yday.unsynced').first();
    await expect(unsynced).toBeVisible();
    await expect(unsynced).not.toHaveClass(/dotted/);
  });

  test('clicking a date asks the parent for that day', async ({ page }) => {
    await page.goto(show('y2026'));
    await page.locator('.yday').nth(200).click();
    expect(await page.evaluate(() => (window as any).__lastDayPick)).toBeTruthy();
  });
});

test.describe('BigYearRibbon', () => {
  const show = (f: string) => `/tests/harness/index.html?c=BigYearRibbon&f=${f}`;

  test('renders fourteen rows of twenty-eight', async ({ page }) => {
    await page.goto(show('y2026'));
    await expect(page.locator('.rrow')).toHaveCount(14);
    await expect(page.locator('.rrow').first().locator('.rday')).toHaveCount(28);
  });

  test('weekend shading forms straight vertical stripes', async ({ page }) => {
    // The 28-day row exists for this. Assert the column indices, not a
    // screenshot: this is the property, and a screenshot would also pass
    // for a subtly different one.
    await page.goto(show('y2026'));
    for (const r of [0, 7, 13]) {
      const cols: number[] = [];
      const days = page.locator('.rrow').nth(r).locator('.rday');
      for (let i = 0; i < 28; i++) {
        if ((await days.nth(i).getAttribute('class'))?.includes('wknd')) cols.push(i);
      }
      expect(cols).toEqual([5, 6, 12, 13, 19, 20, 26, 27]);
    }
  });

  test('days outside the year are dimmed, not blank', async ({ page }) => {
    await page.goto(show('y2026'));
    const out = page.locator('.rday.out').first();
    await expect(out).toBeVisible();
    await expect(out).not.toBeEmpty();
  });

  test('a span crossing a row shows a continuation marker on both halves', async ({ page }) => {
    await page.goto(show('crossing'));
    // The head is squared on its right, the tail on its left.
    await expect(page.locator('.pill.cr:not(.cl)')).toHaveCount(1);
    await expect(page.locator('.pill.cl:not(.cr)')).toHaveCount(1);
  });

  // ---- a title appears once, not on every row ------------------------------

  /** `crossingBigYear`'s span, which is the only text either of its pills
   *  could carry. Read from one place so "the head has it" and "the tail does
   *  not" cannot drift apart. */
  const CROSSING_TITLE = 'Sun-Tue trip';

  test('a title is printed once, on the segment that starts the run', async ({ page }) => {
    // `crossing` is one event across a row boundary: `rows[0]` holds the head
    // (columns 25-27, `cont_right`) and `rows[1]` the tail (columns 0-1,
    // `cont_left`), in that DOM order. A three-row conference used to print its
    // name three times.
    await page.goto(show('crossing'));
    const pills = page.locator('.pill');
    await expect(pills).toHaveCount(2);
    await expect(pills.nth(0)).toHaveText(CROSSING_TITLE);
    // Bare, which also covers the `‹` that used to be the tail's first
    // characters — an empty segment cannot be carrying a chevron.
    await expect(pills.nth(1)).toHaveText('');
  });

  test('a bare continuation is still a pill: it spans its days and it opens', async ({ page }) => {
    // The other half of "shows no text": everything else about the segment is
    // unchanged. Without this, deleting the tail element outright would satisfy
    // the spec above.
    await page.goto(show('crossing'));
    const tail = page.locator('.pill.cl');

    // Two of the row's twenty-eight columns, because the span runs into day 2 —
    // measured against a day in the same row rather than written as a pixel
    // count, so it stays true at any width. The fill is what carries the run
    // now that the text is gone, so a tail collapsed to nothing would be the
    // whole feature lost.
    const tailBox = (await tail.boundingBox())!;
    const dayBox = (await page.locator('.rrow').nth(1).locator('.rday').first().boundingBox())!;
    expect(tailBox.width).toBeGreaterThan(dayBox.width);
    expect(tailBox.width).toBeLessThan(3 * dayBox.width);

    await tail.click();
    expect(await page.evaluate(() => (window as any).__lastOpen?.event?.title))
      .toBe(CROSSING_TITLE);
  });

  test('a continuation segment still has an accessible name', async ({ page }) => {
    // The regression the change above would otherwise have shipped: the tail's
    // only content *was* the title, so it became a `<button>` with nothing in
    // it, and a control with no name is unreachable by name to anything driving
    // the app through the accessibility tree.
    //
    // Both assertions are here on purpose and only the first one bites if the
    // `aria-label` is removed. Measured, by deleting the label and running the
    // `getByRole` line ahead of the other: it still finds both buttons, in
    // WebKit and in Chromium — `title` is also on the element and both engines
    // fall back to it for the accessible name. So the second line cannot be
    // this test's witness, which is exactly the reason the attribute is
    // asserted directly rather than through the name.
    //
    // It is still worth having: it is the one that says the name genuinely
    // resolves in each engine, rather than that an attribute is spelled right.
    // The point of the label is that the name stops depending on a fallback the
    // two engines are free to disagree about, and only one of these two lines
    // can see that the fallback is gone.
    await page.goto(show('crossing'));
    await expect(page.locator('.pill.cl')).toHaveAttribute('aria-label', CROSSING_TITLE);
    await expect(page.getByRole('button', { name: CROSSING_TITLE, exact: true })).toHaveCount(2);
  });

  test('the legend lists every syncing calendar, hidden ones dimmed', async ({ page }) => {
    // The legend is the app's calendar list, not the pills' (2026-09-03): a
    // calendar hidden from here has no pills left to be listed by, and it
    // has to stay listed to be shown again from here. A calendar that does
    // not sync is not offered — there is nothing of it to show.
    await page.goto(show('y2026'));
    const items = page.locator('.legend .item');
    await expect(items).toHaveCount(3);
    await expect(items.filter({ hasText: 'Old team' })).toHaveCount(0);
    const hidden = items.filter({ hasText: 'Holidays in Bulgaria' });
    await expect(hidden).toHaveClass(/off/);
    await expect(hidden).toHaveAttribute('aria-pressed', 'false');
    await expect(items.filter({ hasText: 'work@excitel.com' })).toHaveAttribute('aria-pressed', 'true');
  });

  test('clicking a legend item hands that calendar up to be toggled', async ({ page }) => {
    // Handed up, not written: the ribbon contains no `invoke`, the same
    // property `WeekGrid` keeps. What App does with it is app.spec's.
    await page.goto(show('y2026'));
    await page.locator('.legend .item', { hasText: 'work@excitel.com' }).click();
    const toggled = await page.evaluate(() => (window as any).__lastToggle);
    expect(toggled?.id).toBe(2);
  });

  test('two calendars sharing a name still render the whole ribbon', async ({ page }) => {
    // Two accounts subscribed to the same public calendar report the same
    // `summary`. Keying the legend by it makes Svelte 5 throw
    // `each_key_duplicate`, and that is not a broken legend — the component
    // never mounts, so the rows go with it. The rows are asserted first for
    // exactly that reason: the legend count alone would not say which
    // failure mode this is guarding.
    await page.goto(show('same-name-legend'));
    await expect(page.locator('.rrow')).toHaveCount(14);
    await expect(page.locator('.pill')).toHaveCount(2);
    await expect(page.locator('.legend .item')).toHaveCount(2);
  });

  test('clicking a pill opens the popover', async ({ page }) => {
    await page.goto(show('y2026'));
    await page.locator('.pill').first().click();
    expect(await page.evaluate(() => (window as any).__lastOpen)).toBeTruthy();
  });

  // ---- solid pills: choosing an ink against the fill, not against the theme --
  //
  // `foregroundFor` itself is tabled in `ink.spec.ts`, in Node and without a
  // browser context. What is left here is the part that is genuinely about CSS:
  // that the ink it picks reaches the pill, that the fill really is the
  // calendar's colour at full strength, and that the two edge cases the solid
  // fill created — an unparseable `--cal`, and a continuation marker that used
  // to be drawn in the fill's own colour — still leave something readable.

  /** Theme variables as the engine computes them.
   *
   *  `rgba(0,0,0,.88)` and `rgba(0, 0, 0, 0.88)` are one colour and two
   *  strings, so a spec comparing a pill's computed `color` against
   *  `theme.ts`'s literal would be failing on serialisation rather than on the
   *  property. Putting both sides through the same probe normalises that.
   *
   *  Resolved rather than copied so these tests say "the ink the theme
   *  publishes for a light fill" and not "rgba(0, 0, 0, 0.88)". A copy of those
   *  literals here would be a second place that knows them, which is the thing
   *  `theme.ts` exists to prevent. */
  const resolveInks = (page: Page, vars: string[]) => page.evaluate((vs: string[]) => {
    const probe = document.createElement('span');
    document.body.appendChild(probe);
    const out = vs.map((v) => {
      probe.style.color = v;
      return getComputedStyle(probe).color;
    });
    probe.remove();
    return out;
  }, vars);

  test('a pale fill and a dark one on the same row take different inks', async ({ page }) => {
    // The rendered half of `ink.spec.ts`: that the decision reaches the pill at
    // all. Both pills are in one row, which is the arrangement that makes a
    // fixed `color:` impossible — omacal shows Google's pale yellow beside its
    // dark blue, and a single foreground fails one of them.
    await page.goto(show('pill-inks'));
    const pills = page.locator('.pill');
    await expect(pills).toHaveCount(3);

    const [light, dark] = await resolveInks(page, ['var(--ink-on-light)', 'var(--ink-on-dark)']);
    // Without this the two assertions below could both hold with one ink.
    expect(light).not.toBe(dark);

    const ink = (n: number) => pills.nth(n).evaluate((el) => getComputedStyle(el).color);
    expect(await ink(0)).toBe(light); // #f6bf26, pale
    expect(await ink(1)).toBe(dark);  // #3f51b5, dark

    // …and that the fill really is the calendar's colour at full strength,
    // which is what makes the ink question exist at all. Under the old 16%
    // wash both pills' backgrounds were within a few percent of the theme's
    // own and this would read `rgba(…, 0.16)`.
    const fill = await pills.nth(0).evaluate((el) => getComputedStyle(el).backgroundColor);
    expect(fill).toBe('rgb(246, 191, 38)');
  });

  test('an unreadable colour is still readable', async ({ page }) => {
    // `ev.color` is non-nullable and `to_ui` only ever produces a hex, so this
    // is not a payload the backend sends — it is the guard on `foregroundFor`
    // being called during a render, where a throw takes the whole ribbon down
    // rather than one pill.
    //
    // The claim about *why* `var(--text)` is the right fallback is checked
    // here, not reasoned about: `background: var(--cal)` with a value the
    // browser cannot parse is invalid at computed-value time, so the
    // declaration drops to `transparent` and what shows behind the text is the
    // app's own background — which is exactly the surface `--text` is legible
    // on. If an engine ever resolved that differently the fallback would be
    // wrong, and this is what would say so.
    await page.goto(show('pill-inks'));
    const broken = page.locator('.pill').nth(2);
    await expect(broken).toHaveAttribute('title', 'Unreadable');

    const seen = await broken.evaluate((el) => ({
      color: getComputedStyle(el).color,
      background: getComputedStyle(el).backgroundColor,
    }));
    const [text] = await resolveInks(page, ['var(--text)']);
    // The fill the browser could not paint, and so the surface the text is
    // really sitting on: the app's own background, not the calendar's colour.
    expect(seen.background).toBe('rgba(0, 0, 0, 0)');
    expect(seen.color).toBe(text);
    // …and `--text` is not one of the two inks, so this is a genuinely
    // different branch rather than the light/dark decision landing somewhere
    // that happens to be legible.
    const [light, dark] = await resolveInks(page, ['var(--ink-on-light)', 'var(--ink-on-dark)']);
    expect([light, dark]).not.toContain(text);
  });

  test('a continuation edge stays visible against a solid fill', async ({ page }) => {
    // The dashed left edge is what says "this started earlier". It used to be
    // `border-left-style: dashed` over `border-left: 2px solid var(--cal)`,
    // which worked against a 16% wash and paints nothing at all against a fill
    // that *is* `--cal`: same colour, same colour, no marker. Asserted against
    // the pill's own background rather than against a named colour, so it
    // stays the right question if either end ever changes.
    await page.goto(show('crossing'));
    const tail = page.locator('.pill.cl');
    await expect(tail).toHaveCount(1);

    const edge = await tail.evaluate((el) => {
      const s = getComputedStyle(el);
      return { color: s.borderLeftColor, style: s.borderLeftStyle, background: s.backgroundColor };
    });
    expect(edge.style).toBe('dashed');
    expect(edge.color).not.toBe(edge.background);
  });

  // Task 10. The ribbon's day strip carried no click handler at all before
  // this, so it is the one grid where "empty space" is the whole day cell —
  // and the `z-index` pair that keeps the day number above the target is the
  // same shape `MonthGrid` needs, for the same reason.
  test('clicking a day asks the parent for a new event on it', async ({ page }) => {
    await page.goto(show('y2026'));
    // Row 0, column 4: four days after the ribbon's own anchor of Mon 29 Dec
    // 2025, so Fri 2 Jan 2026. No pill on it (row 0's runs 8-10) and not a
    // first-of-month (which would put a `.mchip` in the way), so nothing else
    // could have answered.
    //
    // Off-centre on purpose: a ribbon day is about 45px wide, its date label
    // sits at the top of it, and the click has to land on the part that is
    // actually empty — which is also what proves the label is still on top of
    // the target rather than buried under it.
    //
    // `y: 3` is inside the date band, which is the one strip of the day box
    // that `.pills` does not cover. That makes this spec blind to the overlay
    // swallowing clicks, and it is why "a day under the pill strip is still
    // clickable" below exists as a separate test rather than as another
    // assertion here.
    await page.locator('.rrow').first().locator('.rday .newhere').nth(4)
      .click({ position: { x: 3, y: 3 } });
    expect(await page.evaluate(() => (window as any).__lastCreate)).toMatchObject({
      startMs: Date.UTC(2026, 0, 2),
    });
  });

  test('a day under the pill strip is still clickable', async ({ page }) => {
    // The trap the overlay sets. `.pills` spans all 28 columns across the
    // middle of every day box, and a grid container receives pointer events
    // across its whole box — not only where a pill is actually drawn. Without
    // `pointer-events: none` on the strip (and `auto` back on the pills
    // themselves) it silently eats every click meant for the empty space
    // underneath it, on exactly the rows that have events on them.
    //
    // Row 0 of `y2026` is the right row for that and a row with no pills at all
    // is not: an empty row still has a `.pills` box covering it, but a spec that
    // used one would be indistinguishable from a spec that got lucky. Column 4
    // (Fri 2 Jan 2026) has no pill on it — row 0's runs 8-10 — and is not a
    // first-of-month, so nothing else could have answered.
    await page.goto(show('y2026'));
    const row = page.locator('.rrow').first();
    await expect(row.locator('.pill')).toHaveCount(1); // the strip is real here

    const day = row.locator('.rday').nth(4);
    const dayBox = (await day.boundingBox())!;
    const strip = (await row.locator('.pills').boundingBox())!;
    const pill = (await row.locator('.pill').boundingBox())!;

    // The point: horizontally over an empty day, vertically in the middle of
    // the strip. Derived from the boxes rather than written as pixels, so it
    // stays the right point if the date band or the lane height changes.
    const x = dayBox.x + dayBox.width / 2;
    const y = strip.y + strip.height / 2;

    // The premise, in two halves. The point is genuinely underneath the strip
    // — otherwise this is just the previous test again — and it is not on a
    // pill, or `oncreate` would rightly never fire.
    expect(y).toBeGreaterThan(strip.y);
    expect(y).toBeLessThan(strip.y + strip.height);
    expect(x > pill.x && x < pill.x + pill.width).toBe(false);

    await page.mouse.click(x, y);
    expect(await page.evaluate(() => (window as any).__lastCreate)).toMatchObject({
      startMs: Date.UTC(2026, 0, 2),
    });
  });

  // ---- an event lights up across its whole span ----------------------------

  test('hovering a segment lights every row the same occurrence runs through', async ({ page }) => {
    // The multi-row half. `crossing` is one occurrence with a segment in each
    // of two rows, and the point of the feature is that both light at once —
    // with a dozen bars stacked, finding where a trip ends is the problem.
    await page.goto(show('crossing'));
    const pills = page.locator('.pill');
    await expect(pills).toHaveCount(2);
    await expect(page.locator('.pill.lit')).toHaveCount(0);

    await pills.nth(0).hover();
    await expect(page.locator('.pill.lit')).toHaveCount(2);

    // And it lets go. Without this a highlight that never cleared would satisfy
    // every other assertion here.
    await page.locator('.legend').hover();
    await expect(page.locator('.pill.lit')).toHaveCount(0);
  });

  test('hovering one occurrence of a series lights that one only', async ({ page }) => {
    // **The witness that matters.** Every occurrence of a recurring series
    // carries its master row's id, so keying the highlight on `ev.id` — the
    // obvious repair once `lane.idx` is ruled out — lights the whole series:
    // hover January's standup and all fifty-two glow.
    //
    // A ribbon of single events cannot see that, because there id and
    // occurrence are the same thing and the broken version passes. `recurring`
    // is three occurrences sharing one id, plus one unrelated event.
    //
    // The middle occurrence, not the first: an implementation that lit "the
    // first segment with this id" would be accidentally right on the first.
    await page.goto(show('recurring'));
    const pills = page.locator('.pill');
    await expect(pills).toHaveCount(4);

    // The fixture's premise, asserted rather than trusted: three of these pills
    // really do share one id, and really do carry different starts. If that
    // ever stopped being true the test below would still pass and would no
    // longer be about anything.
    const identity = await pills.evaluateAll((els) => els.map((el) => el.getAttribute('title')));
    expect(identity.filter((t) => t === 'Standup')).toHaveLength(3);

    await pills.nth(1).hover();
    const lit = page.locator('.pill.lit');
    await expect(lit).toHaveCount(1);
    // …and it is the one under the cursor, not merely "one of them".
    const litBox = (await lit.boundingBox())!;
    const hoveredBox = (await pills.nth(1).boundingBox())!;
    expect(litBox.x).toBeCloseTo(hoveredBox.x, 0);
  });

  test('the occurrence whose popover is open stays lit, across its rows', async ({ page }) => {
    // The other input to the same predicate, and it arrives as a prop: App
    // hands down the `gridSelId`/`gridSelStart` it already keeps for the open
    // popover. Both segments of the crossing span light, with nothing hovered.
    await page.goto(show('crossing-open'));
    await expect(page.locator('.pill')).toHaveCount(2);
    await expect(page.locator('.pill.lit')).toHaveCount(2);
  });

  test('an open popover on one occurrence of a series lights that one only', async ({ page }) => {
    // The recurring trap through the prop rather than through the cursor. Both
    // inputs go through one predicate, but only a spec per input can say so.
    await page.goto(show('recurring-open'));
    await expect(page.locator('.pill')).toHaveCount(4);
    await expect(page.locator('.pill.lit')).toHaveCount(1);
  });

  test('a highlight changes nothing about where a pill sits', async ({ page }) => {
    // These pills are under the cursor by definition. A highlight that moved
    // anything would make the ribbon jump out from under it, and could re-enter
    // the pill and flicker. `filter` and an inset `box-shadow` are chosen for
    // exactly that: they paint without taking part in layout.
    //
    // Every segment's box is compared, not just the hovered one — a highlight
    // that grew the hovered pill would push its neighbours about too, and the
    // second row's segment is the one that would show it.
    await page.goto(show('crossing'));
    const pills = page.locator('.pill');
    const boxes = async () => pills.evaluateAll((els) => els.map((el) => {
      const r = el.getBoundingClientRect();
      return [r.x, r.y, r.width, r.height].map((n) => Math.round(n * 100) / 100);
    }));

    const before = await boxes();
    await pills.nth(0).hover();
    await expect(page.locator('.pill.lit')).toHaveCount(2); // it really is lit
    expect(await boxes()).toEqual(before);
  });

  // ---- the day box is the container, and the event is drawn in it ----------
  //
  // What used to be here was "a fully packed row keeps its day strip, and its
  // weekend stripes with it", from when `.pills` and `.rdays` were siblings in
  // a flex column and a tall pill strip could squeeze the day strip to zero.
  // Its last assertion was `.rdays` height >= one `.rday` height, and under the
  // overlay that **cannot fail**: `.rday` is a grid item in `.rdays`'s single
  // row, so it stretches to exactly `.rdays`'s height and the comparison is
  // `x >= x` whatever the layout does. It was left passing by the restructure
  // rather than made true by it, which is the worse of the two ways for a spec
  // to survive a change. Replaced by the three below, which are about the
  // arrangement that now exists.

  test('the day box is the whole row, not a strip under the pills', async ({ page }) => {
    // The headline of the change. A day cell is the full-height box — the same
    // box the event is drawn in — rather than a thin band of numbers beneath a
    // band of floating bars.
    //
    // Measured against `.rrow` rather than written as a number so it stays true
    // at any window height. The 1px is `.rrow`'s own top border, which is not
    // part of the box its contents get; read off the element for the same
    // reason.
    await page.goto(show('y2026'));
    const row = page.locator('.rrow').nth(1);
    const rowBox = (await row.boundingBox())!;
    const dayBox = (await row.locator('.rday').first().boundingBox())!;
    const border = await row.evaluate((el) => parseFloat(getComputedStyle(el).borderTopWidth));
    expect(border).toBe(1); // the line below is meaningless if this is 0
    expect(dayBox.height).toBeCloseTo(rowBox.height - border, 0);
  });

  test('a pill is drawn inside its day box, below the date', async ({ page }) => {
    // The other half, and the one that fails against the old arrangement: a
    // pill used to live in a strip *above* the day boxes, so its bottom edge
    // was at or above the day's top edge. Now it is within the day's own box,
    // and below the date label that sits at the top of it.
    //
    // Row 1 of `y2026` is Team off-site on columns 4-6, which is a day that
    // genuinely carries the pill — the containment claim is empty if the pill
    // and the day box are not the same days.
    await page.goto(show('y2026'));
    const row = page.locator('.rrow').nth(1);
    const pill = (await row.locator('.pill').boundingBox())!;
    const day = (await row.locator('.rday').nth(5).boundingBox())!;
    const label = (await row.locator('.rday').nth(5).locator('.dlabel').boundingBox())!;

    // The pill really is over that day, horizontally — otherwise the vertical
    // containment below would be a claim about two unrelated boxes.
    expect(pill.x).toBeLessThan(day.x);
    expect(pill.x + pill.width).toBeGreaterThan(day.x + day.width);

    // Inside the box, top and bottom.
    expect(pill.y).toBeGreaterThanOrEqual(day.y);
    expect(pill.y + pill.height).toBeLessThanOrEqual(day.y + day.height + 0.5);

    // …and clear of the date, which sits at the top of the box rather than in
    // the middle of it. Both halves matter: the first says the date is at the
    // top at all, the second that the pills start below it.
    expect(label.y).toBeCloseTo(day.y, 0);
    expect(pill.y).toBeGreaterThanOrEqual(label.y + label.height);
  });

  test('a row that needs a third lane grows to fit it', async ({ page }) => {
    // The property the overlay could most easily have dropped. `pack_lanes`
    // caps at three and the reservation at 720p is two, so this row packs one
    // lane more than the layout budgeted for — and the row has to grow, or the
    // third lane is drawn over the next row's dates.
    //
    // It survives because `.pills` is a *grid item* sharing a cell with
    // `.rdays`, not an absolutely positioned overlay: both layers still size
    // the row. An absolutely positioned strip contributes nothing to its
    // parent's height, and this is the spec that would have caught that.
    // At a viewport this short every row is clamped to its own minimum — the
    // total (13 quiet rows plus the packed one) is well past what `.rows` has,
    // so `.rows` scrolls and no row gets a share of spare height. That is
    // deliberate: with slack available the quiet rows grow to meet the packed
    // one anyway, and the difference this test is about shrinks to under a
    // pixel. Clamped, it is the whole third lane.
    await page.setViewportSize({ width: 1280, height: 500 });
    await page.goto(show('three-lanes-exact'));
    const row = page.locator('.rrow').first();
    await expect(row.locator('.pill')).toHaveCount(3);

    // The strip grew past the reservation: three lanes, not the two reserved.
    const quietPills = (await page.locator('.rrow').nth(1).locator('.pills').boundingBox())!;
    const packedPills = (await row.locator('.pills').boundingBox())!;
    expect(packedPills.height).toBeGreaterThan(quietPills.height);

    // …and the row grew with it. This is the half an absolute overlay fails:
    // out of flow, `.pills` contributes nothing to its parent's height, every
    // row clamps to the same date-band minimum, and the third lane is drawn
    // over the row below. Measured against a quiet row rather than as a number,
    // so it says "this row is taller *because* of its lanes".
    const packedRow = (await row.boundingBox())!;
    const quietRow = (await page.locator('.rrow').nth(1).boundingBox())!;
    expect(packedRow.height).toBeGreaterThan(quietRow.height);
    // …and it is tall enough to actually contain the strip, not merely taller.
    expect(packedPills.y + packedPills.height)
      .toBeLessThanOrEqual(packedRow.y + packedRow.height + 0.5);
  });

  // ---- the reservation follows the height the window actually has ----------

  /** How many lane tracks `.pills` reserves, read off a row with no pills at
   *  all — so it is the reservation being measured and not the content. The
   *  computed `grid-template-rows` of a grid container is its resolved track
   *  list, which is what "reserved" means here. */
  const reservedLanes = (page: Page, rrow: number) => page
    .locator('.rrow').nth(rrow).locator('.pills')
    .evaluate((el) => getComputedStyle(el).gridTemplateRows.split(/\s+/).length);

  /** `.rows` scrolling, in pixels. `<= 0` is "fourteen rows on one screen". */
  const rowsOverflow = (page: Page) => page.locator('.rows')
    .evaluate((el) => el.scrollHeight - el.clientHeight);

  test('all fourteen rows fit on one screen with no scroll', async ({ page }) => {
    // The design doc's own promise for this view (spec §4): "Big Year — one
    // screen, the whole year." Pinned so the budget it depends on can't drift
    // back out of reach without a spec noticing, the way the original fixed
    // 3-lane reservation did.
    //
    // The container is 620px of `.rows` at the suite's default 1280x720
    // viewport (`devices['Desktop Chrome']`/`['Desktop Safari']` in
    // playwright.config.ts — no `setViewportSize` here, same as every other
    // spec in this file), against fourteen rows' own 615px minimum at the
    // 14px lanes of the 2026-08-14 readability pass — a 5px margin, the
    // tightest this promise has ever been held by. It used
    // to be 530px, which is *less* than that minimum: the ribbon was pinned at
    // `calc(100vh - 190px)` and this spec passed only because a fourteen-row
    // ribbon with one pill per row is a hair under what 530px holds. It now
    // reads the box `App` genuinely leaves a view, which
    // `app.spec.ts`'s "a standalone view gets the same box the app gives it"
    // pins to the real thing — so this is a claim about 720p in the app and
    // not only about the harness.
    //
    // 720p is below the 924px at which a third lane fits, so this is also the
    // regression net for the reservation not creeping up: pinned to a constant
    // three, `.rows` overflows here by 205px (the 14px-lane arithmetic, and
    // the order of what this fails with). It deliberately does *not* also assert the lane count.
    // Three lanes at 720p always overflow, so a lane-count line here could
    // never fail on its own — it would be a passenger, and the reservation at
    // the small end is claimed where it can be seen instead: "a tall window
    // levels the busiest row", whose 720p half needs the bulge that only two
    // reserved lanes produce.
    await page.goto(show('y2026'));
    await expect(page.locator('.rrow')).toHaveCount(14);
    expect(await rowsOverflow(page)).toBeLessThanOrEqual(0);
  });

  test('a window tall enough for a third lane reserves one', async ({ page }) => {
    // The other end. 924px is the measured height at which fourteen rows of
    // three reserved lanes plus the legend first fit — `.pills`'s own comment
    // has the arithmetic and how it was measured. Set one pixel above it rather
    // than exactly on it: this spec is about the reservation being taken when
    // there is room, and sitting on the boundary would make it a spec about the
    // boundary, which the pair below is for.
    await page.setViewportSize({ width: 1280, height: 925 });
    await page.goto(show('y2026'));
    await expect(page.locator('.rrow')).toHaveCount(14);
    expect(await reservedLanes(page, 2)).toBe(3);
    // §4 still holds here — taking the third lane must not cost the promise it
    // was traded against in the first place.
    expect(await rowsOverflow(page)).toBeLessThanOrEqual(0);
  });

  test('the third lane is taken exactly where it starts fitting', async ({ page }) => {
    // The threshold itself, from both sides, one pixel apart. A spec that only
    // checked a tall window and a short one would pass for a threshold anywhere
    // between them; this is what says the number is 924 and not "somewhere
    // around 950".
    await page.goto(show('y2026'));

    await page.setViewportSize({ width: 1280, height: 924 });
    expect(await reservedLanes(page, 2)).toBe(3);
    expect(await rowsOverflow(page)).toBeLessThanOrEqual(0);

    await page.setViewportSize({ width: 1280, height: 923 });
    expect(await reservedLanes(page, 2)).toBe(2);
    expect(await rowsOverflow(page)).toBeLessThanOrEqual(0);
  });

  test('a tall window levels the busiest row with the quiet ones', async ({ page }) => {
    // Why the third lane is worth reserving at all: uniform rows. Levelling
    // every row's height was Big Year's original property, and a fixed
    // reservation of two gave it up at every window size to keep §4 at the
    // small end. A tall window does not have to pay that.
    //
    // `three-lanes-exact` is three genuinely overlapping spans with nothing
    // folded away — the busiest shape a three-lane reservation can level. (Its
    // neighbour `three-lanes` also overflows, so its strip carries a fourth
    // implicit track for the "+N more" line and stands proud of a quiet row
    // whatever the reservation is.)
    await page.goto(show('three-lanes-exact'));
    const packed = page.locator('.rrow').nth(0).locator('.pills');
    const quiet = page.locator('.rrow').nth(1).locator('.pills');
    await expect(page.locator('.rrow').nth(0).locator('.pill')).toHaveCount(3);

    await page.setViewportSize({ width: 1280, height: 925 });

    // The premise of the whole method, and it needs stating because it is one
    // CSS declaration away from being false: `.pills` is the lane strip, so its
    // height *means* "the lanes this row has". `align-self: start` is what makes
    // that so; stretched to the shared grid cell it would be the row height
    // minus the date band instead, and both comparisons below would quietly
    // turn into comparisons of two row heights. Measured, that is not a
    // hypothetical — under `stretch` the two rows differ only by where the
    // border falls, 38.14 against 38.16, and this test passed in WebKit and
    // failed in Chromium on 0.02px of rounding. Reading the box against the
    // tracks it is supposed to be makes it fail in both, for the real reason.
    const boxIsItsTracks = async (strip: typeof quiet) => {
      const m = await strip.evaluate((el) => {
        const cs = getComputedStyle(el);
        return {
          height: el.getBoundingClientRect().height,
          tracks: cs.gridTemplateRows.split(/\s+/).map(parseFloat),
          gap: parseFloat(cs.rowGap),
        };
      });
      const tracks = m.tracks.reduce((a, b) => a + b, 0) + (m.tracks.length - 1) * m.gap;
      expect(m.tracks.length).toBeGreaterThan(0);
      expect(m.height).toBeCloseTo(tracks, 1);
    };
    await boxIsItsTracks(quiet);
    await boxIsItsTracks(packed);
    expect((await packed.boundingBox())!.height).toBe((await quiet.boundingBox())!.height);

    // …and at 720p it does bulge, which is the compromise the small end still
    // makes. Asserted rather than left implied: without it, a reservation stuck
    // at three would satisfy the line above and this test would be claiming a
    // property of the *layout* rather than of the window.
    await page.setViewportSize({ width: 1280, height: 720 });
    expect((await packed.boundingBox())!.height)
      .toBeGreaterThan((await quiet.boundingBox())!.height);
  });

  // The reported defect, at the one place App's own specs cannot see it: its
  // `get_calendars` stub returns no calendars, so the App-level height specs
  // in `app.spec.ts` only ever exercise a ribbon with nothing under its rows.
  // The legend is what made the old rule *look* nearly right — `100vh - 190px`
  // was 150px of guessed chrome plus 40px reserved for a legend that is not
  // 40px tall — and it is why the number the user reported (~95px short) was
  // smaller than the 123px this leaves with no legend at all. Nothing reserves
  // anything now: `.legend` takes what it needs, `.rows` takes the rest, and
  // the two together reach the bottom of the box the parent gave the ribbon.
  test('the rows take whatever the legend does not', async ({ page }) => {
    await page.goto(show('y2026'));
    await expect(page.locator('.legend .item')).toHaveCount(3);
    // Measured against the mount container rather than the window: this
    // component no longer knows anything about the window, which is the fix.
    const gap = await page.evaluate(() => {
      const box = document.getElementById('app')!.getBoundingClientRect();
      return box.bottom - document.querySelector('.legend')!.getBoundingClientRect().bottom;
    });
    // `.ribbon`'s own padding, and nothing else — read off the element so this
    // says "nothing but the padding" rather than "nothing but four pixels".
    const pad = await page.locator('.ribbon').evaluate(
      (el) => parseFloat(getComputedStyle(el).paddingBottom),
    );
    expect(gap).toBeCloseTo(pad, 0);
  });

  test('days outside the synced window are hatched, not left blank', async ({ page }) => {
    // §6: the window opens 180 days back, so a ribbon anchored the previous
    // December always begins outside it. Nothing else distinguishes those days
    // from an in-window day with nothing on it, so without this an unsynced
    // stretch reads as "free".
    await page.goto(show('unsynced'));
    await expect(page.locator('.rrow').nth(0).locator('.rday.unsynced')).toHaveCount(28);
    await expect(page.locator('.rrow').nth(1).locator('.rday.unsynced')).toHaveCount(28);
    await expect(page.locator('.rrow').nth(2).locator('.rday.unsynced')).toHaveCount(0);
    // The hatch is a real painted background, not just a class name.
    const hatched = page.locator('.rday.unsynced').first();
    expect(await hatched.evaluate((el) => getComputedStyle(el).backgroundImage))
      .toContain('repeating-linear-gradient');
  });

  test('two co-existing pills in one row each keep their own title', async ({ page }) => {
    // `y2026` and `crossing` never pack more than one pill per row, so `idx`
    // and `lane` never diverge there — a `pill_events[lane.idx]` /
    // `pill_events[lane.lane]` mix-up would still pass every other spec in
    // this file. Same guard as MonthGrid's `two-bars` spec.
    await page.goto(show('two-pills'));
    const pills = page.locator('.pill');
    await expect(pills).toHaveCount(2);
    await expect(pills.nth(0)).toContainText('Berlin trip');
    await expect(pills.nth(1)).toContainText('Team offsite');
  });
});

test.describe('Filmstrip', () => {
  const show = (f: string) => `/tests/harness/index.html?c=Filmstrip&f=${f}`;

  // Frozen inside the fixture's Monday, mid-afternoon-gap, because the list
  // reads the clock now: the marker between "has started" and "still to
  // come" is drawn from it. 13:00 sits between Standup (09:00) and Ops
  // review (14:00), which is what lets the marker spec name its neighbours.
  // Same mechanism as every grid block above; before `page.goto`, since the
  // component reads the clock at mount.
  const STRIP_NOW = MON + 13 * 3_600_000;
  test.beforeEach(async ({ page }) => {
    await page.clock.setFixedTime(STRIP_NOW);
  });

  // Which days are listed and in what order is `filmstrip.ts`'s, and
  // `filmstrip.spec.ts` holds it to that against the payloads directly. This
  // block is about what a day and a row actually *say*.

  test('one section per day, each named by the day it is about', async ({ page }) => {
    await page.goto(show('week'));
    const days = page.locator('.sday');
    await expect(days).toHaveCount(4);
    // The dates, not merely the count: a list that rendered four sections all
    // titled Monday satisfies a count.
    await expect(days.nth(0).locator('.sdate')).toHaveText('Mon, Jan 1');
    await expect(days.nth(1).locator('.sdate')).toHaveText('Wed, Jan 3');
    await expect(days.nth(2).locator('.sdate')).toHaveText('Thu, Jan 4');
    await expect(days.nth(3).locator('.sdate')).toHaveText('Fri, Jan 5');
  });

  test('a row shows the time, the title and the place', async ({ page }) => {
    // Spec §5. The location goes through `locationLabel`, which is why the
    // fixture's Wednesday event carries a bare Zoom URL: a row printing
    // `https://us02we…` would pass a test that only asked whether *something*
    // was there.
    await page.goto(show('week'));
    const row = page.locator('.sday').nth(0).locator('.srow');
    await expect(row.nth(0).locator('.when')).toHaveText('09:00–09:30');
    await expect(row.nth(0).locator('b')).toHaveText('Standup');
    // Standup has no location at all, so nothing is invented for it.
    await expect(row.nth(0).locator('.where')).toHaveCount(0);

    await expect(row.nth(1).locator('.when')).toHaveText('14:00–15:00');
    await expect(row.nth(1).locator('.where')).toHaveText('Room 4A');

    const zoom = page.locator('.sday').nth(1).locator('.srow').nth(1);
    await expect(zoom.locator('b')).toHaveText('Board prep');
    await expect(zoom.locator('.where')).toHaveText('Zoom');
  });

  test('an all-day event says so rather than showing a time it does not have', async ({ page }) => {
    // Spec §5, and the ordering rule beside it — Wednesday is the fixture's one
    // day holding both kinds.
    await page.goto(show('week'));
    const rows = page.locator('.sday').nth(1).locator('.srow');
    await expect(rows).toHaveCount(2);
    await expect(rows.nth(0).locator('.when')).toHaveText('All day');
    await expect(rows.nth(0).locator('b')).toHaveText('Rahul on leave');
    // Not "00:00" and not blank: the two failure shapes an "All day" label
    // exists to prevent.
    await expect(rows.nth(0).locator('.when')).not.toContainText(':');
  });

  test('the calendar\'s colour reaches the row, and is drawn with', async ({ page }) => {
    // Spec §5: the same `--cal` the grid's own chips use, so a recoloured
    // calendar is recoloured here for free. Asserted on the *computed* shadow
    // rather than on the inline custom property, because a `--cal` that is set
    // and never read renders a colourless list while passing the weaker check.
    // The spine is an inset box-shadow, not a `border-left` — see `.srow`'s
    // own comment for the WebKitGTK artifact a one-sided border paints — and
    // a regex rather than the full serialisation, because the engines order
    // the colour and the offsets differently.
    await page.goto(show('week'));
    const allDay = page.locator('.sday').nth(1).locator('.srow').nth(0);
    // `#e2a03f`, the fixture's own colour for that event.
    await expect(allDay).toHaveCSS('box-shadow', /rgb\(226, 160, 63\)/);
    // …and a different event on a different calendar is a different colour, so
    // this is reading the event rather than one hardcoded value.
    const timed = page.locator('.sday').nth(0).locator('.srow').nth(0);
    await expect(timed).toHaveCSS('box-shadow', /rgb\(91, 141, 239\)/);
  });

  test('clicking a row hands the occurrence up rather than opening anything itself', async ({ page }) => {
    // Spec §6: no second way to reach an event's detail. This component owns no
    // popover — `App` opens the one it already had, through `openOccurrence`.
    await page.goto(show('week'));
    await page.locator('.sday').nth(0).locator('.srow').nth(1).click();
    const opened = await page.evaluate(() => (window as any).__lastOpen);
    expect(opened.event).toMatchObject({ title: 'Ops review', start_ms: MON + 14 * 3_600_000 });
    // The anchor is the row's own box on screen, which is what puts the popover
    // beside what was clicked.
    expect(opened.rect.width).toBeGreaterThan(0);
    await expect(page.locator('.pop')).toHaveCount(0);
  });

  test('a month is grouped the same way, across its rows', async ({ page }) => {
    // The month payload reaches the same component through a different
    // grouping — bars and cells rather than a band and day columns — so the
    // rendering is checked through both. §8 of the testing standard.
    await page.goto(show('month'));
    const days = page.locator('.sday');
    await expect(days).toHaveCount(4);
    await expect(days.nth(2).locator('.sdate')).toHaveText('Wed, Aug 5');
    const rows = days.nth(2).locator('.srow');
    await expect(rows.nth(0).locator('.when')).toHaveText('All day');
    await expect(rows.nth(1).locator('.when')).toHaveText('15:00–16:00');
  });

  test('a period with nothing in it says so rather than rendering blank', async ({ page }) => {
    // Spec §3. Skipping empty days is exactly what makes an empty period
    // indistinguishable from a broken view without this line.
    await page.goto(show('empty'));
    await expect(page.locator('.sday')).toHaveCount(0);
    await expect(page.locator('.none')).toHaveText('Nothing scheduled.');
  });

  /** The current instant, drawn once, between the row that has started and
   *  the row still to come — and only in today's section. The other days
   *  carry no marker at all: "now" repeated down every section would orient
   *  nobody. */
  test('the now marker sits between past and future rows of today only', async ({ page }) => {
    await page.goto(show('week'));
    const monday = page.locator('.sday').nth(0);
    await expect(monday.locator('.nowrow')).toHaveCount(1);
    await expect(monday.locator('.nowrow .when')).toHaveText('13:00');
    // Between its neighbours, not merely present: previous row Standup
    // (ended 09:30), next row Ops review (14:00).
    const rows = monday.locator('ul > li');
    await expect(rows.nth(0).locator('b')).toHaveText('Standup');
    await expect(rows.nth(1)).toHaveClass(/nowrow/);
    await expect(rows.nth(2).locator('b')).toHaveText('Ops review');
    // Today only.
    await expect(page.locator('.nowrow')).toHaveCount(1);
  });

  /** The meta cluster, each piece on its own row with a plain row as the
   *  control: repeats-glyph for a series, an invitee count only when there is
   *  somebody besides the user to count, and nothing on an event carrying
   *  none of it. */
  test('a row says what repeats and who is invited, and only then', async ({ page }) => {
    await page.goto(show('meta'));
    const rows = page.locator('.srow');
    await expect(rows.nth(0).locator('.rep')).toBeVisible();       // Standup repeats
    await expect(rows.nth(0).locator('.who')).toHaveCount(0);
    await expect(rows.nth(1).locator('.who')).toHaveText('4');     // Mesh discussion
    await expect(rows.nth(1).locator('.rep')).toHaveCount(0);
    await expect(rows.nth(3).locator('.rep')).toHaveCount(0);      // Solo focus: nothing
    await expect(rows.nth(3).locator('.who')).toHaveCount(0);
  });

  /** The Join chip: only where there is a meeting, a sibling of the row
   *  rather than a control nested inside one, and backend-side by id — the
   *  command goes out with the event's id and the row does NOT also open.
   *  (The URL never travels; `commands::open_conference` re-derives it, for
   *  `open_latest_release`'s reason.) */
  test('Join goes to the backend by id and does not open the row', async ({ page }) => {
    await page.goto(show('meta'));
    const items = page.locator('.srow-li');
    await expect(items.nth(2).locator('.join')).toBeVisible();     // Daily Dev Sync
    await expect(items.nth(3).locator('.join')).toHaveCount(0);    // Solo focus

    await items.nth(2).locator('.join').click();
    const calls = await page.evaluate(() => (window as any).__harness.calls);
    const call = calls.find((c: any) => c.cmd === 'open_conference');
    expect(call.args).toMatchObject({ id: expect.any(Number) });
    expect(await page.evaluate(() => (window as any).__lastOpen)).toBeFalsy();

    // In the left cluster with everything else, not flushed to the far edge
    // of a 1280px row — the field note that reshaped this row applies to its
    // own control most of all.
    const joinBox = (await items.nth(2).locator('.join').boundingBox())!;
    expect(joinBox.x).toBeLessThan(400);
  });

  /** Chrome is not selectable text (app.css): a drag that misses a control
   *  used to sweep a selection across every row — WebKit's selection boxes
   *  read as faint borders wrapping each line. The popover keeps selection,
   *  because its locations and links are exactly what people copy. */
  test('a drag across the list selects nothing', async ({ page }) => {
    await page.goto(show('week'));
    const rows = page.locator('.srow');
    const a = (await rows.nth(0).boundingBox())!;
    const b = (await rows.nth(1).boundingBox())!;
    await page.mouse.move(a.x + 10, a.y + a.height / 2);
    await page.mouse.down();
    await page.mouse.move(b.x + b.width - 10, b.y + b.height / 2, { steps: 6 });
    await page.mouse.up();
    expect(await page.evaluate(() => String(window.getSelection()))).toBe('');
  });

  /** The forecast beside the day heading — the same map `WeekGrid`'s headers
   *  read, keyed the same way, so the list and the grid name one sky for one
   *  day. The `meta` fixture covers Monday only; the absence on a section
   *  past the horizon rides along free in every other fixture. */
  test('a day heading carries its forecast', async ({ page }) => {
    await page.goto(show('meta'));
    const wx = page.locator('.sdate .wx');
    await expect(wx).toHaveCount(1);
    await expect(wx).toHaveText('31°');
    await page.goto(show('week'));
    await expect(page.locator('.sdate .wx')).toHaveCount(0);
  });

  /** The regression the redesign exists to fix: the location sits beside the
   *  title, not flushed to the far edge of a 1280px row. Asserted as a bound
   *  rather than a pixel — the old layout put Room 4A past x=900, the new one
   *  keeps it inside the row's first stretch. */
  test('the location stays next to the title', async ({ page }) => {
    await page.goto(show('meta'));
    const where = page.locator('.srow', { hasText: 'Mesh discussion' }).locator('.where');
    const box = (await where.boundingBox())!;
    expect(box.x).toBeLessThan(400);
  });
});

test.describe('EventForm', () => {
  /**
   * Navigate with the clock frozen, every time.
   *
   * Not optional and not per-spec: the `create` fixture is built from
   * `Date.now()` inside the page (see fixtures.ts), because the "next half
   * hour" default is the thing under test and a fixture that pinned the
   * instant itself could not tell a form that applies the default from one
   * that was handed the answer. Freezing it here means no spec in this block
   * can forget, and none of them rots into a failure on a future date.
   */
  const open = async (page: import('@playwright/test').Page, fixture: string) => {
    await page.clock.setFixedTime(FORM_NOW);
    await page.goto(`/tests/harness/index.html?c=EventForm&f=${fixture}`);
    await expect(page.locator('.pop')).toBeVisible();
  };

  /** Everything the form handed `onsave`, in order — `[]` when it refused.
   *  An array, not a slot: half of what these specs assert is that nothing
   *  was saved at all. */
  const saves = (page: import('@playwright/test').Page) =>
    page.evaluate(() => (window as any).__saves as any[]);

  /**
   * The panel scrolls down, never sideways (Plamen, 2026-10-01: the edit form
   * slid left under a touchpad, every label cut off). The reminder's amount
   * and the repeat's count are each sized by a scoped rule that has to
   * outrank the form's every-field `width: 100%`; once the checkbox and radio
   * exemptions raised that rule to (0,3,1) on 2026-09-02, both lost, and a
   * reminder row came out 470px wide in a 300px card.
   */
  test('the form never scrolls sideways, with a reminder and a counted repeat open', async ({ page }) => {
    await open(page, 'create');
    await page.getByRole('button', { name: '+ Add notification' }).click();
    await page.getByLabel('Repeat', { exact: true }).selectOption('weekly');
    await page.getByLabel('Repeat ends').selectOption('after');

    const overflow = await page.locator('.pop').evaluate((el) => el.scrollWidth - el.clientWidth);
    expect(overflow, 'nothing in the form is wider than the panel').toBe(0);
    expect((await page.getByLabel('Reminder amount').boundingBox())!.width).toBeLessThan(80);
    expect((await page.getByLabel('Number of occurrences').boundingBox())!.width).toBeLessThan(80);
  });

  /**
   * **#78, and the reason this picker exists.** The platform's calendar could
   * not be closed from the page at all: WebKitGTK's popup holds an input
   * grab, so an outside click never reached us — measured on the real build,
   * where clicking another field while it was open did nothing whatever.
   * Escape was the only way out because Escape is the one key the popup
   * itself handles.
   *
   * Owning the calendar is what buys this behaviour, so this is the spec that
   * has to hold: a press anywhere else closes it, and the field keeps the
   * value it already had.
   */
  test('the date calendar closes on a press outside, and keeps the value', async ({ page }) => {
    await open(page, 'create');
    const chooser = page.getByRole('dialog', { name: 'Date chooser' });

    await page.getByRole('button', { name: 'Pick date', exact: true }).click();
    await expect(chooser).toBeVisible();

    const before = await page.getByLabel('Date', { exact: true }).inputValue();
    await page.getByRole('button', { name: 'Close date chooser', exact: true }).click();

    await expect(chooser).toHaveCount(0);
    await expect(page.getByLabel('Date', { exact: true })).toHaveValue(before);
  });

  /** Clicking the field opens the calendar, which is what the platform
   *  control did and what a hand expects (reported 2026-09-09). Typing still
   *  works with it open — the calendar sits below the field, not over it —
   *  so the two ways of naming a date do not fight.
   *
   *  On **click**, deliberately not on focus: Tab through the form would
   *  otherwise pop a calendar open at every date field on its way past. */
  test('clicking the date field opens the calendar, and typing still works', async ({ page }) => {
    await open(page, 'create');
    const field = page.getByLabel('Date', { exact: true });
    const chooser = page.getByRole('dialog', { name: 'Date chooser' });

    await expect(chooser).toHaveCount(0);
    await field.click();
    await expect(chooser).toBeVisible();

    await field.fill('2026-09-24');
    await expect(field).toHaveValue('2026-09-24');
    await expect(chooser, 'typing closed the calendar').toBeVisible();
  });

  /** Tab does not open anything. The form has three date fields and reaching
   *  the third would otherwise leave two calendars behind it. */
  test('tabbing onto a date field leaves its calendar shut', async ({ page }) => {
    await open(page, 'create');
    await page.getByLabel('Title', { exact: true }).focus();
    await page.keyboard.press('Tab');
    await expect(page.getByRole('dialog', { name: 'Date chooser' })).toHaveCount(0);
  });

  /** Escape still works — it was the only way out before and must not become
   *  a casualty of gaining the others. `dismiss.svelte`'s window listener,
   *  so it is heard from wherever focus has wandered to. */
  test('the date calendar closes on Escape without closing the form under it', async ({ page }) => {
    await open(page, 'create');
    await page.getByRole('button', { name: 'Pick date', exact: true }).click();
    await expect(page.getByRole('dialog', { name: 'Date chooser' })).toBeVisible();

    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog', { name: 'Date chooser' })).toHaveCount(0);
    // One keystroke closes the topmost layer only — the form stays.
    await expect(page.locator('.pop')).toBeVisible();
  });

  /** Picking a day writes it back in the form's own `yyyy-mm-dd`, which is
   *  what every caller reads. A picker that looked right and wrote a locale
   *  string would break every save. */
  test('choosing a day writes the date the form speaks', async ({ page }) => {
    await open(page, 'create');
    await page.getByLabel('Date', { exact: true }).fill('2026-09-06');
    await page.getByRole('button', { name: 'Pick date', exact: true }).click();

    await page.getByRole('gridcell', { name: '2026-09-24', exact: true }).click();
    await expect(page.getByLabel('Date', { exact: true })).toHaveValue('2026-09-24');
    await expect(page.getByRole('dialog', { name: 'Date chooser' })).toHaveCount(0);
  });

  test('the typed times echo in the second zone when settings name one', async ({ page }) => {
    await open(page, 'create');
    // Absent while the setting is off — the form has never had this line,
    // and without a second zone it still does not.
    await expect(page.getByTestId('second-zone')).toHaveCount(0);

    await page.evaluate(() => (window as any).__setSecondZone('Asia/Kolkata'));
    await page.getByLabel('Start', { exact: true }).fill('09:00');
    await page.getByLabel('End', { exact: true }).fill('10:30');

    // UTC 09:00–10:30 on Kolkata's clock, live as the times are typed —
    // the same keystroke-commit the grid ghost follows. The zone's short
    // name varies by ICU, so it is matched as a family.
    const line = page.getByTestId('second-zone');
    await expect(line).toContainText('14:30–16:00');
    await expect(line).toContainText(/GMT\+5:30|IST/);

    // All-day silences it: a day is a day in every zone, and printing
    // "05:30–05:30" under a trip would be the line lying with digits.
    await page.getByText('All day').click();
    await expect(page.getByTestId('second-zone')).toHaveCount(0);
  });

  test('typing a fragment offers people from meeting history', async ({ page }) => {
    // "Right now I have to write them from memory or find them in mail"
    // (2026-08-23): the corpus is the store's own attendee history — the
    // harness stub plays that role — matched on name or address, exactly the
    // timezone picker's rule. Clicking a row adds the guest whole.
    await open(page, 'create');
    await page.getByLabel('Add guest').fill('isk');
    const list = page.getByRole('listbox', { name: 'People and contacts' });
    await expect(list).toBeVisible();
    await list.getByRole('option', { name: /Iskren Hadzhinedev/ }).click();
    await expect(page.locator('.guests')).toContainText('iskren.h@x3me.net');
    await expect(page.getByLabel('Add guest')).toHaveValue('');
    await expect(list).toHaveCount(0);

    // Someone already aboard is not offered again.
    await page.getByLabel('Add guest').fill('isk');
    await expect(list).toHaveCount(0);
  });

  test('the list answers to the keyboard, and Escape closes it, not the form', async ({ page }) => {
    await open(page, 'create');
    const input = page.getByLabel('Add guest');
    await input.fill('x3me');
    const list = page.getByRole('listbox', { name: 'People and contacts' });
    await expect(list).toBeVisible();

    // Escape with the list open is the list's alone — the form survives.
    await input.press('Escape');
    await expect(list).toHaveCount(0);
    await expect(page.locator('.pop')).toBeVisible();

    // Typing again re-opens; arrows walk it; Return takes the second row.
    await input.press('Backspace');
    await expect(list).toBeVisible();
    await input.press('ArrowDown');
    await input.press('ArrowDown');
    await input.press('Enter');
    await expect(page.locator('.guests')).toContainText('eva.m@x3me.net');
    // And nothing was saved by that Return — the form is still open.
    expect(await saves(page)).toEqual([]);
  });

  /**
   * "If autocomplete shows 1 entry, ENTER key should select it and apply it"
   * (2026-08-31, by request). Before this, Return on a name fragment took the
   * fragment: `shwet` is not an address, so the form refused it and the person
   * whose row was on screen went uninvited.
   */
  test('Return takes the only offer, without walking the list first', async ({ page }) => {
    await open(page, 'create');
    const input = page.getByLabel('Add guest');
    await input.fill('iskren');
    await expect(page.getByRole('listbox', { name: 'People and contacts' }))
      .toHaveCount(1);

    await input.press('Enter');
    await expect(page.locator('.guests')).toContainText('iskren.h@x3me.net');
    await expect(input).toHaveValue('');
    // A fragment is not an address, so the old answer was an error — there
    // must be none, and no save either.
    await expect(page.getByTestId('form-error')).toHaveCount(0);
    expect(await saves(page)).toEqual([]);
  });

  test('two offers still wait to be told which, and Add agrees with Return', async ({ page }) => {
    await open(page, 'create');
    const input = page.getByLabel('Add guest');
    // `x3me` matches both of the harness's people: picking one of them would
    // be the form deciding who gets invited.
    await input.fill('x3me');
    await input.press('Enter');
    await expect(page.getByTestId('form-error')).toBeVisible();
    await expect(page.locator('[data-guest]')).toHaveCount(0);

    // The button is the same rule, not a second one: narrowed to one person,
    // it takes that person rather than refusing the fragment again.
    await input.fill('eva');
    await page.getByRole('button', { name: 'Add', exact: true }).click();
    await expect(page.locator('.guests')).toContainText('eva.m@x3me.net');
  });

  test('a whole address beats a row that merely contains it', async ({ page }) => {
    // `eva.m@x3me.net` typed in full offers nothing (a picked value has no
    // list). The case that matters is an address that is a *prefix* of a
    // known one: the user spelled out somebody real, and Return must invite
    // who they wrote rather than the longer address underneath.
    await open(page, 'create');
    const input = page.getByLabel('Add guest');
    await input.fill('eva.m@x3me.ne');
    await expect(page.getByRole('listbox', { name: 'People and contacts' }))
      .toHaveCount(1);
    await input.press('Enter');
    // Not `eva.m@x3me.net`: what was typed is itself an address.
    await expect(page.locator('[data-guest="eva.m@x3me.ne"]')).toHaveCount(1);
    await expect(page.locator('[data-guest="eva.m@x3me.net"]')).toHaveCount(0);
  });

  const BANBURY =
    'Banbury Golf Course, 2626 South Marypost Place, Eagle, Idaho 83616, United States';

  test('typing a place fragment offers Photon-shaped hits, and a click fills the address', async ({ page }) => {
    await open(page, 'create');
    await page.getByLabel('Location').fill('Ba');
    const list = page.getByRole('listbox', { name: 'Places' });
    await expect(list).toBeVisible();
    await list.getByRole('option', { name: BANBURY }).click();
    await expect(page.getByLabel('Location')).toHaveValue(BANBURY);
    await expect(list).toHaveCount(0);
  });

  test('ArrowDown and Enter fill the highlighted place, and do not save', async ({ page }) => {
    await open(page, 'create');
    const input = page.getByLabel('Location');
    await input.fill('Ba');
    const list = page.getByRole('listbox', { name: 'Places' });
    await expect(list).toBeVisible();
    await input.press('ArrowDown');
    await input.press('Enter');
    await expect(input).toHaveValue(BANBURY);
    expect(await saves(page)).toEqual([]);
    await expect(page.locator('.pop')).toBeVisible();
  });

  test('Escape closes the place list and leaves the fragment; the form stays open', async ({ page }) => {
    await open(page, 'create');
    const input = page.getByLabel('Location');
    await input.fill('Ba');
    const list = page.getByRole('listbox', { name: 'Places' });
    await expect(list).toBeVisible();
    await input.press('Escape');
    await expect(list).toHaveCount(0);
    await expect(input).toHaveValue('Ba');
    await expect(page.locator('.pop')).toBeVisible();
  });

  test('a query with no hits shows no list; the typed text remains; Create still works', async ({ page }) => {
    await open(page, 'create');
    const input = page.getByLabel('Location');
    await input.fill('zzzznowhere');
    await expect(page.getByRole('listbox', { name: 'Places' })).toHaveCount(0);
    await expect(input).toHaveValue('zzzznowhere');
    await page.getByRole('button', { name: 'Create' }).click();
    const [saved] = await saves(page);
    expect(saved.fields.location).toBe('zzzznowhere');
  });

  test('plain Enter in Location saves when no suggestion is picked', async ({ page }) => {
    // The handler used to preventDefault every unmodified Enter, so a
    // Location field with no list swallowed the key that should Create.
    await open(page, 'create');
    const input = page.getByLabel('Location');
    await input.fill('zzzznowhere');
    await expect(page.getByRole('listbox', { name: 'Places' })).toHaveCount(0);
    await input.press('Enter');
    const [saved] = await saves(page);
    expect(saved.fields.location).toBe('zzzznowhere');
  });

  test('opening edit on a filled location does not search', async ({ page }) => {
    // The $effect used to read value.location, so 300 ms after open the
    // saved place went to search_places — and from there to Photon —
    // without a keystroke. 400 ms is the debounce plus a margin; this
    // is testing the absence of a timed hop, not guessing at layout.
    await open(page, 'edit-with-place');
    await expect(page.getByLabel('Location')).toHaveValue('Room 4A');
    await expect(page.getByRole('listbox', { name: 'Places' })).toHaveCount(0);
    await page.waitForTimeout(400);
    await expect(page.getByRole('listbox', { name: 'Places' })).toHaveCount(0);
    const n = await page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'search_places').length);
    expect(n).toBe(0);
  });

  test('a meeting URL typed into Location is not sent to search_places', async ({ page }) => {
    // Passcodes live in the query string. The typed text can still be
    // saved; it must not leave the machine as a Photon query.
    await open(page, 'create');
    const input = page.getByLabel('Location');
    await input.fill('https://us02web.zoom.us/j/123?pwd=secret');
    await page.waitForTimeout(400);
    const queries = await page.evaluate(() =>
      (window as any).__harness.calls
        .filter((c: any) => c.cmd === 'search_places')
        .map((c: any) => c.args.query));
    expect(queries).toEqual([]);
  });

  /** The time fields speak the app's clock, not the engine's, and since
   *  #111 they are `TimeField`, the task editor's own: a dial entry lands as
   *  storage, either clock is accepted on the way in, and an entry that is
   *  not a time is **marked and refused at Save** — the task editor's rule,
   *  which replaced snapping back to the last good time when the two forms
   *  took one picker (Plamen, 2026-09-17). The 12h rendering itself is
   *  pinned unit-side (timefmt.spec). */
  test('a time typed in either clock lands, and a typo is marked and refused', async ({ page }) => {
    await open(page, 'create');
    const start = page.getByLabel('Start', { exact: true });

    // `blur()` after each fill: commit rides `change`, which fires on
    // leaving the field — exactly what clicking Save does in real use.
    await start.fill('9:30 pm');
    await start.blur();
    await expect(start).toHaveValue('21:30');
    await page.getByLabel('End', { exact: true }).fill('22:00');
    await page.getByLabel('End', { exact: true }).blur();

    await start.fill('half past nine');
    await start.blur();
    await expect(start).toHaveValue('half past nine');
    await expect(start).toHaveAttribute('aria-invalid', 'true');
    await page.getByRole('button', { name: 'Create' }).click();
    expect(await saves(page)).toEqual([]);
    await expect(page.getByTestId('form-error')).toContainText('Type a time like 9:30 or 21:30');

    // An emptied field is not a time either: an event has a start.
    await start.fill('');
    await start.blur();
    await expect(start).toHaveAttribute('aria-invalid', 'true');

    await start.fill('9pm');
    await start.blur();
    await expect(start).toHaveValue('21:00');
    await expect(start).not.toHaveAttribute('aria-invalid', 'true');
    await page.getByRole('button', { name: 'Create' }).click();
    expect(await saves(page)).toHaveLength(1);
  });

  /** #111: a time can be picked, not only typed, and the End list says how
   *  long each choice makes the event. */
  test('start and end times are picked from a list, the end one with durations', async ({ page }) => {
    await open(page, 'create');
    const start = page.getByLabel('Start', { exact: true });
    const end = page.getByLabel('End', { exact: true });
    await start.fill('10:00');
    await start.blur();
    await end.fill('10:30');
    await end.blur();

    await start.click();
    const startList = page.getByRole('listbox', { name: 'Start options' });
    await expect(startList.locator('[data-active]')).toHaveText('10:00');
    await startList.getByRole('option', { name: '11:00', exact: true }).click();
    await expect(start).toHaveValue('11:00');

    await end.click();
    const endList = page.getByRole('listbox', { name: 'End options' });
    await expect(endList.getByRole('option', { name: /^11:30/ })).toContainText('30 min');
    await expect(endList.getByRole('option', { name: /^13:00/ })).toContainText('2 h');
    await expect(endList.getByRole('option', { name: /^10:30/ })).not.toContainText('min');
    await endList.getByRole('option', { name: /^12:30/ }).click();
    await expect(end).toHaveValue('12:30');
    // No clear button: an event always has a start and an end.
    await expect(page.getByRole('button', { name: 'Clear start' })).toHaveCount(0);

    await page.getByRole('button', { name: 'Create' }).click();
    expect(await saves(page)).toHaveLength(1);
  });

  /** One Escape closes the list and nothing behind it; the next closes the form. */
  test('Escape closes an open time list before the form', async ({ page }) => {
    await open(page, 'create');
    await page.getByLabel('Start', { exact: true }).click();
    await expect(page.getByRole('listbox', { name: 'Start options' })).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByRole('listbox', { name: 'Start options' })).toHaveCount(0);
    await expect(page.getByRole('dialog', { name: 'New event' })).toBeVisible();
    expect(await page.evaluate(() => (window as any).__cancels)).toBe(0);
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog', { name: 'New event' })).toHaveCount(0);
  });

  test('only writable calendars are offered', async ({ page }) => {
    // A subscribed holiday calendar is a `reader` and a room is a
    // `freeBusyReader`; `create_impl` refuses both server-side, so offering
    // either produces a Save that can only fail. Two unwritable roles, not
    // one, so a filter written as "anything but reader" is caught too.
    await open(page, 'create');
    await page.getByRole('button', { name: 'Calendar' }).click();
    const list = page.getByRole('listbox', { name: 'Calendar' });
    await expect(list.getByRole('option')).toHaveCount(2);
    await expect(list.getByRole('option', { name: 'Personal' })).toBeVisible();
    await expect(list.getByRole('option', { name: 'Team' })).toBeVisible();
    for (const name of FORM_UNWRITABLE_NAMES) {
      await expect(list.getByRole('option').filter({ hasText: name })).toHaveCount(0);
    }
    // One account offers every row, so no account heading earns its place —
    // the single-account rule the old select's `summary · email` suffix had.
    await expect(list.locator('.acct')).toHaveCount(0);
  });

  test('Escape closes the calendar list and not the form under it', async ({ page }) => {
    // The layering property every stacked panel here relies on: the form's
    // escape guard is registered first and checks the picker's own state, so
    // one press peels one layer. Both halves asserted — the list gone, the
    // dialog still standing — because closing both also "closes the list".
    await open(page, 'create');
    await page.getByRole('button', { name: 'Calendar' }).click();
    await expect(page.getByRole('listbox', { name: 'Calendar' })).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByRole('listbox', { name: 'Calendar' })).toHaveCount(0);
    await expect(page.getByRole('dialog', { name: 'New event' })).toBeVisible();
  });

  test('a connected Zoom account creates a meeting instead of requiring a pasted link', async ({ page }) => {
    await open(page, 'create-zoom');
    await page.getByLabel('Add video call').selectOption('zoom');
    await expect(page.getByText('A unique Zoom meeting will be created when you save.'))
      .toBeVisible();
    await expect(page.getByLabel('Zoom meeting link'))
      .toHaveAttribute('placeholder', 'Existing Zoom link (optional)');

    await page.getByRole('button', { name: 'Create' }).click();
    const [saved] = await saves(page);
    expect(saved.fields.conference).toBe('zoom');
    expect(saved.fields.location).toBeNull();
  });

  test('a create seeded with a calendar it cannot write to falls back to one it can', async ({ page }) => {
    // Filtering the option list is not filtering the value. Seeded with the
    // reader's id, the select rendered *blank* — no option matches — and Save
    // then sent that id with nothing on screen to say so. Task 10 chooses this
    // seed, so the shape is reachable from the next task rather than theoretical.
    await open(page, 'create-seeded-unwritable');
    await page.getByRole('button', { name: 'Calendar' }).click();
    await expect(page.getByRole('option', { name: 'Personal' }))
      .toHaveAttribute('aria-selected', 'true'); // FORM_FALLBACK_ID's summary
    await page.keyboard.press('Escape');

    await page.getByRole('button', { name: 'Create' }).click();
    const [saved] = await saves(page);
    // What is shown and what is saved have to agree; that is the property that
    // was broken, so both halves are asserted.
    expect(saved.calendarId).toBe(FORM_FALLBACK_ID);
    expect(saved.calendarId).not.toBe(FORM_UNWRITABLE_ID);
  });

  test('the calendar can be chosen on an edit, not only on a create', async ({ page }) => {
    // It could not, until `update_event` learned to re-file an event: the
    // control was disabled and the only way to change an event's calendar was
    // to delete it and make it again — losing its guests' answers with it.
    // Both arms in one spec: `disabled={false}` always would pass the edit
    // half on its own.
    await open(page, 'create');
    await expect(page.getByRole('button', { name: 'Calendar' })).toBeEnabled();

    await open(page, 'with-guests');
    await expect(page.getByRole('button', { name: 'Calendar' })).toBeEnabled();
  });

  test('an edit offers only the writable calendars of its own account', async ({ page }) => {
    // Across accounts there is no move — only a copy that takes a new event
    // id and re-invites every guest — so `update_event` refuses it
    // (`MOVE_ACROSS_ACCOUNTS`). An option that can only earn a refusal does
    // not belong in the list, the same rule that keeps a `reader` out of it.
    await open(page, 'edit-two-accounts');
    await page.getByRole('button', { name: 'Calendar' }).click();
    await expect(page.getByRole('option', { name: 'Personal' })).toBeVisible();
    await expect(page.getByRole('option', { name: 'Team' })).toBeVisible();
    await expect(page.getByRole('option', { name: FORM_OTHER_ACCOUNT_NAME }))
      .toHaveCount(0);
    for (const name of FORM_UNWRITABLE_NAMES) {
      await expect(page.getByRole('option', { name })).toHaveCount(0);
    }
  });

  test('an account with one writable calendar says why the event cannot move', async ({ page }) => {
    // Enabled here would open a list holding only the calendar the event is
    // already on — a control that can do nothing, which reads as broken
    // rather than as "there is nowhere to move it".
    await open(page, 'edit-only-one-calendar');
    const picker = page.getByRole('button', { name: 'Calendar' });
    await expect(picker).toBeDisabled();
    await expect(picker).toHaveAttribute(
      'title', 'There is no other calendar on this account to move this event to',
    );
  });

  test('choosing another calendar for a series settles the scope on all events', async ({ page }) => {
    // Neither Google's move nor a CalDAV collection can re-file one
    // occurrence and leave its siblings behind, so `update_event` refuses any
    // other scope. Deciding it here means the radios agree with what will
    // happen, instead of the user meeting the refusal after Save.
    await open(page, 'recurring-edit-two-accounts');
    const thisOne = page.getByRole('radio', { name: 'This event' });
    await expect(thisOne).toBeChecked();

    await page.getByRole('button', { name: 'Calendar' }).click();
    await page.getByRole('option', { name: 'Team' }).click();

    await expect(page.getByRole('radio', { name: 'All events' })).toBeChecked();
    await expect(thisOne).toBeDisabled();
    await expect(page.getByRole('radio', { name: 'This and following' })).toBeDisabled();
    await expect(page.getByTestId('move-series-note')).toBeVisible();
  });

  test('the chosen calendar is what an edit saves', async ({ page }) => {
    // The picker's value has to reach `update_event` as `targetCalendarId`;
    // an enabled control whose choice is dropped on the way is the failure
    // this whole feature exists to end.
    await open(page, 'edit-two-accounts');
    await page.getByRole('button', { name: 'Calendar' }).click();
    await page.getByRole('option', { name: 'Team' }).click();
    await page.getByRole('button', { name: 'Save' }).click();

    const [saved] = await saves(page);
    expect(saved.calendarId).toBe(2); // 'Team'
  });

  test('moving the start date takes the end date with it', async ({ page }) => {
    // Otherwise changing the date of an ordinary one-hour meeting leaves the
    // end date on the old day and Save refuses a range the user never asked
    // for. Asserted through to the saved instants, not just the input: the
    // point is that the save is *accepted* and lands on the new day.
    await open(page, 'create');
    await page.getByLabel('Date', { exact: true }).fill('2026-08-12');
    await expect(page.getByLabel('End date', { exact: true })).toHaveValue('2026-08-12');

    await page.getByRole('button', { name: 'Create' }).click();
    const [saved] = await saves(page);
    // 09:30 on 12 Aug 2026, UTC — the project's `timezoneId`.
    expect(saved.fields.when.kind).toBe('timed');
    expect(saved.fields.when.startMs).toBe(Date.UTC(2026, 7, 12, 9, 30));
    expect(saved.fields.when.endMs).toBe(Date.UTC(2026, 7, 12, 10, 30));
  });

  test('save is refused when the end is before the start', async ({ page }) => {
    // Refused, not corrected. Silently swapping the ends would save something
    // nobody asked for, and on an event with guests mail it to all of them.
    await open(page, 'end-before-start');
    await page.getByRole('button', { name: 'Create' }).click();
    // Nothing saved, asserted first: that is the safety property, and it is
    // the one whose failure names the actual defect. Telling the user why
    // matters too, but a form that saved a backwards event and then apologised
    // would still have saved it.
    expect(await saves(page)).toEqual([]);
    await expect(page.getByTestId('form-error')).toBeVisible();
  });

  /**
   * §7.3, driven through the real inputs.
   *
   * `eventform.spec.ts` proves `timeProblem` answers; this proves the **form
   * asks it and shows the answer**, which is a different claim and the one the
   * defect was about. A spec pointed only at the function stays green if the
   * save handler stops calling it — the same trap §7.2 was caught by.
   */
  test.describe('a time typed into an hour that does not exist', () => {
    // Santiago's clocks go forward 00:00 -> 01:00 on 6 Sep 2026, so that day
    // has no 00:30. **The browser's zone**: a skipped hour is a property of the
    // clock being typed into, and a fixture in a zone with no transition that
    // day would pass against the old code.
    test.use({ timezoneId: 'America/Santiago' });

    test('save is refused, the reason is shown, and the field is marked', async ({ page }) => {
      await open(page, 'create');

      await page.getByLabel('Date', { exact: true }).fill('2026-09-06');
      await page.getByLabel('Start', { exact: true }).fill('00:30');
      await page.getByRole('button', { name: 'Create' }).click();

      // The safety property first: nothing was written. A form that saved an
      // event an hour from where it was typed and then explained itself would
      // still have saved it.
      expect(await saves(page)).toEqual([]);

      const err = page.getByTestId('form-error');
      await expect(err).toBeVisible();
      // The time, the date, and the reason. Without the reason this names a
      // fact about the user's calendar that reads like a bug in the app.
      await expect(err).toContainText('00:30');
      await expect(err).toContainText('2026-09-06');
      await expect(err).toContainText('clocks go forward');

      // Marked, not only described. Nothing else on this form looks wrong, so
      // pointing at the field is most of the help.
      await expect(page.getByLabel('Start', { exact: true })).toHaveAttribute('aria-invalid', 'true');
      await expect(page.getByLabel('End', { exact: true })).not.toHaveAttribute('aria-invalid', 'true');
    });

    test('a real time on the same day saves', async ({ page }) => {
      // The control, and it is not decoration: every assertion above is
      // satisfied by a form that refuses everything on a transition date.
      await open(page, 'create');

      await page.getByLabel('Date', { exact: true }).fill('2026-09-06');
      await page.getByLabel('Start', { exact: true }).fill('01:30');
      await page.getByLabel('End', { exact: true }).fill('02:00');
      await page.getByRole('button', { name: 'Create' }).click();

      expect(await saves(page)).toHaveLength(1);
      await expect(page.getByTestId('form-error')).toBeHidden();
    });
  });

  test('an unrepresentable repeat rule is shown as a disabled Custom option', async ({ page }) => {
    // Spec §6's UI half. `write::repeat_from_rrule` answered `custom` for this
    // last-Friday rule, and the form's job is to show what it cannot rewrite
    // rather than quietly present it as something it can.
    await open(page, 'custom-repeat');
    const select = page.getByLabel('Repeat', { exact: true });
    await expect(select).toHaveValue('custom');

    const custom = select.locator('option[value="custom"]');
    // The *entry* is disabled; the select is not. Disabling the select would
    // make the rule unchangeable rather than un-clobberable, and the whole
    // design is that replacing it stays possible as an explicit act.
    //
    // Asserted through the DOM property rather than `toBeDisabled()`, which
    // resolves disabledness through the ARIA state and reports an `<option>`
    // carrying a real `disabled` attribute as enabled. The property is what
    // actually makes the entry unselectable, so it is what is worth asserting.
    expect(await custom.evaluate((el) => (el as HTMLOptionElement).disabled)).toBe(true);
    await expect(select.locator('option:not([disabled])')).toHaveCount(6);
    await expect(select).toBeEnabled();
    // In words, not as the raw rule: `RRULE:FREQ=MONTHLY;BYDAY=-1FR` is not
    // something to ask a user to read before deciding whether to replace it.
    await expect(custom).toHaveText('Custom · Monthly on the last Friday');
    // And no "Every" beside it: a custom rule's interval, if it has one, is
    // part of the rule the form cannot write, not a field it can offer.
    await expect(page.getByLabel('Repeat every', { exact: true })).toHaveCount(0);
  });

  test('Weekly exposes SMTWRFS buttons and saves the pushed day pattern', async ({ page }) => {
    await open(page, 'create');
    await page.getByLabel('Repeat', { exact: true }).selectOption('weekly');

    const days = page.getByRole('group', { name: 'Repeat on' });
    await expect(days.getByRole('button')).toHaveCount(7);
    await expect(days.getByRole('button', { name: 'Wednesday' })).toHaveAttribute('aria-pressed', 'true');
    await days.getByRole('button', { name: 'Monday' }).click();
    await days.getByRole('button', { name: 'Friday' }).click();

    await page.getByRole('button', { name: 'Create' }).click();
    const [saved] = await saves(page);
    expect(saved.fields.repeat).toBe('weekly');
    expect(saved.fields.weeklyDays).toEqual(['MO', 'WE', 'FR']);
  });

  test('a repeating event can end on a date or after a number of occurrences', async ({ page }) => {
    await open(page, 'create');
    await page.getByLabel('Repeat', { exact: true }).selectOption('weekly');

    const ends = page.getByLabel('Repeat ends');
    await expect(ends).toHaveValue('never');
    await ends.selectOption('on');
    // `exact`, because the field's own picker button names the field it
    // opens — as it must, for anyone listening rather than looking — and
    // accessible-name matching is a substring match by default.
    await page.getByLabel('Repeat end date', { exact: true }).fill('2026-09-30');
    await page.getByRole('button', { name: 'Create' }).click();
    let [saved] = await saves(page);
    expect(saved.fields.repeatEnd).toEqual({ kind: 'on', date: '2026-09-30' });

    await open(page, 'create');
    await page.getByLabel('Repeat', { exact: true }).selectOption('daily');
    await page.getByLabel('Repeat ends').selectOption('after');
    await page.getByLabel('Number of occurrences').fill('12');
    await page.getByRole('button', { name: 'Create' }).click();
    [saved] = (await saves(page)).slice(-1);
    expect(saved.fields.repeatEnd).toEqual({ kind: 'after', count: 12 });
  });

  test('an invalid repeat ending is named and never saved', async ({ page }) => {
    await open(page, 'create');
    await page.getByLabel('Repeat', { exact: true }).selectOption('daily');
    await page.getByLabel('Repeat ends').selectOption('after');
    await page.getByLabel('Number of occurrences').fill('0');
    await page.getByRole('button', { name: 'Create' }).click();
    await expect(page.getByTestId('form-error')).toContainText('at least 1 occurrence');
    expect(await saves(page)).toEqual([]);
  });

  /** "Every N" (#181): the fortnightly meeting, made from the form — with
   *  the weekly days and an ending beside it, because the interval has to
   *  travel with every other part of the rule, not instead of one. */
  test('Every N saves an interval with the weekly days and the ending', async ({ page }) => {
    await open(page, 'create');
    await page.getByLabel('Repeat', { exact: true }).selectOption('weekly');
    const every = page.getByLabel('Repeat every', { exact: true });
    await expect(every).toHaveValue('1');
    await expect(page.locator('.aftercount', { has: every })).toHaveText('week');
    await every.fill('2');
    await expect(page.locator('.aftercount', { has: every })).toHaveText('weeks');
    await page.getByRole('group', { name: 'Repeat on' }).getByRole('button', { name: 'Friday' }).click();
    await page.getByLabel('Repeat ends').selectOption('after');
    await page.getByLabel('Number of occurrences').fill('6');

    await page.getByRole('button', { name: 'Create' }).click();
    const [saved] = await saves(page);
    expect(saved.fields).toMatchObject({
      repeat: 'weekly', repeatInterval: 2, weeklyDays: ['WE', 'FR'],
      repeatEnd: { kind: 'after', count: 6 },
    });
  });

  /** Every one is the default, and it is said by sending nothing: the
   *  backend writes no INTERVAL part for an absent one. Proved by the key's
   *  absence on each cadence that offers the field. */
  test('Every 1 sends no interval at all', async ({ page }) => {
    for (const repeat of ['daily', 'weekly', 'monthly', 'yearly']) {
      await open(page, 'create');
      await page.getByLabel('Repeat', { exact: true }).selectOption(repeat);
      await expect(page.getByLabel('Repeat every', { exact: true })).toHaveValue('1');
      await page.getByRole('button', { name: 'Create' }).click();
      const [saved] = (await saves(page)).slice(-1);
      expect(saved.fields.repeat, repeat).toBe(repeat);
      expect(Object.keys(saved.fields), repeat).not.toContain('repeatInterval');
    }
  });

  /** Every weekday is a cadence of its own and offers no "Every". Leaving a
   *  fortnightly series for it must not carry the hidden 2 along: the
   *  backend refuses that pair rather than guess which one was meant. */
  test('Every weekday offers no interval, and leaving a fortnightly rule for it sends none', async ({ page }) => {
    await open(page, 'create');
    await page.getByLabel('Repeat', { exact: true }).selectOption('weekdays');
    await expect(page.getByLabel('Repeat every', { exact: true })).toHaveCount(0);

    await open(page, 'fortnightly-edit');
    await page.getByLabel('Repeat', { exact: true }).selectOption('weekdays');
    await page.getByRole('button', { name: 'Save' }).click();
    const [saved] = await saves(page);
    expect(saved.fields.repeat).toBe('weekdays');
    expect(Object.keys(saved.fields)).not.toContain('repeatInterval');
  });

  test('an invalid interval is named and never saved', async ({ page }) => {
    for (const typed of ['0', '1000', '']) {
      await open(page, 'create');
      await page.getByLabel('Repeat', { exact: true }).selectOption('daily');
      const every = page.getByLabel('Repeat every', { exact: true });
      await every.fill(typed);
      await page.getByRole('button', { name: 'Create' }).click();
      await expect(page.getByTestId('form-error'), typed).toHaveText(
        'Repeat every must be a whole number from 1 to 999.',
      );
      await expect(every, typed).toHaveAttribute('aria-invalid', 'true');
      expect(await saves(page), typed).toEqual([]);
    }
  });

  /** **Editing a fortnightly series shows it, and saving keeps it** (#181).
   *  Every control reads the backend's answer — Weekly, every 2 weeks, Tue
   *  and Thu, after 8 — and a save that changes only the ending re-sends the
   *  interval with it. That save rewrites the whole rule, so without the
   *  interval the meeting would quietly become weekly. */
  test('a fortnightly series opens as every 2 weeks, and a new ending keeps the interval', async ({ page }) => {
    await open(page, 'fortnightly-edit');
    await expect(page.getByLabel('Repeat', { exact: true })).toHaveValue('weekly');
    await expect(page.getByLabel('Repeat every', { exact: true })).toHaveValue('2');
    const days = page.getByRole('group', { name: 'Repeat on' });
    await expect(days.getByRole('button', { name: 'Tuesday' })).toHaveAttribute('aria-pressed', 'true');
    await expect(days.getByRole('button', { name: 'Thursday' })).toHaveAttribute('aria-pressed', 'true');
    await expect(days.getByRole('button', { name: 'Wednesday' })).toHaveAttribute('aria-pressed', 'false');
    await expect(page.getByLabel('Number of occurrences')).toHaveValue('8');

    await page.getByLabel('Number of occurrences').fill('10');
    await page.getByRole('button', { name: 'Save' }).click();
    const [saved] = await saves(page);
    expect(saved.fields).toMatchObject({
      repeat: 'weekly', repeatInterval: 2, weeklyDays: ['TU', 'TH'],
      repeatEnd: { kind: 'after', count: 10 },
    });
  });

  /** The two other edits to a fortnightly series: one that leaves Repeat
   *  alone sends no rule at all, so the series' own line stays exactly as
   *  the server holds it; one that changes only the interval sends the
   *  whole rule, days and ending included. Each against the other, or a form
   *  that always or never sent the rule would pass one of them. */
  test('a fortnightly edit sends no rule untouched, and the whole rule when only the interval moves', async ({ page }) => {
    await open(page, 'fortnightly-edit');
    await page.getByLabel('Title').fill('Sprint review (moved room)');
    await page.getByRole('button', { name: 'Save' }).click();
    let [saved] = await saves(page);
    expect(Object.keys(saved.fields)).not.toContain('repeat');
    expect(Object.keys(saved.fields)).not.toContain('repeatInterval');

    await open(page, 'fortnightly-edit');
    await page.getByLabel('Repeat every', { exact: true }).fill('3');
    await page.getByRole('button', { name: 'Save' }).click();
    [saved] = (await saves(page)).slice(-1);
    expect(saved.fields).toMatchObject({
      repeat: 'weekly', repeatInterval: 3, weeklyDays: ['TU', 'TH'],
      repeatEnd: { kind: 'after', count: 8 },
    });
  });

  test('an event with guests says the choice is on the buttons, not on Save', async ({ page }) => {
    // **This replaces "Saving will notify 4 guests."** That sentence was true
    // when `update_event` was handed `all` unconditionally; spec §3 makes it a
    // choice, so a warning that states an outcome would now be describing one
    // of the two buttons. The count still excludes the person doing the saving
    // — the fixture has five attendees for exactly that reason.
    await open(page, 'with-guests');
    await expect(page.getByTestId('guest-notice')).toContainText('4 guests');
  });

  test('a description is rendered as text, never as markup', async ({ page }) => {
    // Anyone who knows the user's email can put an event on their calendar,
    // description included, and this webview can invoke Tauri commands.
    await open(page, 'nasty-description');
    await expect(page.locator('img')).toHaveCount(0);
    // And byte for byte: sanitising on the way *in* would rewrite what the
    // author typed and then save the rewrite back over the real event —
    // `stripTags` alone would leave this field empty.
    await expect(page.getByLabel('Description', { exact: true }))
      .toHaveValue('<img src=x onerror=alert(1)>');
  });

  test('a new event opens at the next half hour', async ({ page }) => {
    // 09:12 frozen, so 09:30 is a rounding rather than an echo of the clock.
    await open(page, 'create');
    await expect(page.getByLabel('Date', { exact: true })).toHaveValue('2026-08-05');
    await expect(page.getByLabel('Start', { exact: true })).toHaveValue('09:30');
    await expect(page.getByLabel('End', { exact: true })).toHaveValue('10:30');
  });

  test('a recurring edit offers three scopes and says what All events does', async ({ page }) => {
    // "All events" on a time change shifts the whole series rather than
    // pinning every occurrence to the edited date — deliberate (the
    // alternative drops occurrences before the clicked one) and impossible to
    // infer from three radio labels.
    await open(page, 'recurring-edit');
    await expect(page.getByRole('radio')).toHaveCount(3);
    await expect(page.getByRole('radio', { name: 'This event' })).toBeChecked();
    await expect(page.getByTestId('all-events-note')).toHaveCount(0);

    await page.getByRole('radio', { name: 'All events' }).check();
    await expect(page.getByTestId('all-events-note')).toContainText('every occurrence an hour later');
  });

  test('Ctrl+Enter saves an edit from inside a text field', async ({ page }) => {
    await open(page, 'custom-repeat');
    await page.getByLabel('Description', { exact: true }).fill('Ready to send');

    await page.keyboard.press('Control+Enter');
    const [saved] = await saves(page);
    expect(saved.fields.description).toBe('Ready to send');
    expect(await saves(page)).toHaveLength(1);
  });

  test('Ctrl+Enter keeps the guest notification choice in the save path', async ({ page }) => {
    await open(page, 'with-guests');

    await page.keyboard.press('Control+Enter');
    await expect(page.getByRole('dialog', { name: 'Save event' })).toBeVisible();
    expect(await saves(page)).toEqual([]);
  });

  test('a one-off event offers no scope choice', async ({ page }) => {
    // Without this the scope spec above passes on a form that always shows
    // three radios, whatever it was given.
    await open(page, 'with-guests');
    await expect(page.getByRole('radio')).toHaveCount(0);
  });

  test('a multi-day all-day event keeps its last day, and saves it back unchanged', async ({ page }) => {
    // Google's `end.date` is exclusive and so is the store's `end_ms`: a
    // three-day trip starting Mon 10 Aug ends at midnight on Thu 13th. Showing
    // that date reads a day long; sending back the date shown shortens the trip
    // by a day and mails everyone about it. Both ends are asserted, because
    // converting on only one side is the failure that looks right on screen.
    await open(page, 'multi-day-all-day');
    await expect(page.getByLabel('First day', { exact: true })).toHaveValue(TRIP_FIRST_DAY);
    await expect(page.getByLabel('Last day', { exact: true })).toHaveValue(TRIP_LAST_DAY);

    await page.getByRole('button', { name: 'Save' }).click();
    const [saved] = await saves(page);
    expect(saved.fields.when.kind).toBe('allDay');
    // Still the exclusive end, now named as the date it always was. Playwright
    // pins `timezoneId: 'UTC'`, so this is the same assertion in a different
    // unit — which is exactly why the zone-crossing version of it belongs in a
    // describe of its own, and does not exist yet.
    expect(saved.fields.when.endDate).toBe(TRIP_END_DATE);
  });

  test('saving without touching Repeat sends no rule at all', async ({ page }) => {
    // The property the whole `custom` design rests on: an absent `repeat` means
    // "the user did not touch Repeat", and the existing rule is left alone.
    // Sending `custom` — or anything else — would rewrite a fortnightly meeting
    // as something omacal can express, for the whole guest list.
    await open(page, 'custom-repeat');
    await page.getByRole('button', { name: 'Save' }).click();
    const [saved] = await saves(page);
    expect(Object.keys(saved.fields)).not.toContain('repeat');
  });

  test('choosing another repeat option sends the overwrite explicitly', async ({ page }) => {
    // The other half: leaving an untouched rule alone must not turn into never
    // being able to change one.
    await open(page, 'custom-repeat');
    await page.getByLabel('Repeat', { exact: true }).selectOption('weekly');
    await page.getByRole('button', { name: 'Save' }).click();
    const [saved] = await saves(page);
    expect(saved.fields.repeat).toBe('weekly');
    expect(saved.fields.weeklyDays).toEqual(['WE']);
  });

  /**
   * **A closed panel stops listening — and this is the only spec that can say
   * so.**
   *
   * `escapeCloses` puts the handler on `window`, which it must: focus does not
   * stay put, and nothing short of `window` hears Escape from `<body>`. The
   * price is that the component now owns removing it, where five
   * `<svelte:window>` elements used to have Svelte own it — unprovable but
   * unbreakable. This is what buys that guarantee back.
   *
   * The leak is invisible while the panel is *closed*, because every call
   * site's guard reads false. It is visible when a panel is destroyed while
   * **open**: the closure still captures the state it had, the guard still
   * passes, and the parent is told to close a component that no longer exists.
   *
   * That shape has already cost this project a real defect one layer over — a
   * drag whose `window` handlers outlived their grid sent a write to Google
   * from a view the user had left. Counted rather than flagged, because a
   * boolean cannot tell one call from two.
   */
  test('a form destroyed by Escape does not answer the next one', async ({ page }) => {
    await open(page, 'create');
    const cancels = () => page.evaluate(() => (window as any).__cancels as number);

    await page.keyboard.press('Escape');
    await expect(page.locator('.pop')).toHaveCount(0);
    expect(await cancels(), 'the first Escape closes it').toBe(1);

    // The form is gone. A listener that outlived it would answer this one too.
    await page.keyboard.press('Escape');
    expect(await cancels(), 'a destroyed form must not still be listening').toBe(1);
  });

  // --- The guest list (spec §1, §4, §5) ------------------------------------

  /** The rows currently on the form, by address. */
  const guestRows = (page: import('@playwright/test').Page) =>
    page.locator('[data-guest]');

  /** Types `address` into the add field and presses Add. */
  const addGuest = async (page: import('@playwright/test').Page, address: string) => {
    await page.getByLabel('Add guest', { exact: true }).fill(address);
    await page.getByRole('button', { name: 'Add', exact: true }).click();
  };

  /** Answers the notify choice: presses the form's own action, then the
   *  panel's. Both names, because the two differ on a create — the form says
   *  `Create` and so does the panel under it (see `SaveConfirm`'s `verb`). */
  const answerNotify = async (
    page: import('@playwright/test').Page,
    button: string,
    action = 'Save',
  ) => {
    await page.getByRole('button', { name: action, exact: true }).click();
    await page.getByRole('button', { name: button, exact: true }).click();
  };

  test('the guest list shows everyone on the event, the user included', async ({ page }) => {
    // Five rows, not four. The *notice* excludes the person doing the saving
    // because it counts who gets an email; the list is what the event's
    // attendees would become, and leaving yourself out of that would take you
    // off the event on the next save.
    await open(page, 'with-guests');
    await expect(guestRows(page)).toHaveCount(5);
    await expect(page.locator('[data-guest="me@x.com"]')).toBeVisible();
  });

  /**
   * **The guest editor is on the create path.**
   *
   * It was gated behind `initial.isEdit` for as long as `create_impl` refused
   * a create carrying guests — a form offering what the write path refuses is
   * a form that can only disappoint. Both are gone; this is the witness that
   * the *form* half actually went.
   */
  test('a create can invite somebody', async ({ page }) => {
    await open(page, 'create-guests');
    await expect(page.getByTestId('guests')).toBeVisible();

    await addGuest(page, 'ana@x.com');
    await expect(guestRows(page)).toHaveCount(1);

    await answerNotify(page, 'Create without notifying', 'Create');

    const [saved] = await saves(page);
    expect(saved.fields.guests).toEqual([{ email: 'ana@x.com', optional: false }]);
  });

  /**
   * Issue #114, and the three things that make a CalDAV attendee not a Google
   * guest: the word, the addresses it takes, and who gets told.
   *
   * The `urn:uuid:` row is the reporter's own example. Google's form refuses
   * it and should — it has to mail the thing — but on CalDAV it is a legal
   * attendee, and a form that insisted on a mailbox would refuse a value the
   * server itself may have written.
   */
  test('a CalDAV event takes attendees, any calendar address, and mails nobody', async ({ page }) => {
    await open(page, 'create-attendees');
    const card = page.getByTestId('guests');
    await expect(card).toContainText('Attendees');
    await expect(page.getByTestId('attendee-hint'))
      .toContainText('OmaCal does not send invitations');

    await page.getByLabel('Add attendee', { exact: true }).fill('ada@example.com');
    await page.getByRole('button', { name: 'Add', exact: true }).click();
    await page.getByLabel('Add attendee', { exact: true }).fill('urn:uuid:12345678');
    await page.getByRole('button', { name: 'Add', exact: true }).click();
    await expect(guestRows(page)).toHaveCount(2);

    // The name is separate from the address, which is the only readable half
    // a `urn:uuid:` attendee has.
    await page.getByLabel('Name: urn:uuid:12345678').fill('Ali');

    await page.getByLabel('Title', { exact: true }).fill('Standup');
    await page.getByRole('button', { name: 'Create', exact: true }).click();

    // No notify choice on CalDAV: there is nothing to send, so nothing to ask.
    const [saved] = await saves(page);
    expect(saved.notify).toBe('none');
    expect(saved.fields.guests).toEqual([
      { email: 'ada@example.com', optional: false },
      { email: 'urn:uuid:12345678', optional: false, displayName: 'Ali' },
    ]);
  });

  /** A typo is still a typo. The rule widened to "a calendar user address",
   *  not to "anything", and the refusal names what would be accepted. */
  test('a CalDAV attendee still has to be an address', async ({ page }) => {
    await open(page, 'create-attendees');
    await page.getByLabel('Add attendee', { exact: true }).fill('ada');
    await page.getByRole('button', { name: 'Add', exact: true }).click();
    await expect(page.getByTestId('form-error')).toContainText('is not an address');
    await expect(guestRows(page)).toHaveCount(0);
  });

  /** A create with nobody on it must not grow a dialog. Nobody to tell means
   *  nothing to choose between, and the save goes straight out — the same
   *  shortcut an edit takes, now reached through `mailableGuests`. */
  test('a create with no guests still saves without asking', async ({ page }) => {
    await open(page, 'create-guests');
    await page.getByLabel('Title', { exact: true }).fill('Lunch');
    await page.getByRole('button', { name: 'Create', exact: true }).click();

    const [saved] = await saves(page);
    expect(saved.notify).toBe('none');
    expect(saved.fields.guests).toBeUndefined();
  });

  /** Both answers, because a panel wired to one constant passes either half
   *  alone — and `all` is the only one that mails anybody. */
  test('a create asks before it notifies, and carries the answer', async ({ page }) => {
    for (const [button, expected] of [
      ['Create without notifying', 'none'],
      ['Create and notify guests', 'all'],
    ] as const) {
      await open(page, 'create-guests');
      await addGuest(page, 'ana@x.com');
      await answerNotify(page, button, 'Create');

      const [saved] = await saves(page);
      expect(saved.notify, button).toBe(expected);
    }
  });

  /** The panel says what the button under it will do. "Save" on a form whose
   *  own action reads "Create" is a small lie in the one dialog whose entire
   *  job is to be unambiguous about mailing other people. Both arms, because
   *  a `verb` hardcoded either way passes one of them. */
  test('the notify panel says Create on a create and Save on an edit', async ({ page }) => {
    await open(page, 'create-guests');
    await addGuest(page, 'ana@x.com');
    await page.getByRole('button', { name: 'Create', exact: true }).click();
    await expect(page.getByRole('dialog', { name: 'Create event' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Create without notifying' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Create and notify guests' })).toBeVisible();

    await open(page, 'with-guests');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(page.getByRole('dialog', { name: 'Save event' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Save without notifying' })).toBeVisible();
  });

  /** A new event with guests is an invitation: telling them is what
   *  creating it is for, so notifying is the primary choice there (Plamen,
   *  2026-11-19), as Quick Add's direct create already does. An edit that
   *  leaves the time and place alone keeps "without notifying" primary:
   *  mailing everyone about a typo fix is the outcome that choice exists to
   *  prevent. */
  test('notifying is primary on a create, and not on an untouched edit', async ({ page }) => {
    await open(page, 'create-guests');
    await addGuest(page, 'ana@x.com');
    await page.getByRole('button', { name: 'Create', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Create and notify guests' })).toHaveClass(/\bprimary\b/);
    await expect(page.getByRole('button', { name: 'Create without notifying' })).not.toHaveClass(/\bprimary\b/);

    await open(page, 'with-guests');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Save without notifying' })).toHaveClass(/\bprimary\b/);
    await expect(page.getByRole('button', { name: 'Save and notify guests' })).not.toHaveClass(/\bprimary\b/);
  });

  /** An edit that changes when or where is news the guests act on, and
   *  guests outside Google learn of it only from the email: notifying is the
   *  default answer, as it is for a drag (Plamen, 2026-11-20). A title fix
   *  keeps not notifying first. Each arm against the other, or a panel that
   *  always or never put notifying first would pass. */
  test('an edit that moves the event or its place puts notifying first', async ({ page }) => {
    const primaryAfter = async (edit: () => Promise<void>) => {
      await open(page, 'with-guests');
      await edit();
      await page.getByRole('button', { name: 'Save', exact: true }).click();
      const notify = page.getByRole('button', { name: 'Save and notify guests' });
      const quiet = page.getByRole('button', { name: 'Save without notifying' });
      await expect(notify).toBeVisible();
      return (await notify.getAttribute('class'))?.match(/\bprimary\b/) ? 'notify'
        : (await quiet.getAttribute('class'))?.match(/\bprimary\b/) ? 'quiet' : 'neither';
    };
    expect(await primaryAfter(async () => {
      await page.getByLabel('Start', { exact: true }).fill('11:00');
      await page.getByLabel('End', { exact: true }).fill('12:00');
    }), 'a new time').toBe('notify');
    expect(await primaryAfter(async () => {
      await page.getByLabel('Location').fill('Room 4');
    }), 'a new place').toBe('notify');
    expect(await primaryAfter(async () => {
      await page.getByLabel('Title').fill('A typo fixed');
    }), 'a title fix').toBe('quiet');
    expect(await primaryAfter(async () => {}), 'nothing changed').toBe('quiet');
  });

  /** Every 2 weeks to every 3 is a new schedule for everyone on it — the
   *  same news as a new time — so notifying comes first (#181). The title
   *  fix on the same series is the other arm. */
  test('changing only how far apart a series repeats puts notifying first', async ({ page }) => {
    const primaryAfter = async (edit: () => Promise<void>) => {
      await open(page, 'fortnightly-with-guests');
      await edit();
      await page.getByRole('button', { name: 'Save', exact: true }).click();
      const notify = page.getByRole('button', { name: 'Save and notify guests' });
      const quiet = page.getByRole('button', { name: 'Save without notifying' });
      await expect(notify).toBeVisible();
      return (await notify.getAttribute('class'))?.match(/\bprimary\b/) ? 'notify'
        : (await quiet.getAttribute('class'))?.match(/\bprimary\b/) ? 'quiet' : 'neither';
    };
    expect(await primaryAfter(async () => {
      await page.getByLabel('Repeat every', { exact: true }).fill('3');
    }), 'a new interval').toBe('notify');
    expect(await primaryAfter(async () => {
      await page.getByLabel('Title').fill('A typo fixed');
    }), 'a title fix').toBe('quiet');
  });

  test('an address typed in is added, and reaches the save', async ({ page }) => {
    await open(page, 'with-guests');
    await addGuest(page, 'dan@x.com');
    await expect(guestRows(page)).toHaveCount(6);

    await answerNotify(page, 'Save without notifying');
    const [saved] = await saves(page);
    expect(saved.fields.guests.map((g: any) => g.email)).toContain('dan@x.com');
    // And everyone who was already there is still there: `attendees` is a
    // whole-list replace, so a payload carrying only the new person removes
    // the rest.
    expect(saved.fields.guests).toHaveLength(6);
  });

  /** An address typed and left in the field is a guest, not a draft to
   *  throw away: Save adds it, as Return or Add would, before saving. It
   *  used to be dropped without a word, and the meeting saved without the
   *  person the user had just typed. An address that is not one stops the
   *  save, with the field marked. */
  test('an address left in the field when Save is clicked is added, not dropped', async ({ page }) => {
    await open(page, 'with-guests');
    await page.getByLabel('Add guest', { exact: true }).fill('dan@x.com');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await answerNotify(page, 'Save without notifying');
    const [saved] = await saves(page);
    expect(saved.fields.guests.map((g: any) => g.email)).toContain('dan@x.com');

    await open(page, 'with-guests');
    await page.getByLabel('Add guest', { exact: true }).fill('not an address');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(page.getByText('not an address is not an email address.')).toBeVisible();
    expect(await saves(page)).toHaveLength(0);
  });

  test('Return in the address field adds a guest rather than saving', async ({ page }) => {
    // The field lives inside the `<form>`, so an unhandled Return submits it —
    // saving an event with a half-typed guest list and, on an event with
    // guests, opening the notify choice for a change the user had not finished
    // making.
    await open(page, 'with-guests');
    await page.getByLabel('Add guest', { exact: true }).fill('dan@x.com');
    await page.getByLabel('Add guest', { exact: true }).press('Enter');

    await expect(guestRows(page)).toHaveCount(6);
    expect(await saves(page), 'Return must not have saved anything').toEqual([]);
  });

  /**
   * §5: **refused in the form, before Save** — never by a 400 from Google,
   * which arrives after the user has stopped looking.
   */
  test('an address that is not one is refused, and adds no row', async ({ page }) => {
    await open(page, 'with-guests');
    await addGuest(page, 'not-an-address');

    await expect(page.getByTestId('form-error')).toBeVisible();
    await expect(guestRows(page)).toHaveCount(5);
    // Marked as well as described, the same rule the time fields follow: the
    // message says what is wrong and the field says which one.
    await expect(page.getByLabel('Add guest', { exact: true }))
      .toHaveAttribute('aria-invalid', 'true');
  });

  /** §5: a duplicate is a no-op — not an error, and not a second row. */
  test('an address already invited adds no second row and no error', async ({ page }) => {
    await open(page, 'with-guests');
    await addGuest(page, 'ANA@x.com');

    await expect(guestRows(page)).toHaveCount(5);
    await expect(page.getByTestId('form-error')).toHaveCount(0);
  });

  /** §5: **the organizer cannot be removed.** Google refuses it, so the control
   *  is absent rather than present and disappointing. */
  test('the organizer has no remove control, and everyone else does', async ({ page }) => {
    await open(page, 'with-guests');
    await expect(
      page.locator('[data-guest="ana@x.com"]').getByRole('button'),
      'Ana is the organizer',
    ).toHaveCount(0);
    await expect(page.locator('[data-guest="petya@x.com"]').getByRole('button')).toHaveCount(1);
  });

  test('marks the organizer in the edit form guest list and ignores machine addresses', async ({ page }) => {
    await open(page, 'with-guests');
    await expect(page.locator('[data-guest="ana@x.com"] .addr')).toHaveText('ana@x.com (organizer)');
    await expect(page.locator('[data-guest="me@x.com"] .addr')).toHaveText('me@x.com (you)');
    await expect(page.locator('[data-guest="petya@x.com"] .addr')).toHaveText('petya@x.com');

    await open(page, 'free-private');
    await expect(page.locator('[data-guest="me@x.com"] .addr')).toHaveText('me@x.com (you, organizer)');
    await expect(page.locator('[data-guest="ana@x.com"] .addr')).toHaveText('ana@x.com');

    await open(page, 'machine-organizer-guests');
    await expect(page.locator('[data-guest="c_4a@resource.calendar.google.com"] .addr'))
      .toHaveText('c_4a@resource.calendar.google.com');
    await expect(page.locator('[data-guest="me@x.com"] .addr')).toHaveText('me@x.com (you)');
  });

  /**
   * §5: **removing yourself is not declining, and must not look like an RSVP.**
   * Two things say so — the control names what it does rather than saying
   * "remove", and the form says what it is not.
   */
  test('removing yourself is offered, and does not read as an RSVP', async ({ page }) => {
    await open(page, 'with-guests');
    await expect(
      page.getByRole('button', { name: 'Remove yourself from this event' }),
    ).toBeVisible();
    await expect(page.getByTestId('self-guest-hint')).toContainText('not the same as declining');
  });

  test('removing a guest sends the list without them', async ({ page }) => {
    await open(page, 'with-guests');
    await page.getByRole('button', { name: 'Remove petya@x.com' }).click();
    await expect(guestRows(page)).toHaveCount(4);

    await answerNotify(page, 'Save without notifying');
    const [saved] = await saves(page);
    expect(saved.fields.guests.map((g: any) => g.email)).not.toContain('petya@x.com');
    expect(saved.fields.guests).toHaveLength(4);
  });

  /** §4: the optional flag rides on the same whole-list replace, so this is a
   *  toggle like any other — driven **both ways**, because a control wired to
   *  set `true` passes a one-directional test. */
  test('a guest can be marked optional, and unmarked', async ({ page }) => {
    await open(page, 'with-guests');
    const petya = page.getByLabel('Optional: petya@x.com');
    const ivan = page.getByLabel('Optional: ivan@x.com');
    await expect(ivan, 'the fixture ships one already optional').toBeChecked();

    await petya.check();
    await ivan.uncheck();

    await answerNotify(page, 'Save without notifying');
    const [saved] = await saves(page);
    const by = (e: string) => saved.fields.guests.find((g: any) => g.email === e);
    expect(by('petya@x.com').optional).toBe(true);
    expect(by('ivan@x.com').optional).toBe(false);
  });

  test('a save that left the guest list alone sends no guests at all', async ({ page }) => {
    // Absent means "leave the list alone", which is the only safe instruction
    // for a whole-list replace built from a possibly-stale read.
    await open(page, 'with-guests');
    await answerNotify(page, 'Save without notifying');
    const [saved] = await saves(page);
    expect(Object.keys(saved.fields)).not.toContain('guests');
  });

  // --- The notify choice on Save (spec §3) ---------------------------------

  /**
   * **The don't-notify path, witnessed rather than assumed** — asserted on what
   * the write is asked to send, exactly as the drag specs do it.
   *
   * `sendUpdates=all` used to be unconditional here. Correcting a typo in an
   * address should not mail the whole room, and mail to other people is a
   * deliberate act rather than a consequence of pressing Save.
   */
  test('Save without notifying sends none', async ({ page }) => {
    await open(page, 'with-guests');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(
      page.getByRole('dialog', { name: 'Save event' }).getByRole('button', { name: 'Cancel' }),
    ).toBeFocused();
    await page.getByRole('button', { name: 'Save without notifying' }).click();

    const [saved] = await saves(page);
    expect(saved.notify).toBe('none');
  });

  test('Save and notify guests sends all', async ({ page }) => {
    // The other half, and the only path to `all` from this form. Without it
    // "never notify" would satisfy the spec above.
    await open(page, 'with-guests');
    await answerNotify(page, 'Save and notify guests');

    const [saved] = await saves(page);
    expect(saved.notify).toBe('all');
  });

  // --- Show as and visibility ---------------------------------------------

  test('Show as and Visibility open on the stored values', async ({ page }) => {
    await open(page, 'free-private');
    await expect(page.getByLabel('Show as', { exact: true })).toHaveValue('free');
    await expect(page.getByLabel('Visibility', { exact: true })).toHaveValue('private');
    // No Confidential option on an event that is not confidential: it cannot
    // be chosen, so offering it disabled everywhere would be noise.
    await expect(page.getByLabel('Visibility', { exact: true }).locator('option'))
      .toHaveText(['Default', 'Public', 'Private']);
  });

  /**
   * A change to Show as alone sends that one key, and goes straight out on an
   * event with guests: whether the user's own time is blocked is not news to
   * anyone invited, so there is no notify choice to make.
   */
  test('changing only Show as sends only transparency and asks nobody', async ({ page }) => {
    await open(page, 'with-guests');
    await expect(page.getByLabel('Show as', { exact: true })).toHaveValue('busy');
    await page.getByLabel('Show as', { exact: true }).selectOption('free');
    await page.getByRole('button', { name: 'Save', exact: true }).click();

    await expect(page.getByRole('dialog', { name: 'Save event' })).toHaveCount(0);
    const [saved] = await saves(page);
    expect(saved.notify).toBe('none');
    expect(saved.fields.transparency).toBe('transparent');
    expect('visibility' in saved.fields).toBe(false);
    expect('guests' in saved.fields).toBe(false);
  });

  /**
   * Except on "This and following". That save splits the series: the
   * occurrences from here on become a new event, created with the guest list,
   * and that is news to every guest whatever field prompted it. "This event"
   * and "All events" edit what the guests already have, so they skip.
   */
  test('a Show as change on This and following still asks about guests', async ({ page }) => {
    await open(page, 'recurring-with-guests');
    await page.getByLabel('Show as', { exact: true }).selectOption('free');
    await page.getByRole('radio', { name: 'This and following' }).check();
    await page.getByRole('button', { name: 'Save', exact: true }).click();

    await expect(page.getByRole('dialog', { name: 'Save event' })).toBeVisible();
    expect(await saves(page)).toEqual([]);
    await page.getByRole('button', { name: 'Save and notify guests', exact: true }).click();
    const [saved] = await saves(page);
    expect(saved.scope).toBe('following');
    expect(saved.notify).toBe('all');
    expect(saved.fields.transparency).toBe('transparent');
  });

  for (const [radio, scope] of [['This event', 'this'], ['All events', 'all']] as const) {
    test(`a Show as change on ${radio} goes straight out`, async ({ page }) => {
      await open(page, 'recurring-with-guests');
      await page.getByLabel('Show as', { exact: true }).selectOption('free');
      await page.getByRole('radio', { name: radio }).check();
      await page.getByRole('button', { name: 'Save', exact: true }).click();

      await expect(page.getByRole('dialog', { name: 'Save event' })).toHaveCount(0);
      const [saved] = await saves(page);
      expect(saved.scope).toBe(scope);
      expect(saved.notify).toBe('none');
    });
  }

  test('changing Visibility with something else still asks about guests', async ({ page }) => {
    // The skip is for these two fields *alone*. A title change rides with it
    // here, and that is news to the guests, so the choice comes back.
    await open(page, 'with-guests');
    await page.getByLabel('Visibility', { exact: true }).selectOption('private');
    await page.getByLabel('Title', { exact: true }).fill('Board prep, moved');
    await answerNotify(page, 'Save without notifying');

    const [saved] = await saves(page);
    expect(saved.fields.visibility).toBe('private');
    expect('transparency' in saved.fields).toBe(false);
  });

  test('a save that leaves them alone sends neither, even when they are not the defaults', async ({ page }) => {
    await open(page, 'free-private');
    await answerNotify(page, 'Save without notifying');

    const [saved] = await saves(page);
    expect('transparency' in saved.fields).toBe(false);
    expect('visibility' in saved.fields).toBe(false);
  });

  test('a confidential event shows it, cannot pick it, and keeps it on save', async ({ page }) => {
    await open(page, 'confidential');
    const select = page.getByLabel('Visibility', { exact: true });
    await expect(select).toHaveValue('confidential');
    await expect(select.locator('option[value="confidential"]')).toHaveJSProperty('disabled', true);

    await page.getByLabel('Title', { exact: true }).fill('Review, renamed');
    await page.getByRole('button', { name: 'Save', exact: true }).click();

    const [saved] = await saves(page);
    expect(saved.fields.summary).toBe('Review, renamed');
    expect('visibility' in saved.fields).toBe(false);
  });

  test('Save on an event with guests saves nothing until the choice is made', async ({ page }) => {
    // The panel must *gate* the save rather than merely appear. Witnessed by
    // the absence of a save while it is open — a dialog that is visible and
    // does not gate is the failure this shape is aimed at.
    await open(page, 'with-guests');
    await page.getByRole('button', { name: 'Save' }).click();

    await expect(page.getByRole('dialog', { name: 'Save event' })).toBeVisible();
    expect(await saves(page)).toEqual([]);
  });

  test('cancelling the choice saves nothing and leaves the form open', async ({ page }) => {
    await open(page, 'with-guests');
    await page.getByRole('button', { name: 'Save' }).click();
    await page.getByRole('dialog', { name: 'Save event' })
      .getByRole('button', { name: 'Cancel' }).click();

    expect(await saves(page)).toEqual([]);
    await expect(page.getByRole('dialog', { name: 'Edit event' })).toBeVisible();
  });

  /**
   * Escape closes the choice and **not the form behind it.** Both listen on
   * `window` — they have to, for the reason each says — so without a guard one
   * keystroke dismisses both and the user loses everything they typed.
   */
  test('Escape on the choice returns to the form rather than closing it', async ({ page }) => {
    await open(page, 'with-guests');
    await page.getByRole('button', { name: 'Save' }).click();
    await expect(page.getByRole('dialog', { name: 'Save event' })).toBeVisible();

    await page.keyboard.press('Escape');

    await expect(page.getByRole('dialog', { name: 'Save event' })).toHaveCount(0);
    await expect(page.getByRole('dialog', { name: 'Edit event' })).toBeVisible();
    expect(await saves(page)).toEqual([]);
  });

  test('an event with nobody on it saves straight away, and notifies nobody', async ({ page }) => {
    // No guests, so there is nothing to choose between: asking would be a
    // dialog with one answer. `none` rather than `all`, so that `all` appears
    // exactly where somebody chose it — the same rule the drag path follows.
    await open(page, 'custom-repeat');
    await page.getByRole('button', { name: 'Save' }).click();

    await expect(page.getByRole('dialog', { name: 'Save event' })).toHaveCount(0);
    const [saved] = await saves(page);
    expect(saved.notify).toBe('none');
  });

  // --- Dragging the panel by its top grip strip (#293) ---------------------

  test.describe('moving the panel', () => {
    /** Wait out the 120ms `pop-in` transform animation so `boundingBox()`
     *  measures the settled panel rather than a mid-entrance frame. */
    const openSettled = async (page: import('@playwright/test').Page, fixture: string) => {
      await open(page, fixture);
      await page.locator('.pop').evaluate((el) =>
        Promise.all(el.getAnimations().map((a) => a.finished)),
      );
    };

    const dragGrip = async (
      page: import('@playwright/test').Page,
      dx: number,
      dy: number,
      steps = 6,
    ) => {
      const grip = page.locator('.pop .dragbar');
      const box = (await grip.boundingBox())!;
      const cx = box.x + box.width / 2;
      const cy = box.y + box.height / 2;
      await page.mouse.move(cx, cy);
      await page.mouse.down();
      await page.mouse.move(cx + dx, cy + dy, { steps });
      await page.mouse.up();
    };

    test('dragging the top grip moves the panel and switches grab/grabbing cursors', async ({ page }) => {
      await page.setViewportSize({ width: 1280, height: 1000 });
      await openSettled(page, 'create');
      const pop = page.locator('.pop');
      const grip = pop.locator('.dragbar');

      await expect(grip).toBeVisible();
      const rest = await grip.evaluate((el) => {
        const s = getComputedStyle(el);
        return { cursor: s.cursor, touchAction: s.touchAction };
      });
      expect(rest.cursor).toBe('grab');
      expect(rest.touchAction).toBe('none');

      const before = (await pop.boundingBox())!;
      const g = (await grip.boundingBox())!;
      const cx = g.x + g.width / 2;
      const cy = g.y + g.height / 2;

      await page.mouse.move(cx, cy);
      await page.mouse.down();
      expect(await grip.evaluate((el) => getComputedStyle(el).cursor)).toBe('grabbing');

      await page.mouse.move(cx + 140, cy + 70, { steps: 6 });
      const mid = (await pop.boundingBox())!;
      expect(Math.abs(mid.x - (before.x + 140))).toBeLessThanOrEqual(2);
      expect(Math.abs(mid.y - (before.y + 70))).toBeLessThanOrEqual(2);

      await page.mouse.up();
      expect(await grip.evaluate((el) => getComputedStyle(el).cursor)).toBe('grab');

      // Moving the pointer after release leaves the panel where it was dropped.
      await page.mouse.move(cx + 300, cy + 160, { steps: 4 });
      const after = (await pop.boundingBox())!;
      expect(Math.abs(after.x - mid.x)).toBeLessThanOrEqual(1);
      expect(Math.abs(after.y - mid.y)).toBeLessThanOrEqual(1);
    });

    test('only the primary button drags; pen and touch pointer drags move the panel too', async ({ page }) => {
      await page.setViewportSize({ width: 1280, height: 1000 });
      await openSettled(page, 'create');
      const pop = page.locator('.pop');
      const grip = pop.locator('.dragbar');
      const before = (await pop.boundingBox())!;
      const g = (await grip.boundingBox())!;
      const cx = g.x + g.width / 2;
      const cy = g.y + g.height / 2;

      for (const button of ['right', 'middle'] as const) {
        await page.mouse.move(cx, cy);
        await page.mouse.down({ button });
        await page.mouse.move(cx + 120, cy + 60, { steps: 4 });
        await page.mouse.up({ button });
        const now = (await pop.boundingBox())!;
        expect(Math.abs(now.x - before.x)).toBeLessThanOrEqual(1);
        expect(Math.abs(now.y - before.y)).toBeLessThanOrEqual(1);
      }

      // Touch and pen pointer drags through the same pointer handlers.
      for (const [pointerType, pointerId, dx, dy] of [
        ['touch', 11, 80, 40],
        ['pen', 12, 50, 30],
      ] as const) {
        const start = (await pop.boundingBox())!;
        const cur = (await grip.boundingBox())!;
        const sx = cur.x + cur.width / 2;
        const sy = cur.y + cur.height / 2;
        await grip.evaluate((el, arg) => {
          const base = {
            bubbles: true, cancelable: true, isPrimary: true, button: 0,
            pointerId: arg.pointerId, pointerType: arg.pointerType,
          };
          el.dispatchEvent(new PointerEvent('pointerdown', { ...base, clientX: arg.sx, clientY: arg.sy }));
          el.dispatchEvent(new PointerEvent('pointermove', { ...base, clientX: arg.sx + arg.dx, clientY: arg.sy + arg.dy }));
          el.dispatchEvent(new PointerEvent('pointerup', { ...base, clientX: arg.sx + arg.dx, clientY: arg.sy + arg.dy }));
        }, { pointerType, pointerId, sx, sy, dx, dy });
        const end = (await pop.boundingBox())!;
        expect(Math.abs(end.x - (start.x + dx))).toBeLessThanOrEqual(2);
        expect(Math.abs(end.y - (start.y + dy))).toBeLessThanOrEqual(2);
      }
    });

    test('pointer capture keeps a fast drag moving when the pointer jumps off the strip', async ({ page }) => {
      await page.setViewportSize({ width: 1280, height: 1000 });
      await openSettled(page, 'create');
      const pop = page.locator('.pop');
      const grip = pop.locator('.dragbar');
      const before = (await pop.boundingBox())!;
      const g = (await grip.boundingBox())!;
      const cx = g.x + g.width / 2;
      const cy = g.y + g.height / 2;

      await page.mouse.move(cx, cy);
      await page.mouse.down();
      // One abrupt jump well outside the 18px-tall strip: without pointer
      // capture, `moveDrag` on `.dragbar` never receives this event.
      await page.mouse.move(cx + 220, cy + 120, { steps: 1 });
      await page.mouse.up();

      const after = (await pop.boundingBox())!;
      expect(Math.abs(after.x - (before.x + 220))).toBeLessThanOrEqual(2);
      expect(Math.abs(after.y - (before.y + 120))).toBeLessThanOrEqual(2);
    });

    test('the grip strip stays reachable when the panel content is scrolled', async ({ page }) => {
      await page.setViewportSize({ width: 1280, height: 420 });
      await openSettled(page, 'create');
      const pop = page.locator('.pop');
      const grip = pop.locator('.dragbar');

      const scrolled = await pop.evaluate((el) => {
        el.scrollTop = el.scrollHeight;
        return el.scrollTop;
      });
      expect(scrolled).toBeGreaterThan(80);

      const popBox = (await pop.boundingBox())!;
      const gripBox = (await grip.boundingBox())!;
      expect(Math.abs(gripBox.y - popBox.y)).toBeLessThanOrEqual(2);

      // Hit-test the grip while scrolled so content cannot cover it.
      const hit = await page.evaluate(({ x, y }) => {
        const el = document.elementFromPoint(x, y);
        return el?.classList.contains('dragbar') ?? false;
      }, { x: gripBox.x + gripBox.width / 2, y: gripBox.y + gripBox.height / 2 });
      expect(hit).toBe(true);

      await dragGrip(page, 160, 0);
      const movedBox = (await pop.boundingBox())!;
      expect(Math.abs(movedBox.x - (popBox.x + 160))).toBeLessThanOrEqual(2);
    });

    test('moving back through a scrolled form never leaves a field under the grip strip', async ({ page }) => {
      // Short enough that the form scrolls, so Shift+Tab has to bring each
      // field back into view from above — the side the sticky strip covers.
      await page.setViewportSize({ width: 1280, height: 420 });
      await openSettled(page, 'create');
      const pop = page.locator('.pop');
      await pop.evaluate((el) => { el.scrollTop = el.scrollHeight; });
      await pop.locator('textarea').last().focus();

      /** Where the focused field sits against the strip; `null` once focus has
       *  left the panel. */
      const focused = () => pop.evaluate((el) => {
        const a = document.activeElement as HTMLElement | null;
        if (!a || !el.contains(a)) return null;
        const strip = el.querySelector('.dragbar')!.getBoundingClientRect();
        return {
          what: a.getAttribute('aria-label') ?? a.textContent?.trim().slice(0, 30) ?? a.tagName,
          under: strip.bottom - a.getBoundingClientRect().top,
          scrollTop: el.scrollTop,
        };
      });

      const covered: string[] = [];
      let scrolledUp = 0;
      let last = await pop.evaluate((el) => el.scrollTop);
      for (let i = 0; i < 40; i++) {
        await page.keyboard.press('Shift+Tab');
        // WebKit scrolls a frame or more after it moves focus, so one reading
        // can catch the field before it has been brought back into view.
        await expect.poll(async () => (await focused())?.under ?? 0, { timeout: 1500 })
          .toBeLessThanOrEqual(0.5).catch(() => {});
        const at = await focused();
        if (!at) break;
        if (at.scrollTop < last) scrolledUp++;
        last = at.scrollTop;
        if (at.under > 0.5) covered.push(`${at.what} by ${at.under.toFixed(1)}px`);
      }
      expect(scrolledUp, 'the form had to scroll back up').toBeGreaterThan(0);
      expect(covered).toEqual([]);
    });

    test('dragging keeps the whole panel inside the window with an 8px margin', async ({ page }) => {
      await page.setViewportSize({ width: 1280, height: 720 });
      await openSettled(page, 'create');
      const pop = page.locator('.pop');
      const grip = pop.locator('.dragbar');

      // Drag far past the top-left corner.
      let g = (await grip.boundingBox())!;
      await page.mouse.move(g.x + g.width / 2, g.y + g.height / 2);
      await page.mouse.down();
      await page.mouse.move(-400, -400, { steps: 6 });
      await page.mouse.up();
      const topLeft = (await pop.boundingBox())!;
      expect(Math.abs(topLeft.x - 8)).toBeLessThanOrEqual(1);
      expect(Math.abs(topLeft.y - 8)).toBeLessThanOrEqual(1);

      // Drag far past the bottom-right corner.
      g = (await grip.boundingBox())!;
      await page.mouse.move(g.x + g.width / 2, g.y + g.height / 2);
      await page.mouse.down();
      await page.mouse.move(1700, 1100, { steps: 6 });
      await page.mouse.up();
      const bottomRight = (await pop.boundingBox())!;
      expect(Math.abs(bottomRight.x + bottomRight.width - (1280 - 8))).toBeLessThanOrEqual(1);
      expect(Math.abs(bottomRight.y + bottomRight.height - (720 - 8))).toBeLessThanOrEqual(1);
    });

    test('after a move, growing the panel stays put and only nudges back inside the window', async ({ page }) => {
      // Tall viewport so `max-height: 80vh` (960px) does not cap growth before
      // ResizeObserver fires on both the mid-screen and bottom-edge cases.
      await page.setViewportSize({ width: 1280, height: 1200 });
      await openSettled(page, 'create-guests');
      const pop = page.locator('.pop');
      const initial = (await pop.boundingBox())!;
      // Before any move, the panel opened beside its anchor, not at (8, 8).
      expect(initial.x).toBeGreaterThan(100);

      // Move well away from the anchor, with plenty of room below.
      await dragGrip(page, 260, 0);
      const placed = (await pop.boundingBox())!;
      expect(placed.x - initial.x).toBeGreaterThan(200);

      // Adding guests grows the panel and fires ResizeObserver: it must stay
      // where the user put it rather than jumping back beside the anchor.
      const guestInput = page.getByLabel('Add guest', { exact: true });
      await guestInput.fill('alice@example.com');
      await page.getByRole('button', { name: 'Add', exact: true }).click();
      await guestInput.fill('bob@example.com');
      await page.getByRole('button', { name: 'Add', exact: true }).click();

      await expect.poll(async () => (await pop.boundingBox())!.height).toBeGreaterThan(placed.height + 20);
      const grown = (await pop.boundingBox())!;
      expect(Math.abs(grown.x - placed.x)).toBeLessThanOrEqual(1);
      expect(Math.abs(grown.y - placed.y)).toBeLessThanOrEqual(1);

      // Now drag the panel down against the bottom margin and grow it again:
      // horizontal position stays, vertical position nudges up just enough.
      await dragGrip(page, 0, 700);
      const atBottom = (await pop.boundingBox())!;
      expect(Math.abs(atBottom.y + atBottom.height - (1200 - 8))).toBeLessThanOrEqual(2);

      await page.getByLabel('Repeat', { exact: true }).selectOption('weekly');
      await page.getByRole('button', { name: '+ Add notification' }).click();

      await expect.poll(async () => (await pop.boundingBox())!.height).toBeGreaterThan(atBottom.height + 20);
      const nudged = (await pop.boundingBox())!;
      expect(Math.abs(nudged.x - atBottom.x)).toBeLessThanOrEqual(1);
      expect(nudged.y).toBeLessThan(atBottom.y);
      expect(nudged.y + nudged.height).toBeLessThanOrEqual(1200 - 8 + 1);
    });

    test('after a move, resizing the window keeps the panel put and only pushes it inside', async ({ page }) => {
      await page.setViewportSize({ width: 1280, height: 800 });
      await openSettled(page, 'create');
      const pop = page.locator('.pop');

      // Drag all the way to the right margin, keeping a moderate top.
      await dragGrip(page, 700, 40);
      const movedRight = (await pop.boundingBox())!;
      expect(movedRight.x).toBeGreaterThan(800);

      // Narrow the window: the panel must be pulled inside the new right edge
      // without resetting its vertical spot.
      await page.setViewportSize({ width: 900, height: 800 });
      await expect.poll(async () => {
        const b = (await pop.boundingBox())!;
        return Math.abs(b.x + b.width - (900 - 8));
      }).toBeLessThanOrEqual(2);
      const afterShrink = (await pop.boundingBox())!;
      expect(Math.abs(afterShrink.y - movedRight.y)).toBeLessThanOrEqual(2);

      // When the panel already fits in the new viewport, resizing leaves it put.
      await dragGrip(page, -400, 0);
      const onLeft = (await pop.boundingBox())!;
      await page.setViewportSize({ width: 1100, height: 800 });
      await page.waitForTimeout(50);
      const afterGrow = (await pop.boundingBox())!;
      expect(Math.abs(afterGrow.x - onLeft.x)).toBeLessThanOrEqual(1);
      expect(Math.abs(afterGrow.y - onLeft.y)).toBeLessThanOrEqual(1);
    });

    test('letting go over the backdrop after a drag does not close an unchanged panel', async ({ page }) => {
      await page.setViewportSize({ width: 1280, height: 800 });
      await openSettled(page, 'create');
      const pop = page.locator('.pop');
      const grip = pop.locator('.dragbar');

      // Drag past the right edge so mouseup lands at x = 1278 (inside the 8px
      // margin, strictly over `.scrim`), on a clean form where a real outside
      // click closes the dialog.
      let g = (await grip.boundingBox())!;
      await page.mouse.move(g.x + g.width / 2, g.y + g.height / 2);
      await page.mouse.down();
      await page.mouse.move(1278, g.y + g.height / 2, { steps: 6 });
      await page.mouse.up();
      await expect(pop).toBeVisible();
      expect(await page.evaluate(() => (window as any).__cancels)).toBe(0);

      // Same over the top-left backdrop margin (2, 2).
      g = (await grip.boundingBox())!;
      await page.mouse.move(g.x + g.width / 2, g.y + g.height / 2);
      await page.mouse.down();
      await page.mouse.move(2, 2, { steps: 6 });
      await page.mouse.up();
      await expect(pop).toBeVisible();
      expect(await page.evaluate(() => (window as any).__cancels)).toBe(0);

      // Witness: a real click on the backdrop still closes the unchanged panel.
      await page.locator('button.scrim[aria-label="Cancel"]').click({ position: { x: 2, y: 2 } });
      await expect(pop).toHaveCount(0);
      expect(await page.evaluate(() => (window as any).__cancels)).toBe(1);
    });

    test('dragging keeps focus and typed text in the active field and selects no text', async ({ page }) => {
      await page.setViewportSize({ width: 1280, height: 800 });
      await openSettled(page, 'create');
      const title = page.getByLabel('Title', { exact: true });
      await title.fill('Quarterly review');
      await expect(title).toBeFocused();

      await dragGrip(page, 180, 60);

      await expect(title).toBeFocused();
      await expect(title).toHaveValue('Quarterly review');
      expect(await page.evaluate(() => window.getSelection()?.toString() ?? '')).toBe('');

      // Typing continues in the same field without refocusing it.
      await page.keyboard.type(' notes');
      await expect(title).toHaveValue('Quarterly review notes');
    });

    test('dragging the grip closes open date, time and calendar choosers instead of stranding them', async ({ page }) => {
      await page.setViewportSize({ width: 1280, height: 800 });
      await openSettled(page, 'create');
      const pop = page.locator('.pop');

      // Date chooser
      await page.getByRole('button', { name: 'Pick date', exact: true }).click();
      await expect(page.getByRole('dialog', { name: 'Date chooser' })).toBeVisible();
      let before = (await pop.boundingBox())!;
      await dragGrip(page, 140, 40);
      await expect(page.getByRole('dialog', { name: 'Date chooser' })).toHaveCount(0);
      let after = (await pop.boundingBox())!;
      expect(Math.abs(after.x - (before.x + 140))).toBeLessThanOrEqual(2);

      // Time chooser (and focus in Start stays intact)
      const start = page.getByLabel('Start', { exact: true });
      await start.click();
      await expect(page.getByRole('listbox', { name: 'Start options' })).toBeVisible();
      before = (await pop.boundingBox())!;
      await dragGrip(page, -90, 40);
      await expect(page.getByRole('listbox', { name: 'Start options' })).toHaveCount(0);
      after = (await pop.boundingBox())!;
      expect(Math.abs(after.x - (before.x - 90))).toBeLessThanOrEqual(2);
      await expect(start).toBeFocused();

      // Calendar chooser
      await page.getByRole('button', { name: 'Calendar' }).click();
      await expect(page.getByRole('listbox', { name: 'Calendar' })).toBeVisible();
      before = (await pop.boundingBox())!;
      await dragGrip(page, 80, -30);
      await expect(page.getByRole('listbox', { name: 'Calendar' })).toHaveCount(0);
      after = (await pop.boundingBox())!;
      expect(Math.abs(after.x - (before.x + 80))).toBeLessThanOrEqual(2);
    });

    test('the grip is hidden from screen readers and keyboard focus, while Escape, Save and Cancel stay intact', async ({ page }) => {
      await page.setViewportSize({ width: 1280, height: 800 });
      await openSettled(page, 'create');
      const pop = page.locator('.pop');
      const grip = pop.locator('.dragbar');
      const title = page.getByLabel('Title', { exact: true });

      await expect(grip).toHaveAttribute('aria-hidden', 'true');
      await expect(grip).not.toHaveAttribute('tabindex', /.+/);
      expect(await grip.evaluate((el) => el.tabIndex)).toBe(-1);
      await expect(title).toBeFocused();

      // Reverse-tabbing from the first field must never land on the grip.
      await page.keyboard.press('Shift+Tab');
      expect(await grip.evaluate((el) => document.activeElement === el)).toBe(false);

      // Drag, then Escape still closes the form.
      await dragGrip(page, 120, 40);
      await page.keyboard.press('Escape');
      await expect(pop).toHaveCount(0);
      expect(await page.evaluate(() => (window as any).__cancels)).toBe(1);

      // Drag, then Save still submits.
      await open(page, 'create');
      await page.getByLabel('Title', { exact: true }).fill('Moved event');
      await dragGrip(page, 100, 30);
      await page.getByRole('button', { name: 'Create' }).click();
      const saved = await saves(page);
      expect(saved).toHaveLength(1);
      expect(saved[0].fields.summary).toBe('Moved event');

      // Drag, then Cancel still cancels.
      await open(page, 'create');
      await dragGrip(page, 100, 30);
      await page.locator('.pop').getByRole('button', { name: 'Cancel' }).click();
      await expect(page.locator('.pop')).toHaveCount(0);
      expect(await page.evaluate(() => (window as any).__cancels)).toBe(1);
    });
  });
});

test.describe('DeleteConfirm', () => {
  const show = (f: string) => `/tests/harness/index.html?c=DeleteConfirm&f=${f}`;

  /** A guest's repeating meeting offers This event and All events only:
   *  "This and following" would change the organizer's rule, which Google
   *  ignores on a guest's copy, so the series came back (2026-11-23). The
   *  notice says that removing declines, and that OmaCal then hides it. */
  test('a guest\'s repeating meeting cannot be ended from here, only removed', async ({ page }) => {
    await page.goto(show('recurring-guest'));
    await expect(page.getByRole('radio')).toHaveCount(2);
    await expect(page.getByRole('radio', { name: 'This event' })).toBeChecked();
    await expect(page.getByRole('radio', { name: 'All events' })).toHaveCount(1);
    await expect(page.getByRole('radio', { name: 'This and following' })).toHaveCount(0);
    const notice = page.getByTestId('delete-own-copy-notice');
    await expect(notice).toContainText('removing it declines it');
    await expect(notice).toContainText('OmaCal then hides it');
    await expect(page.getByRole('button', { name: 'Remove from my calendar' })).toBeVisible();

    await page.goto(show('recurring'));
    await expect(page.getByRole('radio', { name: 'This and following' })).toHaveCount(1);
  });

  const open = async (page: import('@playwright/test').Page, fixture: string) => {
    await page.goto(show(fixture));
    await expect(page.locator('.pop')).toBeVisible();
  };

  /** Every scope the panel handed `onconfirm`, in order — `[]` when it asked
   *  and nothing was confirmed. An array, not a slot, for the reason
   *  `EventForm`'s `__saves` is one: half of what these assert is that nothing
   *  happened at all. */
  const confirms = (page: import('@playwright/test').Page) =>
    page.evaluate(() => (window as any).__confirms as any[]);

  /** Hide instead (2026-12-22): an invitation's panel follows what removing
   *  it does with the way to be rid of it that tells nobody, on Google and
   *  on CalDAV alike. A repeating one says the hide takes every occurrence.
   *  Choosing it confirms no delete. */
  test('an invitation can be hidden instead, confirming no delete', async ({ page }) => {
    await open(page, 'recurring-guest');
    const notice = page.getByTestId('delete-hide-notice');
    await expect(notice).toContainText('nobody is told');
    await expect(notice).toContainText('every occurrence');
    await page.getByRole('button', { name: 'Hide instead' }).click();
    expect(await page.evaluate(() => (window as any).__hides)).toBe(1);
    expect(await confirms(page)).toEqual([]);

    await open(page, 'caldav-invitation');
    await expect(notice).toContainText('nobody is told');
    await expect(notice).not.toContainText('every occurrence');
    await expect(page.getByRole('button', { name: 'Hide instead' })).toBeVisible();
  });

  test('the user\'s own meeting offers no Hide instead', async ({ page }) => {
    await open(page, 'one-off');
    await expect(page.getByTestId('delete-hide-notice')).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Hide instead' })).toHaveCount(0);
  });

  test('names the event, says who gets emailed, and warns there is no undo', async ({ page }) => {
    // Three things a confirmation with no undo behind it has to be honest
    // about, and one it must not be: the fixture has three attendees, one of
    // them the signed-in user, so the count is two. Telling somebody they are
    // about to email themselves is just wrong.
    await open(page, 'one-off');
    await expect(page.locator('h2')).toContainText('Board prep');
    await expect(page.getByTestId('delete-guest-notice')).toContainText('2 guests are told by email');
    await expect(page.getByTestId('delete-no-undo')).toContainText('cannot be undone');
    // A one-off has one deletion, so naming it three ways would be three
    // different words for the same act.
    await expect(page.getByRole('radio')).toHaveCount(0);
    expect(await confirms(page)).toEqual([]);
  });

  test('the three scopes are three different operations, and each says which', async ({ page }) => {
    // Not three sizes of one deletion. "This and following" deletes nothing at
    // all — it patches the series' rule so it stops earlier, which is the only
    // way to lose the tail without also losing the occurrences before the
    // clicked one, since they are all the same Google event. "All events" takes
    // the past with it. Neither is inferable from a three-item radio list.
    await open(page, 'recurring');
    const scopes = page.locator('.scope label');
    await expect(scopes).toHaveCount(3);
    await expect(scopes.nth(1)).toContainText('deletes nothing');
    await expect(scopes.nth(1)).toContainText('shortens the series');
    await expect(scopes.nth(2)).toContainText('already happened');
    // Every scope notifies: `sendUpdates=all` is unconditional on the DELETE
    // and on the "this and following" PATCH alike, so the notice may not read
    // as if it applied to only one of the three.
    await expect(page.getByTestId('delete-guest-notice')).toContainText('Whichever you choose');

    // And the chosen scope is the one that comes back — a panel that always
    // confirmed `'this'` would satisfy every assertion above.
    await page.getByRole('radio', { name: 'This and following' }).check();
    await page.getByRole('button', { name: 'Delete' }).click();
    expect(await confirms(page)).toEqual(['following']);
  });

  test('the first scope is focused, arrows change it, and Enter confirms it', async ({ page }) => {
    await open(page, 'recurring');
    await expect(page.getByRole('radio', { name: 'This event' })).toBeFocused();

    await page.keyboard.press('ArrowDown');
    await expect(page.getByRole('radio', { name: 'This and following' })).toBeFocused();
    await expect(page.getByRole('radio', { name: 'This and following' })).toBeChecked();

    await page.keyboard.press('Enter');
    expect(await confirms(page)).toEqual(['following']);
  });

  test('a one-off focuses Cancel and Enter cancels without deleting', async ({ page }) => {
    await open(page, 'one-off');
    await expect(
      page.getByRole('dialog', { name: 'Delete event' }).getByRole('button', { name: 'Cancel' }),
    ).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('dialog', { name: 'Delete event' })).toHaveCount(0);
    expect(await confirms(page)).toEqual([]);
  });

  // Each radio bound to the scope it actually sends, one spec per option, so
  // that no option can be silently rewired to another. The two that are not
  // the default matter most and differ most: "All events" removes a whole
  // series *including its past*, "This and following" removes nothing at all
  // and merely shortens the rule. Wiring the first to the second leaves the
  // panel reading exactly right and is a different, irreversible act — with
  // mail going out either way. Only an assertion per option catches it.
  for (const [label, scope] of [
    ['This event', 'this'],
    ['This and following', 'following'],
    ['All events', 'all'],
  ] as const) {
    test(`"${label}" sends the scope ${scope}`, async ({ page }) => {
      await open(page, 'recurring');
      await page.getByRole('radio', { name: label }).check();
      await page.getByRole('button', { name: 'Delete' }).click();
      expect(await confirms(page)).toEqual([scope]);
    });
  }

  test('an event with nobody on it claims nothing about guests', async ({ page }) => {
    // "0 guests are told by email" is both untrue and alarming. The no-undo
    // line stays either way: that one is about the event, not the guest list.
    await open(page, 'no-guests');
    await expect(page.getByTestId('delete-guest-notice')).toHaveCount(0);
    await expect(page.getByTestId('delete-no-undo')).toBeVisible();
  });

  test('a CalDAV event with attendees promises no email', async ({ page }) => {
    // The guest list is 'one-off''s, so the only difference from the first
    // spec is the provider — and the email line has to go with it.
    await open(page, 'caldav-attendees');
    await expect(page.getByTestId('delete-guest-notice')).toHaveCount(0);
    await expect(page.getByTestId('delete-no-mail-notice')).toContainText('OmaCal emails nobody');
    await expect(page.getByTestId('delete-no-undo')).toBeVisible();
    await page.getByRole('button', { name: 'Delete' }).click();
    expect(await confirms(page)).toEqual(['this']);
  });

  test('somebody else\'s CalDAV event gets no Google own-copy claims', async ({ page }) => {
    await open(page, 'caldav-invitation');
    await expect(page.getByTestId('delete-own-copy-notice')).toHaveCount(0);
    await expect(page.getByTestId('delete-no-mail-notice')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Remove from my calendar' })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Delete' })).toBeVisible();
  });

  test('a CalDAV event nobody else is on says nothing about mail', async ({ page }) => {
    await open(page, 'caldav-solo');
    await expect(page.getByTestId('delete-no-mail-notice')).toHaveCount(0);
    await expect(page.getByTestId('delete-guest-notice')).toHaveCount(0);
    await expect(page.getByTestId('delete-no-undo')).toBeVisible();
  });
});

test.describe('Header invitation tray', () => {
  /** The tray exists because a notification toast can be missed (it was,
   *  live, 2026-08-17) — so the header itself must carry the debt: a badge
   *  while invitations await an answer, a list with the answer buttons
   *  behind it, and nothing at all at inbox-zero. */

  test('rapid replies hide immediately, save in order, and continue after a failure', async ({ page }) => {
    await page.goto(show('Header', 'queued-invites'));
    await page.evaluate(() => {
      window.__harness.holdNextEventCall('respond_to_event', 901);
      window.__harness.holdNextEventCall('respond_to_event', 902);
      window.__harness.holdNextEventCall('respond_to_event', 903);
    });
    await page.getByRole('button', { name: '3 pending invitations' }).click();
    for (const title of ['Invitation 1', 'Invitation 2', 'Invitation 3']) {
      const row = page.getByTestId('invite-row').filter({ hasText: title });
      await row.getByRole('button', { name: 'Yes', exact: true }).click();
      await expect(row).toHaveCount(0);
    }
    const sent = () => page.evaluate(() => window.__harness.calls
      .filter(c => c.cmd === 'respond_to_event').map(c => (c.args as { id: number }).id));
    expect(await sent()).toEqual([901]);
    await expect(page.getByRole('status')).toContainText('Saving 3 responses');
    await page.evaluate(detail => window.__harness.releaseEventCall('respond_to_event', 901, detail), POPOVER_DETAILS[42]);
    await expect.poll(sent).toEqual([901, 902]);
    await page.evaluate(() => window.__harness.rejectEventCall('respond_to_event', 902, 'Network unavailable.'));
    await expect.poll(sent).toEqual([901, 902, 903]);
    await expect(page.getByRole('alert')).toContainText('Invitation 2');
    await expect(page.getByRole('group', { name: 'Pending invitations' })).toHaveCount(0);
    await page.getByRole('button', { name: '1 pending invitation' }).click();
    await expect(page.getByTestId('invite-row')).toHaveCount(1);
    await expect(page.getByTestId('invite-row')).toContainText('Invitation 2');
    await expect(page.getByTestId('invite-row')).toContainText('Network unavailable.');
    await page.evaluate(detail => window.__harness.releaseEventCall('respond_to_event', 903, detail), POPOVER_DETAILS[42]);
    await expect(page.getByRole('status')).toHaveCount(0);
    // A retry is explicit, not an automatic repeat that might notify guests twice.
    await page.getByTestId('invite-row').getByRole('button', { name: 'Yes', exact: true }).click();
    await expect.poll(sent).toEqual([901, 902, 903, 902]);
    await expect(page.getByRole('alert')).toHaveCount(0);
    await expect(page.getByTestId('invite-row')).toHaveCount(0);
  });

  test('inbox-zero renders no badge at all', async ({ page }) => {
    await page.goto(show('Header', 'connected'));
    await expect(page.getByRole('button', { name: 'Menu' })).toBeVisible();
    await expect(page.getByRole('button', { name: /pending invitation/ })).toHaveCount(0);
  });

  test('the badge counts, and the tray lists both kinds of row', async ({ page }) => {
    await page.goto(show('Header', 'with-invites'));
    const badge = page.getByRole('button', { name: '2 pending invitations' });
    await expect(badge).toBeVisible();
    await badge.click();

    const rows = page.getByTestId('invite-row');
    await expect(rows).toHaveCount(2);
    await expect(rows.nth(0)).toContainText('NVP sync meeting');
    await expect(rows.nth(0)).toContainText('from ana@x.com');
    await expect(rows.nth(0).getByRole('button', { name: 'Yes' })).toBeVisible();
    await expect(rows.nth(0).getByRole('button', { name: 'Maybe' })).toBeVisible();
    await expect(rows.nth(0).getByRole('button', { name: 'No' })).toBeVisible();

    // The CalDAV row is real and listed — but no RSVP write exists for it,
    // so it says where the answer lives instead of offering three buttons
    // that could only fail.
    await expect(rows.nth(1)).toContainText('Team offsite');
    await expect(rows.nth(1)).toContainText('answer at your provider');
    await expect(rows.nth(1).getByRole('button', { name: 'Yes' })).toHaveCount(0);
    // Its days come from the calendar-zone strings the backend sent — the
    // fixture's `2024-01-30`, whatever zone this browser runs in.
    await expect(rows.nth(1)).toContainText('Jan 30');
    await expect(rows.nth(1)).toContainText('All day');
  });

  test('Yes answers the whole series with the invite\'s own start', async ({ page }) => {
    await page.goto(show('Header', 'with-invites'));
    await page.getByRole('button', { name: '2 pending invitations' }).click();
    await page.getByTestId('invite-row').nth(0).getByRole('button', { name: 'Yes' }).click();

    // `App` was told — the fact a second host for these rows could drop.
    await expect.poll(() => page.evaluate(() => (window as any).__inviteAnswers)).toBe(1);

    // The premise read from the fixture itself, not a copy typed here.
    const expected = await page.evaluate(() => {
      const inv = (window as any).__fixtureProps.invites[0];
      return { id: inv.id, startMs: inv.start_ms };
    });
    const call = await page.evaluate(() =>
      (window as any).__harness.calls.find((c: { cmd: string }) => c.cmd === 'respond_to_event')?.args);
    expect(call).toEqual({
      id: expected.id,
      response: 'accepted',
      scope: 'all',
      occurrenceStartMs: expected.startMs,
    });
  });

  test('declines by others list beside the invitations, and × acknowledges', async ({ page }) => {
    await page.goto(show('Header', 'with-declines'));
    // One invitation and two declines, counted together and named apart.
    const badge = page.getByRole('button', { name: '1 pending invitation, 2 declines' });
    await expect(badge).toHaveText('✉ 3');
    await badge.click();

    const rows = page.getByTestId('decline-row');
    await expect(rows).toHaveCount(2);
    await expect(page.locator('.sect span')).toHaveText('Declined your meeting');
    await expect(rows.nth(0)).toContainText('Victor declined');
    await expect(rows.nth(0)).toContainText('Weekly ops');
    // No display name falls back to the address; the all-day when line
    // comes from the calendar-zone date strings.
    await expect(rows.nth(1)).toContainText('iskren@x.com declined');
    await expect(rows.nth(1)).toContainText('Jan 30');
    // Declines ask only to be seen: no Yes/Maybe/No on these rows.
    await expect(rows.nth(0).getByRole('button', { name: 'Yes' })).toHaveCount(0);

    await rows.nth(0).getByRole('button', { name: 'Dismiss decline by Victor' }).click();
    // Gone immediately — the optimistic hide — and the badge follows.
    await expect(page.getByTestId('decline-row')).toHaveCount(1);
    await expect(
      page.getByRole('button', { name: '1 pending invitation, 1 decline' })
    ).toHaveText('✉ 2');
    // The acknowledgement went out under the stable ids, and App was told.
    const call = await page.evaluate(() =>
      (window as any).__harness.calls.find((c: { cmd: string }) => c.cmd === 'dismiss_decline_notice')?.args);
    expect(call).toEqual({ calendarId: 1, gid: 'weekly-ops', email: 'victor@x.com' });
    await expect.poll(() => page.evaluate(() => (window as any).__inviteAnswers)).toBe(1);
  });

  test('Dismiss all clears every decline in one stroke, invitations untouched', async ({ page }) => {
    await page.goto(show('Header', 'with-declines'));
    await page.getByRole('button', { name: '1 pending invitation, 2 declines' }).click();
    await page.getByRole('button', { name: 'Dismiss all' }).click();

    await expect(page.getByTestId('decline-row')).toHaveCount(0);
    // The invitation still awaits its answer — Dismiss all is declines-only.
    await expect(page.getByTestId('invite-row')).toHaveCount(1);
    await expect(
      page.getByRole('button', { name: '1 pending invitation' })
    ).toHaveText('✉ 1');
    expect(await page.evaluate(() =>
      (window as any).__harness.calls.some((c: { cmd: string }) => c.cmd === 'dismiss_all_decline_notices'))).toBe(true);
    await expect.poll(() => page.evaluate(() => (window as any).__inviteAnswers)).toBe(1);
  });

  test('one decline offers only its own ×, not a Dismiss all', async ({ page }) => {
    // A single decline's × is already under the finger; "all" of one is
    // noise. Reached by dismissing one of the fixture's two.
    await page.goto(show('Header', 'with-declines'));
    await page.getByRole('button', { name: '1 pending invitation, 2 declines' }).click();
    await page.getByRole('button', { name: 'Dismiss decline by Victor' }).click();
    await expect(page.getByTestId('decline-row')).toHaveCount(1);
    await expect(page.getByRole('button', { name: 'Dismiss all' })).toHaveCount(0);
  });

  test('rescheduled and cancelled meetings list with their old and new slots', async ({ page }) => {
    await page.goto(show('Header', 'with-changes'));
    const badge = page.getByRole('button', {
      name: '1 decline, 2 rescheduled, 2 cancelled',
    });
    await expect(badge).toHaveText('✉ 5');
    await badge.click();

    const moved = page.getByTestId('moved-row');
    await expect(moved).toHaveCount(2);
    // Timed: old day+time → new day+time. The premise (a five-hour, next-day
    // move) is the fixture's own instants.
    await expect(moved.nth(0)).toContainText('NVP sync');
    await expect(moved.nth(0)).toContainText('→');
    // All-day: the calendar-zone date strings, not instant-derived days.
    await expect(moved.nth(1)).toContainText('Offsite');
    await expect(moved.nth(1)).toContainText('Jan 30');
    await expect(moved.nth(1)).toContainText('Feb 2');

    const cancelled = page.getByTestId('cancelled-row');
    await expect(cancelled).toHaveCount(2);
    await expect(cancelled.nth(0)).toContainText('Retro');
    await expect(cancelled.nth(0)).toContainText('was ');

    // One × acknowledges one change, under its stable ids.
    await moved.nth(0).getByRole('button', { name: 'Dismiss reschedule of NVP sync' }).click();
    await expect(page.getByTestId('moved-row')).toHaveCount(1);
    const call = await page.evaluate(() =>
      (window as any).__harness.calls.find((c: { cmd: string }) => c.cmd === 'dismiss_change_notice')?.args);
    expect(call).toEqual({ calendarId: 1, gid: 'nvp' });
  });

  test('answering a reschedule RSVPs at the backend\'s scope and dismisses in one click', async ({ page }) => {
    // A reschedule is a new proposal the old yes should not cover silently
    // (2026-08-21, by request): the moved row offers the same three answers
    // an invitation does, and answering *is* dealing with the notice.
    await page.goto(show('Header', 'with-changes'));
    await page.getByRole('button', { name: '1 decline, 2 rescheduled, 2 cancelled' }).click();

    const nvp = page.getByTestId('moved-row').nth(0);
    await expect(nvp).toContainText('NVP sync');
    await nvp.getByRole('button', { name: 'No' }).click();

    // The write is the popover's own, at the scope and start the backend
    // decided — a moved exception answers this occurrence at its new slot.
    const sent = await page.evaluate(() => (window as any).__lastRespondCall);
    expect(sent.id).toBe(71);
    expect(sent.response).toBe('declined');
    expect(sent.scope).toBe('this');
    expect(sent.occurrenceStartMs).toBe(MON + 58 * 3_600_000);

    // One click did both: the row is gone and its notice acknowledged.
    await expect(page.getByTestId('moved-row')).toHaveCount(1);
    const dismissed = await page.evaluate(() =>
      (window as any).__harness.calls.find((c: { cmd: string }) => c.cmd === 'dismiss_change_notice')?.args);
    expect(dismissed).toEqual({ calendarId: 1, gid: 'nvp' });
  });

  test('a reschedule that cannot be answered offers only the ×', async ({ page }) => {
    // `can_respond` is the backend's gate, same as the invitation rows': a
    // CalDAV move is real and listed, but the answer lives at the provider —
    // three buttons that could only fail must not render. Cancelled rows
    // never answer: there is nothing left to answer to.
    await page.goto(show('Header', 'with-changes'));
    await page.getByRole('button', { name: '1 decline, 2 rescheduled, 2 cancelled' }).click();

    const offsite = page.getByTestId('moved-row').nth(1);
    await expect(offsite).toContainText('Offsite');
    await expect(offsite.getByRole('button', { name: 'No' })).toHaveCount(0);
    await expect(page.getByTestId('cancelled-row').getByRole('button', { name: 'No' }))
      .toHaveCount(0);
  });

  test('Dismiss all is per section: cancelled goes, rescheduled and declines stay', async ({ page }) => {
    await page.goto(show('Header', 'with-changes'));
    await page.getByRole('button', { name: '1 decline, 2 rescheduled, 2 cancelled' }).click();

    // The Cancelled section's own stroke — scoped by the section, since
    // Rescheduled offers an identically labelled button.
    const cancelledSect = page.locator('.sect', { hasText: 'Cancelled' });
    await cancelledSect.getByRole('button', { name: 'Dismiss all' }).click();

    await expect(page.getByTestId('cancelled-row')).toHaveCount(0);
    await expect(page.getByTestId('moved-row')).toHaveCount(2);
    await expect(page.getByTestId('decline-row')).toHaveCount(1);
    const call = await page.evaluate(() =>
      (window as any).__harness.calls.find((c: { cmd: string }) => c.cmd === 'dismiss_all_change_notices')?.args);
    expect(call).toEqual({ kind: 'cancelled' });
    await expect(
      page.getByRole('button', { name: '1 decline, 2 rescheduled' })
    ).toHaveText('✉ 3');
  });

  test('the panel stays on screen when a tiled window wraps the header', async ({ page }) => {
    // In a tiled (narrow) window the header wraps and the badge lands near
    // the LEFT edge — and the panel, hard-anchored to hang right, walked
    // off the screen (seen live, 2026-08-19). The panel now hangs from
    // whichever side has room, and is capped to the viewport.
    await page.setViewportSize({ width: 420, height: 700 });
    await page.goto(show('Header', 'with-invites'));
    await page.getByRole('button', { name: '2 pending invitations' }).click();

    const box = await page.getByRole('group', { name: 'Pending invitations' }).boundingBox();
    if (!box) throw new Error('panel not rendered');
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(421);
    // And its rows are actually readable, not a sliver.
    expect(box.width).toBeGreaterThan(300);
  });

  /** #238 review: the × made rows wider, and on Linux's wider fonts the
   *  panel reached its cap. That cap assumed the panel starts at the
   *  window's edge, so hanging from a badge 27px in, it ran 10px off a tiled
   *  window. Wide text here stands in for those fonts. */
  test('the panel stays on screen in a tiled window even when its rows are wide', async ({ page }) => {
    await page.setViewportSize({ width: 420, height: 700 });
    await page.goto(show('Header', 'with-invites'));
    // Rows wider than the window, as Linux's fonts made them in CI.
    await page.addStyleTag({ content: '[role="group"][aria-label="Pending invitations"] .row { min-width: 440px; }' });
    await page.getByRole('button', { name: '2 pending invitations' }).click();
    const box = (await page.getByRole('group', { name: 'Pending invitations' }).boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(421);
  });

  test('a failed answer stays on its row instead of vanishing', async ({ page }) => {
    await page.goto(show('Header', 'with-invites'));
    await page.evaluate(() =>
      (window as any).__harness.failNextEventCall(
        'respond_to_event', 901, 'could not reach Google right now.'));

    await page.getByRole('button', { name: '2 pending invitations' }).click();
    const row = page.getByTestId('invite-row').nth(0);
    await row.getByRole('button', { name: 'No' }).click();

    await expect(row).toContainText('could not reach Google right now.');
    await expect(row.getByRole('button', { name: 'No' })).toBeEnabled();
    expect(await page.evaluate(() => (window as any).__inviteAnswers)).toBe(0);
  });

  test('× hides an invitation locally without sending a reply, and restores on failure', async ({ page }) => {
    await page.goto(show('Header', 'with-invites'));
    await page.getByRole('button', { name: '2 pending invitations' }).click();

    const rows = page.getByTestId('invite-row');
    await expect(rows.nth(0).getByRole('button', { name: 'Dismiss invitation to NVP sync meeting' }))
      .toHaveAttribute('title', 'Got it');
    await expect(rows.nth(1).getByRole('button', { name: 'Dismiss invitation to Team offsite' }))
      .toHaveAttribute('title', 'Got it');

    // A failed write restores the row rather than pretending it was hidden.
    await page.evaluate(() =>
      window.__harness.failNextEventCall('dismiss_invite', 901, 'db busy'));
    await rows.nth(0).getByRole('button', { name: 'Dismiss invitation to NVP sync meeting' }).click();
    await expect(rows).toHaveCount(2);
    expect(await page.evaluate(() => (window as any).__inviteAnswers)).toBe(0);

    // Succeeding hides immediately, updates the badge, notifies App, and never
    // sends an RSVP to the organizer.
    await rows.nth(0).getByRole('button', { name: 'Dismiss invitation to NVP sync meeting' }).click();
    await expect(page.getByTestId('invite-row')).toHaveCount(1);
    await expect(page.getByRole('button', { name: '1 pending invitation' })).toHaveText('✉ 1');
    const dismissCalls = await page.evaluate(() =>
      (window as any).__harness.calls.filter((c: { cmd: string }) => c.cmd === 'dismiss_invite').map((c: { args: unknown }) => c.args));
    expect(dismissCalls).toEqual([{ eventId: 901 }, { eventId: 901 }]);
    const rsvpCalls = await page.evaluate(() =>
      (window as any).__harness.calls.filter((c: { cmd: string }) => c.cmd === 'respond_to_event').length);
    expect(rsvpCalls).toBe(0);
    await expect.poll(() => page.evaluate(() => (window as any).__inviteAnswers)).toBe(1);
  });
});

test.describe('WeekGrid: zooming the hours', () => {
  const show = (f: string) => `/tests/harness/index.html?c=WeekGrid&f=${f}`;
  const colHeight = (page: Page) =>
    page.locator('.col').first().evaluate((el) => el.getBoundingClientRect().height);
  /** The fraction of the day under a point `y` px below the body's top edge
   *  — the instant a zoom has to hold still. */
  const instantAt = (page: Page, y: number) =>
    page.getByTestId('week-body').evaluate((el, y) => (el.scrollTop + y) / el.scrollHeight, y);

  test('Ctrl+scroll makes the hours taller, keeping the instant under the pointer', async ({ page }) => {
    await page.goto(show('populated'));
    expect(await colHeight(page)).toBe(1680);
    const box = (await page.getByTestId('week-body').boundingBox())!;
    const y = 200;
    await page.mouse.move(box.x + box.width / 2, box.y + y);
    const before = await instantAt(page, y);

    await page.keyboard.down('Control');
    await page.mouse.wheel(0, -200);
    await page.keyboard.up('Control');
    await expect.poll(() => colHeight(page)).toBeGreaterThan(1680);
    expect(await instantAt(page, y)).toBeCloseTo(before, 2);

    // Down brings it back — and a plain scroll, no Ctrl, never touches it.
    await page.keyboard.down('Control');
    await page.mouse.wheel(0, 200);
    await page.keyboard.up('Control');
    await expect.poll(() => colHeight(page)).toBe(1680);
    await page.mouse.wheel(0, -200);
    await page.waitForTimeout(50);
    expect(await colHeight(page)).toBe(1680);
  });

  test('a pinch does the same, from either side of the page', async ({ page }) => {
    await page.goto(show('populated'));
    const box = (await page.getByTestId('week-body').boundingBox())!;
    const at = { clientX: box.x + 100, clientY: box.y + 100 };

    // macOS: WebKit's own gesture events, scale cumulative since gesturestart.
    await page.getByTestId('week-body').evaluate((el, at) => {
      const fire = (type: string, scale: number) => {
        const e = new Event(type, { bubbles: true, cancelable: true });
        Object.assign(e, { scale, ...at });
        el.dispatchEvent(e);
      };
      fire('gesturestart', 1);
      fire('gesturechange', 1.2);
      fire('gesturechange', 1.5);
      fire('gestureend', 1.5);
    }, at);
    await expect.poll(() => colHeight(page)).toBe(1680 * 1.5);

    // Linux: the Tauri event `pinch.rs` emits, same shape, widget coordinates.
    await page.evaluate(async (at) => {
      const h = (window as any).__harness;
      await h.emit('pinch', { phase: 'begin', scale: 1, x: at.clientX, y: at.clientY });
      await h.emit('pinch', { phase: 'update', scale: 0.5, x: at.clientX, y: at.clientY });
      await h.emit('pinch', { phase: 'end', scale: 1, x: at.clientX, y: at.clientY });
    }, at);
    // 105 x 0.5 = 52.5, drawn at 53: the state keeps the fraction, the
    // column does not (see `clampHourPx`).
    await expect.poll(() => colHeight(page)).toBe(53 * 24);
  });

  test("a pinch somewhere else in the window is not this grid's", async ({ page }) => {
    // The Linux event is app-wide; a pinch over the sidebar or the header
    // strip is nothing to the hour grid.
    await page.goto(show('populated'));
    await page.evaluate(async () => {
      const h = (window as any).__harness;
      await h.emit('pinch', { phase: 'begin', scale: 1, x: 5000, y: 5000 });
      await h.emit('pinch', { phase: 'update', scale: 2, x: 5000, y: 5000 });
    });
    await page.waitForTimeout(100);
    expect(await colHeight(page)).toBe(1680);
  });

  test('the hours stop at the range', async ({ page }) => {
    await page.goto(show('populated'));
    const box = (await page.getByTestId('week-body').boundingBox())!;
    await page.mouse.move(box.x + 100, box.y + 100);
    await page.keyboard.down('Control');
    for (let i = 0; i < 12; i++) await page.mouse.wheel(0, -400);
    await page.keyboard.up('Control');
    await expect.poll(() => colHeight(page)).toBe(160 * 24);
  });
});

test.describe('WeekGrid: the padded payload', () => {
  const show = (f: string) => `/tests/harness/index.html?c=WeekGrid&f=${f}`;

  test('at rest only the window is on the track, and nothing from the padding shows', async ({ page }) => {
    await page.goto(show('padded'));
    await expect(page.locator('.col')).toHaveCount(7);
    await expect(page.locator('.head b')).toHaveCount(7);
    expect(await page.locator('.col').first().getAttribute('data-start-ms')).toBe(String(MON));
    // `labelledWeek`'s one block sits on the first padding day.
    await expect(page.locator('.ev')).toHaveCount(0);
    // And the window is a full-width grid, the way an unpadded one was:
    // the track's columns fill the pane, start at its edge, and carry no
    // transform at rest — a transformed ancestor would trap the blocks'
    // fixed-position tooltip.
    const cols = page.locator('.body .cols');
    expect(await cols.evaluate((el) => getComputedStyle(el).transform)).toBe('none');

  });

  test('a swipe puts the whole payload on the track, and the day under the finger stays put', async ({ page }) => {
    await page.goto(show('padded'));
    const box = (await page.getByTestId('week-body').boundingBox())!;
    const colWidth = (await page.locator('.col').first().boundingBox())!.width;
    await page.mouse.move(box.x + box.width / 2, box.y + 100);
    // A quarter column of wheel, which the gain makes half a column of
    // track: no day crossed, so nothing handed up — but the track is
    // sliding, all 21 days of it, and the block from the padding is now on
    // it.
    await page.mouse.wheel(-Math.round(colWidth / 4), 0);
    // Read in one go, straight after the wheel: the lull that settles the
    // track is 120ms away, and on a slow runner separate round trips add up
    // (CI, 2026-09-03: the offset was read mid-snap and came up short).
    const mid = await page.evaluate((mon) => {
      const track = document.querySelector('.body .track')!.getBoundingClientRect();
      const first = document.querySelector(`.col[data-start-ms="${mon}"]`)!.getBoundingClientRect();
      return {
        cols: document.querySelectorAll('.col').length,
        evs: document.querySelectorAll('.ev').length,
        left: first.left - track.left,
        pan: (window as any).__lastPan ?? null,
      };
    }, MON);
    expect(mid.cols).toBe(21);
    expect(mid.evs).toBe(1);
    expect(mid.pan).toBeNull();
    // The window's first day is still the first column at the pane's edge,
    // plus the half column of travel.
    expect(mid.left).toBeCloseTo(colWidth / 2, 0);
    // After the lull it settles back to the window, nothing having moved.
    await expect(page.locator('.col')).toHaveCount(7);
    expect(await page.locator('.col').first().getAttribute('data-start-ms')).toBe(String(MON));
  });
});

test.describe('WeekGrid: the all-day band while sliding', () => {
  const show = (f: string) => `/tests/harness/index.html?c=WeekGrid&f=${f}`;
  const rowsOf = (page: Page) => page.locator('.band .rows').evaluate((el) => {
    const rows = new Set([...el.querySelectorAll('.chip')].map((c) => (c as HTMLElement).style.gridRow));
    return { rows: rows.size, height: el.getBoundingClientRect().height };
  });

  test('the rows are the window\'s, keep their height through a swipe, and off-screen labels pin', async ({ page }) => {
    // Reported 2026-09-03 with a screenshot: two rows at rest became four
    // during the drag — the payload's own packing over three weeks — and
    // snapped back to two on release, and the chips' labels sat off-screen
    // in the padding, so the band read as an empty tinted block.
    await page.goto(show('padded-allday'));
    const chips = page.locator('.band .chip');
    await expect(chips).toHaveCount(2);
    const rest = await rowsOf(page);
    expect(rest.rows).toBe(2);
    // The payload numbered these rows 2 and 3; the band does not care.
    await expect(chips.filter({ hasText: 'From the padding' })).toHaveClass(/cl/);

    const box = (await page.getByTestId('week-body').boundingBox())!;
    const colWidth = (await page.locator('.col').first().boundingBox())!.width;
    await page.mouse.move(box.x + box.width / 2, box.y + 100);
    await page.mouse.wheel(-Math.round(colWidth / 4), 0);
    const mid = await page.evaluate(() => {
      const rows = document.querySelector('.band .rows')!;
      const chips = [...rows.querySelectorAll('.chip')] as HTMLElement[];
      const pinned = chips.find((c) => c.textContent!.includes('From the padding'))!;
      return {
        sliding: rows.classList.contains('sliding'),
        count: chips.length,
        rows: new Set(chips.map((c) => c.style.gridRow)).size,
        height: rows.getBoundingClientRect().height,
        pinnedPadding: parseFloat(getComputedStyle(pinned).paddingLeft),
        pinnedMark: getComputedStyle(pinned, '::before').width,
        continuing: pinned.classList.contains('cl'),
      };
    });
    expect(mid.sliding).toBe(true);
    // The padding-only chip joins in the free row; nothing adds a row.
    expect(mid.count).toBe(3);
    expect(mid.rows).toBe(2);
    expect(mid.height).toBe(rest.height);
    // The chip from the padding runs on into it, uncut — and its label stays
    // at the pane's edge, with the mark, since its start is off the pane.
    expect(mid.continuing).toBe(false);
    expect(mid.pinnedPadding).toBeGreaterThan(7);
    expect(parseFloat(mid.pinnedMark)).toBeGreaterThan(0);

    await expect(chips).toHaveCount(2);
    expect((await rowsOf(page)).height).toBe(rest.height);
  });

  test('a chip out of a padded payload still opens its own event', async ({ page }) => {
    // The lanes are repacked here, and their `idx` has to go on pointing into
    // the payload's own event list, or a click asks for the wrong event —
    // or, when the id resolves to nothing, for none at all (2026-09-04, the
    // shape of "I press an all-day event and nothing happens").
    await page.goto(show('padded-allday'));
    await page.locator('.chip').filter({ hasText: 'From the padding' }).click();
    await expect(page.getByRole('dialog', { name: 'From the padding' })).toBeVisible();
  });
});

test.describe('WeekGrid: more all-day events than the band draws', () => {
  const show = (f: string) => `/tests/harness/index.html?c=WeekGrid&f=${f}`;
  const more = (page: Page) => page.locator('.band .more');

  test('"+N more" expands the band and folds it back', async ({ page }) => {
    // Reported by email 2026-09-04 (Michael Brennan, on 1.2.0): a week with
    // many all-day events showed "+70 more" and clicking it did nothing.
    // Six spans cross this window and four rows are drawn.
    await page.goto(show('allday-overflow'));
    const chips = page.locator('.band .chip');
    await expect(chips).toHaveCount(4);
    await expect(more(page)).toHaveText('+2 more');
    // The count is the window's: the three spans in the padding are not
    // hidden events of the week on screen, and never were.
    await expect(more(page)).toHaveAttribute('aria-expanded', 'false');
    await expect(chips.filter({ hasText: 'Padding span' })).toHaveCount(0);

    await more(page).click();
    await expect(chips).toHaveCount(6);
    await expect(more(page)).toHaveText('Show fewer');
    await expect(more(page)).toHaveAttribute('aria-expanded', 'true');
    // Six rows, so every hidden span is now on one of its own.
    const rows = await page.locator('.band .rows').evaluate(
      (el) => new Set([...el.querySelectorAll('.chip')].map((c) => (c as HTMLElement).style.gridRow)).size,
    );
    expect(rows).toBe(6);
    // And it scrolls rather than pushing the hour grid off the window.
    expect(await page.locator('.band .track').evaluate((el) => getComputedStyle(el).overflowY))
      .toBe('auto');

    await more(page).click();
    await expect(chips).toHaveCount(4);
    await expect(more(page)).toHaveText('+2 more');
  });

  test('the fold is a control, not a label, and only where it can answer', async ({ page }) => {
    // `AllDayBand` mounted without `onexpand` keeps the inert label it had —
    // the rule `MonthGrid`'s row-level "+N more" is written under: a label
    // that cannot answer a click must not invite one.
    await page.goto(show('allday-overflow'));
    expect(await more(page).evaluate((el) => el.tagName)).toBe('BUTTON');
    await page.goto('/tests/harness/index.html?c=AllDayBand&f=overflow');
    const bare = page.locator('.band .more');
    if (await bare.count()) expect(await bare.evaluate((el) => el.tagName)).toBe('DIV');
  });
});

/**
 * #185: a meeting room is a calendar, and the room's name is how people find
 * their way to it. Google's card ends with the calendar's name; the popover
 * named the description and nothing else, because a room's own address is
 * what the organizer line hides and a room booking has no Location.
 */
test.describe('EventPopover: the calendar it is on', () => {
  test('shows a coloured dot in the title row top-right with tooltip, aria-label and click-to-copy', async ({ page }) => {
    await page.goto('/tests/harness/index.html?c=EventPopover&f=room-calendar');
    await expect(page.locator('.pop .calendar')).toHaveCount(0);
    await expect(page.locator('.pop .organizer')).toHaveCount(0);
    // The room's own address stays hidden, as before.
    await expect(page.locator('.pop')).not.toContainText('resource.calendar.google.com');

    const dot = page.locator('.pop .titlerow .caldot');
    await expect(dot).toBeVisible();
    await expect(dot).toHaveAttribute('aria-label', 'LSG - Boardroom');
    await expect(dot).toHaveAttribute('title', 'LSG - Boardroom');
    await expect(dot.locator('.dot')).toHaveCSS('background-color', 'rgb(124, 179, 66)');

    const titleBox = (await page.locator('.pop .titlerow h2').boundingBox())!;
    const dotBox = (await dot.boundingBox())!;
    expect(dotBox.x).toBeGreaterThan(titleBox.x);

    await page.evaluate(() => {
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true,
        value: { writeText: async (value: string) => { (window as any).__fieldCopy = value; } },
      });
    });
    await page.getByRole('button', { name: 'LSG - Boardroom', exact: true }).click();
    await expect.poll(() => page.evaluate(() => (window as any).__fieldCopy)).toBe('LSG - Boardroom');
    await expect(page.locator('.pop .note')).toHaveText('Copied calendar name');
  });

  test('says nothing when the calendar is not known', async ({ page }) => {
    await page.goto('/tests/harness/index.html?c=EventPopover&f=readonly-conference');
    await expect(page.locator('.pop')).toBeVisible();
    await expect(page.locator('.pop .caldot')).toHaveCount(0);
  });
});

test.describe('EventPopover: who said no', () => {
  const show = (f: string) => `/tests/harness/index.html?c=EventPopover&f=${f}`;

  test('the guest list is summed above itself, and only when somebody declined', async ({ page }) => {
    // On a long guest list "how many are out" was a counting exercise.
    await page.goto(show('everyone-declined'));
    await expect(page.locator('.tally')).toHaveText('The other guest declined');
    // Emphasised, because every guest being out is the state worth a look.
    await expect(page.locator('.tally')).toHaveClass(/none/);

    await page.goto(show('some-declined'));
    await expect(page.locator('.tally')).toHaveText('1 of 3 guests declined');
    await expect(page.locator('.tally')).not.toHaveClass(/none/);

    // Nobody out, no row: "0 declined" on every event in the app is furniture.
    await page.goto(show('standup'));
    await expect(page.locator('.guest')).toHaveCount(3);
    await expect(page.locator('.tally')).toHaveCount(1); // petya declined
    await expect(page.locator('.tally')).toHaveText('1 of 2 guests declined');
  });
});

test.describe('WeekGrid: the day header on one line', () => {
  const show = (f: string) => `/tests/harness/index.html?c=WeekGrid&f=${f}`;

  test('name, number and sky share a row, and the number never moves for the sky', async ({ page }) => {
    // Asked for 2026-09-04: two rows at the top of every week, one of which
    // held only "FRI". The number stays centred whether or not the day has a
    // forecast, which is what the old absolutely-positioned `.wx` bought and
    // the three grid tracks buy now.
    await page.goto(show('weather'));
    const head = page.locator('.head:not(.gutter)').first();
    const rows = await head.evaluate((el) => {
      const box = (s: string) => {
        const n = el.querySelector(s);
        return n ? n.getBoundingClientRect() : null;
      };
      const dow = box('.dow')!, num = box('b')!, wx = box('.wx');
      return {
        oneLine: Math.abs(dow.top - num.top) < num.height && !!wx && Math.abs(wx!.top - num.top) < num.height,
        headHeight: el.getBoundingClientRect().height,
      };
    });
    expect(rows.oneLine).toBe(true);

    // Mon/Tue/Wed carry a forecast in this fixture and the rest do not
    // (`WEEK_WEATHER`), so the centres must still agree across the week.
    const centres = await page.locator('.head:not(.gutter)').evaluateAll((els) => els.map((el) => {
      const head = el.getBoundingClientRect();
      const num = el.querySelector('b')!.getBoundingClientRect();
      return Math.round((num.left + num.right) / 2 - (head.left + head.right) / 2);
    }));
    expect(new Set(centres).size, `number centres differ across the week: ${centres}`).toBe(1);
    expect(await page.locator('.head .wx').count()).toBeGreaterThan(0);
    expect(await page.locator('.head .wx').count()).toBeLessThan(centres.length);
  });
});

test.describe('EventBlock: nobody is coming', () => {
  const show = (f: string) => `/tests/harness/index.html?c=EventBlock&f=${f}`;

  test('it is said in words, and drawn as damage to the block in none of them', async ({ page }) => {
    // Reported 2026-09-04: a 1:1 the user organised, declined by its only
    // guest, looked exactly like one that was going ahead. Two louder cuts
    // were rejected on sight before this one — a ✕ in the corner, then a
    // strike through the title — so the marks they used are asserted absent,
    // not merely different.
    await page.goto(show('nobody-coming-60'));
    const ev = page.locator('.ev');
    await expect(ev).toHaveClass(/nobodycoming/);
    await expect(ev).toHaveAttribute('aria-label', /everyone declined/);
    await expect(ev.locator('.rs')).toHaveCount(0);
    await expect(ev.locator('em.none')).toHaveText('Everyone declined');
    // The location still gets its line: the news is added, not substituted.
    await expect(ev.locator('em').last()).toHaveText('Office');
    expect(await ev.locator('b').evaluate((el) => getComputedStyle(el).textDecorationLine))
      .toBe('none');

    // Under the ladder's meta threshold there is no room for a line, and the
    // fill carries it alone: quieter than an ordinary block, but not the
    // hollow of one you declined yourself.
    await page.goto(show('nobody-coming-15'));
    await expect(page.locator('.ev em.none')).toHaveCount(0);
    const quiet = await page.locator('.ev').evaluate((el) => getComputedStyle(el).backgroundColor);
    await page.goto(show('ladder-15'));
    const ordinary = await page.locator('.ev').evaluate((el) => getComputedStyle(el).backgroundColor);
    await page.goto(show('rsvp-declined-15'));
    const declined = await page.locator('.ev').evaluate((el) => getComputedStyle(el).backgroundColor);
    expect(quiet).not.toBe(ordinary);
    expect(quiet).not.toBe(declined);
    // And a block you declined yourself still wears its own strike, which
    // is the idiom this state deliberately stopped borrowing.
    expect(await page.locator('.ev b').evaluate((el) => getComputedStyle(el).textDecorationLine))
      .toContain('line-through');
  });
});

/**
 * The weather card behind a day header's sky (2026-09-07). Its first rule
 * is the place: the forecast is for `report.place`, decided the way
 * `report.source` says, and that may not be where the user is — a detected
 * place is a guess from the connection's IP and can be a city off — so the
 * card leads with both, on every variant, before any number.
 */
test.describe('Weather card', () => {
  const card = (page: import('@playwright/test').Page, name: string) =>
    page.getByRole('dialog', { name: `Weather for ${name}` });

  /** #129: right-clicking the card showed the engine's own menu — Reload,
   *  Inspect — over a calendar. The grid, the month cells and the blocks
   *  already refuse it; the card did not. */
  test('a right-click on the card does not open the browser menu', async ({ page }) => {
    await page.goto(show('WeatherPopover', 'today'));
    const c = card(page, 'Monday, September 7');
    await expect(c).toBeVisible();
    const prevented = await c.evaluate((el) => {
      const e = new MouseEvent('contextmenu', { bubbles: true, cancelable: true });
      el.dispatchEvent(e);
      return e.defaultPrevented;
    });
    expect(prevented).toBe(true);
  });

  test('today leads with now, and names the place and where it came from', async ({ page }) => {
    await page.goto(show('WeatherPopover', 'today'));
    const c = card(page, 'Monday, September 7');
    await expect(c).toBeVisible();
    await expect(c).toContainText('Gurugram');
    await expect(c).toContainText("from your connection's location, which may be a city off");
    await expect(c).toContainText('Now, as of 07:15');
    await expect(c).toContainText('26°C');
    for (const [label, value] of [['Feels', '29°'], ['Wind', '4 km/h'], ['Humid', '73%']]) {
      await expect(c).toContainText(label);
      await expect(c).toContainText(value);
    }
    await expect(c).toContainText('High 33° · Low 25°');
    await expect(c).toContainText('Sunrise 06:05 · Sunset 18:30');
    await expect(c).toHaveScreenshot('weather-card-today.png');
  });

  test('a later day is its forecast: low, rain, wind and the sun', async ({ page }) => {
    await page.goto(show('WeatherPopover', 'later'));
    const c = card(page, 'Thursday, September 10');
    await expect(c).toContainText('Thursday, September 10');
    await expect(c).toContainText('31°C');
    for (const [label, value] of [['Low', '25°'], ['Rain', '85%'], ['Wind', '18 km/h']]) {
      await expect(c).toContainText(label);
      await expect(c).toContainText(value);
    }
    await expect(c).not.toContainText('Feels');
    await expect(c).toContainText('Sunrise 06:06 · Sunset 18:29');
    await expect(c).toContainText('Gurugram');
  });

  test('a place the user chose says so', async ({ page }) => {
    await page.goto(show('WeatherPopover', 'configured'));
    const c = card(page, 'Thursday, September 10');
    await expect(c).toContainText('Sofia');
    await expect(c).toContainText("set in the bar's weather panel");
    await expect(c).not.toContainText('connection');
  });

  /** #117: a place set in OmaCal's own Settings says where it came from. */
  test('a place set in Settings says so', async ({ page }) => {
    await page.goto(show('WeatherPopover', 'settings'));
    const c = card(page, 'Thursday, September 10');
    await expect(c).toContainText('Plovdiv');
    await expect(c).toContainText("set in OmaCal's settings");
    await expect(c).not.toContainText('connection');
  });

  /** Found 2026-09-17: the connection told only the country, and the card
   *  named the city "21.997400". Now it names the country and says the
   *  forecast is no nearer than that. */
  test('a country-only guess names the country and says to set the city', async ({ page }) => {
    await page.goto(show('WeatherPopover', 'country'));
    const c = card(page, 'Thursday, September 10');
    await expect(c).toContainText('India');
    await expect(c).toContainText('only the country is known from your connection — set your city in Settings');
    await expect(c).not.toContainText('a city off');
  });

  /** A cache from before the card: no current, no extras, no place. The
   *  card still opens, says what it can, and calls the unknown place a
   *  detected one — the honest reading of a place nobody chose. */
  test('a cache from before the card still makes a card', async ({ page }) => {
    await page.goto(show('WeatherPopover', 'bare'));
    const c = card(page, 'Monday, September 7');
    await expect(c).toContainText('Unknown place');
    await expect(c).toContainText("from your connection's location");
    await expect(c).toContainText('Today');
    await expect(c).toContainText('30°C');
    await expect(c).toContainText('Low');
    await expect(c).toContainText('24°');
    await expect(c).not.toContainText('Rain');
    await expect(c).not.toContainText('Sunrise');
  });

  /**
   * The age line, which is the whole answer to "would anyone notice we are
   * showing yesterday's sky". It is on every card, so it means something
   * when it turns: a forecast the app could not refresh is kept and shown
   * rather than blanked, and without an age a two-day-old reading looks
   * exactly like a fresh one. The reading's own "as of 07:15" cannot carry
   * this — a stale cache repeats it unchanged.
   */
  test('a fresh card says how old it is, quietly', async ({ page }) => {
    await page.goto(show('WeatherPopover', 'today'));
    const c = card(page, 'Monday, September 7');
    await expect(c.locator('.age')).toHaveText('Updated 20 minutes ago');
    await expect(c.locator('.age.stale')).toHaveCount(0);
  });

  test('a stale card says so, loudly, and every number still shows', async ({ page }) => {
    await page.goto(show('WeatherPopover', 'stale'));
    const c = card(page, 'Monday, September 7');
    await expect(c.locator('.age')).toHaveText('Updated 3 days ago · may be out of date');
    await expect(c.locator('.age.stale')).toHaveCount(1);
    // The numbers are still the best there are; the card does not blank them.
    await expect(c).toContainText('26°C');
    await expect(c).toContainText('High 33° · Low 25°');
    await expect(c).toHaveScreenshot('weather-card-stale.png');
  });

  /** A cache with no timestamp is stale by the same rule: not knowing when
   *  a reading was taken is not a reason to call it current. */
  test('a card that cannot date its forecast says that too', async ({ page }) => {
    await page.goto(show('WeatherPopover', 'bare'));
    await expect(card(page, 'Monday, September 7').locator('.age')).toHaveText(
      'Updated at an unknown time · may be out of date',
    );
  });

  test('Fahrenheit takes mph with it', async ({ page }) => {
    await page.goto(show('WeatherPopover', 'today'));
    await page.evaluate(() => (window as any).__setTemperatureUnit('fahrenheit'));
    const c = card(page, 'Monday, September 7');
    await expect(c).toContainText('80°F');
    await expect(c).toContainText('84°');
    await expect(c).toContainText('3 mph');
    await expect(c).toContainText('High 92° · Low 77°');
  });
});

/**
 * The calendar's scrollers draw no bar (2026-09-07); the dialogs keep
 * theirs. Hiding the bar must not cost the scrolling itself, so the week
 * body is moved and read back.
 */
test.describe('quiet scrolling', () => {
  test('the week body and the filmstrip scroll without a bar, and still scroll', async ({ page }) => {
    await page.goto(show('WeekGrid', 'populated'));
    const body = page.locator('.body');
    expect(await body.evaluate((el) => getComputedStyle(el).scrollbarWidth)).toBe('none');
    const moved = await body.evaluate((el) => {
      el.scrollTop = 200;
      return el.scrollTop;
    });
    expect(moved).toBe(200);

    await page.goto(show('Filmstrip', 'week'));
    expect(await page.locator('.strip').evaluate((el) => getComputedStyle(el).scrollbarWidth)).toBe('none');
  });

  test('a dialog keeps its bar', async ({ page }) => {
    await page.goto(show('EventPopover', 'standup'));
    const pop = page.getByRole('dialog').first();
    await expect(pop).toBeVisible();
    expect(await pop.evaluate((el) => getComputedStyle(el).scrollbarWidth)).toBe('auto');
  });
});

/**
 * Importing a dropped `.ics` (#67). The panel is a preview first and an
 * action second, and these pin that order: what will happen, what will not,
 * and what is being left behind, all before there is anything to confirm.
 */
/** Issue #113: an event can be saved as an `.ics`. The chooser itself is the
 *  platform's, so what is testable here is the call, the occurrence it names,
 *  and what the card says afterwards — including for a cancel, where the
 *  right answer is nothing at all. */
test.describe('exporting an event', () => {
  const pop = (page: import('@playwright/test').Page) =>
    page.getByRole('dialog', { name: 'Standup' });

  test('exports the occurrence that is open, not the series DTSTART', async ({ page }) => {
    await page.goto(show('EventPopover', 'export-occurrence'));
    await pop(page).getByRole('button', { name: 'Export', exact: true }).click();
    await expect(pop(page)).toHaveCount(0);

    const [call] = await page.evaluate(() => window.__harness.calls
      .filter((c) => c.cmd === 'export_event').map((c) => c.args as any));
    expect(call.id).toBe(3);
    // The block that was clicked, which for a series is never `detail.start_ms`
    // — the same occurrence-identity trap the RSVP spec guards.
    expect(call.startMs).toBe(EXPORT_OCCURRENCE_START);
    expect(call.endMs - call.startMs).toBe(30 * 60_000);
  });

  test('the file it saved is named, not its whole path', async ({ page }) => {
    await page.goto(show('EventPopover', 'export-occurrence'));
    await page.evaluate(() => window.__harness.exportAnswers('/home/u/Documents/Board prep.ics'));
    await pop(page).getByRole('button', { name: 'Export', exact: true }).click();
    await expect(pop(page)).toHaveCount(0);
    expect(await page.evaluate(() => (window as any).__lastDone)).toBe('Saved Board prep.ics');
  });

  test('a dismissed chooser says nothing', async ({ page }) => {
    await page.goto(show('EventPopover', 'export-occurrence'));
    await page.evaluate(() => window.__harness.exportAnswers(null));
    await pop(page).getByRole('button', { name: 'Export', exact: true }).click();
    // The call went out; the card stayed quiet. Both halves, because a button
    // that does nothing and a button that refuses look the same from here.
    await expect.poll(async () => (await page.evaluate(() => window.__harness.calls
      .filter((c) => c.cmd === 'export_event'))).length).toBe(1);
    // Back on the card, ready to be pressed again, with nothing announced.
    await expect(pop(page).getByRole('button', { name: 'Export', exact: true })).toBeEnabled();
    expect(await page.evaluate(() => (window as any).__lastDone ?? null)).toBeNull();
  });

  /** Writing a file changes nothing on anybody's calendar, so a read-only
   *  event is exactly as exportable as one's own — and Edit and Delete must
   *  still be absent beside it. */
  test('an event that cannot be edited can still be exported', async ({ page }) => {
    await page.goto(show('EventPopover', 'readonly'));
    const card = page.getByRole('dialog', { name: 'Standup' });
    await expect(card.getByRole('button', { name: 'Export', exact: true })).toBeVisible();
    await expect(card.getByRole('button', { name: 'Edit', exact: true })).toHaveCount(0);
    await expect(card.getByRole('button', { name: 'Delete', exact: true })).toHaveCount(0);
  });
});

/** A guest's proposed new time (`proposal.rs`): both times, and one button for
 *  each answer. */
test.describe('the proposed new time panel', () => {
  const panel = (page: import('@playwright/test').Page) =>
    page.getByRole('dialog', { name: 'Proposed new time' });
  const open = async (page: import('@playwright/test').Page, fixture: string) => {
    await page.clock.setFixedTime(APP_NOW);
    await page.goto(show('ProposalPanel', fixture));
    await expect(panel(page)).toBeVisible();
    return panel(page);
  };
  const said = (page: import('@playwright/test').Page) => page.evaluate(() =>
    ({ moved: (window as any).__proposalMoved ?? false, closed: (window as any).__proposalClosed ?? false }));

  test('shows who proposes, the meeting, and both times', async ({ page }) => {
    const p = await open(page, 'guest');
    await expect(p.getByRole('heading')).toHaveText('Ana proposes a new time');
    await expect(p.locator('.title')).toHaveText('Client call');
    await expect(p.locator('dd')).toHaveText([
      'Tue, Jan 30 · 10:00 – 10:30', 'Wed, Jan 31 · 15:00 – 16:00',
    ]);
    // Nothing to warn about, and one date is not all there is to say of a
    // meeting that has only one.
    await expect(p.locator('.note')).toHaveCount(0);
    await expect(p.getByText('Only this date moves.')).toHaveCount(0);
    await expect(p.getByText('Keeping the current time sends nothing to anybody.')).toBeVisible();
  });

  test('Enter moves the meeting, and the button says the guests are told', async ({ page }) => {
    const p = await open(page, 'guest');
    await expect(p.getByRole('button', { name: 'Move and notify guests' })).toBeFocused();
    await page.keyboard.press('Enter');
    expect(await said(page)).toEqual({ moved: true, closed: false });
  });

  for (const way of ['the button', 'Escape', 'a click outside']) {
    test(`${way} keeps the current time`, async ({ page }) => {
      const p = await open(page, 'guest');
      if (way === 'Escape') await page.keyboard.press('Escape');
      else if (way === 'the button') await p.getByRole('button', { name: 'Keep current time' }).click();
      else await page.mouse.click(5, 5);
      expect(await said(page)).toEqual({ moved: false, closed: true });
    });
  }

  test('a date of a series says the others stay, and an unnamed guest goes by address', async ({ page }) => {
    const p = await open(page, 'series');
    await expect(p.getByRole('heading')).toHaveText('petya@x.com proposes a new time');
    await expect(p.getByText('Only this date moves. The other dates stay as they are.')).toBeVisible();
  });

  test('where nobody is emailed, the button does not say anybody is', async ({ page }) => {
    const p = await open(page, 'caldav');
    await expect(p.getByRole('button', { name: 'Move meeting' })).toBeFocused();
    await expect(p.getByText('notify')).toHaveCount(0);
  });

  test('somebody off the guest list is named by the address the file gives', async ({ page }) => {
    const p = await open(page, 'stranger');
    await expect(p.locator('.note')).toHaveText('ana@elsewhere.example is not on this meeting’s guest list.');
  });

  test('a time that has passed is said to have', async ({ page }) => {
    const p = await open(page, 'guest');
    await expect(p.getByText('The proposed time has already passed.')).toHaveCount(0);
    await page.clock.setFixedTime(APP_NOW + 7 * 24 * 3_600_000);
    await page.reload();
    await expect(p.getByText('The proposed time has already passed.')).toBeVisible();
  });

  test('a meeting past midnight ends on a day of its own', async ({ page }) => {
    const p = await open(page, 'overnight');
    await expect(p.locator('dd.new')).toHaveText('Wed, Jan 31 · 23:00 – Thu, Feb 1 · 01:00');
  });

  test('a meeting already at that time has nothing to move', async ({ page }) => {
    const p = await open(page, 'done');
    await expect(p.getByText('The meeting is already at this time.')).toBeVisible();
    await expect(p.getByRole('button')).toHaveText(['Close']);
    await page.keyboard.press('Enter');
    expect(await said(page)).toEqual({ moved: false, closed: true });
  });

  test('a long name and title stay inside a narrow window', async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 500 });
    const p = await open(page, 'long');
    const box = (await p.boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(360);
    // Nothing cut off sideways, the buttons above all.
    for (const part of ['header', '.body', 'footer', 'footer button']) {
      const cut = await p.locator(part).evaluateAll((els) => els.map((e) => e.scrollWidth - e.clientWidth));
      expect(cut.every((n) => n <= 0), `${part}: ${cut}`).toBe(true);
    }
    for (const b of await p.locator('footer button').all()) {
      const at = (await b.boundingBox())!;
      expect(at.x).toBeGreaterThanOrEqual(box.x);
      expect(at.x + at.width).toBeLessThanOrEqual(box.x + box.width);
    }
  });
});

test.describe('the ICS import panel', () => {
  const panel = (page: import('@playwright/test').Page, file: string) =>
    page.getByRole('dialog', { name: `Import ${file}` });

  test('says what it will import, what it will skip and why, and what it drops', async ({ page }) => {
    await page.goto(show('ImportPanel', 'mixed'));
    const p = panel(page, 'work.ics');
    await expect(p).toBeVisible();
    await expect(p.getByText('2 events to import, 1 skipped, 2 guest entries left behind')).toBeVisible();
    // The refusal is named, not counted.
    await expect(p.getByText('Third Thursday')).toBeVisible();
    await expect(p.getByText(/repeats in a way this version cannot store/)).toBeVisible();
    await expect(p.getByText('Guests are never invited by an import.')).toBeVisible();
    await expect(p.getByRole('button', { name: 'Import 2' })).toBeEnabled();
  });

  test('a file with nothing to import cannot be imported', async ({ page }) => {
    await page.goto(show('ImportPanel', 'nothing'));
    const p = panel(page, 'nothing.ics');
    await expect(p.getByText('0 events to import, 0 skipped')).toBeVisible();
    await expect(p.getByRole('button', { name: 'Import 0' })).toBeDisabled();
  });

  /** A disabled button was the whole button at 42% opacity, which takes its
   *  label and its fill towards each other. Both of the panel's disabled
   *  states are measured: a file with nothing in it, and an import that is
   *  still running, which disables Cancel too. The label and its key hint
   *  keep 3:1 over what is painted under them, any fading by the button or
   *  the panel included. */
  for (const state of ['nothing to import', 'importing'] as const) {
    test(`a disabled button can be read in every theme: ${state}`, async ({ page }) => {
      const running = state === 'importing';
      await page.goto(show('ImportPanel', running ? 'mixed' : 'nothing'));
      const p = panel(page, running ? 'work.ics' : 'nothing.ics');
      const go = p.locator('footer button').last();
      const fill = () => go.evaluate((el) => getComputedStyle(el).backgroundColor);
      if (running) {
        await expect(go).toBeEnabled();
        expect(await fill()).not.toBe('rgba(0, 0, 0, 0)');
        // An import that never answers, so the panel stays busy.
        await page.evaluate(() => {
          const tauri = (window as any).__TAURI_INTERNALS__;
          const invoke = tauri.invoke;
          tauri.invoke = (cmd: string, ...rest: unknown[]) =>
            cmd === 'run_ics_import' ? new Promise(() => {}) : invoke(cmd, ...rest);
        });
        await go.click();
        await expect(go).toHaveText('Importing…');
      }
      await expect(go).toBeDisabled();
      // What says it is not ready is the accent's fill, gone.
      expect(await fill()).toBe('rgba(0, 0, 0, 0)');

      const builtIn: { appearance: string; palette: Record<string, unknown> }[] =
        await page.evaluate(() => (window as any).__TAURI_INTERNALS__.invoke('appearance_previews'));
      const themes = [
        { appearance: 'nord', palette: { bg: '#2e3440', surface: '#353b47', text: '#d8dee9',
                                         muted: '#adb5c4', accent: '#81a1c1', is_dark: true } },
        ...builtIn,
      ];
      expect(themes.length).toBeGreaterThan(8);
      for (const { appearance, palette } of themes) {
        await page.evaluate((c) => (window as any).__setPalette(c), palette);
        const inks = await p.locator('footer button:disabled, footer button:disabled kbd').evaluateAll((els) => {
          const parse = (css: string) => {
            const n = (css.match(/[\d.]+/g) ?? []).map(Number);
            const scale = css.startsWith('color(') ? 255 : 1;
            return [n[0] * scale, n[1] * scale, n[2] * scale, n[3] ?? 1];
          };
          const mix = (top: number[], under: number[], a: number) =>
            [0, 1, 2].map((i) => top[i] * a + under[i] * (1 - a));
          const lum = (c: number[]) => {
            const [r, g, b] = c.map((v) => { v /= 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; });
            return 0.2126 * r + 0.7152 * g + 0.0722 * b;
          };
          return els.map((el) => {
            const chain: Element[] = [];
            for (let e: Element | null = el; e; e = e.parentElement) chain.unshift(e);
            // An element's opacity fades its fill, its children and its text
            // as one, so each is painted with everything in it, then faded.
            const paint = (i: number, under: number[], ink: boolean): number[] => {
              if (i === chain.length) return under;
              const style = getComputedStyle(chain[i]);
              const bg = parse(style.backgroundColor);
              let c = paint(i + 1, mix(bg, under, bg[3]), ink);
              if (ink && i === chain.length - 1) { const t = parse(style.color); c = mix(t, c, t[3]); }
              return mix(c, under, Number(style.opacity));
            };
            const [hi, lo] = [true, false].map((ink) => lum(paint(0, [0, 0, 0], ink))).sort((x, y) => y - x);
            return { what: el.textContent, ratio: (hi + 0.05) / (lo + 0.05) };
          });
        });
        // Import and its hint, or Cancel and Import, which has no hint then.
        expect(inks, appearance).toHaveLength(2);
        for (const { what, ratio } of inks) expect.soft(ratio, `${appearance}: ${what}`).toBeGreaterThanOrEqual(3);
      }
    });
  }

  test('a file that is not a calendar says so instead of a plan', async ({ page }) => {
    await page.goto(show('ImportPanel', 'unreadable'));
    const p = panel(page, 'bad.ics');
    await expect(p.getByRole('alert')).toContainText('not an iCalendar file');
    await expect(p.getByRole('button', { name: /^Import/ })).toBeDisabled();
  });

  /** Issue #112: the panel counted what would arrive and named only what
   *  would not. A count alone asks the user to trust a number about a file
   *  they did not write, which is the wrong way round for a write that
   *  creates many events at once. */
  test('every event that will be imported is named, with when it lands', async ({ page }) => {
    await page.goto(show('ImportPanel', 'mixed'));
    const p = panel(page, 'work.ics');
    const rows = p.locator('.arriving li');
    await expect(rows).toHaveCount(2);
    await expect(rows.nth(0)).toContainText('Lunch');
    await expect(rows.nth(1)).toContainText('Standup');
    // The cadence too: a series and a one-off are different promises, and the
    // plan already knew which was which.
    await expect(rows.nth(1)).toContainText('weekdays');
    await expect(rows.nth(0)).not.toContainText('weekdays');
    // The skipped list is still there, on the other side of the same rule.
    await expect(p.locator('.skipped li')).toHaveCount(1);
  });

  test('an all-day event says its day and invents no time', async ({ page }) => {
    await page.goto(show('ImportPanel', 'allday'));
    const p = panel(page, 'allday.ics');
    const rows = p.locator('.arriving li');
    await expect(rows).toHaveCount(2);
    // `·` separates the day from the clock, and an all-day row has no clock
    // to separate — asserting on the separator rather than on a rendered
    // hour keeps this independent of the clock-format preference.
    await expect(rows.filter({ hasText: 'Berlin trip' })).not.toContainText('·');
    await expect(rows.filter({ hasText: 'Lunch' })).toContainText('·');
    // And its day is the file's own, not the day its instant falls on here.
    await expect(rows.filter({ hasText: 'Berlin trip' })).toContainText('8');
    await expect(rows.filter({ hasText: 'Berlin trip' })).not.toContainText('7');
  });

  test('a file with nothing to import lists nothing', async ({ page }) => {
    await page.goto(show('ImportPanel', 'nothing'));
    await expect(panel(page, 'nothing.ics').locator('.arriving li')).toHaveCount(0);
  });

  const runs = (page: Page) =>
    page.evaluate(() => window.__harness.calls.filter((c) => c.cmd === 'run_ics_import').length);

  // The panel used to turn into a report with a Done button: a second dialog
  // to dismiss for news that needed no answer (2026-12-22). The app says
  // what landed now, so the panel only hands it on.
  test('importing hands on what it did and where, and shows no second step', async ({ page }) => {
    await page.goto(show('ImportPanel', 'mixed'));
    const p = panel(page, 'work.ics');
    await p.getByRole('button', { name: 'Import 2' }).click();
    await expect.poll(() => page.evaluate(() => (window as any).__imported))
      .toEqual({ imported: 2, calendarId: 8 });
    await expect(p.getByRole('button', { name: 'Done' })).toHaveCount(0);
    await expect(p.getByText(/imported\./)).toHaveCount(0);
  });

  test('Enter imports, as the button does', async ({ page }) => {
    await page.goto(show('ImportPanel', 'mixed'));
    const p = panel(page, 'work.ics');
    await expect(p.getByRole('button', { name: 'Import 2' })).toBeEnabled();
    await page.keyboard.press('Enter');
    await expect.poll(() => page.evaluate(() => (window as any).__imported))
      .toEqual({ imported: 2, calendarId: 8 });
    expect(await runs(page)).toBe(1);
  });

  test('Enter imports nothing from a file with nothing to import', async ({ page }) => {
    await page.goto(show('ImportPanel', 'nothing'));
    const p = panel(page, 'nothing.ics');
    await expect(p.getByRole('button', { name: 'Import 0' })).toBeDisabled();
    await page.keyboard.press('Enter');
    await page.waitForTimeout(200);
    expect(await runs(page)).toBe(0);
  });

  // What answers Enter itself keeps it.
  test('Enter on a focused Cancel cancels and imports nothing', async ({ page }) => {
    await page.goto(show('ImportPanel', 'mixed'));
    const p = panel(page, 'work.ics');
    await expect(p.getByRole('button', { name: 'Import 2' })).toBeEnabled();
    await p.getByRole('button', { name: 'Cancel' }).focus();
    await page.keyboard.press('Enter');
    await expect.poll(() => page.evaluate(() => (window as any).__importClosed)).toBe(true);
    await page.waitForTimeout(200);
    expect(await runs(page)).toBe(0);
  });

  test('Enter in the calendar picker opens its list and imports nothing', async ({ page }) => {
    await page.goto(show('ImportPanel', 'mixed'));
    const p = panel(page, 'work.ics');
    await expect(p.getByRole('button', { name: 'Import 2' })).toBeEnabled();
    await p.getByRole('combobox', { name: 'Import into' }).focus();
    await page.keyboard.press('Enter');
    await expect(p.getByRole('listbox', { name: 'Import into' })).toBeVisible();
    await page.waitForTimeout(200);
    expect(await runs(page)).toBe(0);
  });

  /** Reported 2026-12-22, a screenshot of the panel beside the rest of the
   *  app: "it looks squished and bad". These pin what was wrong in it. */

  // The `<select>` it had was drawn by GTK: a white-edged box, the name
  // against its left edge, and a list in the system's colours.
  test("the calendar is picked from the app's own list, and the plan follows the pick", async ({ page }) => {
    await page.goto(show('ImportPanel', 'mixed'));
    const p = panel(page, 'work.ics');
    await expect(p.locator('select')).toHaveCount(0);
    const into = p.getByRole('combobox', { name: 'Import into' });
    await expect(into).toHaveText('Team');
    await into.click();
    await p.getByRole('option', { name: 'Personal' }).click();
    await expect(into).toHaveText('Personal');
    await expect.poll(() => page.evaluate(() => window.__harness.calls
      .filter((c) => c.cmd === 'plan_ics_import').map((c) => (c.args as { calendarId: number }).calendarId).pop()))
      .toBe(APP_PRIMARY_CALENDAR_ID);
  });

  // The file's name was the title, and a saved invitation's name is an id.
  test('a long file name takes one line under the title and stays inside the panel', async ({ page }) => {
    await page.goto(show('ImportPanel', 'longname'));
    const p = panel(page, LONG_ICS);
    await expect(p.getByRole('heading', { name: 'Import events' })).toBeVisible();
    const file = p.getByTitle(LONG_ICS);
    await expect(file).toBeVisible();
    const { lines, right, panelRight } = await file.evaluate((el) => {
      const range = document.createRange();
      range.selectNodeContents(el);
      const tops = new Set([...range.getClientRects()].map((r) => Math.round(r.top)));
      return { lines: tops.size, right: el.getBoundingClientRect().right,
               panelRight: el.closest('[role="dialog"]')!.getBoundingClientRect().right };
    });
    expect(lines).toBe(1);
    expect(right).toBeLessThanOrEqual(panelRight);
  });

  // Beside its reason, a skipped event's name got what the reason left over:
  // "Third Thur…".
  test('a skipped event is named in full, with its reason under it', async ({ page }) => {
    await page.goto(show('ImportPanel', 'mixed'));
    const row = panel(page, 'work.ics').locator('.skipped li');
    const name = row.getByText('Third Thursday', { exact: true });
    const why = row.getByText(/repeats in a way/);
    expect(await name.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    const [n, w] = [await name.boundingBox(), await why.boundingBox()];
    expect(w!.y).toBeGreaterThanOrEqual(n!.y + n!.height - 1);
  });

  // Centred by a transform, the panel was the containing block of the
  // picker's fixed list, and its own clipping cut the list at its edge.
  test("the calendar list opens whole, past the panel's edge", async ({ page }) => {
    await page.goto(show('ImportPanel', 'many-calendars'));
    const p = panel(page, 'nothing-much.ics');
    await p.getByRole('combobox', { name: 'Import into' }).click();
    const list = p.getByRole('listbox', { name: 'Import into' });
    await expect(list).toBeVisible();
    const [l, d] = [await list.boundingBox(), await p.boundingBox()];
    const below = d!.y + d!.height + 10;
    expect(l!.y + l!.height).toBeGreaterThan(below);
    // What is under the pointer there is the list, not whatever the panel
    // let through when it clipped it.
    expect(await page.evaluate(([x, y]) =>
      !!document.elementFromPoint(x, y)?.closest('[role="listbox"]'), [l!.x + 20, below])).toBe(true);
    // WebKitGTK also cuts the list at any ancestor that clips or scrolls,
    // which neither engine here does (seen in the app, 2026-12-23), so the
    // rule itself is pinned: nothing between the list and the page may.
    expect(await list.evaluate((el) => {
      const clips: string[] = [];
      for (let n = el.parentElement; n && n !== document.body; n = n.parentElement) {
        if (getComputedStyle(n).overflow !== 'visible') clips.push(n.className);
      }
      return clips;
    })).toEqual([]);
  });
});

test.describe('Header invitation tray: a row jumps to its date', () => {
  const jumps = (page: Page) => page.evaluate(() => (window as any).__inviteJumps);
  const tray = (page: Page) => page.getByRole('group', { name: 'Pending invitations' });
  const H = 3_600_000;

  test('an invitation hands App its event and start, closes the tray, and answers nothing', async ({ page }) => {
    await page.goto(show('Header', 'with-invites'));
    await page.getByRole('button', { name: '2 pending invitations' }).click();
    await page.getByRole('button', { name: 'Show NVP sync meeting on the calendar' }).click();
    expect(await jumps(page)).toEqual([
      { eventId: 901, startMs: MON + 34 * H, endMs: MON + 35 * H, allDayDate: null },
    ]);
    await expect(tray(page)).toHaveCount(0);
    // Looking is not dealing with it: no RSVP, no dismissal, and the badge
    // still counts both.
    const cmds = await page.evaluate(() => window.__harness.calls.map(c => c.cmd));
    expect(cmds).not.toContain('respond_to_event');
    expect(cmds).not.toContain('dismiss_invite');
    await expect(page.getByRole('button', { name: '2 pending invitations' })).toBeVisible();
  });

  test('an all-day invitation lands on its calendar-zone day, not its instant', async ({ page }) => {
    await page.goto(show('Header', 'with-invites'));
    await page.getByRole('button', { name: '2 pending invitations' }).click();
    await page.getByRole('button', { name: 'Show Team offsite on the calendar' }).click();
    expect(await jumps(page)).toEqual([
      { eventId: 902, startMs: MON + 24 * H, endMs: MON + 96 * H, allDayDate: '2024-01-30' },
    ]);
  });

  test('a repeating invitation hands up its next occurrence, not the series\' first', async ({ page }) => {
    await page.goto(show('Header', 'with-series-invites'));
    await page.getByRole('button', { name: '2 pending invitations' }).click();
    await page.getByRole('button', { name: 'Show Weekly sync on the calendar' }).click();
    // 950, not 911: that occurrence was moved, so it is its own row.
    expect(await jumps(page)).toEqual([
      { eventId: 950, startMs: MON + 36 * H, endMs: MON + 37 * H, allDayDate: null },
    ]);
  });

  test('a series with no known next occurrence lands on its row\'s date and names no event', async ({ page }) => {
    await page.goto(show('Header', 'with-series-invites'));
    await page.getByRole('button', { name: '2 pending invitations' }).click();
    await page.getByRole('button', { name: 'Show Odd series on the calendar' }).click();
    expect(await jumps(page)).toEqual([
      { eventId: null, startMs: MON - 30 * 24 * H, endMs: MON - 30 * 24 * H + H, allDayDate: null },
    ]);
  });

  test('Yes and × answer or dismiss without jumping', async ({ page }) => {
    await page.goto(show('Header', 'with-invites'));
    await page.getByRole('button', { name: '2 pending invitations' }).click();
    await page.getByTestId('invite-row').nth(0).getByRole('button', { name: 'Yes', exact: true }).click();
    await page.getByRole('button', { name: 'Dismiss invitation to Team offsite' }).click();
    expect(await jumps(page)).toEqual([]);
  });

  test('a decline lands on the meeting\'s day with no event to open', async ({ page }) => {
    await page.goto(show('Header', 'with-declines'));
    await page.getByRole('button', { name: '1 pending invitation, 2 declines' }).click();
    await page.getByRole('button', { name: 'Show Weekly ops on the calendar' }).click();
    expect(await jumps(page)).toEqual([
      { eventId: null, startMs: MON + 58 * H, endMs: MON + 59 * H, allDayDate: null },
    ]);
  });

  test('a reschedule lands on its new slot, the one being asked about', async ({ page }) => {
    await page.goto(show('Header', 'with-changes'));
    await page.getByRole('button', { name: /rescheduled/ }).click();
    await page.getByRole('button', { name: 'Show NVP sync on the calendar' }).click();
    await page.getByRole('button', { name: /rescheduled/ }).click();
    await page.getByRole('button', { name: 'Show Offsite on the calendar' }).click();
    expect(await jumps(page)).toEqual([
      { eventId: 71, startMs: MON + 58 * H, endMs: MON + 59 * H, allDayDate: null },
      { eventId: 72, startMs: MON + 96 * H, endMs: MON + 120 * H, allDayDate: '2024-02-02' },
    ]);
  });

  test('a rescheduled series lands on its next occurrence, not the master\'s first', async ({ page }) => {
    await page.goto(show('Header', 'with-series-change'));
    await page.getByRole('button', { name: /rescheduled/ }).click();
    await page.getByRole('button', { name: 'Show Weekly sync on the calendar' }).click();
    expect(await jumps(page)).toEqual([
      { eventId: 81, startMs: MON + 35 * H, endMs: MON + 36 * H, allDayDate: null },
    ]);
  });

  test('a repeating invitation\'s date line names its next occurrence', async ({ page }) => {
    await page.goto(show('Header', 'with-series-invites'));
    await page.getByRole('button', { name: '2 pending invitations' }).click();
    const row = (title: string) => page.getByTestId('invite-row').filter({ hasText: title });
    // MON + 36 h is Tuesday 2 January, 12:00; the series' first is a year
    // back, and the row must not read as that.
    await expect(row('Weekly sync')).toContainText('Tue, Jan 2 · 12:00 – 13:00');
    // With no next occurrence known, the row keeps its own date.
    await expect(row('Odd series')).toContainText('Sat, Dec 2');
  });

  test('a cancellation lands on the slot it vacated, with nothing to open', async ({ page }) => {
    await page.goto(show('Header', 'with-changes'));
    await page.getByRole('button', { name: /rescheduled/ }).click();
    await page.getByRole('button', { name: 'Show Retro on the calendar' }).click();
    expect(await jumps(page)).toEqual([
      { eventId: null, startMs: MON + 80 * H, endMs: MON + 81 * H, allDayDate: null },
    ]);
  });
});
