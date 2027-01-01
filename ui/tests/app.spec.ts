// App.svelte — the wiring the component specs cannot reach: two Tauri event
// listeners, the week-loading effect, and what the user is shown when any of
// it goes wrong. Everything here runs against the real component with a
// stubbed IPC layer (tests/harness/tauri.ts).

import { test, expect, type Page } from '@playwright/test';
import { DEFAULT_MEETING_FORMAT } from '../../packaging/omarchy-plugin/Timeline.mjs';
import {
  CHORDS, EDIT_CHORDS, EVENT_SHORTCUT_LIST, SHORTCUT_LIST, SHORTCUT_TEXT,
} from '../src/lib/shortcuts';
import {
  APP_MON, APP_NOW, KEYBOARD_FIRST_ID, weekLabel,
  APP_SOLO_SERIES_ID, APP_GUEST_OF_ID,
  APP_PRIMARY_CALENDAR_ID, APP_READER_CALENDAR_ID,
  APP_SERIES_DTSTART, APP_SERIES_OCCURRENCE, APP_SERIES_ID,
  APP_ALLDAY_OCCURRENCE, APP_ALLDAY_SERIES_DTSTART,
  XZONE_NOW, XZONE_STORED_START, XZONE_WEEK_START, XZONE_DAY,
  XZONE_DISPLAY_MISREADING,
  APP_ALLDAY_ID, appWritableWeek, APP_ONE_OFF_ID, APP_GUESTS_ID, PROPOSAL_REFUSED, POPOVER_DETAILS, appJanuaryMonth, CREATED_DETAIL,
} from './fixtures';
import { NO_CONFIG_ERROR } from './harness/tauri';
import { APP_CHROME_PX } from './harness/viewbox';
import { MACOS_GESTURES, type Wheel } from './macos-trackpad';

const WEEK = 7 * 24 * 3_600_000;
/** The week the app opens on, and the one a click on › moves to. */
const W1 = APP_MON;
const W2 = APP_MON + WEEK;

const app = (fixture = 'default') => `/tests/harness/index.html?c=App&f=${fixture}`;

/** The values `set_setting` was sent for one key, oldest first. */
const settingValues = (page: Page, key: string): Promise<any[]> =>
  page.evaluate((k) => window.__harness.settingValues(k), key);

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

test.describe('App', () => {
  test.beforeEach(async ({ page }) => {
    // `weekStart(new Date())` decides which week the app opens on, so the
    // clock has to be frozen before the page loads, not after.
    await page.clock.setFixedTime(APP_NOW);
  });

  test('loads the current week and reports the last sync', async ({ page }) => {
    await page.goto(app());
    await expect(page.locator('h1')).toHaveText('January 2024');
    await expect(page.locator('.ev b')).toHaveText(weekLabel(W1));
    // The sentence lives on the status light now (spec §2) rather than in the
    // header's own text. Same fact, same precision — a glance gets the colour
    // and a hover gets the minutes.
    await expect(page.locator('.light')).toHaveAttribute('aria-label', 'Synced 5 min ago');
    await expect(page.locator('.err')).toHaveCount(0);
  });

  test('active and inactive background transparency switch on window focus and persist', async ({ page }) => {
    await page.goto(app());
    await page.getByRole('button', {name: 'Menu'}).click();
    await page.getByRole('button', {name: 'Settings…'}).click();
    let modal = page.getByRole('dialog', {name: 'Settings'});
    await modal.getByRole('tab', {name: 'Appearance'}).click();
    for (const name of ['Active background transparency', 'Inactive background transparency']) {
      await expect(modal.getByRole('slider', {name, exact: true})).toHaveAttribute('max', '50');
      await expect(modal.getByRole('slider', {name, exact: true})).toHaveAttribute('step', '0.1');
    }
    await expect(modal.getByRole('slider', {name: 'Event transparency', exact: true})).toHaveAttribute('max', '25');
    await expect(modal.getByRole('slider', {name: 'Event transparency', exact: true})).toHaveAttribute('step', '0.1');
    for (const [name, value] of [['Active background transparency', '1.5'], ['Inactive background transparency', '4.1'], ['Event transparency', '20.5']]) {
      await modal.getByRole('slider', {name, exact: true}).evaluate((el, value) => {
        (el as HTMLInputElement).value = value;
        el.dispatchEvent(new Event('input', {bubbles: true}));
        el.dispatchEvent(new Event('change', {bubbles: true}));
      }, value);
    }
    await expect.poll(() => page.evaluate(() => (window as any).__harness.settingValues('appearancePreferences').length)).toBe(3);
    const alpha = () => page.evaluate(() => ({background: document.documentElement.style.getPropertyValue('--background-fill-opacity'), events: document.documentElement.style.getPropertyValue('--event-fill-opacity')}));
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await expect.poll(alpha).toEqual({background: '98.5%', events: '79.5%'});
    await page.evaluate(() => window.dispatchEvent(new Event('blur')));
    await expect.poll(alpha).toEqual({background: '95.9%', events: '79.5%'});
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await expect.poll(alpha).toEqual({background: '98.5%', events: '79.5%'});
    await modal.getByRole('slider', {name: 'Event transparency', exact: true}).focus();
    await expect.poll(alpha).toEqual({background: '98.5%', events: '79.5%'});
    await page.reload();
    await page.getByRole('button', {name: 'Menu'}).click();
    await page.getByRole('button', {name: 'Settings…'}).click();
    modal = page.getByRole('dialog', {name: 'Settings'});
    await modal.getByRole('tab', {name: 'Appearance'}).click();
    await expect(modal.getByRole('slider', {name: 'Active background transparency', exact: true})).toHaveValue('1.5');
    await expect(modal.getByRole('slider', {name: 'Inactive background transparency', exact: true})).toHaveValue('4.1');
    await page.evaluate(() => window.dispatchEvent(new Event('blur')));
    await expect.poll(alpha).toEqual({background: '95.9%', events: '79.5%'});
  });

  /** #137: a clicked task announcement opens the Tasks pane, which is where
   *  the task is. The click means "show me", never "done". */
  test('a clicked task announcement opens the Tasks pane', async ({ page }) => {
    await page.goto(app());
    await expect(page.getByRole('complementary', { name: 'Tasks' })).toHaveCount(0);
    await page.evaluate(() => (window as any).__harness.emit('open-task', { id: 11 }));
    await expect(page.getByRole('complementary', { name: 'Tasks' })).toBeVisible();
  });

  /** #165: the Tasks pane on a key, like every other place in the app. `x`,
   *  what goes in a checkbox; it toggles, as Menu → Tasks… does. */
  test('X opens the Tasks pane, and X again closes it', async ({ page }) => {
    await page.goto(app());
    await expect(page.locator('.vswitch button')).toHaveCount(5);
    const side = page.getByRole('complementary', { name: 'Tasks' });
    await expect(side).toHaveCount(0);
    await page.keyboard.press('x');
    await expect(side).toBeVisible();
    await page.keyboard.press('x');
    await expect(side).toHaveCount(0);
  });

  /** #138: the whole interface's size, for a screen whose scaling does not
   *  reach the app. Stored on release, not while the slider moves (zooming
   *  under the hand would move the slider itself), and one press back. */
  test('the interface scale is set on release and can go back to 100%', async ({ page }) => {
    await page.goto(app());
    await page.getByRole('button', {name: 'Menu'}).click();
    await page.getByRole('button', {name: 'Settings…'}).click();
    const modal = page.getByRole('dialog', {name: 'Settings'});
    await modal.getByRole('tab', {name: 'Appearance'}).click();
    const slider = modal.getByRole('slider', {name: 'Interface scale', exact: true});
    await expect(slider).toHaveValue('100');
    await expect(slider).toHaveAttribute('min', '75');
    await expect(slider).toHaveAttribute('max', '200');
    await expect(modal.getByRole('button', {name: 'Back to 100%'})).toHaveCount(0);
    const scaleCalls = () => page.evaluate(() =>
      (window as any).__harness.settingValues('interfaceScalePercent'));

    await slider.evaluate((el) => {
      (el as HTMLInputElement).value = '140';
      el.dispatchEvent(new Event('input', {bubbles: true}));
    });
    await expect(modal.locator('output[for="interface-scale"]')).toHaveText('140%');
    expect(await scaleCalls()).toEqual([]);
    await slider.evaluate((el) => {
      (el as HTMLInputElement).value = '150';
      el.dispatchEvent(new Event('input', {bubbles: true}));
      el.dispatchEvent(new Event('change', {bubbles: true}));
    });
    await expect.poll(scaleCalls).toEqual([150]);
    await expect(slider).toHaveValue('150');

    await modal.getByRole('button', {name: 'Back to 100%'}).click();
    await expect.poll(scaleCalls).toEqual([150, 100]);
    await expect(slider).toHaveValue('100');
    await expect(modal.getByRole('button', {name: 'Back to 100%'})).toHaveCount(0);
  });

  test('stored appearance separately fades the canvas and event fill after reload', async ({ page }) => {
    await page.goto(app());
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Appearance' }).click();

    const commit = (name: string, value: string) =>
      modal.getByRole('slider', { name, exact: true }).evaluate((el, next) => {
        (el as HTMLInputElement).value = next;
        el.dispatchEvent(new Event('input', { bubbles: true }));
        el.dispatchEvent(new Event('change', { bubbles: true }));
      }, value);
    await commit('Active background transparency', '50');
    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.settingValues('appearancePreferences').length,
    )).toBe(1);
    await commit('Event transparency', '25');
    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.settingValues('appearancePreferences').length,
    )).toBe(2);
    await modal.getByRole('radio', { name: 'Square' }).check();
    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.settingValues('appearancePreferences').length,
    )).toBe(3);

    // A fresh document has no preview state to inherit. Only get_settings and
    // App's startup application can reproduce the look after this reload.
    await page.reload();
    await expect(page.locator('.ev').first()).toBeVisible();
    await expect.poll(() => page.evaluate(() => ({
      background: document.documentElement.dataset.backgroundTransparency,
      events: document.documentElement.dataset.eventTransparency,
      corners: document.documentElement.dataset.eventCorners,
    }))).toEqual({ background: '50', events: '25', corners: 'square' });

    const bodyColour = await page.locator('body').evaluate(
      (el) => getComputedStyle(el).backgroundColor,
    );
    const appearanceCss = await page.evaluate(() => ({
      canvas: getComputedStyle(document.documentElement)
        .getPropertyValue('--calendar-canvas').trim(),
      backgroundFill: document.documentElement.style
        .getPropertyValue('--background-fill-opacity'),
      eventFill: document.documentElement.style.getPropertyValue('--event-fill-opacity'),
    }));
    const event = page.locator('.ev').first();
    const eventColour = await event.evaluate((el) => getComputedStyle(el).backgroundColor);
    expect(colourAlpha(bodyColour), JSON.stringify({ bodyColour, appearanceCss }))
      .toBeCloseTo(0.5, 2);
    expect(colourAlpha(eventColour)).toBeCloseTo(0.75, 2);
    await expect(event).toHaveCSS('border-radius', '0px');
    await expect(event).toHaveCSS('opacity', '1');
    await expect(event.locator('b')).toHaveCSS('opacity', '1');
  });

  test("Omarchy's 4% baseline can be previewed all the way down to opaque", async ({ page }) => {
    // The stub starts opaque, as Linux off Omarchy does; this is the Omarchy
    // story, where the backend answers 4 to match the compositor's blend.
    await page.addInitScript(() => {
      sessionStorage.setItem('omacal-stub-settings', JSON.stringify({
        backgroundTransparency: 4, eventTransparency: 4,
      }));
    });
    await page.goto(app());
    await expect.poll(() => page.evaluate(() => ({
      background: document.documentElement.dataset.backgroundTransparency,
      events: document.documentElement.dataset.eventTransparency,
    }))).toEqual({ background: '4', events: '4' });
    expect(colourAlpha(await page.locator('body').evaluate(
      (el) => getComputedStyle(el).backgroundColor,
    ))).toBeCloseTo(0.96, 2);

    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    for (const name of ['Active background transparency', 'Event transparency']) {
      await modal.getByRole('slider', { name, exact: true }).evaluate((el) => {
        (el as HTMLInputElement).value = '0';
        el.dispatchEvent(new Event('input', { bubbles: true }));
      });
    }

    expect(await page.evaluate(() => ({
      background: document.documentElement.style.getPropertyValue('--background-fill-opacity'),
      events: document.documentElement.style.getPropertyValue('--event-fill-opacity'),
    }))).toEqual({ background: '100%', events: '100%' });
    expect(colourAlpha(await page.locator('body').evaluate(
      (el) => getComputedStyle(el).backgroundColor,
    ))).toBe(1);
    expect(colourAlpha(await page.locator('.ev').first().evaluate(
      (el) => getComputedStyle(el).backgroundColor,
    ))).toBe(1);
  });

  test('navigating forward loads the next week', async ({ page }) => {
    await page.goto(app());
    await expect(page.locator('.ev b')).toHaveText(weekLabel(W1));
    await page.getByRole('button', { name: 'Next week' }).click();
    await expect(page.locator('h1')).toHaveText('February 2024');
    await expect(page.locator('.ev b')).toHaveText(weekLabel(W2));
  });

  /** The `open-date` entrance — `omacal 2024-03-14` against a running app.
   *  The backend has already shown the window; the event alone moves the
   *  calendar, in whatever view is already on screen. */
  test('an open-date event moves the calendar to that day', async ({ page }) => {
    await page.goto(app());
    await expect(page.locator('h1')).toHaveText('January 2024');
    await page.evaluate(() => window.__harness.emit('open-date', '2024-03-14'));
    await expect(page.locator('h1')).toHaveText('March 2024');
  });

  /** The `open-event` entrance — a clicked reminder: land on the occurrence
   *  and **select** it, opening nothing.
   *
   *  It used to open the popover, which is a panel carrying Yes/Maybe/No,
   *  Edit and Delete: showing somebody where a meeting is and putting its
   *  destructive controls under their cursor are different favours (Plamen,
   *  2026-09-08).
   *
   *  Three weeks out on purpose. The week is not loaded when the event
   *  arrives, so a version that set the cursor synchronously would look for
   *  the day among the *old* payload, find nothing and select nothing — the
   *  parking is the half that carries this. `keyboard-navigation` because
   *  its fixture draws each event in the day it actually starts in; the
   *  `writable` week deliberately renders four events in Monday's column
   *  whatever their `start_ms`, and no cursor could land on them.
   */
  test('a clicked reminder lands on the occurrence and selects it, opening nothing', async ({ page }) => {
    await page.clock.setFixedTime(APP_MON + 8 * 3_600_000);
    await page.goto(app('keyboard-navigation'));
    await expect(page.locator('.vswitch button.active')).toBeVisible();
    await expect(page.locator('[data-kbd-selected-event]')).toHaveCount(0);

    const start = APP_MON + 21 * 24 * 3_600_000 + 9 * 3_600_000;
    await page.evaluate(([id, s]) => window.__harness.emit('open-event', {
      id, startMs: s, endMs: (s as number) + 3_600_000,
    }), [KEYBOARD_FIRST_ID, start]);

    // The anchor moved to the occurrence's own week...
    await expect(page.locator('h1')).toHaveText('February 2024');
    // ...and the occurrence itself is selected, not merely its day.
    await expect(page.locator('[data-kbd-selected-event]')).toHaveCount(1);
    await expect(page.locator('[data-kbd-selected-event]')).toContainText('Plan the launch');
    // Nothing opened: not the popover it used to open, not anything else.
    await expect(page.getByRole('dialog')).toHaveCount(0);
  });

  /** Year draws no cursor, so anchoring it alone would leave the click showing
   *  a grid of months with nothing marked — strictly less than the popover
   *  this replaces. The click lands on a view that can answer "where is it". */
  test('a reminder clicked from Year lands on a view that can show the selection', async ({ page }) => {
    await page.clock.setFixedTime(APP_MON + 8 * 3_600_000);
    await page.goto(app('keyboard-navigation'));
    await page.getByRole('button', { name: 'Year', exact: true }).click();
    await expect(page.locator('[data-kbd-selected-event]')).toHaveCount(0);

    const start = APP_MON + 21 * 24 * 3_600_000 + 9 * 3_600_000;
    await page.evaluate(([id, s]) => window.__harness.emit('open-event', {
      id, startMs: s, endMs: (s as number) + 3_600_000,
    }), [KEYBOARD_FIRST_ID, start]);

    await expect(page.locator('[data-kbd-selected-event]')).toHaveCount(1);
    await expect(page.locator('[data-kbd-selected-event]')).toContainText('Plan the launch');
    await expect(page.getByRole('dialog')).toHaveCount(0);
  });

  /** The fresh-launch half of the same entrance: the date was parked on the
   *  backend before the webview existed, and mount collects it — so the app
   *  opens on that day instead of on today. */
  test('a dated fresh launch opens on that date', async ({ page }) => {
    await page.goto(app('launched-with-date'));
    await expect(page.locator('h1')).toHaveText('March 2024');
  });

  // D3. A background reload is issued for the week on screen, the user moves
  // on before it answers, and the answer arrives last. Without a stamp on each
  // request the late answer wins and paints the old week under the new week's
  // header — which is `$derived` from `weekStartMs` and has already moved —
  // and nothing short of navigating again ever puts it right.
  test('a slow background reload never repaints a week the user has left', async ({ page }) => {
    await page.goto(app());
    await expect(page.locator('.ev b')).toHaveText(weekLabel(W1));

    // Park the reload that `sync-finished` is about to trigger for W1.
    await page.evaluate((w) => window.__harness.hold(w), W1);
    await page.evaluate(() => window.__harness.emit('sync-finished', { upserted: 3 }));
    await expect.poll(() => page.evaluate(() => window.__harness.held())).toBe(1);

    // The user moves to next week while that request is still in flight.
    await page.getByRole('button', { name: 'Next week' }).click();
    await expect(page.locator('h1')).toHaveText('February 2024');
    await expect(page.locator('.ev b')).toHaveText(weekLabel(W2));

    // Now the stale answer lands. It must be dropped, not painted.
    await page.evaluate((w) => window.__harness.release(w), W1);
    await expect(page.locator('.ev b')).toHaveText(weekLabel(W2));
    await expect(page.locator('h1')).toHaveText('February 2024');
  });

  // D2. The header's "Synced N ago" is computed from the last *successful*
  // sync, so it is structurally incapable of reporting that sync is broken.
  test('a failed background sync says so', async ({ page }) => {
    await page.goto(app());
    await expect(page.locator('.err')).toHaveCount(0);

    await page.evaluate(() =>
      window.__harness.emit('sync-failed', {
        message: 'Sync failed for mragg (dav.example.org). OmaCal will keep trying.',
      }),
    );
    await expect(page.locator('.err')).toContainText('Sync failed for mragg (dav.example.org)');
  });

  test('partial sync refreshes Year while keeping the failed-account message visible', async ({ page }) => {
    await page.goto(app());
    const yearButton = page.getByRole('button', { name: 'Year', exact: true });
    await expect(yearButton).toBeVisible();
    const year = new Date(APP_NOW).getUTCFullYear();
    const months = Array.from({ length: 12 }, (_, index) => ({
      month: index + 1, lead_blanks: 0,
      days: [{ start_ms: Date.UTC(year, index, 1), day: 1, has_all_day: false, unsynced: true }],
    }));
    await page.evaluate((year) => window.__harness.setResponseData({ year }), { year, months });
    await yearButton.click();
    await expect(page.locator('.yday.unsynced')).toHaveCount(12);
    for (const month of months) month.days[0].unsynced = false;
    await page.evaluate(async (year) => {
      window.__harness.setResponseData({ year });
      await window.__harness.emit('sync-failed', { message: 'Other calendar failed' });
    }, { year, months });
    await expect(page.locator('.yday.unsynced')).toHaveCount(0);
    await expect(page.locator('.yday')).toHaveCount(12);
    await expect(page.locator('.err')).toContainText('Other calendar failed');
    await page.evaluate(() => window.__harness.emit('sync-finished', {}));
    await expect(page.locator('.err')).toHaveCount(0);
  });

  // An account whose refresh token died gets its own surface: a standing
  // banner naming the account, with the one button that fixes it. The generic
  // "it will keep trying" toast would be a lie here — the backend has stopped
  // trying — which is why this is `needs_reauth` on status and not `error`.
  test('a dead account offers reconnect, and reconnecting clears it', async ({ page }) => {
    await page.goto(app('needs-reauth'));

    const banner = page.getByTestId('reauth-banner');
    await expect(banner).toContainText('me@x.com');
    // The light agrees with the banner rather than reading "Synced 5 min ago"
    // in green off the last success.
    await expect(page.locator('.light'))
      .toHaveAttribute('aria-label', 'An account needs to be reconnected');

    await banner.getByRole('button', { name: 'Reconnect' }).click();

    // The click runs the real sign-in flow, and the refreshed status stops
    // asking — banner gone, light back on the last successful sync.
    await expect(banner).toHaveCount(0);
    const signIns = await page.evaluate(() =>
      window.__harness.calls.filter((c) => c.cmd === 'sign_in').length);
    expect(signIns).toBe(1);
  });

  // The update notice's one action goes through the backend: no URL crosses
  // from the webview, the command opens the page the daily check fetched.
  test("What's new asks the backend to open the release page", async ({ page }) => {
    await page.goto(app('update-available'));
    const banner = page.getByTestId('update-banner');
    await expect(banner).toContainText('OmaCal 0.2.0 is available');

    await banner.getByRole('button', { name: "What's new" }).click();
    const calls = await page.evaluate(() =>
      window.__harness.calls.filter((c) => c.cmd === 'open_latest_release'));
    expect(calls).toHaveLength(1);
    // No argument at all — the URL is the backend's to choose.
    expect(calls[0].args).toEqual({});
  });

  // D2, the other half: the label has to keep counting on its own. It used to
  // recompute only when `status` changed — that is, only when a sync
  // succeeded — so it froze at its last value exactly when sync stopped.
  test('the synced label keeps counting while nothing happens', async ({ page }) => {
    await page.clock.install({ time: APP_NOW });
    await page.goto(app());
    await expect(page.locator('.light')).toHaveAttribute('aria-label', 'Synced 5 min ago');

    await page.clock.fastForward('10:00');
    // Unweakened by the move: the light's name is built from the same
    // `relativeTime` the label was, so this still catches a value that froze
    // at its last sync — which is exactly when its staleness is worth seeing.
    await expect(page.locator('.light')).toHaveAttribute('aria-label', 'Synced 15 min ago');
  });

  // D6. This reload used to sit outside any try/catch, so a failure here was
  // an unhandled rejection in the console and nothing at all on screen.
  test('a failed background reload surfaces instead of vanishing', async ({ page }) => {
    await page.goto(app());
    await expect(page.locator('.ev b')).toHaveText(weekLabel(W1));

    await page.evaluate(() => window.__harness.failNextWeek('database is locked'));
    await page.evaluate(() => window.__harness.emit('sync-finished', { upserted: 1 }));
    await expect(page.locator('.err')).toContainText('database is locked');
  });

  // D5. The likeliest first-run failure, and the half that matters — "Create
  // it with client_id and client_secret" — is the half a 320px ellipsised
  // line threw away.
  test('the first-run config error is readable in full', async ({ page }) => {
    await page.goto(app('no-config'));
    await page.getByRole('button', { name: 'Connect calendar…' }).click();
    await page.getByRole('menuitem', { name: 'Google Calendar' }).click();

    const err = page.locator('.err');
    await expect(err).toContainText('Create it with client_id and client_secret');

    // Not clipped horizontally, and taller than the single line it used to be
    // squeezed into.
    const clipped = await err.evaluate((el) => el.scrollWidth > el.clientWidth + 1);
    expect(clipped, 'the error text is being cut off horizontally').toBe(false);
    const box = await err.boundingBox();
    expect(box!.height).toBeGreaterThan(24);
  });

  test('the error clears when the user moves to another week', async ({ page }) => {
    await page.goto(app('no-config'));
    await page.getByRole('button', { name: 'Connect calendar…' }).click();
    await page.getByRole('menuitem', { name: 'Google Calendar' }).click();
    await expect(page.locator('.err')).toContainText(NO_CONFIG_ERROR);

    await page.getByRole('button', { name: 'Next week' }).click();
    await expect(page.locator('.err')).toHaveCount(0);
  });

  // Task 6: the calendar popover is Header's own concern, but the reload
  // that feeds it is App's. Without it, a second account's calendars stay
  // invisible until the app is relaunched — a second account you cannot see
  // is the same as no second account.
  test('signing in reloads the calendar list', async ({ page }) => {
    await page.goto(app());
    const calendarCalls = () =>
      page.evaluate(() =>
        window.__harness.calls.filter((c) => c.cmd === 'get_calendars').length,
      );
    // Wait for the mount effect's own `get_calendars` to land before taking
    // the baseline — otherwise that call can race the click below and land
    // during the "after" window instead, inflating the count for the wrong
    // reason and passing even if sign-in never reloads anything.
    await expect.poll(calendarCalls).toBeGreaterThan(0);
    const before = await calendarCalls();

    // Behind the hamburger now (spec §1), so getting to it is part of the act.
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Add Google account' }).click();
    await expect.poll(calendarCalls).toBeGreaterThan(before);
  });

  // Task 7: the picker opens after every sign-in — first account or fifth —
  // so a freshly imported set of calendars, all switched on by default, is
  // never left syncing behind the user's back without them having seen it.
  test('signing in opens the picker with the new calendars in it', async ({ page }) => {
    await page.goto(app('sign-in-adds-account'));
    await page.getByRole('button', { name: 'Connect calendar…' }).click();
    await page.getByRole('menuitem', { name: 'Google Calendar' }).click();
    await expect(page.locator('.panel')).toBeVisible();
    await expect(page.locator('.acct')).toHaveCount(1);
  });

  // Fix round 1 (Task 7), finding 2: `open` is bound two levels deep —
  // `App` to `Header` to `CalendarPopover` — and every existing spec signs
  // in exactly once, so a one-way binding on either leg is invisible: the
  // panel would still be visible right after that first sign-in even if
  // closing it never made its way back up to `App`'s own `pickerOpen`. Only
  // a second sign-in, after the first close, can catch `pickerOpen` stuck
  // true and unable to reopen the (by-then-closed) child.
  test('closing the picker then signing in again reopens it', async ({ page }) => {
    await page.goto(app('sign-in-adds-account'));
    await page.getByRole('button', { name: 'Connect calendar…' }).click();
    await page.getByRole('menuitem', { name: 'Google Calendar' }).click();
    await expect(page.locator('.panel')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.locator('.panel')).toHaveCount(0);
    // **One Escape closes one layer.** The picker is gone and the menu it
    // opened inside is still standing, which is what lets the next click reach
    // Add account — and is the behaviour three `window` keydown listeners
    // would otherwise collapse into one keystroke.
    await page.getByRole('button', { name: 'Add Google account' }).click();
    await expect(page.locator('.panel')).toBeVisible();
  });

  // Same round trip, via the click-away close path rather than Escape —
  // both are ways `CalendarPopover` sets its own `open` to false, and the
  // reviewer who found this confirmed both propagate up correctly.
  test('clicking away then signing in again reopens it', async ({ page }) => {
    await page.goto(app('sign-in-adds-account'));
    await page.getByRole('button', { name: 'Connect calendar…' }).click();
    await page.getByRole('menuitem', { name: 'Google Calendar' }).click();
    await expect(page.locator('.panel')).toBeVisible();
    // **The picker's own scrim**, named exactly: the menu it now sits inside
    // has one too, and clicking the wrong one would close the wrong layer.
    await page.getByRole('button', { name: 'Close', exact: true }).click();
    await expect(page.locator('.panel')).toHaveCount(0);

    await page.getByRole('button', { name: 'Add Google account' }).click();
    await expect(page.locator('.panel')).toBeVisible();
  });

  // Task 5: the switcher, the keyboard, and the shared anchor date. `.col` is
  // WeekGrid's own day-column class (see `WeekGrid.svelte`; the brief's draft
  // used `.daycol` as a placeholder, same correction Task 2 already made for
  // its own two specs).

  // Plan 4 Task 5: Year and Big Year join the other three, replacing the
  // "two of them not yet built" spec this superseded — `disabled` slots are
  // gone for good (DoD: "no disabled slots").
  test('all five views are reachable', async ({ page }) => {
    await page.goto(app('connected'));
    // Wait on the buttons *existing* before asserting none are disabled. The
    // disabled-count assertion alone is satisfied by an unmounted page — zero
    // buttons are disabled when there are zero buttons — so it waited for
    // nothing and the keypress below landed before `<svelte:window onkeydown>`
    // had attached. Same mount race the two specs after this one guard against.
    await expect(page.locator('.vswitch button')).toHaveCount(5);
    await expect(page.locator('.vswitch button[disabled]')).toHaveCount(0);
    await page.keyboard.press('4');
    await expect(page.locator('.ymonth')).toHaveCount(12);
    await page.keyboard.press('5');
    await expect(page.locator('.rrow')).toHaveCount(14);
  });

  test('H and L step by a year in the year views', async ({ page }) => {
    await page.goto(app('connected'));
    // Same mount race every other spec in this file guards against — see
    // "number keys switch views" above: fired before `<svelte:window
    // onkeydown>` has attached, the keypress lands on nothing and is gone.
    await expect(page.locator('.vswitch button')).toHaveCount(5);
    await page.keyboard.press('4');
    const before = await page.locator('.ygrid').getAttribute('data-year');
    await page.keyboard.press('l');
    const after = await page.locator('.ygrid').getAttribute('data-year');
    expect(Number(after)).toBe(Number(before) + 1);
  });

  test('the keys work on a layout that writes its own script (#38)', async ({ page }) => {
    // @xmha97's top-row digits write Persian ۱۲۳, so only the numpad, which
    // writes Latin digits on every layout, switched views; his `h` writes
    // something else too. The physical key is read instead when the layout
    // writes a non-ASCII character. `dispatchEvent` because Playwright's
    // keyboard cannot type a layout; the app reads the same `key`/`code`
    // pair a real press would carry.
    await page.goto(app('connected'));
    await expect(page.locator('.vswitch button')).toHaveCount(5); // mount race — see above
    await page.locator('body').dispatchEvent('keydown', { key: '۱', code: 'Digit1' });
    await expect(page.locator('.col')).toHaveCount(1);
    await page.locator('body').dispatchEvent('keydown', { key: '۳', code: 'Digit3' });
    await expect(page.locator('.mcell').first()).toBeVisible();
    await expect(page.locator('h1')).toHaveText('January 2024');
    // Bulgarian phonetic: х on the H key steps back a month.
    await page.locator('body').dispatchEvent('keydown', { key: 'х', code: 'KeyH' });
    await expect(page.locator('h1')).toHaveText('December 2023');
    // Dvorak's d on the same physical key means d, which is no shortcut.
    await page.locator('body').dispatchEvent('keydown', { key: 'd', code: 'KeyH' });
    await expect(page.locator('h1')).toHaveText('December 2023');
  });

  test('big year reaches this year and next, and no further back', async ({ page }) => {
    // Spec §4: it is a planning surface — what is coming, not what happened.
    await page.goto(app('connected'));
    await expect(page.locator('.vswitch button')).toHaveCount(5); // mount race — see above
    await page.keyboard.press('5');
    const opened = await page.locator('.ribbon').getAttribute('data-year');
    await page.keyboard.press('h');
    expect(await page.locator('.ribbon').getAttribute('data-year')).toBe(opened);
    await page.keyboard.press('l');
    expect(Number(await page.locator('.ribbon').getAttribute('data-year'))).toBe(Number(opened) + 1);
    await page.keyboard.press('l');
    expect(Number(await page.locator('.ribbon').getAttribute('data-year'))).toBe(Number(opened) + 1);
  });

  test('the arrows step a year too, and say so', async ({ page }) => {
    await page.goto(app('connected'));
    await expect(page.locator('.vswitch button')).toHaveCount(5); // mount race — see above
    await page.keyboard.press('4');
    await expect(page.getByRole('button', { name: 'Next year' })).toBeVisible();
    const before = await page.locator('.ygrid').getAttribute('data-year');
    await page.getByRole('button', { name: 'Next year' }).click();
    expect(Number(await page.locator('.ygrid').getAttribute('data-year'))).toBe(Number(before) + 1);
  });

  test('number keys switch views', async ({ page }) => {
    await page.goto(app('connected'));
    // `page.keyboard.press` is a one-shot dispatch, not an auto-waiting
    // locator action — pressed before `<svelte:window onkeydown>` has
    // actually attached (mount.svelte.ts imports `App.svelte` via a dynamic
    // `import()`, which can still be in flight when `goto` resolves), the
    // keydown lands on a window with no listener yet and is gone for good;
    // nothing about it is retried. Waiting for the switcher itself — the
    // thing that same mount attaches — is what makes the keypress land on a
    // window that's actually listening.
    await expect(page.locator('.vswitch button')).toHaveCount(5);
    await page.keyboard.press('3');
    await expect(page.locator('.mrow')).toHaveCount(6);
    await page.keyboard.press('1');
    await expect(page.locator('.col')).toHaveCount(1);
  });

  test('the anchor date survives a view switch', async ({ page }) => {
    // Spec §5: switching Month -> Day lands on the day you were looking at,
    // not on today. This is what makes "+N more" and the day-number click
    // work as handoffs rather than jumps.
    await page.goto(app('connected'));
    await expect(page.locator('.vswitch button')).toHaveCount(5); // see above
    await page.keyboard.press('3');
    await page.locator('.mcell .num').nth(14).click();
    await expect(page.locator('.col')).toHaveCount(1);
    const shown = await page.locator('.col').getAttribute('data-start-ms');
    // The day that was clicked: cell 14 of `busyDayMonth`, which is row 2
    // column 0 — Mon 10 Aug 2026 00:00 UTC, the grid's own midnight for it.
    expect(Number(shown)).toBe(1786320000000);
  });

  test('the legend under the ribbon hides a calendar, and the ribbon reloads', async ({ page }) => {
    // The strip under Big Year was a read-only key. It now flips the same
    // `selected` switch the sidebar's checkbox does (2026-09-03), and the
    // ribbon refetches so its pills follow the switch.
    await page.goto(app('writable'));
    await expect(page.locator('.vswitch button')).toHaveCount(5); // mount race — see above
    await page.keyboard.press('5');
    await expect(page.locator('.rrow')).toHaveCount(14);
    await expect(page.locator('.legend .item')).toHaveCount(3);
    const calls = (cmd: string) => page.evaluate(
      (c) => window.__harness.calls.filter((call) => call.cmd === c).map((call) => call.args), cmd,
    );
    const fetchesBefore = (await calls('get_big_year')).length;

    await page.locator('.legend .item', { hasText: 'Team' }).click();
    await expect.poll(() => calls('set_calendar_selected')).toEqual([{ id: 8, on: false }]);
    await expect.poll(async () => (await calls('get_big_year')).length).toBeGreaterThan(fetchesBefore);
  });

  test('the title reserves its width, so the arrows never move between months', async ({ page }) => {
    // "September 2026" to "May 2026" moved the arrows, Today and the
    // switcher by more than an arrow's own width, so stepping months by
    // repeated clicks misclicked (reported 2026-09-03). The title's box is
    // now as wide as the widest month in the locale, whichever is shown —
    // and the year alone, in the year views, sits in the same slot.
    await page.goto(app('connected'));
    await expect(page.locator('.vswitch button')).toHaveCount(5); // mount race — see above
    await page.keyboard.press('3');
    await expect(page.locator('h1')).toHaveText('January 2024');
    const next = page.getByRole('button', { name: 'Next month' });
    const arrowX = (await next.boundingBox())!.x;
    const switcherX = (await page.locator('.vswitch').boundingBox())!.x;

    for (let i = 0; i < 4; i++) await page.keyboard.press('l');
    await expect(page.locator('h1')).toHaveText('May 2024');
    expect((await next.boundingBox())!.x).toBe(arrowX);
    expect((await page.locator('.vswitch').boundingBox())!.x).toBe(switcherX);

    await page.keyboard.press('4');
    await expect(page.locator('h1')).toHaveText('2024');
    expect((await page.getByRole('button', { name: 'Next year' }).boundingBox())!.x).toBe(arrowX);
  });

  test('the year views are titled by the year alone, and the arrows move it', async ({ page }) => {
    // The `<h1>` formatted month-and-year for every view, so Big Year — a
    // ribbon of the whole year — was headed "September 2026" after the
    // anchor's month, and `›`, which steps a whole year, appeared to leave
    // the title alone (reported 2026-09-03). The clock is frozen to Jan
    // 2024, which is also Big Year's lower bound (spec §4).
    await page.goto(app('connected'));
    await expect(page.locator('.vswitch button')).toHaveCount(5); // mount race — see above
    await page.keyboard.press('4');
    await expect(page.locator('h1')).toHaveText('2024');
    await page.keyboard.press('l');
    await expect(page.locator('h1')).toHaveText('2025');

    await page.keyboard.press('5');
    await expect(page.locator('h1')).toHaveText('2024');
    await page.getByRole('button', { name: 'Next year' }).click();
    await expect(page.locator('h1')).toHaveText('2025');

    // And back in a month-shaped view the month returns — the anchor never
    // moved while the year counters did.
    await page.keyboard.press('2');
    await expect(page.locator('h1')).toHaveText('January 2024');
  });

  /** An all-day hit's year is its own date's, not its instant's. New Year's
   *  Day on a calendar east of here is stored at 22:00 UTC on 31 December,
   *  and Year view landed on the year before (the jump took the year from
   *  that instant while the day came from the date). */
  test('a search jump in Year view lands on an all-day hit\'s own year', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('4');
    await expect(page.locator('.ygrid')).toHaveAttribute('data-year', '2024');
    await page.keyboard.press('/');
    await page.getByLabel('Search events and tasks').fill('new year');
    await page.getByRole('dialog', { name: 'Search' }).getByRole('listitem').first().click();
    await expect(page.locator('.ygrid')).toHaveAttribute('data-year', '2025');
  });

  test('the anchor date reaches Year view too, but never Big Year', async ({ page }) => {
    // Spec §5 says "every switch", and Year is a switch. `yearNum` is its own
    // counter seeded from the real clock, so Year used to open on the current
    // year no matter where the anchor stood — here, anchored in Aug 2026 under
    // a clock frozen to Jan 2024, it opened on 2024.
    await page.goto(app('connected'));
    await expect(page.locator('.vswitch button')).toHaveCount(5); // mount race — see above
    await page.keyboard.press('3');
    await page.locator('.mcell .num').nth(14).click(); // anchors on 10 Aug 2026
    await expect(page.locator('.col')).toHaveCount(1);

    await page.keyboard.press('4');
    await expect(page.locator('.ygrid')).toHaveAttribute('data-year', '2026');

    // Big Year is deliberately left out: spec §4 bounds it to the real current
    // year and the next, so an anchor in the past has nowhere to put it —
    // seeding it would either break the bound or drag the anchor forward past
    // it. The clock is frozen to Jan 2024, so that bound is 2024.
    await page.keyboard.press('5');
    await expect(page.locator('.ribbon')).toHaveAttribute('data-year', '2024');
  });

  // Whole-branch review, finding 1: the `<h1>` was derived from `weekStartMs`
  // in every view, so Day and Month — which render `anchorMs`'s own month —
  // were titled with the month the *Monday of that week* falls in. The two
  // disagree whenever the anchor's week began in the previous month, which is
  // two keystrokes away from any given day. 1 Feb 2024 is the shape: a
  // Thursday, in the week that started Mon 29 Jan.
  //
  // All three units in one spec, because the bug is precisely that they
  // shared one: Day and Month must read February, Week must still read
  // January for the same anchor.
  test('the title names the month of the unit actually on screen', async ({ page }) => {
    await page.goto(app('connected'));
    await expect(page.locator('.vswitch button')).toHaveCount(5); // see above
    await page.keyboard.press('1'); // Day view, anchored on Mon 29 Jan (APP_MON)
    await page.keyboard.press('l'); // 30 Jan
    await page.keyboard.press('l'); // 31 Jan
    await page.keyboard.press('l'); // 1 Feb — a Thursday, week still begins 29 Jan
    await expect(page.locator('h1')).toHaveText('February 2024');

    await page.keyboard.press('3'); // Month view: the February grid, titled for February
    await expect(page.locator('.mrow')).toHaveCount(6);
    await expect(page.locator('h1')).toHaveText('February 2024');

    // Week keeps its own rule — the month its Monday falls in — which is what
    // makes this anchor tell the three units apart at all.
    await page.keyboard.press('2');
    await expect(page.locator('h1')).toHaveText('January 2024');
  });

  // The same seam by mouse. `‹`/`›` used to step a week in *every* view while
  // announcing themselves as "Previous week"/"Next week" — in Month view that
  // moved the grid by a week, sometimes not changing the month at all and
  // sometimes crossing a boundary. One spec per unit, so each proves its own
  // motion rather than the first failure hiding the rest.
  test('the header arrows step a day in Day view, and say so', async ({ page }) => {
    await page.goto(app('connected'));
    await expect(page.locator('.vswitch button')).toHaveCount(5); // see above
    await page.keyboard.press('1');
    const next = page.getByRole('button', { name: 'Next day' });
    await expect(next).toBeVisible();
    await expect(page.locator('.col')).toHaveCount(1);

    const before = Number(await page.locator('.col').getAttribute('data-start-ms'));
    await next.click();
    // `toHaveAttribute` retries, so this waits for the re-fetch rather than
    // racing the click against it.
    await expect(page.locator('.col'))
      .toHaveAttribute('data-start-ms', String(before + 24 * 3600 * 1000)); // 30 Jan
    await page.getByRole('button', { name: 'Previous day' }).click();
    await expect(page.locator('.col')).toHaveAttribute('data-start-ms', String(before));
  });

  // Read off Day view's own column rather than the `<h1>`, so this pins the
  // *motion* independently of the title fix above: a week step from 29 Jan
  // lands on 5 Feb, which names February just as correctly as 29 Feb does.
  test('the header arrows step a month in Month view, and say so', async ({ page }) => {
    await page.goto(app('connected'));
    await expect(page.locator('.vswitch button')).toHaveCount(5); // see above
    await page.keyboard.press('3'); // Month view, anchored Mon 29 Jan (APP_MON)
    const next = page.getByRole('button', { name: 'Next month' });
    await expect(next).toBeVisible();
    await next.click();

    await page.keyboard.press('1');
    await expect(page.locator('.col'))
      .toHaveAttribute('data-start-ms', String(Date.UTC(2024, 1, 29))); // 29 Feb, not 5 Feb

    await page.keyboard.press('3');
    await page.getByRole('button', { name: 'Previous month' }).click();
    await page.keyboard.press('1');
    await expect(page.locator('.col'))
       .toHaveAttribute('data-start-ms', String(Date.UTC(2024, 0, 29))); // back to 29 Jan
  });

  // Month/Year period paging (spec 2026-10-06). A wheel notch is a page; the
  // momentum tail is not a second one; and the same guard that mutes the
  // keyboard mutes the wheel.
  test.describe('the wheel pages Month and Year, one period at a time', () => {
    test('four quick trackpad strokes advance two months and return to the start', async ({ page }) => {
      await page.clock.install({ time: APP_NOW });
      await page.goto(app('connected'));
      await expect(page.locator('.vswitch button')).toHaveCount(5);
      await page.keyboard.press('3');
      await expect(page.locator('h1')).toHaveText('January 2024');
      await page.clock.pauseAt(await page.evaluate(() => Date.now()) + 500);

      const row = page.locator('.mrow').first();
      for (const [direction, title] of [
        [1, 'February 2024'], [1, 'March 2024'], [-1, 'February 2024'], [-1, 'January 2024'],
      ] as const) {
        for (const travel of [5, 12, 20, 17, 7, 3]) {
          await row.dispatchEvent('wheel', { deltaY: direction * travel, cancelable: true });
          await page.clock.runFor(12);
        }
        await page.clock.runFor(70);
        await expect(page.locator('h1')).toHaveText(title);
      }
    });

    test('a notch pages the Month view forward, and its tail does not', async ({ page }) => {
      await page.clock.install({ time: APP_NOW });
      await page.goto(app('connected'));
      await expect(page.locator('.vswitch button')).toHaveCount(5);
      await page.keyboard.press('3'); // Month view, anchored Mon 29 Jan 2024
      await expect(page.locator('h1')).toHaveText('January 2024');

      await page.clock.pauseAt(await page.evaluate(() => Date.now()) + 500);

      const view = page.locator('.view');
      await view.dispatchEvent('wheel', { deltaY: 120, cancelable: true });
      await expect(page.locator('h1')).toHaveText('February 2024');

      // The rest of the roll: the next notch belongs to the same gesture and
      // is swallowed, so the month does not run away.
      await page.clock.runFor(120);
      await view.dispatchEvent('wheel', { deltaY: 120, cancelable: true });
      await expect(page.locator('h1')).toHaveText('February 2024');

      // A deliberate notch after a pause is a new gesture, and pages once.
      await page.clock.runFor(400);
      await view.dispatchEvent('wheel', { deltaY: 120, cancelable: true });
      await expect(page.locator('h1')).toHaveText('March 2024');
    });

    test('a notch pages the Year view forward by a year', async ({ page }) => {
      await page.goto(app('connected'));
      await expect(page.locator('.vswitch button')).toHaveCount(5);
      await page.keyboard.press('4'); // Year view, seeded from the anchor
      await expect(page.locator('h1')).toHaveText('2024');
      await page.locator('.view').dispatchEvent('wheel', { deltaY: 120, cancelable: true });
      await expect(page.locator('h1')).toHaveText('2025');
    });

    test('a wheel does not page while the search overlay is open', async ({ page }) => {
      await page.goto(app('connected'));
      await expect(page.locator('.vswitch button')).toHaveCount(5);
      await page.keyboard.press('3');
      await expect(page.locator('h1')).toHaveText('January 2024');
      await page.keyboard.press('/');
      await expect(page.getByRole('dialog', { name: 'Search' })).toBeVisible();
      await page.locator('.view').dispatchEvent('wheel', { deltaY: 120, cancelable: true });
      await expect(page.locator('h1')).toHaveText('January 2024');
    });

    test('a wheel does not page in Week view', async ({ page }) => {
      await page.goto(app('connected'));
      await expect(page.locator('.vswitch button')).toHaveCount(5);
      await page.keyboard.press('2'); // Week — its own pan handler, not the pager
      await expect(page.locator('h1')).toHaveText('January 2024');
      await page.locator('.view').dispatchEvent('wheel', { deltaY: 120, cancelable: true });
      await expect(page.locator('h1')).toHaveText('January 2024');
    });

    test('reduced motion still pages exactly one period', async ({ page }) => {
      await page.emulateMedia({ reducedMotion: 'reduce' });
      await page.goto(app('connected'));
      await expect(page.locator('.vswitch button')).toHaveCount(5);
      await page.keyboard.press('3');
      await expect(page.locator('h1')).toHaveText('January 2024');
      await page.locator('.view').dispatchEvent('wheel', { deltaY: 120, cancelable: true });
      await expect(page.locator('h1')).toHaveText('February 2024');
    });

    test('a strong touch swipe pages the Month view', async ({ page }) => {
      await page.goto(app('connected'));
      await expect(page.locator('.vswitch button')).toHaveCount(5);
      await page.keyboard.press('3');
      await expect(page.locator('h1')).toHaveText('January 2024');
      // A finger drag, up, fast enough and far enough to be strong. The moves
      // are paced at ~16ms so the velocity estimate sees real speed rather than
      // three events in one tick. 80px a step is ~5 px/ms against the 2 px/ms
      // threshold: at 40px (2.5 px/ms) a timer running late on a loaded runner
      // took it under, and CI failed it on both engines. The threshold's edges
      // are `swipePage`'s own tests (periodscroll.spec.ts); this one is the
      // wiring.
      await page.locator('.view').evaluate((view) => new Promise<void>((resolve) => {
        const fire = (type: string, y: number) => view.dispatchEvent(new PointerEvent(type, {
          pointerType: 'touch', pointerId: 7, clientX: 120, clientY: y, bubbles: true,
        }));
        let y = 400;
        fire('pointerdown', y);
        const step = () => {
          y -= 80;
          fire('pointermove', y);
          if (y > 160) { setTimeout(step, 16); } else { fire('pointerup', y); resolve(); }
        };
        setTimeout(step, 16);
      }));
      // Finger up = forward (the sheet follows the finger).
      await expect(page.locator('h1')).toHaveText('February 2024');
    });

    test('a clipped Month scrolls before it pages', async ({ page }) => {
      // Short enough that the six rows no longer fit the view.
      await page.setViewportSize({ width: 1280, height: 400 });
      await page.goto(app('connected'));
      await expect(page.locator('.vswitch button')).toHaveCount(5);
      await page.keyboard.press('3');
      await expect(page.locator('h1')).toHaveText('January 2024');
      const grid = page.locator('.view .grid');
      expect(await grid.evaluate((el) => el.scrollHeight - el.clientHeight)).toBeGreaterThan(10);
      // Not at an edge: the period scrolls, so the wheel must not page.
      await page.locator('.view').dispatchEvent('wheel', { deltaY: 120, cancelable: true });
      await expect(page.locator('h1')).toHaveText('January 2024');
      // At the edge, the very same wheel pages.
      await grid.evaluate((el) => { el.scrollTop = el.scrollHeight; });
      await page.locator('.view').dispatchEvent('wheel', { deltaY: 120, cancelable: true });
      await expect(page.locator('h1')).toHaveText('February 2024');
    });

    test('Ctrl+wheel does not page', async ({ page }) => {
      await page.goto(app('connected'));
      await expect(page.locator('.vswitch button')).toHaveCount(5);
      await page.keyboard.press('3');
      await expect(page.locator('h1')).toHaveText('January 2024');
      await page.locator('.view').dispatchEvent('wheel', { deltaY: 120, ctrlKey: true, cancelable: true });
      await expect(page.locator('h1')).toHaveText('January 2024');
    });

    test('a sync after a page refetches the shown month', async ({ page }) => {
      await page.goto(app('connected'));
      await expect(page.locator('.vswitch button')).toHaveCount(5);
      await page.keyboard.press('3');
      await expect(page.locator('h1')).toHaveText('January 2024');
      await page.locator('.view').dispatchEvent('wheel', { deltaY: 120, cancelable: true });
      await expect(page.locator('h1')).toHaveText('February 2024');
      const febCalls = () => page.evaluate(() => (window as any).__harness.calls
        .filter((c: any) => c.cmd === 'get_month' && c.args.month === 2).length);
      const before = await febCalls();
      await page.evaluate(() => window.__harness.emit('sync-finished', { upserted: 1 }));
      // The sync's reload must fetch February for real, not draw the prefetch
      // that landed us here (review 2026-10-08).
      await expect.poll(febCalls).toBeGreaterThan(before);
    });

    test('landing on a period prefetches the next one', async ({ page }) => {
      await page.goto(app('connected'));
      await expect(page.locator('.vswitch button')).toHaveCount(5);
      await page.keyboard.press('3'); // January 2024
      await expect(page.locator('h1')).toHaveText('January 2024');
      // February is fetched before any gesture asks for it, so the snap after a
      // page has its target ready (ticket 04).
      await expect.poll(() => page.evaluate(() =>
        (window as any).__harness.calls.some(
          (c: any) => c.cmd === 'get_month' && c.args.month === 2),
      )).toBe(true);
    });
  });

  test('H and L step by the current view\'s unit', async ({ page }) => {
    await page.goto(app('connected'));
    await expect(page.locator('.vswitch button')).toHaveCount(5); // see above
    await page.keyboard.press('2');
    const before = await page.locator('.col').first().getAttribute('data-start-ms');
    await page.keyboard.press('l');
    const after = await page.locator('.col').first().getAttribute('data-start-ms');
    expect(Number(after) - Number(before)).toBe(7 * 24 * 3600 * 1000);
  });

  // Fix round 1, finding 2: the pinned "H and L step" spec above only ever
  // presses `2` first, so the day and month units were unexercised — the
  // reviewer changed the month branch to step by seven days (silently
  // behaving like week-stepping) and all 262 tests passed. Day and month
  // each get their own spec below.
  test('H and L step by a day when Day view is active', async ({ page }) => {
    await page.goto(app('connected'));
    await expect(page.locator('.vswitch button')).toHaveCount(5);
    await page.keyboard.press('1');
    const before = await page.locator('.col').first().getAttribute('data-start-ms');
    await page.keyboard.press('l');
    const after = await page.locator('.col').first().getAttribute('data-start-ms');
    expect(Number(after) - Number(before)).toBe(24 * 3600 * 1000);
  });

  // Fix round 1, finding 1: a bare `setMonth` overflows for a day-of-month
  // the target month doesn't have — Jan 31 `+1` used to land on Mar 3,
  // skipping February outright, and stayed wrong forever after (`H` from
  // there landed Feb 3, not back on Jan 31). This spec starts from the 31st
  // for exactly that reason — it is finding 1's regression spec and finding
  // 2's month-unit spec at once. 2024 is a leap year, so the correct,
  // clamped landing is Feb 29, not Feb 28 or Mar 3.
  test('H and L step by a month, clamped to the target month\'s last day', async ({ page }) => {
    await page.goto(app('connected'));
    await expect(page.locator('.vswitch button')).toHaveCount(5);
    await page.keyboard.press('1'); // Day view, anchored on 29 Jan (APP_MON)
    await page.keyboard.press('l'); // 30 Jan
    await page.keyboard.press('l'); // 31 Jan
    await page.keyboard.press('3'); // Month view; the anchor survives the switch (31 Jan)
    await page.keyboard.press('l'); // step +1 month from the 31st
    await page.keyboard.press('1'); // back to Day view to read the anchor off `.col`
    const shown = await page.locator('.col').getAttribute('data-start-ms');
    expect(Number(shown)).toBe(Date.UTC(2024, 1, 29)); // 29 Feb 2024 — clamped, not skipped to March
  });

  // Fix round 1, finding 4: `MonthGrid`'s own spec proves it *calls*
  // `onopen`; nothing proved App's `monthSelId`/`monthDetail`/`EventPopover`
  // wiring on the receiving end actually opens anything. The reviewer
  // replaced `onopen={openMonthEvent}` with a no-op and all 38 App specs
  // stayed green — the DoD's "clicking an event in any view opens the
  // popover" was unverified for Month.
  test('clicking an event in Month view opens the popover', async ({ page }) => {
    await page.goto(app('connected'));
    await expect(page.locator('.vswitch button')).toHaveCount(5);
    await page.keyboard.press('3');
    await page.locator('.mcell .timed').first().click();
    await expect(page.locator('.pop')).toBeVisible();
    await expect(page.locator('.pop h2')).toHaveText('Standup');
  });

  test('T returns to today', async ({ page }) => {
    await page.goto(app('connected'));
    const col = page.locator('.col').first();
    // Capture where the app opened rather than inventing a global to remember
    // it — whatever "today" is for the fixture clock, two steps forward and T
    // must land back on exactly this value. `getAttribute` is itself an
    // auto-waiting locator read, so it already doubles as the mount-stability
    // wait the other specs above take explicitly.
    const opened = await col.getAttribute('data-start-ms');
    await page.keyboard.press('l');
    await page.keyboard.press('l');
    expect(await col.getAttribute('data-start-ms')).not.toBe(opened);
    await page.getByTestId('week-body').evaluate((el) => { el.scrollTop = 0; });
    await page.keyboard.press('t');
    expect(await col.getAttribute('data-start-ms')).toBe(opened);
    // The reveal request must wait for today's payload rather than being
    // consumed by the week that was still mounted when T was pressed.
    await expect.poll(() => page.evaluate(() => {
      const viewport = document.querySelector<HTMLElement>('[data-testid="week-body"]')!;
      const marker = viewport.querySelector<HTMLElement>('.now')!;
      const box = viewport.getBoundingClientRect();
      const position = (marker.getBoundingClientRect().top - box.top) / box.height;
      return Math.abs(position - 0.45);
    })).toBeLessThan(0.07);
  });

  test('Today recenters NOW in Week and Day, even when already on today', async ({ page }) => {
    await page.clock.setFixedTime(APP_MON + 16 * 3_600_000);
    await page.goto(app('connected'));

    const hideNow = () => page.getByTestId('week-body').evaluate((el) => { el.scrollTop = 0; });
    const nowPosition = () => page.evaluate(() => {
      const viewport = document.querySelector<HTMLElement>('[data-testid="week-body"]')!;
      const marker = viewport.querySelector<HTMLElement>('.now')!;
      const box = viewport.getBoundingClientRect();
      return (marker.getBoundingClientRect().top - box.top) / box.height;
    });
    const expectCentered = async () => {
      await expect.poll(async () => Math.abs((await nowPosition()) - 0.45))
        .toBeLessThan(0.07);
    };

    // Already on today's week: changing the anchor alone would be a no-op, so
    // this proves the key itself carries an explicit reveal request.
    await hideNow();
    await page.keyboard.press('t');
    await expectCentered();

    // The header button is the same action, including on a second invocation.
    await hideNow();
    await page.getByRole('button', { name: 'Today', exact: true }).click();
    await expectCentered();

    // Day uses the same clock grid with one column and keeps the same contract.
    await page.keyboard.press('1');
    await expect(page.locator('.col')).toHaveCount(1);
    await hideNow();
    await page.keyboard.press('t');
    await expectCentered();
  });

  // Own spec, guarding the keyboard trap (not in the brief's five): the event
  // popover has RSVP buttons and a description, and a stray `3` while one of
  // those buttons has focus must not switch views out from under it.
  test('typing keys are ignored while the event popover has focus', async ({ page }) => {
    await page.goto(app('connected'));
    await page.locator('.ev').click();
    await expect(page.locator('.pop')).toBeVisible();
    await page.getByRole('button', { name: 'Yes' }).focus();
    await page.keyboard.press('3');
    await expect(page.locator('.mrow')).toHaveCount(0);
    await expect(page.locator('.pop')).toBeVisible();
  });

  /**
   * An occurrence-scoped RSVP writes an *exception row*, and the block on
   * screen keeps carrying the master's id until the payload reloads — so a
   * reopened popover read the master's own answer, eternally the old one
   * (seen live, 2026-08-11: decline, reopen, "Yes", decline again). The
   * restyle override bridges the pixels; the reload is what fixes identity,
   * and it is the reload this asserts.
   */
  test('an RSVP is followed by a payload reload, not only a restyle', async ({ page }) => {
    await page.goto(app('connected'));
    await page.locator('.ev').click();
    await expect(page.locator('.pop')).toBeVisible();
    // Counted with the popover already open, so the startup fetch is fully
    // in the tally — sampled at goto, the startup fetch alone satisfied the
    // poll and the test passed with the reload deleted (caught red-handed).
    const before = (await callsTo(page, 'get_week')).length;
    await page.getByRole('button', { name: 'No' }).click();
    await expect
      .poll(async () => (await callsTo(page, 'get_week')).length, {
        message: 'the week payload must be re-fetched after a successful RSVP',
      })
      .toBeGreaterThan(before);
  });

  // Task 10: creating, editing and deleting, wired into the views.
  //
  // Every one of these drives the real `App` against the stubbed IPC layer and
  // asserts on the *arguments* a write command was given, because that is where
  // this branch's one unrecoverable mistake lives: `occurrenceStartMs` has to be
  // the clicked block's own `start_ms` and never `detail.start_ms`, which for a
  // series is the master's DTSTART. Both values type-check, both read
  // correctly, and the wrong one silently rewrites or deletes occurrence #0 with
  // `sendUpdates=all` behind it. See `eventdetail.ts`.

  /** Every argument list the app has passed to `cmd`, in order. */
  const callsTo = (page: Page, cmd: string): Promise<any[]> =>
    page.evaluate(
      (c) => window.__harness.calls.filter((call) => call.cmd === c).map((call) => call.args),
      cmd,
    );

  /** The `writable` scenario, opened and settled: two editable events on
   *  Monday's column, and a calendar list that has actually landed.
   *
   *  Waiting for `.trigger` — the calendar picker's own button, which only
   *  exists once `calendars` is non-empty — is not decoration. `App` seeds a
   *  new event's calendar from that list, and `EventForm` snapshots the seed on
   *  mount; a form opened before `get_calendars` answered would carry `null`
   *  and refuse to save, intermittently.
   *
   *  The picker now lives behind the hamburger, so the menu has to be opened to
   *  see it and closed again afterwards. Deliberately the same signal rather
   *  than a weaker one that happens to be visible: what this waits for is
   *  `get_calendars` having answered, and nothing else in the header says so. */
  const writable = async (page: Page) => {
    await page.goto(app('writable'));
    await page.getByRole('button', { name: 'Menu' }).click();
    await expect(page.locator('.trigger')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.locator('.trigger')).toHaveCount(0);
    await expect(page.locator('.vswitch button')).toHaveCount(5); // mount race — see above
  };

  const block = (page: Page, title: string) => page.locator('.ev').filter({ hasText: title });

  test('RSVP refresh reports syncing without making calendar controls busy', async ({ page }) => {
    await writable(page);
    await page.evaluate(() => window.__harness.holdNextSync());
    await block(page, 'Standup').click();
    await page.getByRole('button', { name: 'Yes', exact: true }).click();
    await page.getByRole('button', { name: 'All of them', exact: true }).click();
    await expect.poll(() => page.evaluate(() => window.__harness.calls
      .filter(c => c.cmd === 'sync_now').length)).toBe(1);
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: 'Menu' }).click();
    await expect(page.getByRole('img', { name: 'Syncing now' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Sync now', exact: true })).toBeDisabled();
    await expect(page.getByRole('button', { name: 'Today', exact: true })).toBeEnabled();
    await page.evaluate(() => window.__harness.releaseSync());
  });
  /** An `AllDayBand` chip. A different element and a different component from
   *  `block` above — `commands::assemble_week` puts every `is_all_day` event in
   *  the band and never in a day column, so this is the *only* way to reach an
   *  all-day event's popover, and therefore its edit and delete. */
  const chip = (page: Page, title: string) => page.locator('.chip').filter({ hasText: title });
  const newForm = (page: Page) => page.getByRole('dialog', { name: 'New event' });
  const editForm = (page: Page) => page.getByRole('dialog', { name: 'Edit event' });
  const confirmPanel = (page: Page) => page.getByRole('dialog', { name: 'Delete event' });

  /**
   * **A drag writes, and it cannot notify anybody.**
   *
   * Asserted here rather than in the grid because this is the boundary the app
   * actually crosses: what the grid hands up is one thing, what reaches
   * `update_event` is another, and only the second can email a guest list.
   * (The other boundary — what reaches Google — is
   * `events::tests::a_move_sends_the_send_updates_it_was_given`, on the wire
   * with wiremock.)
   */
  test.describe('dragging an event writes without notifying anybody', () => {
    /** Grabs `title`'s block and drags it `dy` px, releasing. */
    const dragBy = async (page: Page, title: string, dy: number) => {
      const b = block(page, title).first();
      await b.scrollIntoViewIfNeeded();
      const box = await b.boundingBox();
      if (!box) throw new Error(`no box for ${title}`);
      const cx = box.x + box.width / 2;
      const cy = box.y + box.height / 2;
      await page.mouse.move(cx, cy);
      await page.mouse.down();
      await page.mouse.move(cx, cy + dy, { steps: 4 });
      await page.mouse.up();
      return { cx, cy };
    };

    /** A drag the window loses mid-gesture (Alt-Tab, a notification taking
     *  focus, a touchpad palm-rejected) is abandoned, as Escape abandons it.
     *  It used to stay armed until the next release anywhere, which then
     *  committed a move the user never finished. */
    test('a drag the window loses is abandoned, not dropped on the next release', async ({ page }) => {
      await writable(page);
      const b = block(page, 'Board prep').first();
      await b.scrollIntoViewIfNeeded();
      const box = (await b.boundingBox())!;
      const cx = box.x + box.width / 2;
      const cy = box.y + box.height / 2;
      await page.mouse.move(cx, cy);
      await page.mouse.down();
      await page.mouse.move(cx, cy + 60, { steps: 4 });
      await page.evaluate(() => window.dispatchEvent(new Event('blur')));
      await page.mouse.move(cx, cy + 120, { steps: 4 });
      await page.mouse.up();
      await page.waitForTimeout(300);
      expect(await callsTo(page, 'update_event'), 'nothing was moved').toHaveLength(0);
    });

    /**
     * **A dragged block is drawn as it would land, not as it was packed.**
     * Its lane — second of two, say, beside a meeting it overlapped — belongs
     * to the slot it left. Carried along, a block dragged into a free slot on
     * another day stayed a half-width sliver there (Plamen, 2026-09-24). The
     * same-day drag only looked right because hover widens a block across its
     * own day, and hover does not follow the pointer into the next one.
     */
    test('a block dragged out of a shared slot spans the column it is dragged into', async ({ page }) => {
      await writable(page);
      const w = appWritableWeek();
      // 'Standup' and 'Board prep' side by side, as an overlap packs them.
      w.days[0].placed = [
        { idx: 0, column: 1, columns: 2, top: 0.10, height: 0.02 },
        { idx: 1, column: 0, columns: 2, top: 0.10, height: 0.04 },
        { idx: 2, column: 0, columns: 1, top: 0.20, height: 0.02 },
        { idx: 3, column: 0, columns: 1, top: 0.30, height: 0.02 },
      ];
      await page.evaluate(async (week) => {
        window.__harness.setResponseData({ week });
        await window.__harness.emit('sync-finished', null);
      }, w);
      const b = block(page, 'Standup').first();
      await b.scrollIntoViewIfNeeded();
      const packed = (await b.boundingBox())!;
      const column = (await page.locator('.col').nth(1).boundingBox())!;
      expect(packed.width).toBeLessThan(column.width / 2 + 1);

      await page.mouse.move(packed.x + packed.width / 2, packed.y + packed.height / 2);
      await page.mouse.down();
      // Into Tuesday, and down into hours nothing else occupies.
      await page.mouse.move(column.x + column.width / 2, packed.y + packed.height / 2 + 300, { steps: 6 });
      const dragged = (await b.boundingBox())!;
      expect(Math.abs(dragged.x - (column.x + 3))).toBeLessThan(2);
      expect(Math.abs(dragged.width - (column.width - 6))).toBeLessThan(2);
      await page.keyboard.press('Escape');
      await page.mouse.up();
    });

    test('the value sent is none, never all', async ({ page }) => {
      await writable(page);
      await dragBy(page, 'Board prep', 60);

      await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);
      const [args] = await callsTo(page, 'update_event');

      expect(args.sendUpdates).toBe('none');
      // Said twice on purpose. The line above fails if the value changes; this
      // one fails if the argument is dropped altogether and the Rust side
      // starts defaulting, which the line above would not notice.
      expect(args.sendUpdates).not.toBe('all');
    });

    test('the moved span is what gets written', async ({ page }) => {
      await writable(page);
      // Four snap steps, computed rather than guessed: a 1200px column over a
      // 24-hour day makes a 15-minute step 12.5px, so "an hour down" is 50px
      // and not the round number it looks like.
      const col = await page.locator('.col').first().boundingBox();
      if (!col) throw new Error('no column');
      await dragBy(page, 'Board prep', (col.height / 96) * 4);

      await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);
      const [args] = await callsTo(page, 'update_event');

      // `occurrenceStartMs` is the clicked block's own start — the invariant
      // every write in this file turns on — and the payload's times are the
      // ones it was dropped on, an hour later on a 1200px day.
      expect(args.fields.when.kind).toBe('timed');
      expect(args.fields.when.startMs - args.occurrenceStartMs).toBe(60 * 60_000);
      expect(args.fields.when.endMs - args.fields.when.startMs).toBe(60 * 60_000);
    });

    /**
     * A drag long enough to cross midnight writes the **next day**.
     *
     * Here because nothing else discriminates it: every other drag in this
     * block stays inside one day, where the date the payload carries is the
     * date it started on and sending the old one is indistinguishable. A
     * mutation that never applied the moved date reddened nothing until this
     * spec existed.
     *
     * Task 3's preview is vertical-only, so the block visibly runs past the
     * bottom of its column on a drag this long — a rendering limitation
     * recorded there, not a disagreement about the instant. What is written is
     * where the pointer actually is.
     */
    test('a drag past midnight writes the next day, not the same time today', async ({ page }) => {
      await writable(page);
      const col = await page.locator('.col').first().boundingBox();
      if (!col) throw new Error('no column');

      // 'Board prep' sits at 14:00; twelve hours down is 02:00 tomorrow.
      await dragBy(page, 'Board prep', (col.height / 24) * 12);

      await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);
      const [args] = await callsTo(page, 'update_event');

      expect(args.fields.when.startMs - args.occurrenceStartMs).toBe(12 * 60 * 60_000);
      // Said as a date as well as a delta, because the delta alone is what a
      // payload carrying the old date would still get right if the *time* had
      // been applied on it.
      const landedOn = await page.evaluate(
        (ms) => new Date(ms).toISOString().slice(0, 10),
        args.fields.when.startMs,
      );
      const startedOn = await page.evaluate(
        (ms) => new Date(ms).toISOString().slice(0, 10),
        args.occurrenceStartMs,
      );
      expect(landedOn).not.toBe(startedOn);
    });

    /**
     * **The absence of a call, never a no-op response.** §4 says a drop that
     * lands where it started takes no action at all, and the only way to say
     * that is to look for a request that is not there.
     */
    test('a drop where it started issues no request at all', async ({ page }) => {
      await writable(page);

      const b = block(page, 'Board prep').first();
      await b.scrollIntoViewIfNeeded();
      const box = await b.boundingBox();
      if (!box) throw new Error('no box');
      const cx = box.x + box.width / 2;
      const cy = box.y + box.height / 2;
      await page.mouse.move(cx, cy);
      await page.mouse.down();
      await page.mouse.move(cx, cy + 80, { steps: 4 });
      await page.mouse.move(cx, cy, { steps: 4 });
      await page.mouse.up();

      // Given a moment to be wrong in: `moveOccurrence` is async, so asserting
      // immediately would pass against a build that issued the write a tick
      // later.
      await page.waitForTimeout(300);
      expect(await callsTo(page, 'update_event')).toHaveLength(0);
      // And nothing was even looked up — the guard is in the grid, before any
      // of the write path is entered.
      expect(await callsTo(page, 'event_detail')).toHaveLength(0);
    });

    /**
     * §6: a drag that appears to have worked and silently did not is worse
     * than one that visibly refuses. The block is already back where it
     * started — the grid returns it on drop and only a refresh moves it — so
     * what a failure has to do is *say so*.
     */
    /** The move confirmation, by its accessible name. */
    const movePanel = (page: Page) => page.getByRole('dialog', { name: 'Move event' });

    /**
     * **No dialog where there is nobody to tell and nothing to choose.**
     *
     * §2 is explicit that silence is correct here, and it is not merely
     * tidiness: a confirmation nobody needs is one people learn to dismiss
     * without reading, which is exactly the habit the *other* cases depend on
     * them not having.
     */
    test('an event with no guests that does not repeat is moved without asking', async ({ page }) => {
      await writable(page);
      await dragBy(page, 'Board prep', 60);

      await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);
      await expect(movePanel(page)).toBeHidden();
      const [args] = await callsTo(page, 'update_event');
      expect(args.sendUpdates).toBe('none');
    });

    /** A meeting moved is a meeting its guests need to hear about, so the
     *  notify answer is the default one, the one Enter takes (Plamen,
     *  2026-11-20: "when rescheduling a meeting the default should be to
     *  Notify"). The dialog itself still stands between a drag and the mail. */
    test('an event with guests asks, and notifying is the default Enter takes', async ({ page }) => {
      await writable(page);
      await dragBy(page, 'Client call', 60);

      await expect(movePanel(page)).toBeVisible();
      // Nothing is written while the question is on screen.
      expect(await callsTo(page, 'update_event')).toHaveLength(0);
      // One guest, and the person doing the moving is not one of them.
      await expect(page.getByTestId('move-guest-notice')).toContainText('1 guest');
      // A one-off: there is no scope to choose, so the chooser is not offered.
      await expect(movePanel(page).getByRole('radiogroup')).toHaveCount(0);

      const notify = movePanel(page).getByRole('button', { name: 'Move and notify guests' });
      await expect(notify).toBeFocused();
      await expect(notify).toHaveClass(/primary/);
      await page.keyboard.press('Enter');

      await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);
      const [args] = await callsTo(page, 'update_event');
      expect(args.sendUpdates).toBe('all');
    });

    test('Move without notifying is one click away and sends none', async ({ page }) => {
      await writable(page);
      await dragBy(page, 'Client call', 60);

      await movePanel(page).getByRole('button', { name: 'Move without notifying' }).click();

      await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);
      const [args] = await callsTo(page, 'update_event');
      expect(args.sendUpdates).toBe('none');
    });

    /**
     * **A guest's drag reaches nobody, and the panel says so.** Google keeps
     * an invitee's copy apart from the organizer's, so moving somebody else's
     * meeting changes this calendar alone. The notify choice would be a
     * promise to mail people about a change none of them receives, so it is
     * not offered: one button, named for what it does, and `none` on the
     * wire because there is no mail to send.
     */
    test('moving somebody else\'s meeting names it as your copy and offers no notify choice',
      async ({ page }) => {
        await writable(page);
        await dragBy(page, 'Vendor review', 60);

        await expect(movePanel(page)).toBeVisible();
        await expect(page.getByTestId('move-own-copy-notice')).toContainText('only your copy');
        await expect(page.getByTestId('move-own-copy-notice')).toContainText('ana@x.com');
        await expect(page.getByTestId('move-guest-notice')).toHaveCount(0);
        await expect(
          movePanel(page).getByRole('button', { name: 'Move and notify guests' }),
        ).toHaveCount(0);

        await expect(movePanel(page).getByRole('button', { name: 'Move my copy' })).toBeFocused();
        await page.keyboard.press('Enter');

        await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);
        const [args] = await callsTo(page, 'update_event');
        expect(args.sendUpdates).toBe('none');
      });

    /**
     * The exception, kept a real choice: an organizer who ticked "guests can
     * modify" made a guest's move reach everyone, so the notify question is
     * back — and the panel says why it is.
     */
    test('when the organizer lets guests modify, the move reaches everyone and asks', async ({ page }) => {
      await writable(page);
      await dragBy(page, 'Design review', 60);

      await expect(movePanel(page)).toBeVisible();
      await expect(page.getByTestId('move-own-copy-notice')).toHaveCount(0);
      await expect(page.getByTestId('move-guest-notice')).toContainText('reaches everyone');
      await movePanel(page).getByRole('button', { name: 'Move and notify guests' }).click();

      await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);
      const [args] = await callsTo(page, 'update_event');
      expect(args.sendUpdates).toBe('all');
    });

    /** Clicked, not only by Enter: the notify button sends `all`. */
    test('Move and notify guests is the one path that sends all', async ({ page }) => {
      await writable(page);
      await dragBy(page, 'Client call', 60);

      await movePanel(page).getByRole('button', { name: 'Move and notify guests' }).click();

      await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);
      const [args] = await callsTo(page, 'update_event');
      expect(args.sendUpdates).toBe('all');
    });

    /**
     * **Cancel issues no request at all** — the absence of a call, never a
     * no-op response or a returned success. The same shape as the no-op drop,
     * and for the same reason: a dialog that is merely *visible* proves
     * nothing about what happens when it closes.
     */
    test('Cancel issues no request at all and the block does not move', async ({ page }) => {
      await writable(page);
      const topOf = () =>
        page.evaluate(() => {
          const e = [...document.querySelectorAll('.ev')]
            .find((n) => n.getAttribute('aria-label')?.startsWith('Client call,')) as HTMLElement;
          return e.offsetTop;
        });

      const before = await topOf();
      await dragBy(page, 'Client call', 60);
      await expect(movePanel(page)).toBeVisible();

      await movePanel(page).getByRole('button', { name: 'Cancel' }).click();

      // Given a moment to be wrong in: the write is async, so asserting the
      // instant the panel closes would pass against a build that issued it a
      // tick later.
      await page.waitForTimeout(300);
      expect(await callsTo(page, 'update_event')).toHaveLength(0);
      await expect(movePanel(page)).toBeHidden();
      expect(await topOf(), 'the block returns to where it was').toBeCloseTo(before, 0);
    });

    /**
     * §3: **one dialog, never two.** An event that both repeats and has guests
     * gets the scope prompt *carrying* the notify choice, rather than a second
     * panel appearing behind the first.
     */
    test('a repeating event with guests gets exactly one dialog', async ({ page }) => {
      await writable(page);
      await dragBy(page, 'Standup', 60);

      // One panel on screen, and it is the move one — asserted as a count so a
      // second dialog stacked behind it fails here rather than passing a
      // `toBeVisible` on whichever is on top.
      await expect(page.getByRole('dialog')).toHaveCount(1);
      await expect(movePanel(page)).toBeVisible();

      // Both questions, in the one panel.
      await expect(movePanel(page).getByRole('radiogroup', { name: 'Move' })).toBeVisible();
      await expect(
        movePanel(page).getByRole('button', { name: 'Move and notify guests' }),
      ).toBeVisible();
    });

    /**
     * §3: **a series asks even with nobody on it.** The scope question is not
     * about notifying — "this one", "this and following" and "all" are three
     * different writes whether or not anybody hears about them.
     *
     * Here because the two questions are independent and every other fixture
     * answers them together: deleting the recurring half of the check reddened
     * nothing until this existed, since every repeating event also had guests.
     */
    test('a repeating event with no guests still asks which occurrences', async ({ page }) => {
      await writable(page);
      await dragBy(page, 'Gym', 60);

      await expect(movePanel(page)).toBeVisible();
      expect(await callsTo(page, 'update_event')).toHaveLength(0);
      await expect(movePanel(page).getByRole('radiogroup', { name: 'Move' })).toBeVisible();

      // And **no notify choice**, because there is nobody to notify. One
      // button that moves, and Cancel.
      await expect(page.getByTestId('move-guest-notice')).toHaveCount(0);
      await expect(
        movePanel(page).getByRole('button', { name: 'Move and notify guests' }),
      ).toHaveCount(0);

      await expect(movePanel(page).getByRole('radio', { name: 'This event' })).toBeFocused();
      await page.keyboard.press('ArrowDown');
      await expect(
        movePanel(page).getByRole('radio', { name: 'This and following' }),
      ).toBeChecked();
      await page.keyboard.press('Enter');
      await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);
      const [args] = await callsTo(page, 'update_event');
      expect(args.sendUpdates).toBe('none');
      expect(args.scope).toBe('following');
    });

    /**
     * **CalDAV mails nobody, so a drag there never offers to.** 'Book club'
     * has an attendee and does not repeat: on Google that is the notify
     * question, on CalDAV there is nothing to ask and it moves at once, the
     * same silence the form's Save keeps on that provider.
     */
    test('a CalDAV one-off with attendees moves without asking', async ({ page }) => {
      await writable(page);
      await dragBy(page, 'Book club', 60);

      await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);
      await expect(movePanel(page)).toBeHidden();
      const [args] = await callsTo(page, 'update_event');
      expect(args.sendUpdates).toBe('none');
    });

    /** A CalDAV series still asks which occurrences — and nothing else: no
     *  notify buttons, and no Google own-copy notice although somebody else
     *  organizes it. */
    test('a CalDAV series with attendees asks the scope and offers no email', async ({ page }) => {
      await writable(page);
      await dragBy(page, 'Choir', 60);

      await expect(movePanel(page)).toBeVisible();
      await expect(movePanel(page).getByRole('radiogroup', { name: 'Move' })).toBeVisible();
      await expect(page.getByTestId('move-guest-notice')).toHaveCount(0);
      await expect(page.getByTestId('move-own-copy-notice')).toHaveCount(0);
      await expect(
        movePanel(page).getByRole('button', { name: 'Move and notify guests' }),
      ).toHaveCount(0);
      await expect(movePanel(page).getByRole('button', { name: 'Move my copy' })).toHaveCount(0);

      await movePanel(page).getByRole('button', { name: 'Move', exact: true }).click();
      await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);
      const [args] = await callsTo(page, 'update_event');
      expect(args.sendUpdates).toBe('none');
    });

    /** Escape closes a confirmation and writes nothing — the same key that
     *  closes everything else here, and the same guarantee as Cancel. */
    test('Escape closes the dialog and issues no request', async ({ page }) => {
      await writable(page);
      await dragBy(page, 'Client call', 60);
      await expect(movePanel(page)).toBeVisible();

      await page.keyboard.press('Escape');

      await expect(movePanel(page)).toBeHidden();
      await page.waitForTimeout(300);
      expect(await callsTo(page, 'update_event')).toHaveLength(0);
    });

    test('the scope chosen in the dialog is the scope written', async ({ page }) => {
      await writable(page);
      await dragBy(page, 'Standup', 60);

      await movePanel(page).getByRole('radio', { name: 'All events' }).check();
      await movePanel(page).getByRole('button', { name: 'Move without notifying' }).click();

      await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);
      const [args] = await callsTo(page, 'update_event');
      expect(args.scope).toBe('all');
      // The default is 'this', so a dialog that ignored the radio would send
      // that — this is not satisfied by whatever the panel happened to open on.
      expect(args.scope).not.toBe('this');
      expect(args.sendUpdates).toBe('none');
    });

    /** Drags `title`'s block sideways by `dx` and vertically by `dy`. */
    const dragXY = async (page: Page, title: string, dx: number, dy: number) => {
      const b = block(page, title).first();
      await b.scrollIntoViewIfNeeded();
      const box = await b.boundingBox();
      if (!box) throw new Error(`no box for ${title}`);
      const cx = box.x + box.width / 2;
      const cy = box.y + box.height / 2;
      await page.mouse.move(cx, cy);
      await page.mouse.down();
      await page.mouse.move(cx + dx, cy + dy, { steps: 6 });
      await page.mouse.up();
    };

    /** Drags an edge of `title`'s block by `dy`. */
    const dragEdge = async (page: Page, title: string, edge: 'top' | 'bottom', dy: number) => {
      const b = block(page, title).first();
      await b.scrollIntoViewIfNeeded();
      const box = await b.boundingBox();
      if (!box) throw new Error(`no box for ${title}`);
      const cx = box.x + box.width / 2;
      const cy = edge === 'top' ? box.y + 2 : box.y + box.height - 2;
      await page.mouse.move(cx, cy);
      await page.mouse.down();
      await page.mouse.move(cx, cy + dy, { steps: 6 });
      await page.mouse.up();
    };

    /**
     * Task #64: the two new gestures reach the same write with the same
     * guarantees. Asserted rather than assumed — a gesture added in front of a
     * write path is exactly where a guarantee stops applying quietly.
     */
    test('a drag to another day writes that day, still without notifying', async ({ page }) => {
      await writable(page);
      const col = await page.locator('.col').first().boundingBox();
      if (!col) throw new Error('no column');

      await dragXY(page, 'Board prep', col.width, 0);

      await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);
      const [args] = await callsTo(page, 'update_event');
      expect(args.fields.when.startMs - args.occurrenceStartMs).toBe(24 * 60 * 60_000);
      expect(args.sendUpdates).toBe('none');
    });

    test('a resize writes the new span, still without notifying', async ({ page }) => {
      await writable(page);
      const col = await page.locator('.col').first().boundingBox();
      if (!col) throw new Error('no column');

      await dragEdge(page, 'Board prep', 'bottom', (col.height / 96) * 2);

      await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);
      const [args] = await callsTo(page, 'update_event');
      // The start is untouched and the end is half an hour later — a resize,
      // not a move, all the way through to the payload.
      expect(args.fields.when.startMs).toBe(args.occurrenceStartMs);
      expect(args.fields.when.endMs - args.fields.when.startMs).toBe(90 * 60_000);
      expect(args.sendUpdates).toBe('none');
    });

    /** The gate applies to the new gestures too: a resize on an event with
     *  guests asks before it writes, exactly as a move does. */
    test('a resize on an event with guests still asks first', async ({ page }) => {
      await writable(page);
      const col = await page.locator('.col').first().boundingBox();
      if (!col) throw new Error('no column');

      await dragEdge(page, 'Client call', 'bottom', (col.height / 96) * 2);

      await expect(movePanel(page)).toBeVisible();
      expect(await callsTo(page, 'update_event')).toHaveLength(0);

      await movePanel(page).getByRole('button', { name: 'Move and notify guests' }).click();
      await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);
      const [args] = await callsTo(page, 'update_event');
      expect(args.sendUpdates).toBe('all');
    });

    test('a write that fails is reported and moves nothing', async ({ page }) => {
      await writable(page);
      await page.evaluate(() => window.__harness.failNextUpdate('that event is no longer here'));

      // `offsetTop`, not a bounding box: the box is in viewport coordinates
      // and this grid scrolls, so two measurements either side of a
      // `scrollIntoViewIfNeeded` compare different origins — which is exactly
      // what this spec did until it read -209 against 240. `offsetTop` is
      // relative to the column the block is positioned in, which is the frame
      // the drag actually moves it in.
      const topOf = () =>
        page.evaluate(() => {
          const e = [...document.querySelectorAll('.ev')]
            .find((n) => n.getAttribute('aria-label')?.startsWith('Board prep,')) as HTMLElement;
          return e.offsetTop;
        });

      const before = await topOf();
      await dragBy(page, 'Board prep', 60);

      await expect(page.locator('.err')).toBeVisible();
      await expect(page.locator('.err')).toContainText('no longer here');

      expect(await topOf(), 'a failed write must leave the block where it was')
        .toBeCloseTo(before, 0);
    });

    /** Where `title`'s block sits in its column, as `offsetTop` (the frame a
     *  drag moves it in; see the failed-write spec above for why not a box). */
    const topOfBlock = (page: Page, title: string) => page.evaluate((t) => {
      const e = [...document.querySelectorAll('.ev')]
        .find((n) => n.getAttribute('aria-label')?.startsWith(`${t},`)) as HTMLElement;
      return e.offsetTop;
    }, title);

    test.describe('a change shows at once and saves behind you', () => {
      test('a dropped meeting stays where it lands while it saves', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('update_event'));
        const before = await topOfBlock(page, 'Board prep');

        await dragBy(page, 'Board prep', 60);
        await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);

        // Google has not answered yet: at the new place, marked, and counted.
        await expect(block(page, 'Board prep')).toHaveClass(/pending/);
        expect(await topOfBlock(page, 'Board prep')).toBeGreaterThan(before + 20);
        await expect(page.locator('header [role="status"]').filter({ hasText: 'Saving 1 change' })).toBeVisible();

        await page.evaluate(() => window.__harness.releaseWrite());
        // Saved and reloaded. (The stub's week does not apply writes, so where
        // the block ends up afterwards says nothing; only that it is no longer
        // pending does.)
        await expect(block(page, 'Board prep')).not.toHaveClass(/pending/);
        await expect(page.locator('header [role="status"]').filter({ hasText: 'change' })).toHaveCount(0);
      });

      test('a refused move goes back where it was, with the reason', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('update_event'));
        const before = await topOfBlock(page, 'Board prep');

        await dragBy(page, 'Board prep', 60);
        await expect(block(page, 'Board prep')).toHaveClass(/pending/);
        await page.evaluate(() => window.__harness.rejectWrite('that event is no longer here'));

        await expect(page.locator('.err')).toContainText('Could not move “Board prep”');
        await expect(page.locator('.err')).toContainText('no longer here');
        await expect(block(page, 'Board prep')).not.toHaveClass(/pending/);
        expect(await topOfBlock(page, 'Board prep')).toBeCloseTo(before, 0);
      });

      test('a drop that asks first holds while it asks, and Cancel puts it back', async ({ page }) => {
        await writable(page);
        const before = await topOfBlock(page, 'Client call');

        await dragBy(page, 'Client call', 60);
        await expect(movePanel(page)).toBeVisible();
        await expect(block(page, 'Client call')).toHaveClass(/pending/);
        expect(await topOfBlock(page, 'Client call')).toBeGreaterThan(before + 20);
        // Held, not saving: nothing has been sent.
        await expect(page.locator('header [role="status"]').filter({ hasText: 'change' })).toHaveCount(0);

        await page.keyboard.press('Escape');
        await expect(movePanel(page)).toBeHidden();
        await expect(block(page, 'Client call')).not.toHaveClass(/pending/);
        expect(await topOfBlock(page, 'Client call')).toBeCloseTo(before, 0);
        expect(await callsTo(page, 'update_event')).toHaveLength(0);
      });

      test('a drop shows where it lands before anything is read or sent', async ({ page }) => {
        await writable(page);
        // The detail read the drop starts with, parked: nothing is known about
        // the event yet, and the card must already sit where it was dropped.
        await page.evaluate((id) => window.__harness.holdNextEventCall('event_detail', id), APP_ONE_OFF_ID);
        const before = await topOfBlock(page, 'Board prep');

        await dragBy(page, 'Board prep', 60);
        await expect(block(page, 'Board prep')).toHaveClass(/pending/);
        expect(await topOfBlock(page, 'Board prep')).toBeGreaterThan(before + 20);
        expect(await callsTo(page, 'update_event')).toHaveLength(0);

        await page.evaluate(([id, d]) => window.__harness.releaseEventCall('event_detail', id, d),
          [APP_ONE_OFF_ID, POPOVER_DETAILS[APP_ONE_OFF_ID]] as const);
        await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);
      });

      test('a meeting still saving cannot be dragged again', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('update_event'));
        await dragBy(page, 'Board prep', 60);
        await expect(block(page, 'Board prep')).toHaveClass(/pending/);

        await dragBy(page, 'Board prep', 60);
        await page.waitForTimeout(300);
        // A second drop would queue behind the first, held write: one change
        // saving, not two, says it was refused.
        await expect(page.locator('header [role="status"]').filter({ hasText: 'Saving 1 change' })).toBeVisible();
        await page.evaluate(() => window.__harness.releaseWrite());
        await page.waitForTimeout(400);
        expect(await callsTo(page, 'update_event')).toHaveLength(1);
      });

      test('a deleted meeting disappears at once, and a refused delete brings it back', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('delete_event_cmd'));

        await block(page, 'Board prep').click();
        await page.getByRole('button', { name: 'Delete' }).click();
        await confirmPanel(page).getByRole('button', { name: 'Delete' }).click();

        await expect(block(page, 'Board prep')).toHaveCount(0);
        await expect(page.locator('header [role="status"]').filter({ hasText: 'Saving 1 change' })).toBeVisible();

        await page.evaluate(() => window.__harness.rejectWrite('the server said no'));
        await expect(block(page, 'Board prep')).toHaveCount(1);
        await expect(page.locator('.err')).toContainText('Could not delete “Board prep”');
      });

      test('a meeting still saving offers no Edit or Delete', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('update_event'));
        await dragBy(page, 'Board prep', 60);
        await expect(block(page, 'Board prep')).toHaveClass(/pending/);

        await block(page, 'Board prep').click();
        const popover = page.getByRole('dialog', { name: 'Board prep' });
        await expect(popover).toBeVisible();
        await expect(popover.getByRole('button', { name: 'Edit', exact: true })).toHaveCount(0);
        await expect(popover.getByRole('button', { name: 'Delete', exact: true })).toHaveCount(0);
        await page.keyboard.press('Escape');
        await page.evaluate(() => window.__harness.releaseWrite());
      });

      test('the keyboard cannot edit or delete a meeting still saving', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('update_event'));
        await dragBy(page, 'Board prep', 60);
        await expect(block(page, 'Board prep')).toHaveClass(/pending/);

        await block(page, 'Board prep').click();
        await expect(page.getByRole('dialog', { name: 'Board prep' })).toBeVisible();
        await page.keyboard.press('d');
        await page.keyboard.press('e');
        await page.waitForTimeout(200);
        await expect(confirmPanel(page)).toHaveCount(0);
        await expect(editForm(page)).toHaveCount(0);
        await page.keyboard.press('Escape');
        await page.evaluate(() => window.__harness.releaseWrite());
      });

      /** Review finding 1: "this occurrence" of a series is only in the
       *  local store after the follow-up sync, so a reload in between must
       *  not clear the card. The stub's week never applies a write, which is
       *  exactly that case. */
      test('a move whose follow-up sync is still running survives a week step and back', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextSync());
        await dragBy(page, 'Board prep', 60);
        await expect.poll(() => callsTo(page, 'sync_now')).toHaveLength(1); // written; sync running
        await expect(block(page, 'Board prep')).toHaveClass(/pending/);
        const moved = await topOfBlock(page, 'Board prep');

        await page.getByRole('button', { name: 'Next week' }).click();
        await page.getByRole('button', { name: 'Previous week' }).click();
        await page.waitForTimeout(300);
        await expect(block(page, 'Board prep')).toHaveClass(/pending/);
        expect(await topOfBlock(page, 'Board prep')).toBeCloseTo(moved, 0);
        await page.evaluate(() => window.__harness.releaseSync());
      });

      /** The sync a write waits on is the written calendar's, not every
       *  account's: a full sync fails when any account or feed does, and a
       *  failed follow-up sync leaves the saved event dimmed and locked. The
       *  backend half (only that calendar is asked) is `sync_one_calendar`'s
       *  test; this is the wiring that asks for it. */
      test("a write's follow-up sync names the written calendar", async ({ page }) => {
        await writable(page);
        await dragBy(page, 'Board prep', 60);
        await expect.poll(() => callsTo(page, 'sync_now')).toEqual([{ calendarId: APP_PRIMARY_CALENDAR_ID }]);
      });

      test('a background reload while the follow-up sync runs does not undo a move', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextSync());
        await dragBy(page, 'Board prep', 60);
        await expect.poll(() => callsTo(page, 'sync_now')).toHaveLength(1);
        const moved = await topOfBlock(page, 'Board prep');

        await page.evaluate(() => window.__harness.emit('sync-finished', null));
        await page.waitForTimeout(300);
        await expect(block(page, 'Board prep')).toHaveClass(/pending/);
        expect(await topOfBlock(page, 'Board prep')).toBeCloseTo(moved, 0);
        await page.evaluate(() => window.__harness.releaseSync());
      });

      /** Review finding 2: occurrences of a series share an id, so a copy
       *  dropped onto its sibling's slot shared the sibling's key in the grid's
       *  keyed list — Svelte threw and the dropped card was not drawn. */
      test('a meeting dropped onto its own series\' next slot is drawn beside it', async ({ page }) => {
        const errors: string[] = [];
        page.on('pageerror', (e) => errors.push(e.message));
        await writable(page);
        const w = appWritableWeek();
        const s = w.days[0].events[0];
        w.days[0] = { ...w.days[0], events: w.days[0].events.slice(1),
          placed: w.days[0].placed.slice(1).map((p, i) => ({ ...p, idx: i })) };
        const pl = { idx: 0, column: 0, columns: 1, top: (9 * 60) / 1440, height: 30 / 1440 };
        w.days[3] = { ...w.days[3], events: [s], placed: [pl] };
        w.days[4] = { ...w.days[4], events: [{ ...s, start_ms: s.start_ms + 86_400_000, end_ms: s.end_ms + 86_400_000 }], placed: [pl] };
        await page.evaluate(async (week) => {
          window.__harness.setResponseData({ week });
          await window.__harness.emit('sync-finished', null);
        }, w);
        await expect(block(page, 'Standup')).toHaveCount(2);
        await block(page, 'Standup').nth(0).scrollIntoViewIfNeeded();

        const a = (await block(page, 'Standup').nth(0).boundingBox())!;
        const b = (await block(page, 'Standup').nth(1).boundingBox())!;
        await page.mouse.move(a.x + a.width / 2, a.y + a.height / 2);
        await page.mouse.down();
        await page.mouse.move(b.x + a.width / 2, a.y + a.height / 2, { steps: 8 });
        await page.mouse.up();

        await expect(movePanel(page)).toBeVisible(); // a series asks this-or-all
        await expect(block(page, 'Standup')).toHaveCount(2);
        await expect(block(page, 'Standup').and(page.locator('.pending'))).toHaveCount(1);
        expect(errors, 'no keyed-each collision').toEqual([]);
        await page.keyboard.press('Escape');
      });

      /** Opens Board prep's form from its popover. */
      const openBoardPrepForm = async (page: Page) => {
        await block(page, 'Board prep').click();
        await page.getByRole('button', { name: 'Edit' }).click();
        await expect(editForm(page)).toBeVisible();
      };

      test('a saved title shows at once, dashed, while it saves', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('update_event'));
        await openBoardPrepForm(page);
        await editForm(page).getByLabel('Title', { exact: true }).fill('Board review');
        await editForm(page).getByRole('button', { name: 'Save' }).click();

        await expect(block(page, 'Board review')).toHaveClass(/pending/);
        await expect(block(page, 'Board prep')).toHaveCount(0);
        await expect(page.locator('header [role="status"]').filter({ hasText: 'Saving 1 change' })).toBeVisible();
        await page.evaluate(() => window.__harness.releaseWrite());
      });

      test('a saved time moves the card at once', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('update_event'));
        const before = await topOfBlock(page, 'Board prep');
        await openBoardPrepForm(page);
        const start = editForm(page).getByLabel('Start', { exact: true });
        const was = await start.inputValue();
        const [h, m] = was.split(':').map(Number);
        const hhmm = (hh: number) => `${String(hh).padStart(2, '0')}:${String(m).padStart(2, '0')}`;
        // The form keeps End where it was when Start moves, so both are set:
        // an end before its start is a form Save refuses.
        await start.fill(hhmm(h + 2));
        await start.press('Tab');
        await editForm(page).getByLabel('End', { exact: true }).fill(hhmm(h + 3));
        await editForm(page).getByLabel('End', { exact: true }).press('Tab');
        await editForm(page).getByRole('button', { name: 'Save' }).click();

        await expect(block(page, 'Board prep')).toHaveClass(/pending/);
        expect(await topOfBlock(page, 'Board prep')).toBeGreaterThan(before + 20);
        await page.evaluate(() => window.__harness.releaseWrite());
      });

      test('All day on moves it into the band at once', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('update_event'));
        await openBoardPrepForm(page);
        await editForm(page).getByLabel('All day').check();
        await editForm(page).getByRole('button', { name: 'Save' }).click();

        await expect(block(page, 'Board prep')).toHaveCount(0);
        await expect(chip(page, 'Board prep')).toHaveClass(/pending/);
        await page.evaluate(() => window.__harness.releaseWrite());
      });

      test('a refused save puts the meeting back, with the reason', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('update_event'));
        await openBoardPrepForm(page);
        await editForm(page).getByLabel('Title', { exact: true }).fill('Board review');
        await editForm(page).getByRole('button', { name: 'Save' }).click();
        await expect(block(page, 'Board review')).toHaveClass(/pending/);

        await page.evaluate(() => window.__harness.rejectWrite('the server said no'));
        await expect(block(page, 'Board prep')).toHaveCount(1);
        await expect(block(page, 'Board review')).toHaveCount(0);
        await expect(page.locator('.err')).toContainText('Could not save “Board review”');
      });

      test('the saving card\'s details show the new title, without Edit or Delete', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('update_event'));
        await openBoardPrepForm(page);
        await editForm(page).getByLabel('Title', { exact: true }).fill('Board review');
        await editForm(page).getByRole('button', { name: 'Save' }).click();
        await expect(block(page, 'Board review')).toHaveClass(/pending/);

        await block(page, 'Board review').click();
        const popover = page.getByRole('dialog', { name: 'Board review' });
        await expect(popover).toBeVisible();
        await expect(popover.getByRole('button', { name: 'Edit', exact: true })).toHaveCount(0);
        await page.keyboard.press('Escape');
        await page.evaluate(() => window.__harness.releaseWrite());
      });

      test('the details card of a meeting just made all-day opens, without Edit', async ({ page }) => {
        const errors: string[] = [];
        page.on('pageerror', (e) => errors.push(e.message));
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('update_event'));
        await openBoardPrepForm(page);
        await editForm(page).getByLabel('All day').check();
        await editForm(page).getByRole('button', { name: 'Save' }).click();
        await expect(chip(page, 'Board prep')).toHaveClass(/pending/);

        await chip(page, 'Board prep').click();
        const popover = page.getByRole('dialog', { name: 'Board prep' });
        await expect(popover).toBeVisible();
        await expect(popover.getByRole('button', { name: 'Edit', exact: true })).toHaveCount(0);
        expect(errors).toEqual([]);
        await page.keyboard.press('Escape');
        await page.evaluate(() => window.__harness.releaseWrite());
      });

      test('in Month, a meeting just made all-day is a bar whose details open', async ({ page }) => {
        await writable(page);
        await page.evaluate((m) => window.__harness.setResponseData({ month: m }), appJanuaryMonth());
        await page.keyboard.press('3');
        await expect(page.locator('.timed').filter({ hasText: 'Board prep' })).toBeVisible();
        const errors: string[] = [];
        page.on('pageerror', (e) => errors.push(e.message));
        await page.locator('.timed').filter({ hasText: 'Board prep' }).click();
        await page.getByRole('dialog', { name: 'Board prep' }).getByRole('button', { name: 'Edit', exact: true }).click();
        await expect(editForm(page)).toBeVisible();
        await page.evaluate(() => window.__harness.holdNextWrite('update_event'));
        await editForm(page).getByLabel('All day').check();
        await editForm(page).getByRole('button', { name: 'Save' }).click();
        const bar = page.locator('.bar').filter({ hasText: 'Board prep' });
        await expect(bar).toHaveClass(/pending/);
        await expect(page.locator('.timed').filter({ hasText: 'Board prep' })).toHaveCount(0);

        await bar.click();
        const popover = page.getByRole('dialog', { name: 'Board prep' });
        await expect(popover).toBeVisible();
        await expect(popover.getByRole('button', { name: 'Edit', exact: true })).toHaveCount(0);
        expect(errors).toEqual([]);
        await page.keyboard.press('Escape');
        await page.evaluate(() => window.__harness.releaseWrite());
      });

      test('a details card left open closes when its save lands', async ({ page }) => {
        // Its values were the save's, drawn over a detail fetched before it;
        // once the save lands that detail is stale, and its Edit would write
        // the old values back.
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('update_event'));
        await openBoardPrepForm(page);
        await editForm(page).getByLabel('Title', { exact: true }).fill('Board review');
        await editForm(page).getByRole('button', { name: 'Save' }).click();
        await block(page, 'Board review').click();
        await expect(page.getByRole('dialog', { name: 'Board review' })).toBeVisible();

        await page.evaluate(() => window.__harness.releaseWrite());
        await expect(page.locator('header [role="status"]').filter({ hasText: 'Saving' })).toHaveCount(0);
        await expect(block(page, 'Board review')).toHaveCount(0); // landed and cleared
        await expect(page.getByRole('dialog', { name: /Board/ })).toHaveCount(0);
      });

      test('in Month, a details card left open closes when its save lands', async ({ page }) => {
        await writable(page);
        await page.evaluate((m) => window.__harness.setResponseData({ month: m }), appJanuaryMonth());
        await page.keyboard.press('3');
        await page.locator('.timed').filter({ hasText: 'Board prep' }).click();
        await page.getByRole('dialog', { name: 'Board prep' }).getByRole('button', { name: 'Edit', exact: true }).click();
        await page.evaluate(() => window.__harness.holdNextWrite('update_event'));
        await editForm(page).getByLabel('Title', { exact: true }).fill('Board review');
        await editForm(page).getByRole('button', { name: 'Save' }).click();
        const line = page.locator('.timed').filter({ hasText: 'Board review' });
        await expect(line).toHaveClass(/pending/);
        await line.click();
        await expect(page.getByRole('dialog', { name: 'Board review' })).toBeVisible();

        await page.evaluate(() => window.__harness.releaseWrite());
        await expect(page.locator('.timed').filter({ hasText: 'Board review' })).toHaveCount(0); // landed and cleared
        await expect(page.getByRole('dialog', { name: /Board/ })).toHaveCount(0);
      });

      test('an "All events" retime the store already holds clears with the next load', async ({ page }) => {
        // `update_via_client` folds a patch of the series' own row straight
        // into the store, so a load before the sync already draws the series
        // moved; drawing the shift over it again would move it twice (part 2
        // review). The harness's week does not move, so "cleared" is the proof.
        await writable(page);
        await page.evaluate(() => { window.__harness.holdNextWrite('update_event'); window.__harness.holdNextSync(); });
        await block(page, 'Gym').first().click();
        await page.getByRole('button', { name: 'Edit', exact: true }).click();
        await expect(editForm(page)).toBeVisible();
        const start = editForm(page).getByLabel('Start', { exact: true });
        const [h, m] = (await start.inputValue()).split(':').map(Number);
        const hhmm = (hh: number) => `${String(hh).padStart(2, '0')}:${String(m).padStart(2, '0')}`;
        await start.fill(hhmm(h + 1));
        await start.press('Tab');
        const end = editForm(page).getByLabel('End', { exact: true });
        const [eh, em] = (await end.inputValue()).split(':').map(Number);
        await end.fill(`${String(eh + 1).padStart(2, '0')}:${String(em).padStart(2, '0')}`);
        await end.press('Tab');
        await editForm(page).getByRole('radio', { name: 'All events' }).check();
        await editForm(page).getByRole('button', { name: 'Save' }).click();
        await expect(block(page, 'Gym').first()).toHaveClass(/pending/);

        const d = POPOVER_DETAILS[APP_SOLO_SERIES_ID];
        await page.evaluate((moved) => window.__harness.releaseWrite(moved),
          { ...d, start_ms: d.start_ms + 3_600_000, end_ms: d.end_ms + 3_600_000 });
        await expect.poll(() => callsTo(page, 'sync_now')).toHaveLength(1); // written; sync held
        await page.getByRole('button', { name: 'Next week' }).click();
        await page.getByRole('button', { name: 'Previous week' }).click();
        await expect(block(page, 'Gym').first()).toBeVisible();
        await expect(block(page, 'Gym').first()).not.toHaveClass(/pending/);
        await page.evaluate(() => window.__harness.releaseSync());
      });

      test('an "All events" drop the store already holds clears with the next load', async ({ page }) => {
        // The drag's write reads the same answer as the form's Save.
        await writable(page);
        await page.evaluate(() => { window.__harness.holdNextWrite('update_event'); window.__harness.holdNextSync(); });
        await dragBy(page, 'Gym', 60);
        await movePanel(page).getByRole('radio', { name: 'All events' }).check();
        await movePanel(page).getByRole('button', { name: 'Move', exact: true }).click();
        await expect(block(page, 'Gym').first()).toHaveClass(/pending/);

        const d = POPOVER_DETAILS[APP_SOLO_SERIES_ID];
        await page.evaluate((moved) => window.__harness.releaseWrite(moved),
          { ...d, start_ms: d.start_ms + 3_600_000, end_ms: d.end_ms + 3_600_000 });
        await expect.poll(() => callsTo(page, 'sync_now')).toHaveLength(1); // written; sync held
        await page.getByRole('button', { name: 'Next week' }).click();
        await page.getByRole('button', { name: 'Previous week' }).click();
        await expect(block(page, 'Gym').first()).toBeVisible();
        await expect(block(page, 'Gym').first()).not.toHaveClass(/pending/);
        await page.evaluate(() => window.__harness.releaseSync());
      });

      /** `n`, a title, Create: a new event on the anchor day (Mon 29 Jan). */
      const createLunch = async (page: Page, setUp: (form: ReturnType<typeof newForm>) => Promise<unknown> = async () => {}) => {
        await page.keyboard.press('n');
        await expect(newForm(page)).toBeVisible();
        await newForm(page).getByLabel('Title', { exact: true }).fill('Lunch');
        await setUp(newForm(page));
        await newForm(page).getByRole('button', { name: 'Create', exact: true }).click();
        await expect(newForm(page)).toHaveCount(0);
      };

      test('a new event shows at once, dashed, while it saves', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('create_event'));
        await createLunch(page);
        await expect(block(page, 'Lunch')).toHaveClass(/pending/);
        await expect(page.locator('header [role="status"]').filter({ hasText: 'Saving 1 change' })).toBeVisible();
        await page.evaluate(() => window.__harness.releaseWrite());
      });

      test('a new all-day event shows in the band at once', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('create_event'));
        await createLunch(page, (f) => f.getByLabel('All day').check());
        await expect(chip(page, 'Lunch')).toHaveClass(/pending/);
        await page.evaluate(() => window.__harness.releaseWrite());
      });

      test('a new event opens nothing while it saves, and says it is saving', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('create_event'));
        await createLunch(page);
        await block(page, 'Lunch').hover();
        await expect(page.locator('.tip').filter({ hasText: 'Saving…' })).toBeVisible();
        await block(page, 'Lunch').click();
        await page.waitForTimeout(300);
        await expect(page.getByRole('dialog')).toHaveCount(0);
        expect(await callsTo(page, 'event_detail')).toHaveLength(0);
        await expect(page.locator('.err')).toHaveCount(0);
        await page.evaluate(() => window.__harness.releaseWrite());
      });

      test('in Month, a new event opens nothing while it saves', async ({ page }) => {
        await writable(page);
        await page.evaluate((m) => window.__harness.setResponseData({ month: m }), appJanuaryMonth());
        await page.keyboard.press('3');
        await expect(page.locator('.timed').filter({ hasText: 'Board prep' })).toBeVisible();
        await page.evaluate(() => window.__harness.holdNextWrite('create_event'));
        await createLunch(page);
        const line = page.locator('.timed').filter({ hasText: 'Lunch' });
        await expect(line).toHaveClass(/pending/);
        await line.click();
        await page.waitForTimeout(300);
        await expect(page.getByRole('dialog')).toHaveCount(0);
        expect(await callsTo(page, 'event_detail')).toHaveLength(0);
        await expect(page.locator('.err')).toHaveCount(0);
        await page.evaluate(() => window.__harness.releaseWrite());
      });

      test('a refused create takes it away, with the reason', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('create_event'));
        await createLunch(page);
        await expect(block(page, 'Lunch')).toHaveClass(/pending/);
        await page.evaluate(() => window.__harness.rejectWrite('the server said no'));
        await expect(block(page, 'Lunch')).toHaveCount(0);
        await expect(page.locator('.err')).toContainText('Could not create “Lunch”');
        expect(await callsTo(page, 'sync_now')).toHaveLength(0);
      });

      test('a create that reached Google stays drawn until the sync brings it in', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => {
          window.__harness.holdNextSync();
          window.__harness.failNextCreate('The event was created on Google, but OmaCal could not record it locally. ' +
            'The next sync will bring it in — do not create it again.');
        });
        await createLunch(page);
        await expect(block(page, 'Lunch')).toHaveClass(/pending/);
        await expect(page.locator('.err')).toContainText('The event was created on Google');
        await page.evaluate(() => window.__harness.releaseSync());
        await expect(block(page, 'Lunch')).toHaveCount(0); // the harness's week has no Lunch
        expect(await callsTo(page, 'create_event')).toHaveLength(1);
      });

      test('Quick Add\'s direct create shows at once', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('create_event'));
        await page.keyboard.press('q');
        const quick = page.getByRole('dialog', { name: 'Quick add event' });
        await quick.getByLabel('Describe the event').fill('at 2pm Lunch');
        await quick.getByRole('button', { name: /^Create/ }).click();
        await expect(quick).toHaveCount(0);
        await expect(block(page, 'Lunch')).toHaveClass(/pending/);
        await page.evaluate(() => window.__harness.releaseWrite());
      });

      test('a new event survives a week step while it saves', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('create_event'));
        await createLunch(page);
        await page.getByRole('button', { name: 'Next week' }).click();
        await page.getByRole('button', { name: 'Previous week' }).click();
        await expect(block(page, 'Lunch')).toHaveClass(/pending/);
        await page.evaluate(() => window.__harness.releaseWrite());
      });

      test('a new repeating event draws one occurrence at once', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('create_event'));
        await createLunch(page, (f) => f.getByLabel('Repeat', { exact: true }).selectOption('daily'));
        await expect(block(page, 'Lunch')).toHaveCount(1);
        await expect(block(page, 'Lunch')).toHaveClass(/pending/);
        await page.evaluate(() => window.__harness.releaseWrite());
      });

      test('a new event the next load brings in is drawn once', async ({ page }) => {
        // `create_impl` stores the row it answers with: the copy is gone once
        // the write lands (the queue reloads at once), and the load that
        // brings the real event draws it once, not dashed. The copy-to-real
        // handoff itself is 'a new event is itself as soon as its write lands'.
        await writable(page);
        const w = appWritableWeek();
        const mon = w.days[0];
        mon.events.push({ ...mon.events[1], id: CREATED_DETAIL.id, title: 'Lunch' });
        mon.placed.push({ ...mon.placed[1], idx: mon.events.length - 1, top: 0.5 });
        await page.evaluate(() => window.__harness.holdNextSync());
        await createLunch(page);
        await expect.poll(() => callsTo(page, 'sync_now')).toHaveLength(1); // written; sync held
        await page.evaluate((week) => window.__harness.setResponseData({ week }), w);
        await page.getByRole('button', { name: 'Next week' }).click();
        await page.getByRole('button', { name: 'Previous week' }).click();
        await expect(block(page, 'Lunch')).toHaveCount(1);
        await expect(block(page, 'Lunch')).not.toHaveClass(/pending/);
        await page.evaluate(() => window.__harness.releaseSync());
      });

      test('a new event is itself as soon as its write lands, before the sync', async ({ page }) => {
        // The store holds it once `create_event` answers: drawn as the real,
        // clickable event then, not after the follow-up sync (part 3 review).
        await writable(page);
        const w = appWritableWeek();
        const mon = w.days[0];
        mon.events.push({ ...mon.events[1], id: CREATED_DETAIL.id, title: 'Lunch' });
        mon.placed.push({ ...mon.placed[1], idx: mon.events.length - 1, top: 0.5 });
        await page.evaluate((week) => window.__harness.setResponseData({ week }), w);
        await page.evaluate(() => window.__harness.holdNextSync());
        await createLunch(page);
        await expect.poll(() => callsTo(page, 'sync_now')).toHaveLength(1); // written; sync held
        await expect(block(page, 'Lunch')).toHaveCount(1);
        await expect(block(page, 'Lunch')).not.toHaveClass(/pending/);
        await block(page, 'Lunch').click();
        await expect.poll(async () => (await callsTo(page, 'event_detail')).map((a) => a.id)).toContain(CREATED_DETAIL.id);
        await page.evaluate(() => window.__harness.releaseSync());
      });

      test('Backspace on a new event still saving does nothing', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('create_event'));
        await createLunch(page);
        await expect(block(page, 'Lunch')).toHaveClass(/pending/);
        const selected = page.locator('[data-kbd-selected-event]');
        for (let i = 0; i < 8; i++) {
          if ((await selected.count()) && ((await selected.textContent()) ?? '').includes('Lunch')) break;
          await page.keyboard.press('j');
        }
        await expect(selected).toContainText('Lunch');
        await page.keyboard.press('Backspace');
        await page.waitForTimeout(300);
        expect(await callsTo(page, 'event_detail')).toHaveLength(0);
        await expect(page.locator('.err')).toHaveCount(0);
        await expect(page.getByRole('dialog', { name: 'Delete event' })).toHaveCount(0);
        await page.evaluate(() => window.__harness.releaseWrite());
      });

      test('list mode offers no Join on a new event still saving', async ({ page }) => {
        // Its call opens by id on the backend, and an unsaved event has none.
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('create_event'));
        await createLunch(page, (f) => f.getByLabel('Location', { exact: true }).fill('https://us02web.zoom.us/j/123456789'));
        await page.keyboard.press('f');
        const row = page.locator('li.srow-li').filter({ hasText: 'Lunch' });
        await expect(row).toHaveCount(1);
        await expect(row.getByRole('button', { name: 'Join video call' })).toHaveCount(0);
        await page.evaluate(() => window.__harness.releaseWrite());
      });

      test('a new all-day event\'s chip says it is saving', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('create_event'));
        await createLunch(page, (f) => f.getByLabel('All day').check());
        await expect(chip(page, 'Lunch')).toHaveAttribute('title', /Saving…/);
        await page.evaluate(() => window.__harness.releaseWrite());
      });

      /** events.rs `SAVED_NOT_STORED`: the server took the write, only the
       *  local refresh failed. Not a refusal: the change stays drawn. */
      const SAVED_NOT_STORED = 'The change was saved, but OmaCal could not record it locally. The next sync will bring it in.';

      test('an edit the server took but OmaCal could not record stays drawn until the sync', async ({ page }) => {
        await writable(page);
        await page.evaluate((m) => { window.__harness.holdNextSync(); window.__harness.failNextUpdate(m); }, SAVED_NOT_STORED);
        await openBoardPrepForm(page);
        await editForm(page).getByLabel('Title', { exact: true }).fill('Board review');
        await editForm(page).getByRole('button', { name: 'Save' }).click();
        await expect(page.locator('.err')).toContainText('The change was saved');
        await expect(block(page, 'Board review')).toHaveClass(/pending/);
        await page.evaluate(() => window.__harness.releaseSync());
        await expect(block(page, 'Board review')).toHaveCount(0); // the harness never changed it
      });

      test('a delete the server took but OmaCal could not record stays gone', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => { window.__harness.holdNextSync(); window.__harness.holdNextWrite('delete_event_cmd'); });
        await block(page, 'Board prep').click();
        await page.getByRole('button', { name: 'Delete', exact: true }).click();
        await confirmPanel(page).getByRole('button', { name: /^Delete/ }).last().click();
        await expect(block(page, 'Board prep')).toHaveCount(0);
        await page.evaluate((m) => window.__harness.rejectWrite(m), SAVED_NOT_STORED);
        await expect(page.locator('.err')).toContainText('The change was saved');
        await expect(block(page, 'Board prep')).toHaveCount(0);
        await page.evaluate(() => window.__harness.releaseSync());
      });

      test('a move the server took but OmaCal could not record stays where it was dropped', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => { window.__harness.holdNextSync(); window.__harness.holdNextWrite('update_event'); });
        const before = await topOfBlock(page, 'Board prep');
        await dragBy(page, 'Board prep', 60);
        await expect(block(page, 'Board prep')).toHaveClass(/pending/);
        const moved = await topOfBlock(page, 'Board prep');
        expect(moved).toBeGreaterThan(before + 20);
        await page.evaluate((m) => window.__harness.rejectWrite(m), SAVED_NOT_STORED);
        await expect(page.locator('.err')).toContainText('The change was saved');
        await expect(block(page, 'Board prep')).toHaveClass(/pending/);
        expect(await topOfBlock(page, 'Board prep')).toBeCloseTo(moved, 0);
        await page.evaluate(() => window.__harness.releaseSync());
      });

      test('a refused create offers to reopen what was typed', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('create_event'));
        await createLunch(page, (f) => f.getByLabel('Location', { exact: true }).fill('Cafe'));
        await page.evaluate(() => window.__harness.rejectWrite('the server said no'));
        await expect(page.locator('.err')).toContainText('Could not create “Lunch”');

        await page.locator('.err').getByRole('button', { name: 'Reopen' }).click();
        await expect(newForm(page)).toBeVisible();
        await expect(newForm(page).getByLabel('Title', { exact: true })).toHaveValue('Lunch');
        await expect(newForm(page).getByLabel('Location', { exact: true })).toHaveValue('Cafe');
        await expect(page.locator('.err').getByRole('button', { name: 'Reopen' })).toHaveCount(0);
      });

      /** A refused write is news about something the user did, and a
       *  week step is not an answer to it: the banner, and its Reopen, stay
       *  until the user dismisses them. It used to clear on the next load,
       *  so stepping a week erased the only record that a change was lost. */
      test('a refused write stays through a week step until it is dismissed', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('create_event'));
        await createLunch(page);
        await page.evaluate(() => window.__harness.rejectWrite('the server said no'));
        await expect(page.locator('.err').getByRole('button', { name: 'Reopen' })).toBeVisible();

        await page.getByRole('button', { name: 'Next week' }).click();
        await expect(page.locator('.err')).toContainText('Could not create “Lunch”');
        await expect(page.locator('.err').getByRole('button', { name: 'Reopen' })).toBeVisible();

        await page.locator('.err').getByRole('button', { name: 'Dismiss' }).click();
        await expect(page.locator('.err')).toHaveCount(0);
        await expect(page.getByRole('button', { name: 'Reopen' })).toHaveCount(0);
      });

      /** A refused edit is as much typing as a refused create, and gets the
       *  same way back to it. */
      test('a refused edit offers to reopen what was typed', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('update_event'));
        await openBoardPrepForm(page);
        await editForm(page).getByLabel('Title', { exact: true }).fill('Board review');
        await editForm(page).getByRole('button', { name: 'Save' }).click();
        await page.evaluate(() => window.__harness.rejectWrite('the server said no'));
        await expect(page.locator('.err')).toContainText('Could not save “Board review”');

        await page.locator('.err').getByRole('button', { name: 'Reopen' }).click();
        await expect(editForm(page)).toBeVisible();
        await expect(editForm(page).getByLabel('Title', { exact: true })).toHaveValue('Board review');
      });

      /** A click beside a form with changes in it is a missed click, not a
       *  decision to throw them away: the form stays. One with nothing
       *  changed still closes on it, and Cancel discards either way. */
      test('a click outside a form keeps what was typed in it', async ({ page }) => {
        await writable(page);
        await openBoardPrepForm(page);
        const outside = page.locator('button.scrim[aria-label="Cancel"]');
        await editForm(page).getByLabel('Title', { exact: true }).fill('Board review');
        await outside.click({ position: { x: 5, y: 5 } });
        await expect(editForm(page)).toBeVisible();
        await expect(editForm(page).getByLabel('Title', { exact: true })).toHaveValue('Board review');

        await editForm(page).getByRole('button', { name: 'Cancel' }).click();
        await expect(editForm(page)).toHaveCount(0);
        await openBoardPrepForm(page);
        await outside.click({ position: { x: 5, y: 5 } });
        await expect(editForm(page)).toHaveCount(0);
      });

      test('reopening the event panel places it beside the slot again without remembering a move', async ({ page }) => {
        await writable(page);
        await openBoardPrepForm(page);
        const dialog = editForm(page);
        const settle = () => dialog.evaluate((el) =>
          Promise.all(el.getAnimations().map((a) => a.finished)),
        );
        await settle();
        const first = (await dialog.boundingBox())!;

        const grip = (await dialog.locator('.dragbar').boundingBox())!;
        const cx = grip.x + grip.width / 2;
        const cy = grip.y + grip.height / 2;
        await page.mouse.move(cx, cy);
        await page.mouse.down();
        await page.mouse.move(cx + 220, cy - 40, { steps: 6 });
        await page.mouse.up();

        const moved = (await dialog.boundingBox())!;
        expect(Math.abs(moved.x - (first.x + 220))).toBeLessThanOrEqual(2);
        expect(Math.abs(moved.y - (first.y - 40))).toBeLessThanOrEqual(2);

        await dialog.getByRole('button', { name: 'Cancel' }).click();
        await expect(dialog).toHaveCount(0);

        await openBoardPrepForm(page);
        await settle();
        const reopened = (await dialog.boundingBox())!;
        expect(Math.abs(reopened.x - first.x)).toBeLessThanOrEqual(2);
        expect(Math.abs(reopened.y - first.y)).toBeLessThanOrEqual(2);
      });

      test('an edited occurrence survives a week step while its sync runs', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextSync());
        await openBoardPrepForm(page);
        await editForm(page).getByLabel('Title', { exact: true }).fill('Board review');
        await editForm(page).getByRole('button', { name: 'Save' }).click();
        await expect.poll(() => callsTo(page, 'sync_now')).toHaveLength(1); // written; sync running

        await page.getByRole('button', { name: 'Next week' }).click();
        await page.getByRole('button', { name: 'Previous week' }).click();
        await page.waitForTimeout(300);
        await expect(block(page, 'Board review')).toHaveClass(/pending/);
        await page.evaluate(() => window.__harness.releaseSync());
      });

      test('a repeat change keeps the old drawing, marked as saving and locked', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('update_event'));
        const before = await topOfBlock(page, 'Board prep');
        await openBoardPrepForm(page);
        await editForm(page).getByLabel('Repeat', { exact: true }).selectOption('weekly');
        await editForm(page).getByRole('button', { name: 'Save' }).click();

        await expect(page.locator('header [role="status"]').filter({ hasText: 'Saving 1 change' })).toBeVisible();
        await expect(block(page, 'Board prep')).toHaveClass(/pending/);
        expect(await topOfBlock(page, 'Board prep')).toBeCloseTo(before, 0); // not moved
        await block(page, 'Board prep').click();
        await expect(page.getByRole('dialog', { name: 'Board prep' }).getByRole('button', { name: 'Edit', exact: true })).toHaveCount(0);
        await page.keyboard.press('Escape');
        await page.evaluate(() => window.__harness.releaseWrite());
      });

      test('a move still saving survives a week step and back', async ({ page }) => {
        await writable(page);
        await page.evaluate(() => window.__harness.holdNextWrite('update_event'));
        await dragBy(page, 'Board prep', 60);
        await expect(block(page, 'Board prep')).toHaveClass(/pending/);
        const moved = await topOfBlock(page, 'Board prep');

        await page.getByRole('button', { name: 'Next week' }).click();
        await page.getByRole('button', { name: 'Previous week' }).click();
        await expect(block(page, 'Board prep')).toHaveClass(/pending/);
        expect(await topOfBlock(page, 'Board prep')).toBeCloseTo(moved, 0);
        await page.evaluate(() => window.__harness.releaseWrite());
      });
    });
  });

  test('n opens the form on the anchor date', async ({ page }) => {
    // The anchor, not today. The clock is frozen to midday on Mon 29 Jan, so a
    // form built from `Date.now()` would open on the 29th — two `l`s away from
    // where the user is actually looking.
    await writable(page);
    await page.keyboard.press('1'); // Day view, anchored on Mon 29 Jan (APP_MON)
    await page.keyboard.press('l'); // 30 Jan
    await page.keyboard.press('l'); // 31 Jan
    await expect(page.locator('.col'))
      .toHaveAttribute('data-start-ms', String(Date.UTC(2024, 0, 31)));

    await page.keyboard.press('n');
    await expect(newForm(page)).toBeVisible();
    await expect(newForm(page).getByLabel('Date', { exact: true })).toHaveValue('2024-01-31');
    // The *time* still comes from the clock — the next half hour after midday.
    // Both halves asserted, because a form that took the whole instant from the
    // anchor would open at midnight and look almost right.
    await expect(newForm(page).getByLabel('Start', { exact: true })).toHaveValue('12:30');
  });

  test('n is consumed instead of becoming the new event title', async ({ page }) => {
    await writable(page);
    // WebKitGTK applies a keydown's default insertion after the shortcut has
    // mounted and focused the title field. A synthetic cancelable event makes
    // that contract observable in Playwright; the empty title confirms the
    // form itself still opens cleanly.
    const prevented = await page.evaluate(() => {
      const event = new KeyboardEvent('keydown', {
        key: 'n', cancelable: true, bubbles: true,
      });
      window.dispatchEvent(event);
      return event.defaultPrevented;
    });
    expect(prevented, 'an unconsumed n is typed into the title it just focused').toBe(true);
    await expect(newForm(page)).toBeVisible();
    await expect(newForm(page).getByLabel('Title', { exact: true })).toHaveValue('');
  });

  test('clicking empty grid space opens the form at that time', async ({ page }) => {
    await writable(page);
    const col = page.locator('.col').first();
    await expect(col).toHaveAttribute('data-start-ms', String(APP_MON));
    const box = (await col.boundingBox())!;

    // 10:15 down the column: the middle of the 10:00 half hour, so this asserts
    // the snapping rule rather than pixel-exact hit testing — a dozen pixels of
    // slack either way still lands in the same slot. Well clear of both blocks,
    // which sit inside the column's top tenth.
    await col.click({ position: { x: box.width / 2, y: box.height * (10.25 / 24) } });

    await expect(newForm(page)).toBeVisible();
    await expect(newForm(page).getByLabel('Date', { exact: true })).toHaveValue('2024-01-29');
    await expect(newForm(page).getByLabel('Start', { exact: true })).toHaveValue('10:00');
    await expect(newForm(page).getByLabel('End', { exact: true })).toHaveValue('11:00');
  });

  /**
   * **The all-day draft stays visible too.** Releasing a sideways sweep used
   * to take its ribbon with it, so the span stopped being on screen at
   * exactly the moment the user was deciding about it (reported
   * 2026-08-31). It becomes the dashed not-yet-real bar instead — same
   * place, same days, joined across the columns rather than three chips.
   */
  test('a sideways sweep leaves its ribbon behind as the form’s draft', async ({ page }) => {
    await writable(page);
    const col = page.locator('.col').first();
    const box = (await col.boundingBox())!;
    const y = box.y + box.height * (10.25 / 24);
    await page.mouse.move(box.x + box.width / 2, y);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width / 2 + 2 * box.width, y, { steps: 8 });
    const ribbon = (await page.locator('.sweep').first().boundingBox())!;
    await page.mouse.up();

    await expect(newForm(page)).toBeVisible();
    await expect(newForm(page).getByLabel('All day')).toBeChecked();

    const draft = page.getByTestId('form-preview');
    await expect(draft).toHaveCount(3);
    const after = (await draft.first().boundingBox())!;
    expect(Math.round(after.y), 'stays where the hand drew it').toBe(Math.round(ribbon.y));

    // Joined, not overlapping: two translucent fills stacked at a join read
    // as a bright seam down the middle of what should be one bar.
    const overlap = await page.evaluate(() => {
      const e = [...document.querySelectorAll('[data-testid="form-preview"]')];
      const a = e[0].getBoundingClientRect(), b = e[1].getBoundingClientRect();
      return +(a.right - b.left).toFixed(2);
    });
    expect(overlap).toBe(0);
  });

  test('the open form draws its event on the grid, live', async ({ page }) => {
    // A click opens the form on 10:00–11:00 — and the grid must show that
    // block already, not after Save: the whole point is watching the event
    // land while its times are still being typed (2026-08-20, by request).
    await writable(page);
    const col = page.locator('.col').first();
    const box = (await col.boundingBox())!;
    await col.click({ position: { x: box.width / 2, y: box.height * (10.25 / 24) } });
    await expect(newForm(page)).toBeVisible();

    const ghost = page.getByTestId('form-preview');
    await expect(ghost).toBeVisible();
    const before = (await ghost.boundingBox())!;

    // Stretch the end to 12:30: the ghost must follow the keystrokes. Two
    // and a half times taller, within rendering slack — the premise (an hour
    // → 2h30) is in the same fields the click spec above pins.
    await newForm(page).getByLabel('End', { exact: true }).fill('12:30');
    await expect
      .poll(async () => (await ghost.boundingBox())!.height / before.height)
      .toBeGreaterThan(2.2);

    // Cancel takes the draft with it — a ghost that outlives its form is a
    // phantom meeting.
    await page.keyboard.press('Escape');
    await expect(ghost).toHaveCount(0);
  });

  test('Ctrl+C on an event, Ctrl+V opens the form pre-filled with it', async ({ page }) => {
    // The whole chain through App, not the halves the component specs pin:
    // the popover's chord fills a buffer that outlives the popover, and the
    // paste opens a *create* on it — a draft to fine-tune, never a write.
    await writable(page);
    await block(page, 'Standup').click();
    await expect(page.getByRole('dialog', { name: 'Standup' })).toBeVisible();
    await page.keyboard.press('Control+c');
    // The card is out of the way for the paste, with no Escape needed.
    await expect(page.locator('.pop')).toHaveCount(0);
    await expect(page.locator('.toast')).toContainText('Event copied, Ctrl+V to paste');

    // The paste lands on the day under the mouse (2026-08-20, by request) —
    // point at Thursday's column, a different day from both the copied
    // block's Monday and the DTSTART, so a paste that ignored the pointer
    // cannot pass by luck.
    // A fixed on-screen y rather than the column's own centre: the column is
    // the full 24 hours and scrolls, so its box centre can sit below the
    // viewport — where a real mouse can never be, and where
    // `elementFromPoint` sees nothing.
    const thu = page.locator('.col').nth(3);
    const box = (await thu.boundingBox())!;
    await page.mouse.move(box.x + box.width / 2, 400);
    await page.keyboard.press('Control+v');
    await expect(newForm(page)).toBeVisible();
    await expect(newForm(page).getByLabel('Title', { exact: true })).toHaveValue('Standup');
    await expect(newForm(page).getByLabel('Date', { exact: true })).toHaveValue('2024-02-01');
    // The copied time window, on the pointed day.
    await expect(newForm(page).getByLabel('Start', { exact: true })).toHaveValue('09:00');
    // A draft like any other: the live ghost draws it, and Escape takes it
    // away having created nothing.
    await expect(page.getByTestId('form-preview')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(newForm(page)).toHaveCount(0);
  });

  test('a paste with the mouse over no day falls back to the n answer', async ({ page }) => {
    // Parked over the app header, the hit-test finds nothing — the chord must
    // still work, and land where `n` would.
    await writable(page);
    await block(page, 'Standup').click();
    await page.keyboard.press('Control+c');
    await page.keyboard.press('Escape');

    await page.keyboard.press('n');
    const nDate = await newForm(page).getByLabel('Date', { exact: true }).inputValue();
    await page.keyboard.press('Escape');
    await expect(newForm(page)).toHaveCount(0);

    await page.mouse.move(5, 5);
    await page.keyboard.press('Control+v');
    await expect(newForm(page)).toBeVisible();
    await expect(newForm(page).getByLabel('Title', { exact: true })).toHaveValue('Standup');
    await expect(newForm(page).getByLabel('Date', { exact: true })).toHaveValue(nDate);
    await page.keyboard.press('Escape');
  });

  test('a pasted event is created with the copied invitees', async ({ page }) => {
    // The boundary that matters, same as the notify pair above: the pasted
    // form *showing* the guest list is one thing, the list reaching
    // `create_event` is another — and the unchanged-means-absent diff read a
    // pre-filled list as nothing to say, so pasted events arrived guestless
    // (2026-08-20, reported the day paste shipped).
    await writable(page);
    await block(page, 'Client call').click();
    await expect(page.getByRole('dialog', { name: 'Client call' })).toBeVisible();
    await page.keyboard.press('Control+c');
    await page.keyboard.press('Escape');

    await page.keyboard.press('Control+v');
    await expect(newForm(page)).toBeVisible();
    await newForm(page).getByRole('button', { name: 'Create', exact: true }).click();
    // Guests on board means Create asks who to tell, same as a typed list.
    await page.getByRole('button', { name: 'Create without notifying', exact: true }).click();
    await expect(newForm(page)).toHaveCount(0);

    const [args] = await callsTo(page, 'create_event');
    // Ana alone: `me@x.com` is the copier's own row (`is_self` on the
    // source), and the copier is the new event's organizer, not its guest —
    // sending it invited the user to their own copy.
    // Her name rides along with her address (#114): inert on Google, where a
    // person's display name is echoed back rather than sent, and the `CN` a
    // pasted CalDAV event should keep.
    expect(args.fields.guests).toEqual([
      { email: 'ana@x.com', optional: false, displayName: 'Ana' },
    ]);
  });

  test('Ctrl+V with nothing copied is not a key omacal answers to', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('Control+v');
    await expect(newForm(page)).toHaveCount(0);
  });

  /**
   * Task 6, at the top of the stack: **sweeping empty grid opens the form on
   * the span that was swept**, rather than creating anything silently.
   *
   * Here rather than only in `WeekGrid`'s own specs for the reason the two
   * Month/Big Year specs below give: a callback prop asserted at the component
   * proves the grid hands a span up, and says nothing about whether `App` does
   * anything with it. `oncreate={() => {}}` left the suite green once already.
   *
   * The end is the half of it that can regress on its own — the start reaches
   * the form through the same argument a click has always used, so a build that
   * dropped the span entirely would still open on 10:00 and only the **End**
   * field would disagree.
   */
  test('sweeping empty grid space opens the form on the swept span', async ({ page }) => {
    await writable(page);
    const col = page.locator('.col').first();
    await expect(col).toHaveAttribute('data-start-ms', String(APP_MON));
    // Scrolled so both ends of the sweep are on screen; the pane is ~590px of
    // a 1680px column, and it opens part-way down.
    await page.locator('[data-testid="week-body"]').evaluate((el) => {
      el.scrollTop = Math.max(0, (10.5 / 24) * el.scrollHeight - el.clientHeight / 2);
    });
    const box = (await col.boundingBox())!;
    const x = box.x + box.width / 2;
    const y = (hour: number) => box.y + (box.height * hour) / 24;

    await page.mouse.move(x, y(10));
    await page.mouse.down();
    await page.mouse.move(x, y(11), { steps: 6 });
    await page.mouse.up();

    await expect(newForm(page)).toBeVisible();
    await expect(newForm(page).getByLabel('Date', { exact: true })).toHaveValue('2024-01-29');
    await expect(newForm(page).getByLabel('Start', { exact: true })).toHaveValue('10:00');
    await expect(newForm(page).getByLabel('End', { exact: true })).toHaveValue('11:00');
  });

  /**
   * Right-click is the other spelling of "new event here" — the gesture
   * every desktop calendar answers. Same column, same slot arithmetic as the
   * left-click spec above; only the button differs.
   */
  test('right-clicking empty grid space opens the form at that time', async ({ page }) => {
    await writable(page);
    const col = page.locator('.col').first();
    await page.locator('[data-testid="week-body"]').evaluate((el) => {
      el.scrollTop = Math.max(0, (10.5 / 24) * el.scrollHeight - el.clientHeight / 2);
    });
    const box = (await col.boundingBox())!;
    await page.mouse.click(box.x + box.width / 2, box.y + (box.height * 10) / 24, { button: 'right' });

    await expect(newForm(page)).toBeVisible();
    await expect(newForm(page).getByLabel('Start', { exact: true })).toHaveValue('10:00');
  });

  /**
   * And the browser's own menu stays out of the app — except over text
   * fields, where right-click carries copy and paste. `dispatchEvent`
   * returns false when a handler called `preventDefault`, which is the
   * closest a DOM test can get to "no native menu appeared".
   */
  test('the webview context menu is suppressed, except in text fields', async ({ page }) => {
    await writable(page);
    const allowed = (selector: string) => page.evaluate((sel) => {
      const el = document.querySelector(sel)!;
      return el.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
    }, selector);

    expect(await allowed('.col'), 'the grid must not offer Reload and View Source').toBe(false);

    await page.keyboard.press('n');
    await expect(newForm(page)).toBeVisible();
    expect(await allowed('input.title'), 'a text field keeps its copy/paste menu').toBe(true);
  });

  /**
   * **A gesture cannot outlive the grid it was made in.**
   *
   * `WeekGrid` hangs its pointer handlers off `window` while a sweep or a drag
   * is in flight, because a pointer that leaves the column must still be
   * followed. Nothing removes them if the component goes away first — switching
   * view unmounts it — so the release lands in a closure belonging to a grid
   * that is no longer on screen, and asks `App` for a form on a span from it.
   *
   * Only reachable at this level: the component's own specs never unmount it.
   */
  test('a sweep abandoned by switching view opens no form', async ({ page }) => {
    await writable(page);
    const col = page.locator('.col').first();
    const box = (await col.boundingBox())!;
    const x = box.x + box.width / 2;

    await page.mouse.move(x, box.y + box.height * (10 / 24));
    await page.mouse.down();
    await page.mouse.move(x, box.y + box.height * (11 / 24), { steps: 6 });

    await page.keyboard.press('3'); // Month — this grid unmounts
    await expect(page.locator('.mcell').first()).toBeVisible();
    await page.mouse.up();

    await expect(newForm(page), 'a grid that is gone asks for nothing').toHaveCount(0);
  });

  /**
   * The same rule for the more expensive gesture, and the reason the one above
   * is worth fixing rather than tolerating: an abandoned *drag* does not open a
   * form, it **writes** — a request to Google from a grid the user left.
   *
   * The drag path has had this since Task 3. It is asserted here now because
   * the sweep was about to be a second copy of it.
   */
  test('a drag abandoned by switching view writes nothing', async ({ page }) => {
    await writable(page);
    const b = page.locator('.ev').filter({ hasText: 'Board prep' }).first();
    await b.scrollIntoViewIfNeeded();
    const box = (await b.boundingBox())!;
    const cx = box.x + box.width / 2;
    const cy = box.y + box.height / 2;

    await page.mouse.move(cx, cy);
    await page.mouse.down();
    await page.mouse.move(cx, cy + 60, { steps: 4 });

    await page.keyboard.press('3'); // Month — this grid unmounts
    await expect(page.locator('.mcell').first()).toBeVisible();
    await page.mouse.up();

    await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(0);
  });

  // Year and Big Year keep their own counters and never touch `anchorMs`, so
  // `n` there used to open a form in the year the user had navigated *away*
  // from. That matters more in Year than anywhere else: it is the one view
  // with no empty grid space to click, so `n` is its only way to create, and a
  // substitute that lands in the wrong year is not a substitute. One spec per
  // view, because the two read different counters.
  test('n follows the year on screen in Year view, not the anchor', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('4'); // Year, re-seeded from the anchor: 2024
    await expect(page.locator('.ygrid')).toHaveAttribute('data-year', '2024');
    await page.keyboard.press('l');
    await expect(page.locator('.ygrid')).toHaveAttribute('data-year', '2025');

    await page.keyboard.press('n');
    await expect(newForm(page)).toBeVisible();
    // The anchor's own month and day — 29 January — moved into the year on
    // screen, rather than 2024's.
    await expect(newForm(page).getByLabel('Date', { exact: true })).toHaveValue('2025-01-29');
  });

  test('n follows the year on screen in Big Year view too', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('5');
    await expect(page.locator('.ribbon')).toHaveAttribute('data-year', '2024');
    await page.keyboard.press('l'); // its own bound is the real current year and next
    await expect(page.locator('.ribbon')).toHaveAttribute('data-year', '2025');

    await page.keyboard.press('n');
    await expect(newForm(page)).toBeVisible();
    await expect(newForm(page).getByLabel('Date', { exact: true })).toHaveValue('2025-01-29');
  });

  // Four entry points were delivered; the two above witness Day/Week and the
  // keyboard. These two are Month and Big Year, whose `oncreate` reaches `App`
  // through components `WeekGrid`'s specs never touch — `oncreate={() => {}}`
  // on both left the suite green. Fix round 1's finding 4 was this exact shape
  // for `onopen`, one control earlier.
  test('clicking a Month cell opens the form on that day', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('3');
    // The grid's first cell, Mon 27 Jul 2026, which carries only its own
    // number — so the middle of it is genuinely empty space.
    await page.locator('.mcell').first().locator('.newhere').click();
    await expect(newForm(page)).toBeVisible();
    await expect(newForm(page).getByLabel('Date', { exact: true })).toHaveValue('2026-07-27');
  });

  test('clicking a Big Year day opens the form on that day', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('5');
    // The ribbon is anchored on the Monday on or before 1 Jan of the year on
    // screen. The clock is frozen in Jan 2024 and 1 Jan 2024 *is* a Monday, so
    // the anchor is that day itself and row 0 column 10 is Thu 11 Jan.
    // Off-centre because a ribbon day is ~45px by ~15px with its own number in
    // the middle.
    await page.locator('.rrow').first().locator('.rday .newhere').nth(10)
      .click({ position: { x: 3, y: 3 } });
    await expect(newForm(page)).toBeVisible();
    await expect(newForm(page).getByLabel('Date', { exact: true })).toHaveValue('2024-01-11');
  });

  test('a new event lands on a calendar the user can write to', async ({ page }) => {
    // The list leads with a `reader` (a subscribed holiday calendar, the
    // ordinary case) and then a `writer`, with the user's own primary last, so
    // this id rejects both `calendars[0]` and "the first writable one".
    await writable(page);
    await page.keyboard.press('n');
    await expect(newForm(page)).toBeVisible();
    await newForm(page).getByLabel('Title', { exact: true }).fill('Lunch');
    await newForm(page).getByRole('button', { name: 'Create' }).click();
    await expect(newForm(page)).toHaveCount(0);

    const [args] = await callsTo(page, 'create_event');
    expect(args.calendarId).toBe(APP_PRIMARY_CALENDAR_ID);
    expect(args.calendarId).not.toBe(APP_READER_CALENDAR_ID);
    expect(args.fields.summary).toBe('Lunch');
  });

  test('q quick-add previews one line and creates it directly', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('q');

    const quick = page.getByRole('dialog', { name: 'Quick add event' });
    await expect(quick).toBeVisible();
    const source = quick.getByLabel('Describe the event');
    await expect(source).toBeFocused();
    await source.fill('30 min at 2pm Meet with Tim invite tim@example.com +meet');

    // The interpretation is a read-only receipt, not a compact second form.
    await expect(quick.getByText('Meet with Tim', { exact: true })).toBeVisible();
    await expect(quick.getByText('Google Meet', { exact: true })).toBeVisible();
    await expect(quick.getByText(/tim@example\.com.*invitations will be emailed/)).toBeVisible();
    await expect(quick.locator('.interpretation input, .interpretation select, .interpretation textarea'))
      .toHaveCount(0);

    await quick.getByRole('button', { name: 'Create & send 1 invite' }).click();
    await expect(quick).toHaveCount(0);

    const [args] = await callsTo(page, 'create_event');
    expect(args.calendarId).toBe(APP_PRIMARY_CALENDAR_ID);
    expect(args.sendUpdates).toBe('all');
    expect(args.fields.summary).toBe('Meet with Tim');
    expect(args.fields.guests).toEqual([{ email: 'tim@example.com', optional: false }]);
    expect(args.fields.conference).toBe('googleMeet');
    expect(args.fields.when.endMs - args.fields.when.startMs).toBe(30 * 60_000);
    expect(new Date(args.fields.when.startMs).getUTCHours()).toBe(14);
  });

  /** A hint is drawn on its button, and the Create button is the accent's
   *  fill, which no theme chose its `--muted` against: Enter was under 1.4:1
   *  in every built-in theme and Space under 3.8:1 (reported 2026-12-16 on
   *  Omarchy's Nord: 1.19:1 and 2.98:1). Measured the way the screen
   *  composites it: the hint's ink through its own opacity, over the fills
   *  beneath it. Nord is not a built-in, so it is stated here as
   *  `theme::parse_colors` makes it from Omarchy's `colors.toml`. */
  test("quick-add's key hints read on their buttons in every theme", async ({ page }) => {
    await writable(page);
    await page.keyboard.press('q');
    const quick = page.getByRole('dialog', { name: 'Quick add event' });
    await quick.getByLabel('Describe the event').fill('Lunch tomorrow noon');
    // A disabled button fades everything on it, label and hint alike, which
    // is a different statement from the one made here.
    await expect(quick.getByRole('button', { name: 'Continue editing' })).toBeEnabled();
    await expect(quick.getByRole('button', { name: /^Create event/ })).toBeEnabled();

    const builtIn: { appearance: string; palette: Record<string, unknown> }[] =
      await page.evaluate(() => (window as any).__TAURI_INTERNALS__.invoke('appearance_previews'));
    const themes = [
      { appearance: 'nord', palette: { bg: '#2e3440', surface: '#353b47', text: '#d8dee9',
                                       muted: '#adb5c4', accent: '#81a1c1', is_dark: true } },
      ...builtIn,
    ];
    // A list that came back empty would pass the loop without looking.
    expect(themes.length).toBeGreaterThan(8);
    for (const { appearance, palette } of themes) {
      await page.evaluate((p) => window.__harness.emit('theme-changed', p), palette);
      const hints = await quick.locator('footer kbd').evaluateAll((els) => {
        // Bytes and an alpha, from either form an engine computes a colour
        // in: `rgb()`/`rgba()`, or `color(srgb r g b / a)` for a `color-mix`.
        const parse = (css: string) => {
          const n = (css.match(/[\d.]+/g) ?? []).map(Number);
          const scale = css.startsWith('color(') ? 255 : 1;
          return [n[0] * scale, n[1] * scale, n[2] * scale, n[3] ?? 1];
        };
        const over = (fg: number[], bg: number[]) =>
          [...[0, 1, 2].map((i) => fg[i] * fg[3] + bg[i] * (1 - fg[3])), 1];
        const lum = (c: number[]) => {
          const [r, g, b] = c.map((v) => { v /= 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; });
          return 0.2126 * r + 0.7152 * g + 0.0722 * b;
        };
        return els.map((el) => {
          const above: Element[] = [];
          for (let e = el.parentElement; e; e = e.parentElement) above.unshift(e);
          const ground = above.reduce(
            (g, e) => over(parse(getComputedStyle(e).backgroundColor), g), [0, 0, 0, 1]);
          const style = getComputedStyle(el);
          const ink = parse(style.color);
          ink[3] *= Number(style.opacity);
          const [hi, lo] = [lum(over(ink, ground)), lum(ground)].sort((x, y) => y - x);
          return { key: el.textContent, ratio: (hi + 0.05) / (lo + 0.05),
                   drawn: `${style.color} at ${style.opacity} on ${ground.slice(0, 3).map(Math.round)}` };
        });
      });
      expect(hints.map((h) => h.key), appearance).toEqual(['Space', 'Enter']);
      for (const h of hints) {
        expect(h.ratio, `${appearance}: ${h.key} is ${h.drawn}`).toBeGreaterThanOrEqual(4.5);
      }
    }
  });

  test('the header entry point opens quick-add too', async ({ page }) => {
    await writable(page);
    await page.getByRole('button', { name: 'Quick add event' }).click();
    await expect(page.getByRole('dialog', { name: 'Quick add event' })).toBeVisible();
  });

  test('Continue editing carries the interpretation into the full editor', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('q');
    const quick = page.getByRole('dialog', { name: 'Quick add event' });
    await quick.getByLabel('Describe the event').fill(
      'tomorrow 3p 45m Design review invite ana@example.com +meet',
    );
    await quick.getByRole('button', { name: 'Continue editing' }).click();

    const form = newForm(page);
    await expect(quick).toHaveCount(0);
    await expect(form).toBeVisible();
    await expect(form.getByLabel('Title', { exact: true })).toHaveValue('Design review');
    await expect(form.getByLabel('Add video call')).toHaveValue('googleMeet');
    await expect(form.locator('[data-guest="ana@example.com"]')).toBeVisible();
    await expect(form.getByText('A unique Google Meet link will be generated when you save.'))
      .toBeVisible();
  });

  test('Tab selects Continue editing: Space opens it, while Enter creates directly', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('q');
    let quick = page.getByRole('dialog', { name: 'Quick add event' });
    let source = quick.getByLabel('Describe the event');
    await source.fill('tomorrow 3p Design review');
    await source.press('Tab');
    await expect(quick.getByRole('button', { name: 'Continue editing' })).toBeFocused();
    await page.keyboard.press('Space');
    await expect(quick).toHaveCount(0);
    await expect(newForm(page)).toBeVisible();
    expect(await callsTo(page, 'create_event')).toEqual([]);

    await newForm(page).getByRole('button', { name: 'Cancel' }).click();
    await page.keyboard.press('q');
    quick = page.getByRole('dialog', { name: 'Quick add event' });
    source = quick.getByLabel('Describe the event');
    await source.fill('tomorrow 3p Send directly');
    await source.press('Tab');
    await expect(quick.getByRole('button', { name: 'Continue editing' })).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(quick).toHaveCount(0);
    await expect.poll(() => callsTo(page, 'create_event')).toHaveLength(1);
    expect((await callsTo(page, 'create_event'))[0].fields.summary).toBe('Send directly');
  });

  test('quick-add previews and creates a bounded weekly series', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('q');
    const quick = page.getByRole('dialog', { name: 'Quick add event' });
    const source = quick.getByLabel('Describe the event');
    await source.fill('MWF 9am Team sync until Sep 30');
    await expect(quick.getByText('Weekly · Mon, Wed, Fri', { exact: true })).toBeVisible();
    await expect(quick.getByText(/On Sep 30, 2024/)).toBeVisible();
    await source.press('Enter');
    const [args] = await callsTo(page, 'create_event');
    expect(args.fields.repeatEnd).toEqual({ kind: 'on', date: '2024-09-30' });
  });

  test('MWF quick-add previews and hands the same weekly pattern to creation', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('q');
    const quick = page.getByRole('dialog', { name: 'Quick add event' });
    await quick.getByLabel('Describe the event').fill('MWF at 9am Team sync');
    await expect(quick.getByText('Weekly · Mon, Wed, Fri', { exact: true })).toBeVisible();
    // The app fixture freezes time on Monday 29 Jan; Monday belongs to MWF,
    // so the first occurrence is today rather than needlessly skipping ahead.
    await expect(quick.getByText(/Mon, Jan 29, 2024.*09:00/)).toBeVisible();

    await quick.getByRole('button', { name: 'Continue editing' }).click();
    const form = newForm(page);
    const repeatOn = form.getByRole('group', { name: 'Repeat on' });
    for (const name of ['Monday', 'Wednesday', 'Friday']) {
      await expect(repeatOn.getByRole('button', { name })).toHaveAttribute('aria-pressed', 'true');
    }
    await expect(repeatOn.getByRole('button', { name: 'Tuesday' }))
      .toHaveAttribute('aria-pressed', 'false');

    await form.getByRole('button', { name: 'Create' }).click();
    const [args] = await callsTo(page, 'create_event');
    expect(args.fields.repeat).toBe('weekly');
    expect(args.fields.weeklyDays).toEqual(['MO', 'WE', 'FR']);
  });

  /** The empty panel opens with both its buttons disabled, and a button faded
   *  as a whole takes its label and its fill towards each other: Create was
   *  2.43:1 on Omarchy's Nord and 1.84:1 at the lowest (reported 2026-12-23).
   *  So the label and its hint keep 3:1 over what is painted under them, any
   *  fading by the button or the panel included, and what says the button is
   *  not ready is the accent's fill, there only once it can be pressed. */
  test("quick-add's buttons can be read before they can be pressed, in every theme", async ({ page }) => {
    await writable(page);
    await page.keyboard.press('q');
    const quick = page.getByRole('dialog', { name: 'Quick add event' });
    const create = quick.getByRole('button', { name: /^Create event/ });
    await expect(create).toBeDisabled();
    await expect(quick.getByRole('button', { name: /^Continue editing/ })).toBeDisabled();

    const builtIn: { appearance: string; palette: Record<string, unknown> }[] =
      await page.evaluate(() => (window as any).__TAURI_INTERNALS__.invoke('appearance_previews'));
    const themes = [
      { appearance: 'nord', palette: { bg: '#2e3440', surface: '#353b47', text: '#d8dee9',
                                       muted: '#adb5c4', accent: '#81a1c1', is_dark: true } },
      ...builtIn,
    ];
    expect(themes.length).toBeGreaterThan(8);
    for (const { appearance, palette } of themes) {
      await page.evaluate((p) => window.__harness.emit('theme-changed', p), palette);
      const inks = await quick.locator('footer button:disabled, footer button:disabled kbd').evaluateAll((els) => {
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
          // An element's opacity fades its fill, its children and its text as
          // one, so each is painted with everything in it, and then faded.
          const paint = (i: number, under: number[], ink: boolean): number[] => {
            if (i === chain.length) return under;
            const style = getComputedStyle(chain[i]);
            const fill = parse(style.backgroundColor);
            let c = paint(i + 1, mix(fill, under, fill[3]), ink);
            if (ink && i === chain.length - 1) { const t = parse(style.color); c = mix(t, c, t[3]); }
            return mix(c, under, Number(style.opacity));
          };
          const [hi, lo] = [true, false].map((ink) => lum(paint(0, [0, 0, 0], ink))).sort((x, y) => y - x);
          return { what: el.textContent, ratio: (hi + 0.05) / (lo + 0.05) };
        });
      });
      expect(inks, appearance).toHaveLength(4);
      for (const { what, ratio } of inks) expect(ratio, `${appearance}: ${what}`).toBeGreaterThanOrEqual(3);
    }

    const fill = () => create.evaluate((el) => getComputedStyle(el).backgroundColor);
    expect(await fill()).toBe('rgba(0, 0, 0, 0)');
    await quick.getByLabel('Describe the event').fill('Lunch tomorrow noon');
    await expect(create).toBeEnabled();
    expect(await fill()).not.toBe('rgba(0, 0, 0, 0)');
  });

  /** Quick add's type, and the weekday row it hands the form to, as their
   *  rules set it. Six of those rules were written `font: <size>/<line-height>
   *  inherit`, which no engine accepts (`inherit` is a whole value, never a
   *  family), so each was dropped and its element fell back to whatever the
   *  engine gives it: a control's own font and size for the field and the
   *  buttons, monospace for the hints, the inherited size for the matched
   *  chips. So every one is asked for the app's family and for the size,
   *  weight and line height its rule names. The chips are why the size is
   *  asked as well as the family: a `b` inherits the family either way. */
  test("quick-add and the weekday row take the app's font at the sizes their rules set", async ({ page }) => {
    await writable(page);
    await page.keyboard.press('q');
    const quick = page.getByRole('dialog', { name: 'Quick add event' });
    const field = quick.getByLabel('Describe the event');
    const family = await page.evaluate(() => getComputedStyle(document.body).fontFamily);
    const typeOf = async (what: string, el: import('@playwright/test').Locator,
                          size: number, weight: string, line: number) => {
      const got = await el.evaluate((node) => {
        const s = getComputedStyle(node);
        return { family: s.fontFamily, size: parseFloat(s.fontSize), weight: s.fontWeight,
                 line: parseFloat(s.lineHeight) };
      });
      expect(got.family, `${what}: the app's family`).toBe(family);
      expect(got.size, `${what}: its size`).toBe(size);
      expect(got.weight, `${what}: its weight`).toBe(weight);
      expect(got.line, `${what}: its line height`).toBeCloseTo(size * line, 1);
    };

    // Empty, the panel offers examples; the footer's hints sit in its buttons.
    await typeOf('the header hint', quick.locator('header kbd'), 11, '400', 1.3);
    await typeOf('the field', field, 18, '500', 1.45);
    await typeOf('an example', quick.locator('.examples button').first(), 13, '400', 1.35);
    await typeOf('a footer button', quick.getByRole('button', { name: /^Continue editing/ }), 13, '400', 1.2);
    await typeOf('a footer hint', quick.locator('footer kbd').first(), 10, '400', 1.3);

    await field.fill('MWF at 9am Team sync');
    await typeOf('a matched chip', quick.locator('.matched b').first(), 11, '500', 1.35);

    await quick.getByRole('button', { name: /^Continue editing/ }).click();
    const days = newForm(page).getByRole('group', { name: 'Repeat on' });
    await typeOf('a weekday', days.getByRole('button', { name: 'Monday' }), 11, '600', 1);
  });

  /** Nothing in quick add is set under 10px, in any state it draws: empty
   *  (the examples and the syntax line), filled (the chips, the preview's
   *  labels and values, a warning), and refusing (an error). The panel was
   *  first drawn at 8.5px to 11.5px around its field, which read small once
   *  its fonts took effect (2026-12-19). Every element with text of its own is
   *  measured, so a rule added later is held to the same floor. */
  test('nothing in quick add is set under 10px, empty, filled or refusing', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('q');
    const quick = page.getByRole('dialog', { name: 'Quick add event' });
    const field = quick.getByLabel('Describe the event');
    const smallest = () => quick.evaluate((panel) => {
      let least = { size: Infinity, what: '' };
      for (const el of panel.querySelectorAll('*')) {
        const own = [...el.childNodes].some((n) => n.nodeType === Node.TEXT_NODE && n.textContent!.trim());
        const size = parseFloat(getComputedStyle(el).fontSize);
        if (own && size < least.size) least = { size, what: `${el.tagName.toLowerCase()} “${el.textContent!.trim().slice(0, 24)}”` };
      }
      return least;
    });
    const states: [string, string, import('@playwright/test').Locator][] = [
      ['empty', '', quick.locator('.examples p')],
      ['filled', 'at 2 Call Tim invite tim@example.com', quick.locator('.warning')],
      ['refusing', '2p 3p Call', quick.locator('.error')],
    ];
    for (const [state, line, shown] of states) {
      await field.fill(line);
      // The state's own element is there, so its type is among what is measured.
      await expect(shown, state).toBeVisible();
      const least = await smallest();
      expect(least.size, `${state}: ${least.what}`).toBeGreaterThanOrEqual(10);
    }
  });

  test('Make it a zoom continues into the Zoom hook and saves a pasted link', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('q');
    const quick = page.getByRole('dialog', { name: 'Quick add event' });
    await quick.getByLabel('Describe the event').fill('tomorrow 3p 45m Design review make it a zoom');

    // This fixture has no connected Zoom account, so direct creation is
    // blocked until the user connects or supplies a real link; the requested
    // provider still rides into the ordinary editor rather than being lost.
    await expect(quick.getByRole('button', { name: 'Create event' })).toBeDisabled();
    await expect(quick.getByText(
      'Connect Zoom in Settings → Accounts, or paste an existing Zoom meeting link.',
    ))
      .toBeVisible();
    await quick.getByRole('button', { name: 'Continue editing' }).click();

    const form = newForm(page);
    const video = form.getByLabel('Add video call');
    await expect(video).toHaveValue('zoom');
    await expect(video.locator('option')).toHaveText([
      'Add Video Call', 'Google Meet', 'Zoom',
    ]);
    const zoom = form.getByLabel('Zoom meeting link');
    await zoom.fill('https://us02web.zoom.us/j/987654321');
    await form.getByRole('button', { name: 'Create', exact: true }).click();

    const [args] = await callsTo(page, 'create_event');
    expect(args.fields.summary).toBe('Design review');
    expect(args.fields.location).toBe('Zoom: https://us02web.zoom.us/j/987654321');
    expect(args.fields.conference).toBeUndefined();
  });

  test('Add Video Call generates Meet from an ordinary new event', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('n');
    const form = newForm(page);
    await form.getByLabel('Title', { exact: true }).fill('Planning');
    await form.getByLabel('Add video call').selectOption('googleMeet');
    await form.getByRole('button', { name: 'Create', exact: true }).click();

    const [args] = await callsTo(page, 'create_event');
    expect(args.fields.conference).toBe('googleMeet');
  });

  /**
   * **A create can invite people, and only a deliberate answer mails them.**
   *
   * Asserted here rather than in the component specs because this is the
   * boundary that matters: what the form hands up is one thing, what reaches
   * `create_event` is another, and only the second can email anybody. (The
   * other boundary — what reaches Google — is
   * `events::tests::a_create_sends_the_send_updates_it_was_given`, on the wire
   * with wiremock.)
   *
   * Both answers, because `sendUpdates` wired to a constant passes either half
   * on its own — and `'none'` is the constant it was until this task.
   */
  for (const [button, expected] of [
    ['Create without notifying', 'none'],
    ['Create and notify guests', 'all'],
  ] as const) {
    test(`${button} reaches create_event as ${expected}`, async ({ page }) => {
      await writable(page);
      await page.keyboard.press('n');
      await expect(newForm(page)).toBeVisible();
      await newForm(page).getByLabel('Title', { exact: true }).fill('Design review');
      await newForm(page).getByLabel('Add guest').fill('ana@x.com');
      await newForm(page).getByRole('button', { name: 'Add', exact: true }).click();
      await newForm(page).getByRole('button', { name: 'Create', exact: true }).click();
      await page.getByRole('button', { name: button, exact: true }).click();
      await expect(newForm(page)).toHaveCount(0);

      const [args] = await callsTo(page, 'create_event');
      expect(args.sendUpdates).toBe(expected);
      expect(args.fields.guests).toEqual([{ email: 'ana@x.com', optional: false }]);
    });
  }

  /**
   * The duplicate-create guard, from the UI side. The backend's fixed
   * sentence (events.rs `CREATED_NOT_STORED`) means "Google succeeded, only
   * the local half failed" — the event exists and the guests are mailed —
   * so `App` must run its ordinary post-write sync (which fetches the event
   * like any other) rather than stopping the way it does for a real
   * failure. Stopping is what invites the user to create the event again.
   * Both halves asserted: the banner still says what happened, and
   * `sync_now` proves the heal ran.
   */
  test('a create that reached Google heals by syncing, not by retrying', async ({ page }) => {
    await writable(page);
    await page.evaluate(() => window.__harness.failNextCreate(
      'The event was created on Google, but OmaCal could not record it locally. ' +
      'The next sync will bring it in — do not create it again.'));

    await page.keyboard.press('n');
    await newForm(page).getByLabel('Title', { exact: true }).fill('Lunch');
    await newForm(page).getByRole('button', { name: 'Create', exact: true }).click();
    await expect(newForm(page)).toHaveCount(0);

    // The heal ran: one sync, and the reload it feeds ends with the banner
    // clear — the event on the grid IS the report, and a standing "do not
    // create it again" beside a visible event would only confuse. (A heal
    // that cannot reach Google is refreshAfterWrite's own catch, whose
    // message correctly says the change was made.)
    await expect.poll(() => page.evaluate(() =>
      window.__harness.calls.filter((c) => c.cmd === 'sync_now').length)).toBe(1);
    await expect(page.locator('.err')).toHaveCount(0);
    const creates = await page.evaluate(() =>
      window.__harness.calls.filter((c) => c.cmd === 'create_event').length);
    expect(creates, 'exactly one create — the guard exists so there is never a second').toBe(1);
  });

  /** And the boundary: an ordinary failed create still stops — no sync, no
   *  refetch — because retrying a create that never happened is safe and
   *  syncing would imply something was written. */
  test('a create Google refused stops without the heal', async ({ page }) => {
    await writable(page);
    await page.evaluate(() => window.__harness.failNextCreate('this calendar is not writable from OmaCal'));

    await page.keyboard.press('n');
    await newForm(page).getByLabel('Title', { exact: true }).fill('Lunch');
    await newForm(page).getByRole('button', { name: 'Create', exact: true }).click();

    await expect(page.locator('.err')).toContainText('not writable');
    const synced = await page.evaluate(() =>
      window.__harness.calls.filter((c) => c.cmd === 'sync_now').length);
    expect(synced, 'nothing was created, so nothing may sync as if it was').toBe(0);
  });

  test('saving the Zoom choice carries its API-create instruction to the event command', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('n');
    await newForm(page).getByLabel('Title', { exact: true }).fill('Zoom planning');
    await newForm(page).getByLabel('Add video call').selectOption('zoom');
    await newForm(page).getByRole('button', { name: 'Create', exact: true }).click();
    await expect(newForm(page)).toHaveCount(0);

    const [args] = await callsTo(page, 'create_event');
    expect(args.fields.conference).toBe('zoom');
    expect(args.fields.location).toBeNull();
  });

  /**
   * The whole chain of the default-calendar setting, in one pass: chosen in
   * Settings, told to `App` through `onsettingschange`, honoured by the next
   * `n` — **without a restart**. The propagation is the part worth the test:
   * `App` reads settings once at startup, and with the callback dropped this
   * still saves correctly and lands every create on the old default until
   * the app is relaunched.
   */
  test('a default chosen in Settings is where n lands next', async ({ page }) => {
    await writable(page);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.locator('#default-cal').selectOption({ label: 'Team' });
    await page.keyboard.press('Escape');
    await expect(modal).toHaveCount(0);

    await page.keyboard.press('n');
    await expect(newForm(page)).toBeVisible();
    await newForm(page).getByRole('button', { name: 'Calendar' }).click();
    await expect(newForm(page).getByRole('option', { name: 'Team' }))
      .toHaveAttribute('aria-selected', 'true');
  });

  test('a default meeting duration chosen in Settings is used by n immediately', async ({ page }) => {
    await writable(page);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('spinbutton', { name: 'Default meeting duration' }).fill('45');
    await modal.getByRole('button', { name: 'Save default meeting duration' }).click();
    await page.keyboard.press('Escape');

    await page.keyboard.press('n');
    await newForm(page).getByLabel('Title', { exact: true }).fill('Short review');
    await newForm(page).getByRole('button', { name: 'Create', exact: true }).click();

    const [args] = await callsTo(page, 'create_event');
    expect(args.fields.when.kind).toBe('timed');
    expect(args.fields.when.endMs - args.fields.when.startMs).toBe(45 * 60_000);
  });

  /**
   * The default-view row itself: its five options match the switcher's own
   * slots, so a choice cannot silently describe a view that isn't one of
   * the five, the choice reaches the command, and it defaults to Week — the
   * view every install already opened on before this setting existed.
   */
  test('the default view can be chosen, and still defaults to Week', async ({ page }) => {
    await writable(page);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    const select = modal.locator('#default-view');
    await expect(select).toHaveValue('week');
    await expect(select.locator('option')).toHaveText([
      'Day', 'Week', 'Month', 'Year', 'Big Year', 'Last view',
    ]);

    await select.selectOption('month');
    const [value] = await settingValues(page, 'defaultView');
    expect(value).toBe('month');

    // Reopened, the select shows what was stored rather than its own default.
    await page.keyboard.press('Escape');
    await expect(modal).toHaveCount(0);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    await expect(modal.locator('#default-view')).toHaveValue('month');
  });

  /**
   * `defaultCalendarId`'s own test pins the shape this one repeats: chosen
   * in Settings and stored **without a restart**, but a *default*, not a
   * live jump — the calendar behind the modal keeps showing whatever the
   * user actually navigated to, exactly as a chosen default calendar waits
   * for the next `n` rather than repainting the header. Only a fresh launch
   * — proxied here by a reload, the same stand-in
   * `the chosen first day survives a reload` uses — picks the new default up.
   */
  test('a default view chosen in Settings is what a reload opens on, not this session', async ({ page }) => {
    await writable(page);
    await expect(page.locator('.vswitch button.active')).toHaveText('Week');

    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    await modal.locator('#default-view').selectOption('month');
    await page.keyboard.press('Escape');
    await expect(modal).toHaveCount(0);

    // Unchanged this session: a default for next time, not a live jump.
    await expect(page.locator('.vswitch button.active')).toHaveText('Week');

    await page.reload();
    await expect(page.locator('.vswitch button.active')).toHaveText('Month');
  });

  /** A launch fetches the view it will show, once. The app used to start on
   *  Week, fetch that week, and then switch to the stored default when the
   *  settings arrived: a flash of the wrong view, and a fetch thrown away.
   *  The first fetch now waits for the settings. */
  test('a launch on a stored Month view fetches no week first', async ({ page }) => {
    await writable(page);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    await modal.locator('#default-view').selectOption('month');
    await page.keyboard.press('Escape');

    await page.reload();
    await expect(page.locator('.vswitch button.active')).toHaveText('Month');
    await expect.poll(() => callsTo(page, 'get_month').then((c) => c.length)).toBeGreaterThan(0);
    expect(await callsTo(page, 'get_week'), 'no week fetched on the way to Month').toHaveLength(0);
  });

  /**
   * `tray::open_plain`'s reason: closing the window only hides it, and
   * hiding never remounts `App`, so nothing re-read `defaultView` on the way
   * back — reported after the setting shipped, working on a full restart but
   * never on the ordinary close-to-tray-then-reopen cycle.
   */
  test('reopening OmaCal (tray menu, bare CLI relaunch) applies the default view', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('3'); // Month — away from the stored default
    await expect(page.locator('.vswitch button.active')).toHaveText('Month');

    await page.evaluate(() => window.__harness.emit('app-opened', null));
    await expect(page.locator('.vswitch button.active')).toHaveText('Week');
  });

  /**
   * The boundary `app-opened` deliberately does not cross: a dated launch or
   * a clicked reminder already name a destination (`open-date`/`open-event`,
   * spec comment in `App.svelte`), and the view on screen is not that
   * destination's decision to make — only a *plain* reopen, with none of its
   * own, defers to the stored default.
   */
  test('a dated reopen leaves the view alone, unlike a plain one', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('3'); // Month
    await expect(page.locator('.vswitch button.active')).toHaveText('Month');

    await page.evaluate(() => window.__harness.emit('open-date', '2024-03-14'));
    await expect(page.locator('.vswitch button.active')).toHaveText('Month');
  });

  /**
   * The sixth row on the same one-question control `saveWeekView` already
   * uses for Week view: "Last view" is `defaultViewFollowsLast` turned on,
   * every other row is a fixed `defaultView` — and picking one of those
   * turns the flag back off atomically, the same round trip
   * `choosing Sunday rotates the Month header immediately`'s neighbours pin
   * for `weekStartsToday`.
   */
  test('choosing Last view, then a fixed view again, moves the flag both ways', async ({ page }) => {
    await writable(page);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    const select = modal.locator('#default-view');

    await select.selectOption('last');
    const [follows] = await settingValues(page, 'defaultViewFollowsLast');
    expect(follows).toBe(true);

    await select.selectOption('day');
    const [view] = await settingValues(page, 'defaultView');
    expect(view).toBe('day');

    // Reopened, the select reports the fixed choice, not "Last view" —
    // the same atomic clear `Setting::DefaultView` makes on the backend.
    await page.keyboard.press('Escape');
    await expect(modal).toHaveCount(0);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    await expect(modal.locator('#default-view')).toHaveValue('day');
  });

  /**
   * The point of the setting, end to end: with "Last view" chosen, wherever
   * the switcher was last left is where a reload — a fresh launch's own
   * stand-in, `the chosen first day survives a reload`'s reason — opens.
   * `pick` records the view on every switch (`lastView`), regardless of
   * whether this mode is even on, precisely so turning it on has a real
   * memory to open on rather than a blank one.
   */
  test('Last view reopens wherever the switcher was left, across a reload', async ({ page }) => {
    await writable(page);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    await modal.locator('#default-view').selectOption('last');
    await page.keyboard.press('Escape');
    await expect(modal).toHaveCount(0);

    await page.keyboard.press('4'); // Year
    await expect(page.locator('.vswitch button.active')).toHaveText('Year');

    await page.reload();
    await expect(page.locator('.vswitch button.active')).toHaveText('Year');
  });

  /**
   * `reopening OmaCal (tray menu, bare CLI relaunch) applies the default
   * view`'s own scenario, under "Last view" instead of a fixed default: the
   * `app-opened` signal still applies whatever `App` currently holds as the
   * effective default, which under this mode is `lastView`, not `defaultView`.
   */
  test('reopening under Last view lands back on the view last picked, not the fixed default', async ({ page }) => {
    await writable(page);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    await modal.locator('#default-view').selectOption('last');
    await page.keyboard.press('Escape');
    await expect(modal).toHaveCount(0);

    await page.keyboard.press('3'); // Month
    await page.keyboard.press('1'); // Day — the most recent pick
    await expect(page.locator('.vswitch button.active')).toHaveText('Day');

    await page.evaluate(() => window.__harness.emit('app-opened', null));
    await expect(page.locator('.vswitch button.active')).toHaveText('Day');
  });

  /**
   * A draft can be placed by hand, the way a saved event can (2026-09-02, by
   * request: "when I create a new meeting I want to be able to move it
   * visually also").
   *
   * Driven through `App` rather than `WeekGrid` alone, because the loop is
   * the point: the grid reports the gesture, the *form* owns the times, and
   * the ghost only follows because the new value comes back out again. A
   * spec against the grid by itself could pass with the form untouched,
   * which is precisely the bug worth catching — a draft that appears to move
   * and saves its old time.
   */
  test('a new event’s draft can be dragged on the grid, and the form follows', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('n');
    const form = newForm(page);
    await expect(form).toBeVisible();
    const startField = form.getByLabel('Start', { exact: true });
    const endField = form.getByLabel('End', { exact: true });
    const before = {
      start: await startField.inputValue(),
      end: await endField.inputValue(),
    };

    const ghost = page.locator('[data-testid="form-preview"]').first();
    await expect(ghost).toBeVisible();
    const box = (await ghost.boundingBox())!;
    // A column is 24 hours over its height, so an hour is height/24. Two
    // slots down — far enough to pass the 4px threshold and to land on a
    // different quarter hour whatever the rounding.
    const col = (await page.locator('.col').first().boundingBox())!;
    const hourPx = col.height / 24;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2 + hourPx, { steps: 6 });
    await page.mouse.up();

    // The form's own fields moved, which is the fact that survives to a save.
    await expect
      .poll(async () => await startField.inputValue(), { timeout: 3000 })
      .not.toBe(before.start);
    const after = {
      start: await startField.inputValue(),
      end: await endField.inputValue(),
    };
    expect(after.end).not.toBe(before.end);
    // A move, not a resize: the draft kept its length.
    const mins = (hhmm: string) => {
      const [h, m] = hhmm.split(':').map(Number);
      return h * 60 + m;
    };
    expect(mins(after.end) - mins(after.start)).toBe(mins(before.end) - mins(before.start));
    expect(mins(after.start)).toBeGreaterThan(mins(before.start));
  });

  /** #131: the draft's edges resize it, and now say so. `EventBlock`'s grips
   *  (#77) do this for saved events; the draft had the cursor on a
   *  pseudo-element, which is not what the pointer lands on, so the hand
   *  stayed `grab` over an edge that would resize. */
  test('the draft’s edges show the resize cursor, and its middle the move cursor', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('n');
    await expect(newForm(page)).toBeVisible();
    const ghost = page.locator('[data-testid="form-preview"]').first();
    await expect(ghost).toBeVisible();
    const box = (await ghost.boundingBox())!;
    const at = (dy: number) => page.evaluate(({ px, py }) => {
      const el = document.elementFromPoint(px, py) as HTMLElement | null;
      return el ? getComputedStyle(el).cursor : null;
    }, { px: box.x + box.width / 2, py: box.y + dy });

    expect(await at(2)).toBe('ns-resize');
    expect(await at(Math.round(box.height) - 2)).toBe('ns-resize');
    expect(await at(Math.round(box.height / 2))).toBe('grab');
    // And the grips are the whole of it: nothing else in the ghost claims a
    // resize cursor, so a press in the middle is still a move.
    expect(await ghost.locator('.grip').count()).toBe(2);
  });

  test('dragging the draft’s bottom edge extends it without moving its start', async ({ page }) => {
    // The other half of the gesture, and the one a move-only implementation
    // would silently fail: `edgeAt` decides which this is from where inside
    // the ghost the press landed.
    await writable(page);
    await page.keyboard.press('n');
    const form = newForm(page);
    const startField = form.getByLabel('Start', { exact: true });
    const endField = form.getByLabel('End', { exact: true });
    const before = {
      start: await startField.inputValue(),
      end: await endField.inputValue(),
    };

    const ghost = page.locator('[data-testid="form-preview"]').first();
    const box = (await ghost.boundingBox())!;
    const col = (await page.locator('.col').first().boundingBox())!;
    const hourPx = col.height / 24;
    // Inside the bottom resize band, not the middle.
    await page.mouse.move(box.x + box.width / 2, box.y + box.height - 2);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height - 2 + hourPx, { steps: 6 });
    await page.mouse.up();

    await expect
      .poll(async () => await endField.inputValue(), { timeout: 3000 })
      .not.toBe(before.end);
    expect(await startField.inputValue()).toBe(before.start);
  });

  test('the dragged draft is what the create actually writes', async ({ page }) => {
    // The whole point of the loop. A ghost that moves on screen and a form
    // that saves its original time would look right and be wrong, and only a
    // spec that reads the *request* can tell those apart.
    await writable(page);
    await page.keyboard.press('n');
    const form = newForm(page);
    const startField = form.getByLabel('Start', { exact: true });
    const before = await startField.inputValue();

    const ghost = page.locator('[data-testid="form-preview"]').first();
    const box = (await ghost.boundingBox())!;
    const col = (await page.locator('.col').first().boundingBox())!;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    await page.mouse.move(
      box.x + box.width / 2, box.y + box.height / 2 + col.height / 24, { steps: 6 },
    );
    await page.mouse.up();
    await expect.poll(async () => await startField.inputValue()).not.toBe(before);
    const moved = await startField.inputValue();

    await form.getByLabel('Title', { exact: true }).fill('Dragged into place');
    await form.getByRole('button', { name: 'Create', exact: true }).click();

    const [args] = await callsTo(page, 'create_event');
    // Read back **in the page**, not in Node: the browser context runs an
    // emulated zone and the test process does not, so a clock string built
    // here would be comparing two different days' worth of hours.
    const hhmm = await page.evaluate((ms: number) => {
      const d = new Date(ms);
      const p = (n: number) => String(n).padStart(2, '0');
      return `${p(d.getHours())}:${p(d.getMinutes())}`;
    }, args.fields.when.startMs as number);
    expect(hhmm).toBe(moved);
  });

  test('the form still sits above its own draft where the two overlap', async ({ page }) => {
    // The ghost has to rise above the form's scrim to be grabbable at all,
    // which puts it one layer from the panel itself. If it ever wins that
    // comparison, the fields under it stop taking clicks — a worse bug than
    // the one being fixed, and invisible in a screenshot.
    await writable(page);
    await page.keyboard.press('n');
    const form = newForm(page);
    await expect(form).toBeVisible();
    const panel = (await form.boundingBox())!;
    const hit = await page.evaluate(({ x, y }) => {
      const el = document.elementFromPoint(x, y);
      return el?.closest('[data-testid="form-preview"]') ? 'ghost' : 'form';
    }, { x: panel.x + panel.width / 2, y: panel.y + 12 });
    expect(hit).toBe('form');
  });

  /**
   * Issue #30. omacal has no theme of its own — it wears Omarchy's — so on
   * any other desktop the dark fallback was the only answer the app had, for
   * good. The palette *application* is pinned by the `theme-changed` specs
   * above, in both directions; what this pins is that a user can ask for the
   * other one, and that asking for nothing still means what it always did.
   */
  test('the appearance can be chosen, and still defaults to the desktop', async ({ page }) => {
    await writable(page);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    const themes = modal.getByRole('radiogroup', { name: 'Theme' });
    // Off Omarchy the plain Light and Dark are retired: Daylight and Daylight
    // Dark do their job (`theme::Appearance::on_this_desktop`).
    await expect(themes.locator('.tname')).toHaveText([
      'Follow the desktop',
      'Tokyo Night', 'Catppuccin Mocha', 'Catppuccin Latte', 'Rosé Pine Dawn', 'Retro Bloom',
      'Daylight', 'Daylight Dark',
    ]);
    // The chosen card's tick is drawn, not named: the names are the labels.
    await expect(themes.getByRole('radio', { name: 'Follow the desktop', exact: true })).toHaveAttribute('aria-checked', 'true');

    await themes.getByRole('radio', { name: 'Daylight', exact: true }).click();
    await expect.poll(() => settingValues(page, 'appearance')).toEqual(['daylight']);

    // Reopened, the picker shows what was stored rather than its own default.
    await page.keyboard.press('Escape');
    await expect(modal).toHaveCount(0);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    await expect(modal.getByRole('radio', { name: 'Daylight', exact: true })).toHaveAttribute('aria-checked', 'true');
  });

  /** The named themes, for a desktop with no Omarchy theme to follow — macOS
   *  above all, where the choice was Light or a grey Dark. Each card is drawn
   *  in the palette choosing it paints; the choice is stored as Omarchy spells
   *  the theme, kept, and reachable from the keyboard as a radio group is. */
  /** On Omarchy the named themes are one `omarchy-theme-set` away, and a
   *  pinned one here would fight it: the picker offers the three it always did. */
  test('on Omarchy the picker offers following the theme, Light and Dark only', async ({ page }) => {
    await page.addInitScript(() => sessionStorage.setItem('omacal-stub-settings', JSON.stringify({ desktop: 'omarchy' })));
    await writable(page);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    await expect(modal.getByRole('radiogroup', { name: 'Theme' }).locator('.tname'))
      .toHaveText(['Follow the desktop', 'Light', 'Dark']);
  });

  test('a named theme is chosen by its card, stored as Omarchy spells it, and kept', async ({ page }) => {
    await writable(page);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    const dawn = modal.getByRole('radio', { name: 'Rosé Pine Dawn' });
    // Its miniature wears Dawn's own background, from the backend's palette.
    await expect(dawn.locator('.mini')).toHaveCSS('background-color', 'rgb(250, 244, 237)');
    await dawn.click();
    await expect.poll(() => settingValues(page, 'appearance')).toEqual(['rose-pine-dawn']);

    // Arrows move and choose, one card at a time.
    await expect(dawn).toBeFocused();
    await page.keyboard.press('ArrowLeft');
    await expect(modal.getByRole('radio', { name: 'Catppuccin Latte' })).toBeFocused();
    await expect.poll(() => settingValues(page, 'appearance')).toEqual(['rose-pine-dawn', 'catppuccin-latte']);

    await page.keyboard.press('Escape');
    await expect(modal).toHaveCount(0);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    await expect(modal.getByRole('radio', { name: 'Catppuccin Latte' })).toHaveAttribute('aria-checked', 'true');
  });

  /** "Follow the desktop" wears a light theme and a dark one, and which two
   *  is the user's choice, as a Mac app offers it. The two pickers show only
   *  while it is chosen; each offers the themes of its own side, sorted by
   *  the backend's palettes rather than a list of names here; each choice is
   *  stored, survives a detour through a pinned theme, and is kept. The
   *  pickers are the app's own (`ListPicker`), so their lists are drawn in
   *  the theme rather than by GTK. */
  test('following the desktop, a theme is chosen for light mode and for dark mode', async ({ page }) => {
    await writable(page);
    const open = async () => {
      await page.getByRole('button', { name: 'Menu' }).click();
      await page.getByRole('button', { name: 'Settings…' }).click();
      await modal.getByRole('tab', { name: 'Appearance' }).click();
    };
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await open();
    const light = modal.getByRole('combobox', { name: 'In light mode' });
    const dark = modal.getByRole('combobox', { name: 'In dark mode' });
    const list = (name: string) => page.getByRole('listbox', { name });
    // Nothing chosen is Daylight and Daylight Dark: what following the
    // desktop wore before there was a choice.
    await expect(light).toHaveText('Daylight');
    await expect(dark).toHaveText('Daylight Dark');
    // Never the plain Light and Dark, retired where these rows show; Retro
    // Bloom is dark.
    await light.click();
    await expect(list('In light mode').locator('.name')).toHaveText(['Catppuccin Latte', 'Rosé Pine Dawn', 'Daylight']);
    await expect(list('In light mode').getByRole('option', { name: 'Daylight', exact: true })).toHaveAttribute('aria-selected', 'true');
    // Escape closes only the list: the pane stays.
    await page.keyboard.press('Escape');
    await expect(page.getByRole('listbox')).toHaveCount(0);
    await expect(modal).toBeVisible();
    await dark.click();
    await expect(list('In dark mode').locator('.name')).toHaveText(['Tokyo Night', 'Catppuccin Mocha', 'Retro Bloom', 'Daylight Dark']);
    await page.keyboard.press('Escape');

    // The "Follow the desktop" card is drawn in what it resolves to, so a
    // new choice fetches the previews again.
    const previews = () => page.evaluate(() =>
      window.__harness.calls.filter((c: any) => c.cmd === 'appearance_previews').length);
    await expect.poll(previews).toBeGreaterThan(0);
    const before = await previews();
    await light.click();
    await list('In light mode').getByRole('option', { name: 'Rosé Pine Dawn', exact: true }).click();
    await expect.poll(() => settingValues(page, 'autoLightTheme')).toEqual(['rose-pine-dawn']);
    await expect(light).toHaveText('Rosé Pine Dawn');
    await expect.poll(previews).toBe(before + 1);
    await dark.click();
    await list('In dark mode').getByRole('option', { name: 'Tokyo Night', exact: true }).click();
    await expect.poll(() => settingValues(page, 'autoDarkTheme')).toEqual(['tokyo-night']);

    // A pinned theme has no sides, so the pickers go, and come back holding
    // what was chosen.
    const themes = modal.getByRole('radiogroup', { name: 'Theme' });
    await themes.getByRole('radio', { name: 'Daylight', exact: true }).click();
    await expect(light).toHaveCount(0);
    await expect(dark).toHaveCount(0);
    await themes.getByRole('radio', { name: 'Follow the desktop', exact: true }).click();
    await expect(light).toHaveText('Rosé Pine Dawn');
    await expect(dark).toHaveText('Tokyo Night');

    await page.keyboard.press('Escape');
    await expect(modal).toHaveCount(0);
    await open();
    await expect(light).toHaveText('Rosé Pine Dawn');
    await expect(dark).toHaveText('Tokyo Night');
  });

  /** The closed field shows the whole name of the theme it holds: the two
   *  Catppuccins differ only past the point an ellipsis would cut. Every
   *  name on each side is picked in turn, so the widest one is covered
   *  whichever it is in the engine's font. */
  test('each mode picker shows the whole name of the theme it holds', async ({ page }) => {
    await writable(page);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    for (const label of ['In light mode', 'In dark mode']) {
      const field = modal.getByRole('combobox', { name: label });
      const list = page.getByRole('listbox', { name: label });
      // Until the previews arrive a side lists only its current choice.
      await field.click();
      await expect.poll(() => list.getByRole('option').count()).toBeGreaterThan(1);
      const names = await list.locator('.name').allTextContents();
      await page.keyboard.press('Escape');
      for (const name of names) {
        if ((await field.textContent())?.trim() !== name) {
          await field.click();
          await list.getByRole('option', { name, exact: true }).click();
        }
        await expect(field).toHaveText(name);
        const cut = await field.locator('.name').evaluate((el) => el.scrollWidth > el.clientWidth);
        expect(cut, `${label}: "${name}" is cut short`).toBe(false);
      }
    }
  });

  /** On Omarchy, following the desktop wears the Omarchy theme, which is
   *  neither side of anything: there is no pair to choose. */
  test('on Omarchy there is no light or dark theme to choose', async ({ page }) => {
    await page.addInitScript(() => sessionStorage.setItem('omacal-stub-settings', JSON.stringify({ desktop: 'omarchy' })));
    await writable(page);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    // Settings have loaded and say Omarchy: until they do, Follow the
    // desktop is already checked and the rows are already absent, so the
    // assertions below would pass on a form that has not decided yet.
    await expect(modal.getByText('wears your Omarchy theme')).toBeVisible();
    await expect(modal.getByRole('radio', { name: 'Follow the desktop', exact: true })).toHaveAttribute('aria-checked', 'true');
    await expect(modal.getByRole('combobox', { name: /mode$/ })).toHaveCount(0);
  });

  /** The form offers each side only its own themes, so a refusal comes from
   *  a stale form. Played by previews that put Tokyo Night on the light side
   *  while the stub's backend still reads it as dark: the backend's sentence
   *  shows, and the field stays on what is stored rather than showing a
   *  choice that was never kept. */
  test('a dark theme offered for light mode is refused and the picker keeps what is stored', async ({ page }) => {
    await writable(page);
    await page.evaluate(() => {
      const ipc = (window as any).__TAURI_INTERNALS__;
      const invoke = ipc.invoke;
      ipc.invoke = async (cmd: string, ...rest: unknown[]) => {
        const answer = await invoke(cmd, ...rest);
        if (cmd !== 'appearance_previews') return answer;
        return answer.map((p: any) => (p.appearance === 'tokyo-night' ? { ...p, palette: { ...p.palette, is_dark: false } } : p));
      };
    });
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    const light = modal.getByRole('combobox', { name: 'In light mode' });
    await light.click();
    await page.getByRole('listbox', { name: 'In light mode' }).getByRole('option', { name: 'Tokyo Night', exact: true }).click();
    await expect(modal.getByText('light mode needs a light theme')).toBeVisible();
    await expect(light).toHaveText('Daylight');
    expect(await settingValues(page, 'autoLightTheme')).toEqual(['tokyo-night']);
  });

  /**
   * Issue #36. The row exists, its list is asserted whole so a choice cannot
   * quietly vanish, the choice reaches the command, and the default is the
   * one every install already had: follow the desktop.
   */
  test('the window frame can be chosen, and still follows the desktop', async ({ page }) => {
    await writable(page);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    const select = modal.locator('#window-frame');
    await expect(select).toHaveValue('auto');
    await expect(select.locator('option')).toHaveText(['Follow the desktop', 'Shown', 'Hidden']);

    await select.selectOption('shown');
    const [value] = await settingValues(page, 'windowFrame');
    expect(value).toBe('shown');

    // Reopened, the select shows what was stored rather than its own default.
    await page.keyboard.press('Escape');
    await expect(modal).toHaveCount(0);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    await expect(modal.locator('#window-frame')).toHaveValue('shown');
  });

  /**
   * The macOS half of #36: the backend reports no frame choice there, since
   * the overlay title bar is the frame and a row that did nothing would be
   * worse than no row. Seeded as the stub's answer rather than as a platform
   * flag, because an absent answer is all the form knows about.
   */
  test('with no frame choice to make, the row is not offered', async ({ page }) => {
    await page.addInitScript(() => {
      sessionStorage.setItem('omacal-stub-settings', JSON.stringify({ windowFrame: null }));
    });
    await writable(page);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    // The tab still has its other rows — only the frame is missing.
    await expect(modal.locator('#appearance')).toHaveCount(1);
    await expect(modal.locator('#window-frame')).toHaveCount(0);
  });

  /**
   * The split itself, since a control can be moved back by accident as
   * easily as it was moved here: the look lives on Appearance and the
   * behaviour on General, and neither tab carries the other's rows.
   */
  test('Appearance holds the look and General the behaviour', async ({ page }) => {
    await writable(page);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await expect(modal.getByRole('tab')).toHaveText([
      'General', 'Appearance', 'Menu bar', 'Calendars', 'Accounts', 'Notifications', 'About',
    ]);
    const look = ['#appearance', '#window-frame', '#week-view'];
    const behaviour = ['#sync-interval', '#time-format', '#display-tz', '#start-on-login'];

    for (const id of look) await expect(modal.locator(id)).not.toBeVisible();
    for (const id of behaviour) await expect(modal.locator(id)).toHaveCount(1);

    await modal.getByRole('tab', { name: 'Appearance' }).click();
    for (const id of look) await expect(modal.locator(id)).toHaveCount(1);
    for (const id of behaviour) await expect(modal.locator(id)).not.toBeVisible();
  });

  /**
   * Issue #26. The setting exists; the default does not move. Both halves are
   * asserted here because the second is the one a future edit is likeliest to
   * break — an install that never touches this checkbox must go on hiding on
   * close, which is what keeps its reminders firing.
   */
  test('closing the window quits only once the setting says so', async ({ page }) => {
    await writable(page);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    const box = modal.getByRole('checkbox', { name: 'Closing the window quits omacal' });
    await expect(box).not.toBeChecked();

    await box.check();
    const [value] = await settingValues(page, 'quitOnClose');
    expect(value).toBe(true);

    // Reopened, the box shows what was stored rather than its own default.
    await page.keyboard.press('Escape');
    await expect(modal).toHaveCount(0);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    await expect(
      modal.getByRole('checkbox', { name: 'Closing the window quits omacal' }),
    ).toBeChecked();
  });

  /**
   * Issue #28. A self-hosted CalDAV server is named by LAN address and signed
   * into with a bare username, and the form was built for neither: the
   * identity field was `type="email"`, so the browser's own validation
   * refused to submit "plamen" and nothing was ever sent. That is the
   * *ordinary* shape of a Radicale account, so the form has to carry it as
   * far as the backend before anything can be said about the server.
   */
  /** The WebCal form, which shipped in 5.1.0 with no browser coverage at all
   *  while the CalDAV form beside it — same modal, same shape — had this. */
  test('a public calendar is subscribed to by its address, and a typo is refused', async ({ page }) => {
    await writable(page);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Accounts' }).click();
    await modal.getByRole('button', { name: 'Add WebCal account' }).click();

    // A subscription takes no writes, and the form says so before you commit.
    await expect(modal.getByText(/Read-only: the feed syncs/)).toBeVisible();

    // The same cleartext rule CalDAV states, said while the address is typed.
    await modal.getByLabel('Calendar URL', { exact: true }).fill('http://feeds.example.com/x.ics');
    await expect(modal.getByText(/Plain http is accepted only/)).toBeVisible();

    // A typo is refused by name rather than as a sync fault.
    await modal.getByLabel('Calendar URL', { exact: true }).fill('not a url');
    await modal.getByRole('button', { name: 'Subscribe' }).click();
    await expect(modal.getByText(/not a calendar address/)).toBeVisible();

    await modal.getByLabel('Calendar URL', { exact: true }).fill('webcal://example.com/holidays.ics');
    await modal.getByLabel('Name').fill('Holidays');
    await modal.getByRole('button', { name: 'Subscribe' }).click();

    await expect(modal.getByText(/Subscribed\./)).toBeVisible();
    // Two submits: the refused typo, then the real one.
    const calls = await callsTo(page, 'subscribe_webcal');
    expect(calls).toHaveLength(2);
    expect(calls[calls.length - 1], 'the submit never reached the backend').toMatchObject({
      url: 'webcal://example.com/holidays.ics',
      name: 'Holidays',
    });
  });

  test('a CalDAV server on the LAN connects with a bare username', async ({ page }) => {
    await writable(page);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Accounts' }).click();
    await modal.getByRole('button', { name: 'Add CalDAV account' }).click();

    await modal.getByLabel('Server address').fill('http://192.168.1.5:5232/');
    // The rule the transport enforces, said while the address is being typed
    // rather than after a failed attempt.
    await expect(modal.getByText(/Plain http is accepted only/)).toBeVisible();
    await modal.getByLabel('Email or account name').fill('plamen');
    await modal.getByLabel('Password').fill('hunter2');
    // Exact: the Zoom section in this same dialog offers a Disconnect, and an
    // accessible-name substring match would resolve to both.
    await modal.getByRole('button', { name: 'Connect', exact: true }).click();

    await expect(modal.getByText(/plamen connected/)).toBeVisible();
    const [args] = await callsTo(page, 'connect_caldav');
    expect(args, 'the submit never reached the backend').toMatchObject({
      kind: 'caldav',
      serverUrl: 'http://192.168.1.5:5232/',
      email: 'plamen',
    });
  });

  /**
   * The picker wears the chosen calendar's colour (2026-08-10, by request):
   * names identify calendars to a reader who knows them, colour to everyone.
   * Both halves asserted — the resting colour and it *following* a change —
   * because a dot painted once at mount passes the first alone.
   */
  test('the calendar picker wears the chosen calendar’s colour', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('n');
    await expect(newForm(page)).toBeVisible();

    const dot = newForm(page).getByRole('button', { name: 'Calendar' }).locator('i');
    await expect(dot).toHaveCSS('background-color', 'rgb(91, 141, 239)'); // Personal #5b8def
    await newForm(page).getByRole('button', { name: 'Calendar' }).click();
    await newForm(page).getByRole('option', { name: 'Team' }).click();
    await expect(dot).toHaveCSS('background-color', 'rgb(47, 191, 113)'); // Team #2fbf71
  });

  /**
   * The dot answers "which calendar" for anyone looking at the *form*; the
   * draft on the grid answers it for anyone looking at the *calendar* — "so
   * it's visually more clear which calendar I'm using to create a meeting"
   * (2026-08-31, by request). Both directions of the switch are asserted:
   * this fixture's default calendar happens to share `--accent`'s blue, so
   * only the *change* can tell a wired colour from the stylesheet fallback.
   */
  test('the grid draft wears the calendar the form would write to', async ({ page }) => {
    await writable(page);
    const col = page.locator('.col').first();
    const box = (await col.boundingBox())!;
    await col.click({ position: { x: box.width / 2, y: box.height * (10.25 / 24) } });
    await expect(newForm(page)).toBeVisible();

    const ghost = page.getByTestId('form-preview');
    await expect(ghost).toBeVisible();
    await expect(ghost).toHaveCSS('border-top-color', 'rgb(91, 141, 239)'); // Personal #5b8def

    const picker = newForm(page).getByRole('button', { name: 'Calendar' });
    await picker.click();
    await newForm(page).getByRole('option', { name: 'Team' }).click();
    await expect(ghost).toHaveCSS('border-top-color', 'rgb(47, 191, 113)'); // Team #2fbf71

    // And back, so the tile is following the choice rather than latching on
    // the first change.
    await picker.click();
    await newForm(page).getByRole('option', { name: 'Personal' }).click();
    await expect(ghost).toHaveCSS('border-top-color', 'rgb(91, 141, 239)');
  });

  /**
   * The gesture is already the colour of the draft it becomes: the sweep used
   * to be `--accent` on the grounds that no calendar had been chosen, but the
   * form opens on the default one, so releasing the button recoloured the tile
   * for no reason the user could see.
   */
  test('the sweep wears the colour a create would land in', async ({ page }) => {
    await writable(page);
    // Make the default calendar one whose colour is *not* `--accent`, which
    // is the only way this assertion can fail when the wiring is missing.
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.locator('#default-cal').selectOption({ label: 'Team' });
    await page.keyboard.press('Escape');
    await expect(modal).toHaveCount(0);

    const col = page.locator('.col').first();
    const box = (await col.boundingBox())!;
    const y = box.y + box.height * (10.25 / 24);
    await page.mouse.move(box.x + box.width / 2, y);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width / 2, y + box.height / 12, { steps: 6 });

    // Mid-gesture: the box's dashed edge, in Team's green.
    await expect(page.locator('.sweep')).toHaveCSS('border-top-color', 'rgb(47, 191, 113)');
    await page.mouse.up();

    // And the draft it becomes keeps it.
    await expect(newForm(page)).toBeVisible();
    await expect(page.getByTestId('form-preview'))
      .toHaveCSS('border-top-color', 'rgb(47, 191, 113)');
  });

  /**
   * The reminder rows through the rendered form, not only the pure layer —
   * a markup wired to nothing keeps every `eventform.spec.ts` test green.
   * The add control's default row is 15 minutes, and one added row must reach
   * `create_event` as explicit overrides (reminders spec §§2–3).
   */
  test('a reminder added in the form reaches the create', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('n');
    await expect(newForm(page)).toBeVisible();
    await newForm(page).getByLabel('Title', { exact: true }).fill('Lunch');
    await newForm(page).getByRole('button', { name: '+ Add notification' }).click();
    await expect(newForm(page).getByLabel('Reminder amount')).toHaveValue('15');
    await newForm(page).getByRole('button', { name: 'Create' }).click();
    await expect(newForm(page)).toHaveCount(0);

    const [args] = await callsTo(page, 'create_event');
    expect(args.fields.reminders).toEqual({
      useDefault: false,
      overrides: [{ method: 'popup', minutes: 15 }],
    });
  });

  /**
   * The form's selects opt out of the platform widget style. WebKitGTK paints
   * a native select with a light background the form's light text vanishes on
   * (seen on Omarchy, 2026-08-10); Chromium and WKWebView honour the custom
   * background, so only computed style — not a pixel on these engines — can
   * witness the rule that protects the third.
   */
  test('a select never wears the platform widget background', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('n');
    await expect(newForm(page)).toBeVisible();
    const appearance = await newForm(page)
      .getByLabel('Repeat', { exact: true })
      .evaluate((el) => getComputedStyle(el).appearance);
    expect(appearance).toBe('none');
  });

  /// The same property for "Copy link": a series' link names the occurrence
  /// that was clicked, so the block's start is what the backend is asked for.
  test('Copy link on the grid copies the clicked occurrence\'s link, not the series\'', async ({ page }) => {
    await writable(page);
    await page.evaluate(() => {
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true,
        value: { writeText: async (value: string) => { (window as any).__fieldCopy = value; } },
      });
    });
    await block(page, 'Standup').click();
    await page.getByRole('button', { name: 'Copy link to this event' }).click();
    await expect(page.locator('.pop')).toHaveCount(0);
    await expect(page.locator('.toast')).toContainText('Event link copied');
    const copied = await page.evaluate(() => (window as any).__fieldCopy);
    expect(copied).toBe(`https://www.google.com/calendar/event?eid=test-${APP_SERIES_ID}-${APP_SERIES_OCCURRENCE}`);
    expect(copied).not.toContain(String(APP_SERIES_DTSTART));
  });

  /// The month's card is `App`'s own and not the grid's, so it is wired apart.
  test('an exported event closes the card and names the file, in week and month', async ({ page }) => {
    await writable(page);
    for (const view of ['week', 'month']) {
      if (view === 'month') {
        await page.getByRole('button', { name: 'Month', exact: true }).click();
        // Gone, not merely covered: a click too soon would test the week twice.
        await expect(page.locator('.hour-crop')).toHaveCount(0);
      }
      await page.getByRole('button', { name: /Standup/ }).first().click();
      await page.locator('.pop').getByRole('button', { name: 'Export', exact: true }).click();
      await expect(page.locator('.pop')).toHaveCount(0);
      await expect(page.locator('.toast')).toContainText('Saved Board prep.ics');
      await expect(page.locator('.toast')).toHaveCount(0, { timeout: 8_000 });
    }
  });

  /// The file chooser is another window: the card can be closed, and another
  /// opened, while it waits. A late answer is still news, but not about the
  /// card that is open by then.
  test('a file saved after its card was closed leaves the next card open', async ({ page }) => {
    await writable(page);
    await page.evaluate(() => {
      const internals = (window as any).__TAURI_INTERNALS__;
      const real = internals.invoke;
      internals.invoke = (cmd: string, ...rest: unknown[]) => cmd === 'export_event'
        ? new Promise((done) => { (window as any).__choose = () => done('/home/u/late.ics'); })
        : real(cmd, ...rest);
    });
    await block(page, 'Standup').click();
    await page.locator('.pop').getByRole('button', { name: 'Export', exact: true }).click();
    await page.keyboard.press('Escape');
    await expect(page.locator('.pop')).toHaveCount(0);
    await block(page, 'Standup').click();
    await expect(page.locator('.pop')).toBeVisible();
    await page.evaluate(() => (window as any).__choose());
    await expect(page.locator('.toast')).toContainText('Saved late.ics');
    await expect(page.locator('.pop')).toBeVisible();
  });

  /// Five actions under a meeting of your own, now that Copy link is one: a
  /// wide font (the Omarchy font is a monospace one) cannot fit them in a
  /// 320px panel, and the row then breaks between buttons rather than inside
  /// one. "Duplicat|e" and a two-line "Copy link" were what it did instead.
  test('the action row breaks between buttons, never inside a word', async ({ page }) => {
    await writable(page);
    await page.addStyleTag({ content: '.pop { font-family: monospace; }' });
    await block(page, 'Standup').click();
    const own = page.locator('.pop .own button');
    await expect(own).toHaveText(['Edit', 'Duplicate', 'Export', 'Copy link', 'Open in Google', 'Delete']);
    // One line box per label, nothing cut off inside a button, and every
    // button inside the row: the panel clips sideways, so a row that never
    // wraps hides its last buttons past the edge instead of breaking words.
    const lines = await own.evaluateAll((buttons) => buttons.map((b) => {
      const text = document.createRange();
      text.selectNodeContents(b);
      const row = b.parentElement!.getBoundingClientRect();
      const box = b.getBoundingClientRect();
      return {
        label: b.textContent, lines: text.getClientRects().length, clipped: b.scrollWidth > b.clientWidth,
        inside: box.left >= row.left - 0.5 && box.right <= row.right + 0.5,
      };
    }));
    for (const l of lines) expect(l).toEqual({ label: l.label, lines: 1, clipped: false, inside: true });
  });

  /// The occurrence-identity property, at the top of the stack: the clicked
  /// block's own start_ms must reach the command, not detail.start_ms.
  test('editing an occurrence sends the clicked block start, not the series start', async ({ page }) => {
    await writable(page);
    const syncsBefore = (await callsTo(page, 'sync_now')).length;
    await block(page, 'Standup').click();
    await expect(page.getByRole('dialog', { name: 'Standup' })).toBeVisible();
    await page.getByRole('button', { name: 'Edit' }).click();

    // The form is anchored on the occurrence too — 1 Feb, not the series'
    // 29 Jan. That is the same value, one step earlier, and getting it wrong
    // here would make an untouched time read as a move of three days.
    await expect(editForm(page)).toBeVisible();
    await expect(editForm(page).getByLabel('Date', { exact: true })).toHaveValue('2024-02-01');

    // This event has guests, so Save asks who to tell before it saves
    // anything (guest-list spec §3). Answering is now part of saving.
    await editForm(page).getByRole('button', { name: 'Save' }).click();
    await page.getByRole('button', { name: 'Save without notifying', exact: true }).click();
    await expect(editForm(page)).toHaveCount(0);

    const [args] = await callsTo(page, 'update_event');
    expect(args.occurrenceStartMs).toBe(APP_SERIES_OCCURRENCE);
    expect(args.occurrenceStartMs).not.toBe(APP_SERIES_DTSTART);
    // **The don't-notify path, at the boundary the app actually crosses.**
    // The component specs assert what the form hands up; this is what reaches
    // the command, and only this can email anybody. It used to be `'all'`
    // unconditionally.
    expect(args.sendUpdates).toBe('none');
    // Task 9's anchoring invariant, asserted at the only place both values
    // exist together: an untouched time means these two are equal *exactly*,
    // because the Rust side reads any difference between them as a move.
    expect(args.fields.when.startMs).toBe(args.occurrenceStartMs);

    // And the edit is followed by a sync, not just a local re-read. This is
    // the *edit* path's own witness: it shares `refreshAfterWrite` with the
    // delete path, but a shared function is not a shared assertion — replacing
    // this call site alone with `reload()` left the whole suite green, and the
    // consequence is the one `updateEvent`'s doc comment names, that a `this`
    // edit against a bare master is not written back locally and the popover
    // goes on showing the old title for up to a sync interval.
    await expect
      .poll(async () => (await callsTo(page, 'sync_now')).length)
      .toBeGreaterThan(syncsBefore);
  });

  test('delete asks for confirmation and names the event', async ({ page }) => {
    await writable(page);
    await block(page, 'Standup').click();
    await page.getByRole('button', { name: 'Delete' }).click();

    await expect(confirmPanel(page)).toBeVisible();
    await expect(confirmPanel(page).locator('h2')).toContainText('Standup');
    // Asked, not done. Nothing may have gone to Google at the moment the
    // question is on screen — that is the whole of what "confirm" means, and
    // there is no undo behind it.
    expect(await callsTo(page, 'delete_event_cmd')).toEqual([]);
  });

  /**
   * A guest cannot delete somebody else's event, only their copy of it —
   * and Google's help is explicit that Calendar then tells the organizer
   * they declined. The panel says that, names the organizer, and labels the
   * button for what it does; the guest count it used to print would have
   * been a claim about who loses the event.
   */
  test('deleting somebody else\'s meeting is removing your copy, and says so', async ({ page }) => {
    await writable(page);
    await block(page, 'Vendor review').click();
    await page.getByRole('button', { name: 'Delete' }).click();

    await expect(confirmPanel(page)).toBeVisible();
    await expect(confirmPanel(page).getByTestId('delete-own-copy-notice'))
      .toContainText('removing it declines it');
    await expect(confirmPanel(page).getByTestId('delete-own-copy-notice'))
      .toContainText('Google tells ana@x.com');
    await expect(confirmPanel(page).getByTestId('delete-guest-notice')).toHaveCount(0);
    await expect(confirmPanel(page).getByRole('button', { name: 'Delete' })).toHaveCount(0);
    await confirmPanel(page).getByRole('button', { name: 'Remove from my calendar' }).click();

    await expect.poll(() => callsTo(page, 'delete_event_cmd')).toHaveLength(1);
  });

  /** Hide (2026-12-22, from a spam invitation): the invitation leaves the
   *  grid and nothing is sent, no delete and no reply. Settings → Appearance
   *  lists it, on the user's clock, with its calendar and who sent it, and
   *  Show again brings it back. */
  test('Hide takes an invitation off the grid without replying, and Settings shows it again', async ({ page }) => {
    await page.addInitScript(() =>
      sessionStorage.setItem('omacal-stub-settings', JSON.stringify({ timeFormat: '12h' })));
    await writable(page);
    await block(page, 'Vendor review').click();
    await page.locator('.pop .own').getByRole('button', { name: 'Hide', exact: true }).click();

    await expect(block(page, 'Vendor review')).toHaveCount(0);
    expect(await callsTo(page, 'hide_event')).toEqual([{ eventId: APP_GUEST_OF_ID }]);
    expect(await callsTo(page, 'delete_event_cmd')).toHaveLength(0);
    expect(await callsTo(page, 'respond_to_event')).toHaveLength(0);

    await page.getByRole('button', { name: 'Menu', exact: true }).click();
    await page.getByRole('button', { name: 'Settings…', exact: true }).click();
    await page.getByRole('tab', { name: 'Appearance', exact: true }).click();
    const hidden = page.getByTestId('hidden-events');
    await expect(hidden.getByRole('listitem')).toHaveCount(1);
    await expect(hidden.getByRole('listitem')).toContainText('Vendor review');
    await expect(hidden.getByRole('listitem')).toContainText('ana@x.com');
    await expect(hidden.getByRole('listitem')).toContainText(/\d{1,2}:\d{2} [AP]M · Work/);
    await hidden.getByRole('button', { name: 'Show “Vendor review” again' }).click();

    await expect(hidden.getByRole('listitem')).toHaveCount(0);
    await expect(hidden).toContainText('None.');
    expect(await callsTo(page, 'unhide_event'))
      .toEqual([{ calendarId: APP_PRIMARY_CALENDAR_ID, gid: `g${APP_GUEST_OF_ID}` }]);
    await page.keyboard.press('Escape');
    await expect(block(page, 'Vendor review')).toHaveCount(1);
  });

  /** The toast a hide leaves behind: the event is off the screen, so the way
   *  back is offered there for a while and not only in Settings. */
  const hideVendorReview = async (page: Page) => {
    await page.clock.install({ time: APP_NOW });
    await writable(page);
    await block(page, 'Vendor review').click();
    await page.locator('.pop .own').getByRole('button', { name: 'Hide', exact: true }).click();
    await expect(block(page, 'Vendor review')).toHaveCount(0);
    return page.getByRole('status').filter({ hasText: '“Vendor review” hidden' });
  };

  test('Undo on the toast brings a hidden invitation back', async ({ page }) => {
    const toast = await hideVendorReview(page);
    await toast.getByRole('button', { name: 'Undo' }).click();

    await expect(block(page, 'Vendor review')).toHaveCount(1);
    await expect(toast).toHaveCount(0);
    expect(await callsTo(page, 'unhide_event'))
      .toEqual([{ calendarId: APP_PRIMARY_CALENDAR_ID, gid: `g${APP_GUEST_OF_ID}` }]);
  });

  test('an Undo that fails says so', async ({ page }) => {
    const toast = await hideVendorReview(page);
    await page.evaluate(() => sessionStorage.setItem('omacal-stub-unhide-error', 'database is locked'));
    await toast.getByRole('button', { name: 'Undo' }).click();
    await expect(page.locator('.err')).toContainText('Could not show the event again: database is locked');
    await expect(block(page, 'Vendor review')).toHaveCount(0);
  });

  // One occurrence is clicked and the whole series goes, so the toast says it.
  test('hiding a repeating invitation says every occurrence went', async ({ page }) => {
    await writable(page);
    await page.evaluate((id) => window.__harness.makeRepeating(id), APP_GUEST_OF_ID);
    await block(page, 'Vendor review').click();
    await page.locator('.pop .own').getByRole('button', { name: 'Hide', exact: true }).click();
    await expect(page.getByRole('status').filter({ hasText: '“Vendor review” hidden, every occurrence' })).toBeVisible();
  });

  test('the Undo toast outlasts a plain one, then goes and leaves the event hidden', async ({ page }) => {
    const toast = await hideVendorReview(page);
    await page.clock.runFor(6_000);
    await expect(toast).toBeVisible();
    await page.clock.runFor(3_000);
    await expect(toast).toHaveCount(0);
    await expect(block(page, 'Vendor review')).toHaveCount(0);
    expect(await callsTo(page, 'unhide_event')).toHaveLength(0);
  });

  test('the Undo toast does not go while its button is under the pointer or focused', async ({ page }) => {
    const toast = await hideVendorReview(page);
    const undo = toast.getByRole('button', { name: 'Undo' });
    await undo.hover();
    await page.clock.runFor(20_000);
    await expect(toast).toBeVisible();
    await undo.focus();
    await page.mouse.move(5, 5);
    await page.clock.runFor(20_000);
    await expect(toast).toBeVisible();
    await undo.blur();
    await page.clock.runFor(9_000);
    await expect(toast).toHaveCount(0);
  });

  /** Month draws its own popover (App's, not the week grid's), and its
   *  Hide asks for the invitation that was clicked. */
  test('Hide in Month hides the invitation that was clicked', async ({ page }) => {
    await writable(page);
    await page.evaluate(({ m, id }) => {
      const cell = m.rows[4].cells[0];
      cell.timed = [{ ...cell.timed[0], id, title: 'Vendor review' }];
      window.__harness.setResponseData({ month: m });
    }, { m: appJanuaryMonth(), id: APP_GUEST_OF_ID });
    await page.keyboard.press('3');
    await page.locator('.timed').filter({ hasText: 'Vendor review' }).click();
    await page.getByRole('dialog', { name: 'Vendor review' }).getByRole('button', { name: 'Hide', exact: true }).click();

    await expect.poll(() => callsTo(page, 'hide_event')).toEqual([{ eventId: APP_GUEST_OF_ID }]);
    await expect(page.getByRole('dialog', { name: 'Vendor review' })).toHaveCount(0);
  });

  /** The delete panel's way out for an invitation: Hide instead hides, and
   *  the delete that would have declined it is never sent. */
  test('"Hide instead" in the delete panel hides rather than declines', async ({ page }) => {
    await writable(page);
    await block(page, 'Vendor review').click();
    await page.getByRole('button', { name: 'Delete' }).click();
    await confirmPanel(page).getByRole('button', { name: 'Hide instead' }).click();

    await expect(confirmPanel(page)).toHaveCount(0);
    await expect(block(page, 'Vendor review')).toHaveCount(0);
    expect(await callsTo(page, 'hide_event')).toEqual([{ eventId: APP_GUEST_OF_ID }]);
    expect(await callsTo(page, 'delete_event_cmd')).toHaveLength(0);
  });

  test('a hide that fails says so, and the invitation stays', async ({ page }) => {
    await writable(page);
    await page.evaluate(() => window.__harness.failNextHide('database is locked'));
    await block(page, 'Vendor review').click();
    await page.locator('.pop .own').getByRole('button', { name: 'Hide', exact: true }).click();

    await expect(page.locator('.err')).toContainText('Could not hide the event: database is locked');
    await expect(block(page, 'Vendor review')).toHaveCount(1);
  });

  /** Declined meetings are hidden until asked for, since a guest's "Remove
   *  from my calendar" is a decline on Google (2026-11-23). The switch saves,
   *  reloads the calendar (the backend leaves them out of the payloads), and
   *  survives reopening Settings. */
  test('"Show meetings I\'ve declined" is off until turned on, and reloads the calendar', async ({ page }) => {
    await page.goto(app('writable'));
    const openAppearance = async () => {
      await page.getByRole('button', { name: 'Menu', exact: true }).click();
      await page.getByRole('button', { name: 'Settings…', exact: true }).click();
      await page.getByRole('tab', { name: 'Appearance', exact: true }).click();
    };
    await openAppearance();
    const toggle = page.getByRole('checkbox', { name: "Show meetings I've declined", exact: true });
    await expect(toggle).not.toBeChecked();
    const reads = () => page.evaluate(() => window.__harness.calls.filter((c) => ['get_week', 'get_range', 'get_day'].includes(c.cmd)).length);
    const before = await reads();
    await toggle.check();
    await expect.poll(reads).toBeGreaterThan(before);
    await page.keyboard.press('Escape');
    await openAppearance();
    await expect(toggle).toBeChecked();
    await toggle.uncheck();
    await expect.poll(() => page.evaluate(() => window.__harness.settingValues('showDeclinedEvents'))).toEqual([true, false]);
  });

  test('a non-recurring event offers no scope choice', async ({ page }) => {
    // Without this, the three-scope spec below passes on a confirmation that
    // always shows three radios, whatever it was given.
    await writable(page);
    await block(page, 'Board prep').click();
    await page.getByRole('button', { name: 'Delete' }).click();
    await expect(confirmPanel(page)).toBeVisible();
    await expect(confirmPanel(page).getByRole('radio')).toHaveCount(0);
  });

  test('a recurring event offers all three scopes', async ({ page }) => {
    await writable(page);
    await block(page, 'Standup').click();
    await page.getByRole('button', { name: 'Delete' }).click();

    const panel = confirmPanel(page);
    await expect(panel.getByRole('radio')).toHaveCount(3);
    await expect(panel.getByRole('radio', { name: 'This event' })).toBeChecked();
    await expect(panel.getByRole('radio', { name: 'This and following' })).toHaveCount(1);
    await expect(panel.getByRole('radio', { name: 'All events' })).toHaveCount(1);
  });

  test('deleting an occurrence sends the clicked block start, and syncs after it', async ({ page }) => {
    await writable(page);
    const syncsBefore = (await callsTo(page, 'sync_now')).length;

    await block(page, 'Standup').click();
    await page.getByRole('button', { name: 'Delete' }).click();
    await confirmPanel(page).getByRole('button', { name: 'Delete' }).click();
    await expect(confirmPanel(page)).toHaveCount(0);

    const [args] = await callsTo(page, 'delete_event_cmd');
    expect(args.scope).toBe('this');
    expect(args.occurrenceStartMs).toBe(APP_SERIES_OCCURRENCE);
    expect(args.occurrenceStartMs).not.toBe(APP_SERIES_DTSTART);

    // A `this` delete against a bare master patches a Google resource this app
    // has no row for, so the backend correctly skips its local write-back and
    // the block stays on screen. Re-reading the database cannot find that out;
    // only a sync can, which is why the refresh after a write is a sync.
    await expect
      .poll(async () => (await callsTo(page, 'sync_now')).length)
      .toBeGreaterThan(syncsBefore);
  });

  // Whole-branch review, finding 3: Task 10 wired `AllDayBand` chips into the
  // same popover -> edit/delete route as `EventBlock` (`WeekGrid.svelte`,
  // `onopen={openPopover}`), and nothing witnessed it end to end — searching
  // this file for `all_day`/`all-day`/`AllDay` returned nothing, and
  // `AllDayBand`'s own specs are screenshots and chip corners, which never
  // click a chip at all.
  //
  // It matters more than an ordinary gap. An all-day event has no `EventBlock`
  // to fall back on, so a chip is its whole surface; and the all-day edit path
  // is exactly where this branch's *pinned* date-boundary defect lives
  // (`eventform.spec.ts`), so the one route that reaches a known-shipped bug
  // was the one route with no App-level witness. Both specs assert on
  // `occurrenceStartMs`, for the reason the block above gives: it must be the
  // chip's own day and never `detail.start_ms`, which here is the all-day
  // series' DTSTART two days earlier.

  test('editing from an all-day chip sends the chip\'s own day', async ({ page }) => {
    await writable(page);
    await chip(page, 'Diwali').click();
    await expect(page.getByRole('dialog', { name: 'Diwali' })).toBeVisible();
    await page.getByRole('button', { name: 'Edit' }).click();

    // The form is anchored on the clicked day too — Wed 31 Jan, not the
    // series' Mon 29 Jan — which is the same value one step earlier, and the
    // step at which getting it wrong turns an untouched date into a two-day
    // move of every following occurrence. `First day`, not `Date`: an all-day
    // event's form renders the date pair under its own labels (see
    // `EventForm.svelte`), which is itself a small proof that the all-day
    // branch is the one on screen.
    await expect(editForm(page)).toBeVisible();
    await expect(editForm(page).getByLabel('First day', { exact: true }))
      .toHaveValue('2024-01-31');

    await editForm(page).getByRole('button', { name: 'Save' }).click();
    await page.getByRole('button', { name: 'Save without notifying', exact: true }).click();
    await expect(editForm(page)).toHaveCount(0);

    const [args] = await callsTo(page, 'update_event');
    expect(args.occurrenceStartMs).toBe(APP_ALLDAY_OCCURRENCE);
    expect(args.occurrenceStartMs).not.toBe(APP_ALLDAY_SERIES_DTSTART);
  });

  test('deleting from an all-day chip sends the chip\'s own day', async ({ page }) => {
    await writable(page);
    await chip(page, 'Diwali').click();
    await expect(page.getByRole('dialog', { name: 'Diwali' })).toBeVisible();
    await page.getByRole('button', { name: 'Delete' }).click();

    await expect(confirmPanel(page)).toBeVisible();
    await confirmPanel(page).getByRole('button', { name: 'Delete' }).click();
    await expect(confirmPanel(page)).toHaveCount(0);

    const [args] = await callsTo(page, 'delete_event_cmd');
    // `'this'` is the confirmation's own default, and it is the scope that
    // makes the day matter most: aimed at the DTSTART it removes the series'
    // *first* occurrence rather than the one whose chip was clicked, and mails
    // every guest about it.
    expect(args.scope).toBe('this');
    expect(args.occurrenceStartMs).toBe(APP_ALLDAY_OCCURRENCE);
    expect(args.occurrenceStartMs).not.toBe(APP_ALLDAY_SERIES_DTSTART);
  });

  test('cancelling the confirmation with Enter deletes nothing', async ({ page }) => {
    await writable(page);
    await block(page, 'Board prep').click();
    await page.getByRole('button', { name: 'Delete' }).click();
    await expect(confirmPanel(page).getByRole('button', { name: 'Cancel' })).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(confirmPanel(page)).toHaveCount(0);
    expect(await callsTo(page, 'delete_event_cmd')).toEqual([]);
  });

  /**
   * **The only path from a save to `sendUpdates=all`.**
   *
   * Its sibling above witnesses the don't-notify path; without this one, "never
   * notify" would satisfy it and the choice would be a choice in name. Asserted
   * at the command, because that is the boundary that can email a guest list.
   */
  test('Save and notify guests is the one way a save mails anybody', async ({ page }) => {
    await writable(page);
    await block(page, 'Standup').click();
    await page.getByRole('button', { name: 'Edit' }).click();
    await expect(editForm(page)).toBeVisible();

    await editForm(page).getByRole('button', { name: 'Save' }).click();
    await page.getByRole('button', { name: 'Save and notify guests', exact: true }).click();

    await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);
    const [args] = await callsTo(page, 'update_event');
    expect(args.sendUpdates).toBe('all');
  });

  /**
   * The same fact on the save path: editing somebody else's meeting saves
   * your copy, and the panel says so instead of offering to notify people
   * whose copies do not change. Asserted at the command as well — the one
   * button sends `none`, and nothing on this path can send `all`.
   */
  test('saving an edit to somebody else\'s meeting names it as your copy', async ({ page }) => {
    await writable(page);
    await block(page, 'Vendor review').click();
    await page.getByRole('button', { name: 'Edit' }).click();
    await expect(editForm(page)).toBeVisible();

    await editForm(page).getByRole('button', { name: 'Save' }).click();
    const panel = page.getByRole('dialog', { name: 'Save event' });
    await expect(panel.getByTestId('save-own-copy-notice')).toContainText('only your copy');
    await expect(panel.getByRole('button', { name: 'Save and notify guests' })).toHaveCount(0);
    await panel.getByRole('button', { name: 'Save my copy' }).click();

    await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);
    const [args] = await callsTo(page, 'update_event');
    expect(args.sendUpdates).toBe('none');
  });

  /** §3 again, from the side that matters most: **Cancel writes nothing at
   *  all** — witnessed by the absence of a call, never by a visible dialog. */
  test('cancelling the notify choice issues no write', async ({ page }) => {
    await writable(page);
    await block(page, 'Standup').click();
    await page.getByRole('button', { name: 'Edit' }).click();
    await editForm(page).getByRole('button', { name: 'Save' }).click();

    await page.getByRole('dialog', { name: 'Save event' })
      .getByRole('button', { name: 'Cancel' }).click();

    await expect(editForm(page), 'the form keeps what was typed into it').toBeVisible();
    expect(await callsTo(page, 'update_event')).toHaveLength(0);
  });

  /**
   * A guest added in the form reaches `update_event` as the whole list.
   *
   * The end-to-end witness that the guest editor is wired to the write path at
   * all: the component specs assert what the form hands up, and `oncreate`-
   * shaped gaps between a form and `App` have shipped on this project before.
   */
  test('a guest added in the form reaches the command as the whole list', async ({ page }) => {
    await writable(page);
    await block(page, 'Standup').click();
    await page.getByRole('button', { name: 'Edit' }).click();
    await editForm(page).getByLabel('Add guest', { exact: true }).fill('dan@x.com');
    await editForm(page).getByRole('button', { name: 'Add', exact: true }).click();

    await editForm(page).getByRole('button', { name: 'Save' }).click();
    await page.getByRole('button', { name: 'Save without notifying', exact: true }).click();

    await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);
    const [args] = await callsTo(page, 'update_event');
    // Everyone, not just the new one: `attendees` is a whole-list replace, so a
    // payload carrying only the addition removes the rest of the room.
    expect(args.fields.guests.map((g: any) => g.email)).toEqual(
      ['ana@x.com', 'petya@x.com', 'me@x.com', 'dan@x.com'],
    );
  });

  test('editing from the Month view popover reaches the form too', async ({ page }) => {
    // Month and Big Year do not go through `WeekGrid`: `App` renders a second
    // `EventPopover` of its own for them, so its Edit/Delete wiring is
    // separate code that every spec above leaves untouched. This is finding 4
    // of Fix round 1 again, one control further on — that one caught
    // `onopen={() => {}}` on this exact popover with 38 App specs still green.
    await writable(page);
    await page.keyboard.press('3');
    await page.locator('.mcell .timed').first().click();
    await expect(page.getByRole('dialog', { name: 'Standup' })).toBeVisible();
    await page.getByRole('button', { name: 'Edit' }).click();

    await expect(editForm(page)).toBeVisible();
    // And the popover it was opened from is gone, rather than left behind its
    // own scrim under the form — two stacked modals, each claiming
    // `aria-modal`, with the one underneath unreachable.
    await expect(page.getByRole('dialog', { name: 'Standup' })).toHaveCount(0);
    // The clicked block's own instant, carried through `App`'s own
    // `gridSelStart`/`gridSelEnd`. `busyDayMonth` builds its Standup at
    // `BUSY_DAY_START_MS + 9h`, and that constant is now the busy cell's own
    // midnight (see its comment in fixtures.ts), so under the project's
    // `timezoneId: 'UTC'` the form reads 09:00.
    //
    // The *date* is what makes this discriminating: this event's detail is a
    // weekly master whose DTSTART is Mon **3** Aug, so `App` handing the form
    // `gridDetail.start_ms` — the Plan 2 defect, in its second instance —
    // shows 2026-08-03 here. The End field binds `gridSelEnd` the same way.
    await expect(editForm(page).getByLabel('Date', { exact: true })).toHaveValue('2026-08-10');
    await expect(editForm(page).getByLabel('Start', { exact: true })).toHaveValue('09:00');
    await expect(editForm(page).getByLabel('End', { exact: true })).toHaveValue('09:30');
  });

  test('the views do not move under an open form', async ({ page }) => {
    // Focus is moved to a control *outside* the panel first, and that is the
    // whole spec. `isTypingTarget` already drops a view key aimed at an
    // `<input>` or at anything inside `.pop`, and the form takes focus on its
    // title field on mount — so a spec that presses `3` straight after opening
    // the form passes whether or not the modal guard exists. (Written that way
    // first; removing the guard left it green.)
    //
    // Reachable without contrivance: the panel has no focus trap, so tabbing
    // past its Create button lands on whatever is behind the scrim, and a bare
    // `3` from there would switch the view under an open form.
    await writable(page);
    await page.keyboard.press('n');
    await expect(newForm(page)).toBeVisible();

    await page.getByRole('button', { name: 'Today' }).focus();
    await page.keyboard.press('3');
    await expect(page.locator('.mrow')).toHaveCount(0);
    await expect(newForm(page)).toBeVisible();
  });

  // --- Search (spec §1, §6, §7) --------------------------------------------

  const search = (page: Page) => page.getByRole('dialog', { name: 'Search' });
  const field = (page: Page) => page.getByLabel('Search events and tasks');
  const results = (page: Page) => search(page).getByRole('listitem');

  test('slash opens search, and Escape closes it leaving the view alone', async ({ page }) => {
    // §1: the calendar is still behind it, and closing without choosing leaves
    // the user exactly where they were. The month title is the witness — it is
    // what moves when the anchor does.
    await writable(page);
    const title = await page.locator('h1').textContent();

    await page.keyboard.press('/');
    await expect(search(page)).toBeVisible();
    await expect(field(page)).toBeFocused();

    await page.keyboard.press('Escape');
    await expect(search(page)).toHaveCount(0);
    expect(await page.locator('h1').textContent()).toBe(title);
  });

  test('the slash that opens search is consumed, not typed into it', async ({ page }) => {
    // Seen on WebKitGTK proper (Omarchy, 2026-08-10): the keydown's default
    // action — inserting the character — runs after the overlay has mounted
    // and focused its field, so an unconsumed `/` becomes the first character
    // of every query and "sync" is searched as "/sync". Playwright's own
    // `press` cannot reach that ordering (its insertion lands before the field
    // exists), so the field staying empty here proves nothing — the witness is
    // the contract itself: the handler must cancel the event.
    await writable(page);
    const prevented = await page.evaluate(() => {
      const e = new KeyboardEvent('keydown', { key: '/', cancelable: true, bubbles: true });
      window.dispatchEvent(e);
      return e.defaultPrevented;
    });
    expect(prevented, 'an unconsumed / is typed into the field it just focused').toBe(true);
    await expect(search(page)).toBeVisible();
    await expect(field(page)).toHaveValue('');
  });

  test('the header offers a control, not a field', async ({ page }) => {
    // The header was emptied on purpose; putting a permanent input back into
    // it would undo that.
    await writable(page);
    await expect(page.locator('header input')).toHaveCount(0);
    await page.getByRole('button', { name: 'Search' }).click();
    await expect(search(page)).toBeVisible();
  });

  test('results appear as you type, and clear when the field does', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('/');
    await field(page).fill('standup');

    await expect(results(page)).toHaveCount(2);
    await expect(results(page).first()).toContainText('Standup');

    await field(page).fill('');
    await expect(results(page)).toHaveCount(0);
  });

  /** Search is keyboard-first like the rest of the app: Enter opens the top
   *  result, and the arrows move a selection Enter then opens. Before, the
   *  field took neither, so a result could be reached only by Tab or the
   *  mouse. The second "standup" hit is the guests fixture, whose details
   *  are titled "Client call", which is what tells the two picks apart. */
  test('Enter opens the top result, and the arrows choose another', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('/');
    await field(page).fill('standup');
    await expect(results(page)).toHaveCount(2);
    await page.keyboard.press('Enter');
    await expect(search(page)).toHaveCount(0);
    await expect(page.getByRole('dialog', { name: 'Standup' })).toBeVisible();
    await page.keyboard.press('Escape');

    await page.keyboard.press('/');
    await field(page).fill('standup');
    await expect(results(page)).toHaveCount(2);
    const hits = search(page).getByRole('option');
    await page.keyboard.press('ArrowDown');
    await expect(hits.nth(0)).toHaveAttribute('aria-selected', 'true');
    await page.keyboard.press('ArrowDown');
    await expect(hits.nth(1)).toHaveAttribute('aria-selected', 'true');
    await expect(hits.nth(0)).toHaveAttribute('aria-selected', 'false');
    await page.keyboard.press('ArrowDown'); // the last stays chosen
    await page.keyboard.press('ArrowUp');
    await expect(hits.nth(0)).toHaveAttribute('aria-selected', 'true');
    await page.keyboard.press('ArrowDown');
    await expect(field(page)).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('dialog', { name: 'Client call' })).toBeVisible();
  });

  /** An all-day result is named by its own date, in its calendar's zone.
   *  Read from its instant in this webview's zone, an Auckland all-day event
   *  was listed as the day before. */
  test('an all-day result shows its own date', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('/');
    await field(page).fill('valentines');
    await expect(results(page)).toHaveCount(1);
    await expect(results(page).first()).toContainText('14');
    await expect(results(page).first()).not.toContainText('13');
  });

  /** A hidden window does not redraw for nobody. Closing the window only
   *  hides it, and every background sync used to reload the week, the
   *  calendars, the invitations and the tasks into a window nobody could
   *  see. Now a sync that finishes while hidden marks it stale, and the
   *  reload runs once, when the window is shown. */
  for (const thenFails of [false, true]) {
    test(`a sync that finishes while the window is hidden reloads when it is shown${thenFails ? ' after a later failure' : ''}`, async ({ page }) => {
      await writable(page);
      const setHidden = (hidden: boolean) => page.evaluate((h) => {
        Object.defineProperty(document, 'hidden', { value: h, configurable: true });
        Object.defineProperty(document, 'visibilityState', { value: h ? 'hidden' : 'visible', configurable: true });
        document.dispatchEvent(new Event('visibilitychange'));
      }, hidden);
      const weeks = async () => (await callsTo(page, 'get_week')).length;

      await setHidden(true);
      const before = await weeks();
      await page.evaluate(() => window.__harness.emit('sync-finished', null));
      await page.waitForTimeout(300);
      expect(await weeks(), 'no reload into a hidden window').toBe(before);

      const calendarReads = () => callsTo(page, 'get_calendars').then(calls => calls.length);
      const beforeCalendars = await calendarReads();
      if (thenFails) {
        await page.evaluate(() => window.__harness.emit('sync-failed', { message: 'Other account failed' }));
      }
      await setHidden(false);
      await expect.poll(calendarReads).toBeGreaterThan(beforeCalendars);
      if (thenFails) await expect(page.locator('.err')).toContainText('Other account failed');
      await expect.poll(weeks).toBeGreaterThan(before);
    });
  }

  test('a query that matches nothing says so', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('/');
    await field(page).fill('zzzz');
    await expect(search(page)).toContainText('Nothing matches');
  });

  /** #267. The place is on the row, because the title is not what matched;
   *  a row found by its title does not grow one. "Harbour cleanup" has the
   *  word in its title only, so it belongs to the second half alone. */
  test('location: finds events by where they are, and says where', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('/');
    await field(page).fill('location: harbour');
    await expect(results(page)).toHaveCount(1);
    await expect(results(page).first()).toContainText('Offsite');
    await expect(results(page).first()).toContainText('Harbour Hall 12 Quay St');

    await field(page).fill('offsite');
    await expect(results(page)).toHaveCount(1);
    await expect(results(page).first()).toContainText('Offsite');
    await expect(results(page).first()).not.toContainText('Harbour Hall');

    await field(page).fill('harbour');
    await expect(results(page)).toHaveCount(1);
    await expect(results(page).first()).toContainText('Harbour cleanup');

    await field(page).fill('location: zzzz');
    await expect(search(page)).toContainText('No event’s location matches “zzzz”.');
  });

  /** The one place search says what it takes. A prefix with nothing after it
   *  has asked nothing yet, so it keeps the hint: "Nothing matches" there
   *  would answer a question the user is still typing. */
  test('the search hint stays until there is something to look for', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('/');
    const hint = search(page).getByTestId('search-hint');
    await expect(hint).toContainText('location: office');

    await field(page).fill('zzzz');
    await expect(search(page)).toContainText('Nothing matches “zzzz”.');
    await expect(hint).toHaveCount(0);

    await field(page).fill('location:');
    await expect(hint).toBeVisible();
    await expect(search(page)).not.toContainText('matches');

    await field(page).fill('board');
    await expect(results(page)).toHaveCount(1);
    await expect(hint).toHaveCount(0);
    await field(page).fill('');
    await expect(hint).toBeVisible();
  });

  /**
   * **The race, driven deliberately.**
   *
   * Type `stan`, then `board`. The first query is held and released *after*
   * the second has already answered — which is exactly the ordering that
   * overwrites current results with stale ones, and exactly what a debounce
   * makes rarer rather than impossible.
   *
   * The overlay tags each request and drops any answer that is not the latest.
   * Without that guard this shows `Standup` after the user typed `board`, with
   * no keystroke left to correct it because the field already says `board`.
   */
  test('a slow answer to an earlier query does not overwrite a later one', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('/');

    await page.evaluate(() => window.__harness.holdNextSearch());
    await field(page).fill('stan');          // held
    await field(page).fill('board');         // answers immediately
    await expect(results(page)).toHaveCount(1);
    await expect(results(page).first()).toContainText('Board prep');

    // The stale answer arrives now.
    await page.evaluate(() => window.__harness.releaseSearch());

    await expect(results(page)).toHaveCount(1);
    await expect(
      results(page).first(),
      'the superseded query must not replace what is on screen',
    ).toContainText('Board prep');
  });

  /**
   * §6: the calendar moves to that date **in the view already on screen**, the
   * popover opens, and search closes rather than lingering behind it.
   */
  test('choosing a result moves the calendar and opens the event', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('4'); // Year — the view must not change either
    await expect(page.locator('.ygrid')).toBeVisible();

    await page.keyboard.press('/');
    await field(page).fill('board');
    await results(page).first().click();

    await expect(search(page), 'search does not linger behind the popover').toHaveCount(0);
    await expect(page.getByRole('dialog', { name: 'Board prep' })).toBeVisible();
    await expect(page.locator('.ygrid'), 'still the view they were in').toBeVisible();
  });

  /**
   * §6's first half, on its own: **the calendar moves to the result's date.**
   *
   * The `Dentist` fixture sits 45 days out, in a different month from the one
   * the app opens on — which is what makes the move witnessable. Every other
   * searchable event is in the same January as the anchor, so choosing one
   * moves nothing and a version that never moved the anchor would pass.
   */
  test('choosing a result moves the calendar to that date', async ({ page }) => {
    await writable(page);
    await expect(page.locator('h1')).toHaveText('January 2024');

    await page.keyboard.press('/');
    await field(page).fill('dentist');
    await results(page).first().click();

    await expect(page.locator('h1')).toHaveText('March 2024');
  });

  /**
   * The single-key shortcuts must not fire while search is open — and the
   * *field* is not the whole of it. `isTypingTarget` already spares an input;
   * what it cannot spare is focus on a **result button**, which is one Tab
   * away and where `4` would otherwise switch view out from under the panel.
   */
  test('a view shortcut does nothing while search is open', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('/');
    await field(page).fill('board');
    // The **result** (an option), not the `<li>` around it. A list item is not focusable,
    // so focusing one leaves focus in the field — where `isTypingTarget`
    // already spares the key, and the guard under test never runs. That is
    // what the first version of this spec did, and a mutation is what said so.
    await results(page).first().getByRole('option').focus();
    await expect(field(page)).not.toBeFocused();

    await page.keyboard.press('4');

    await expect(search(page), 'search must still be open').toBeVisible();
    await expect(page.locator('.ygrid'), 'and Year must not have opened').toHaveCount(0);
  });

  /** §7: a lookup and nothing else. Opening and choosing must not write. */
  test('searching and choosing writes nothing', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('/');
    await field(page).fill('board');
    await results(page).first().click();
    await expect(page.getByRole('dialog', { name: 'Board prep' })).toBeVisible();

    for (const cmd of ['update_event', 'create_event', 'delete_event_cmd', 'sync_now']) {
      expect(await callsTo(page, cmd), `${cmd} must not have been called`).toHaveLength(0);
    }
  });

  test('typing in the search field does not trigger the view shortcuts', async ({ page }) => {
    // `1`-`5`, `h`, `l`, `t`, `n` and `/` are all bare keys, and a search field
    // is full of them. Without the guard, typing "lunch" walks the calendar
    // forward, jumps to today and opens an event form.
    await writable(page);
    await page.keyboard.press('/');
    await field(page).fill('lunch');

    await expect(field(page)).toHaveValue('lunch');
    await expect(newForm(page), 'the n in lunch must not open a form').toHaveCount(0);
    await expect(search(page)).toBeVisible();
  });

  /**
   * **A task is searchable too**. A task has no occurrence and no
   * grid block, so choosing one cannot move the calendar; it opens the Tasks
   * pane and lands on the row — the same "you end up on the thing" the event
   * popover gives, in the surface a task actually has.
   */
  test('a task result opens the Tasks pane on its row', async ({ page }) => {
    await writable(page);
    const title = await page.locator('h1').textContent();

    await page.keyboard.press('/');
    await field(page).fill('milk');
    await expect(results(page)).toHaveCount(1);
    await expect(results(page).first()).toContainText('Buy milk');
    await results(page).first().getByRole('option').click();

    await expect(search(page), 'search does not linger').toHaveCount(0);
    const side = page.getByRole('complementary', { name: 'Tasks' });
    await expect(side).toBeVisible();
    await expect(page.locator('#task-11')).toHaveClass(/flash/);
    expect(await page.locator('h1').textContent(), 'a task has no date to move to').toBe(title);
  });

  /**
   * The headings name a kind only when there is another to tell it from: a
   * lone section carries none, and both appear together when both match.
   */
  test('two headings when one query matches both kinds, none for a lone kind', async ({ page }) => {
    await writable(page);
    await page.keyboard.press('/');

    await field(page).fill('milk'); // a task, and no event
    await expect(search(page).getByRole('heading', { name: 'Tasks' })).toHaveCount(0);

    // `e` is in "Standup review" and "Dentist", and in "Ship the release" and
    // "Answer the issue" — both kinds, so both headings appear.
    await field(page).fill('e');
    await expect(search(page).getByRole('heading', { name: 'Events' })).toBeVisible();
    await expect(search(page).getByRole('heading', { name: 'Tasks' })).toBeVisible();
  });

  // --- The filmstrip toggle (spec §1-§6) -----------------------------------

  const toggle = (page: Page) => page.getByRole('button', { name: 'List view' });
  const rows = (page: Page) => page.locator('.srow');

  /** The app, opened and settled far enough that a bare keypress can land —
   *  same mount race every spec in this file guards against, and the same
   *  witness (`.vswitch`, which the same mount attaches the key handler with).
   *  Waiting for the toggle as well, because it is only rendered once the
   *  stored preference has been read. */
  const opened = async (page: Page, fixture = 'default') => {
    await page.goto(app(fixture));
    await expect(page.locator('.vswitch button')).toHaveCount(5);
    await expect(toggle(page)).toBeVisible();
  };

  test('F draws the period as a list, and F again puts the grid back', async ({ page }) => {
    await opened(page);
    await expect(page.locator('.ev')).toHaveCount(1);

    await page.keyboard.press('f');
    await expect(rows(page)).toHaveCount(1);
    await expect(rows(page)).toHaveText(/2024-01-29/);
    // The grid is *gone*, not merely covered: `WeekGrid`'s own scrolling body.
    await expect(page.getByTestId('week-body')).toHaveCount(0);
    await expect(page.locator('.ev')).toHaveCount(0);

    await page.keyboard.press('f');
    await expect(page.locator('.ev')).toHaveCount(1);
    await expect(rows(page)).toHaveCount(0);
  });

  test('Today reveals the NOW row in list view', async ({ page }) => {
    await page.clock.setFixedTime(APP_MON + 20 * 3_600_000);
    await page.setViewportSize({ width: 900, height: 260 });
    await opened(page);
    await page.keyboard.press('f');

    const strip = page.locator('.strip');
    const marker = strip.locator('.nowrow');
    await expect(marker).toHaveCount(1);
    await strip.evaluate((el) => {
      (el as HTMLElement).style.flex = 'none';
      (el as HTMLElement).style.height = '30px';
      el.scrollTop = 0;
    });
    await expect.poll(async () => {
      const viewport = await strip.boundingBox();
      const now = await marker.boundingBox();
      return !!viewport && !!now && now.y > viewport.y + viewport.height;
    }).toBe(true);

    await page.keyboard.press('t');
    await expect.poll(async () => {
      const viewport = await strip.boundingBox();
      const now = await marker.boundingBox();
      return !!viewport && !!now
        && now.y >= viewport.y
        && now.y + now.height <= viewport.y + viewport.height;
    }).toBe(true);
  });

  test('the control and the key are the same switch', async ({ page }) => {
    await opened(page);
    await toggle(page).click();
    await expect(toggle(page)).toHaveAttribute('aria-pressed', 'true');
    await expect(rows(page)).toHaveCount(1);

    // …and the key turns off what the click turned on, so the two really are
    // one piece of state rather than two that agree by coincidence.
    await page.keyboard.press('f');
    await expect(toggle(page)).toHaveAttribute('aria-pressed', 'false');
    await expect(rows(page)).toHaveCount(0);
  });

  test('turning it on stores it', async ({ page }) => {
    await opened(page);
    expect(await settingValues(page, 'listMode')).toHaveLength(0);
    await page.keyboard.press('f');
    await expect(rows(page)).toHaveCount(1);
    expect(await settingValues(page, 'listMode')).toEqual([true]);
  });

  /**
   * **The one assertion a single session cannot make** (spec §7).
   *
   * A test that flips the toggle and looks at the screen proves a variable
   * changed. Only ending the session and starting another can tell that from a
   * stored preference — so this reloads the page, which throws away every
   * `$state` in the app and re-runs the harness from scratch, and then asserts
   * the list is *already* there before anything has been clicked.
   *
   * The stub's settings outlive the reload for exactly this reason; see
   * `loadSettings` in `harness/tauri.ts`. A stub that seeded the value instead
   * would pass this against an app that never wrote anything.
   */
  test('the choice survives a restart', async ({ page }) => {
    await opened(page);
    await page.keyboard.press('f');
    await expect(rows(page)).toHaveCount(1);

    await page.reload();
    await expect(page.locator('.vswitch button')).toHaveCount(5);
    await expect(rows(page), 'the list did not survive the reload').toHaveCount(1);
    await expect(toggle(page)).toHaveAttribute('aria-pressed', 'true');
    await expect(page.locator('.ev')).toHaveCount(0);

    // And off again, which is the half that says the *value* was stored rather
    // than the app having learned to always open as a list.
    await page.keyboard.press('f');
    await expect(page.locator('.ev')).toHaveCount(1);
    await page.reload();
    await expect(page.locator('.vswitch button')).toHaveCount(5);
    await expect(page.locator('.ev')).toHaveCount(1);
    await expect(rows(page)).toHaveCount(0);
  });

  /**
   * A choice made while the stored one is still loading is the one that stands.
   *
   * `F` works the instant `<svelte:window>` is listening, and `get_settings` is
   * a round trip. Without a supersession stamp the read — which describes the
   * world *before* the keystroke — lands afterwards and puts the calendar back,
   * having also silently disagreed with the row `listMode` wrote in the
   * meantime. The user sees the key not working.
   *
   * The read is armed through `addInitScript` rather than through the harness,
   * because the one worth holding is issued on mount, before `window.__harness`
   * exists for a spec to call.
   */
  test('a choice made while the stored one is still loading is not undone by it', async ({ page }) => {
    await page.addInitScript(() => { (window as any).__holdSettings = true; });
    await page.goto(app());
    await expect(page.locator('.vswitch button')).toHaveCount(5);

    await page.keyboard.press('f');
    await expect(rows(page)).toHaveCount(1);

    // Now the parked answer lands, saying "grid" — the truth as of the question
    // it was asked, and stale by one keystroke.
    await page.evaluate(() => window.__harness.releaseSettings());
    await expect(rows(page), 'the stale read undid the keystroke').toHaveCount(1);
    await expect(toggle(page)).toHaveAttribute('aria-pressed', 'true');
    // …and the write that keystroke made is what survives to the next launch.
    expect(await settingValues(page, 'listMode')).toEqual([true]);
  });

  /**
   * `viewChoices`'s reason, `a choice made while the stored one is still
   * loading is not undone by it` for the view switcher: the number keys work
   * the instant `<svelte:window>` is listening, well before the startup
   * `get_settings` read — which seeds `view` from the stored default — has
   * landed. Without the same supersession stamp, that stale read would put
   * the calendar back on Week the moment it resolved.
   */
  test('a view picked while the stored default is still loading is not undone by it', async ({ page }) => {
    await page.addInitScript(() => { (window as any).__holdSettings = true; });
    await page.goto(app());
    await expect(page.locator('.vswitch button')).toHaveCount(5);

    await page.keyboard.press('3'); // Month
    await expect(page.locator('.vswitch button.active')).toHaveText('Month');

    // Now the parked answer lands, saying "Week" — the stored default as of
    // the question it was asked, stale by one keystroke.
    await page.evaluate(() => window.__harness.releaseSettings());
    await expect(
      page.locator('.vswitch button.active'), 'the stale read undid the keystroke',
    ).toHaveText('Month');
  });

  test('the choice follows the user across views', async ({ page }) => {
    // Spec §4: it is how you read the calendar, not a per-visit decision.
    await opened(page);
    await page.keyboard.press('f');
    await expect(rows(page)).toHaveCount(1);

    await page.keyboard.press('3'); // Month
    await expect(page.locator('.mrow'), 'Month must not draw its grid').toHaveCount(0);
    // `busyDayMonth`'s one populated cell, four timed events on Mon 10 Aug.
    await expect(page.locator('.sday')).toHaveCount(1);
    await expect(rows(page)).toHaveCount(4);

    await page.keyboard.press('1'); // Day
    await expect(page.getByTestId('week-body')).toHaveCount(0);
    await expect(page.locator('.strip')).toHaveCount(1);
  });

  /**
   * Spec §2: the toggle is **absent** in Year and Big Year rather than present
   * and inert — and `F` is absent with it, since a key that stored a preference
   * in the one view offering no way to see or undo it would be worse than the
   * control it duplicates.
   *
   * The honest probe **adds** rather than deletes (testing standard §3): the
   * rule is enforced by markup that is not there, so the mutation is `'year'`
   * and `'bigyear'` appended to `LISTABLE_VIEWS` in `filmstrip.ts`.
   */
  for (const [key, view, grid] of [['4', 'year', '.ygrid'], ['5', 'bigyear', '.ribbon']] as const) {
    test(`the toggle is absent in ${view} view, and F does nothing there`, async ({ page }) => {
      await opened(page);
      await page.keyboard.press(key);
      await expect(page.locator(grid)).toHaveCount(1);
      await expect(toggle(page)).toHaveCount(0);

      await page.keyboard.press('f');
      // Nothing on screen changed…
      await expect(page.locator(grid)).toHaveCount(1);
      await expect(page.locator('.strip')).toHaveCount(0);
      // …**and nothing was stored**, which is the half a look at the screen
      // cannot make: a view that simply has no list to draw would satisfy the
      // assertions above while the preference had already been flipped
      // underneath it. Proved by an absence, per testing standard §7.
      expect(await settingValues(page, 'listMode')).toHaveLength(0);

      // Back to a view that has one, and it is still a grid.
      await page.keyboard.press('2');
      await expect(page.locator('.ev')).toHaveCount(1);
      await expect(page.locator('.strip')).toHaveCount(0);
    });
  }

  test('a row opens the same popover the grid does', async ({ page }) => {
    // Spec §6: no second way to reach an event's detail. Same `openOccurrence`,
    // so the same `event_detail` round trip and the same panel.
    await opened(page);
    await page.keyboard.press('f');
    await rows(page).first().click();
    await expect(page.getByRole('dialog', { name: weekLabel(W1) })).toBeVisible();
    expect(await callsTo(page, 'event_detail')).toHaveLength(1);
  });

  test('a drag in list mode writes nothing, because there is no drag', async ({ page }) => {
    // Spec §6: a list has no geometry to drop onto, so the handlers do not
    // exist — not disabled, absent. Witnessed by an absence (testing standard
    // §7): the same press-move-release that moves a block in the grid, and no
    // request at all.
    await opened(page);
    await page.keyboard.press('f');
    const row = rows(page).first();
    const box = (await row.boundingBox())!;

    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2 + 160, { steps: 12 });
    await page.mouse.up();

    expect(await callsTo(page, 'update_event')).toHaveLength(0);
    // The row is still where it was — nothing moved it, and nothing offered to.
    await expect(rows(page)).toHaveCount(1);
  });

  test('n still opens the form while the calendar is a list', async ({ page }) => {
    // Spec §6: creating still works through `n` and through the form.
    await opened(page, 'writable');
    await page.keyboard.press('f');
    await expect(page.locator('.strip')).toHaveCount(1);
    await page.keyboard.press('n');
    await expect(newForm(page)).toBeVisible();
  });

  test('edit and delete are hidden when can_edit is false', async ({ page }) => {
    // The default scenario's one event takes `detail()`'s own `can_edit: false`
    // — which is why that default is `false` (see fixtures.ts): a fixture list
    // that were editable throughout would satisfy the "shown" specs above by
    // itself, and a `can_edit` check nobody wrote would look implemented.
    await page.goto(app());
    await page.locator('.ev').click();
    await expect(page.locator('.pop')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Edit' })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Delete' })).toHaveCount(0);

    // **Guest-list spec §5's `can_edit` rule, and it is this same gate.**
    // Editing the guest list lives in the edit form and nowhere else, so an
    // event that offers no Edit offers no way to reach it — asserted here
    // rather than as a second flag on the form, which would be a rule that is
    // always true in the app and therefore untestable against anything real.
    await expect(page.getByTestId('guests')).toHaveCount(0);
  });

  test('a theme-changed event repaints without a reload', async ({ page }) => {
    await page.goto(app());
    await page.evaluate(() =>
      window.__harness.emit('theme-changed', {
        bg: '#fdfdfb', surface: '#ffffff', text: '#1a1a1a',
        muted: '#6b6b70', accent: '#c04a2b', is_dark: false,
      }),
    );
    await expect
      .poll(() =>
        page.evaluate(() =>
          document.documentElement.style.getPropertyValue('--accent').trim(),
        ),
      )
      .toBe('#c04a2b');
  });

  test('the accent chooses its own ink, against the fill and not the theme', async ({ page }) => {
    // Text on an accent fill used to be `var(--bg)` — right whenever the
    // background happened to contrast with the accent, wrong the day a light
    // theme carried a light accent. Both palettes below are light; only the
    // accent differs. If the ink followed `is_dark` instead of the fill's own
    // luminance, the two assertions could not both hold.
    await page.goto(app());
    const onAccent = () => page.evaluate(() =>
      document.documentElement.style.getPropertyValue('--on-accent').trim());

    await page.evaluate(() => window.__harness.emit('theme-changed', {
      bg: '#fdfdfb', surface: '#ffffff', text: '#1a1a1a',
      muted: '#6b6b70', accent: '#e0af68', is_dark: false,
    }));
    await expect.poll(onAccent).toBe('var(--ink-on-light)');

    await page.evaluate(() => window.__harness.emit('theme-changed', {
      bg: '#fdfdfb', surface: '#ffffff', text: '#1a1a1a',
      muted: '#6b6b70', accent: '#3b2a5a', is_dark: false,
    }));
    await expect.poll(onAccent).toBe('var(--ink-on-dark)');
  });

  test('color-scheme follows the palette, so engine chrome matches the theme', async ({ page }) => {
    // The scrollbar is the one piece of the window omacal does not paint: the
    // engine draws it from `color-scheme`, which no published variable
    // reaches. Left unset it defaults to light — which is how a dark calendar
    // shipped with a white scrollbar on macOS. Inline style rather than
    // computed, like the `--accent` assertion above: `setPalette` writing it
    // onto :root is the contract under test.
    await page.goto(app());
    await expect
      .poll(() => page.evaluate(() => document.documentElement.style.colorScheme))
      .toBe('dark');

    // Both directions, because `is_dark: false` must mean light chrome — dark
    // scrollbars on a light Omarchy theme would be this bug mirrored.
    await page.evaluate(() =>
      window.__harness.emit('theme-changed', {
        bg: '#fdfdfb', surface: '#ffffff', text: '#1a1a1a',
        muted: '#6b6b70', accent: '#c04a2b', is_dark: false,
      }),
    );
    await expect
      .poll(() => page.evaluate(() => document.documentElement.style.colorScheme))
      .toBe('light');
  });

  test('a theme with a style sets the knobs, and the next theme removes them', async ({ page }) => {
    // Daylight is the one palette that carries `style`; everything else
    // must leave the stylesheets on their own fallbacks, which is what keeps
    // the other themes pixel-identical. Removal is the half that can rot: a
    // `setPalette` that only ever wrote would leave Daylight's bolder blocks
    // on every theme chosen after it. Today's column is the exception that
    // proves the rule: it is not a knob of its own but replaces
    // `--today-tint`, so it goes back to that variable's stock value.
    await page.goto(app());
    const knobs = () => page.evaluate(() => {
      const s = document.documentElement.style;
      return ['--event-tint', '--event-tint-hover', '--event-spine-width',
              '--event-title-weight', '--event-chip-weight', '--event-ink',
              '--event-sub-opacity', '--heading-size', '--heading-weight',
              '--title-year', '--today-tint'].map((n) => s.getPropertyValue(n));
    });
    expect((await knobs())[10]).not.toBe('');
    expect((await knobs()).slice(0, 10)).toEqual(Array(10).fill(''));

    await page.evaluate(() => window.__harness.emit('theme-changed', {
      bg: '#ffffff', surface: '#f4f6f9', text: '#14161a', muted: '#5a6270',
      accent: '#d32f3a', is_dark: false,
      style: { tint: 22, spine: 3, title_weight: 600, ink: 48, sub: 85,
               today: '#f2f2f4', heading_size: 24, heading_weight: 700 },
    }));
    await expect.poll(knobs).toEqual(['22%', '31%', '3px', '600', '500', '48%',
                                      '0.85', '24px', '700', 'var(--accent)', '#f2f2f4']);
    // The title keeps its text whole and only the year turns the accent.
    const h1 = page.locator('header h1');
    await expect(h1.locator('.year')).toHaveCSS('color', 'rgb(211, 47, 58)');
    expect(await h1.evaluate((e) => e.textContent)).toMatch(/^[A-Za-z]+\s?\d{4}$/);
    await expect(h1.locator('span:not(.year)').first()).not.toHaveCSS('color', 'rgb(211, 47, 58)');

    // Daylight Dark turns the same knobs to its own values, straight over
    // Daylight's: nothing of the bright one may survive the switch.
    await page.evaluate(() => window.__harness.emit('theme-changed', {
      bg: '#16171a', surface: '#1f2125', text: '#eceef1', muted: '#9aa1ab',
      accent: '#ef5350', is_dark: true,
      style: { tint: 10, spine: 3, title_weight: 600, ink: 42, sub: 85,
               today: '#1e2024', heading_size: 24, heading_weight: 700,
               tint_space: 'srgb-linear', accent_fill: '#d32f3a' },
    }));
    await expect.poll(knobs).toEqual(['10%', '19%', '3px', '600', '500', '42%',
                                      '0.85', '24px', '700', 'var(--accent)', '#1e2024']);
    await expect(h1.locator('.year')).toHaveCSS('color', 'rgb(239, 83, 80)');
    // Its two knobs of its own. A timed block's fill is mixed in linear
    // light, which keeps yellow and orange calendars from going olive over
    // near-black; and the accent's fills (the active view here) take the
    // deeper red, so their text is the light ink rather than dark text on
    // a bright red.
    const extra = () => page.evaluate(() => {
      const s = document.documentElement.style;
      return ['--event-tint-space', '--accent-fill', '--on-accent'].map((n) => s.getPropertyValue(n));
    });
    await expect.poll(extra).toEqual(['srgb-linear', '#d32f3a', 'var(--ink-on-dark)']);
    const probe = (css: string) => page.evaluate((c) => {
      const el = document.createElement('span');
      el.style.color = c;
      document.body.append(el);
      const got = getComputedStyle(el).color;
      el.remove();
      return got;
    }, css);
    // Compared as sRGB channels: the event-transparency rule re-mixes the
    // fill in sRGB, so the block reports `color(srgb …)` whichever space the
    // tint was mixed in, while the probe reports the space it was given.
    const srgb = (css: string) => {
      const m = /^color\((srgb(?:-linear)?) ([\d.e-]+) ([\d.e-]+) ([\d.e-]+)/.exec(css);
      if (!m) return css.match(/[\d.]+/g)!.slice(0, 3).map((v) => Number(v) / 255);
      const ch = m.slice(2, 5).map(Number);
      return m[1] === 'srgb' ? ch : ch.map((v) => (v <= 0.0031308 ? 12.92 * v : 1.055 * v ** (1 / 2.4) - 0.055));
    };
    const block = page.locator('.ev').first();
    const cal = await block.evaluate((el) => getComputedStyle(el).getPropertyValue('--cal').trim());
    const fill = srgb(await block.evaluate((el) => getComputedStyle(el).backgroundColor));
    const linear = srgb(await probe(`color-mix(in srgb-linear, ${cal} 10%, #16171a)`));
    const plain = srgb(await probe(`color-mix(in srgb, ${cal} 10%, #16171a)`));
    fill.forEach((v, i) => expect(v).toBeCloseTo(linear[i], 2));
    expect(Math.max(...fill.map((v, i) => Math.abs(v - plain[i])))).toBeGreaterThan(0.02);
    const view = page.locator('.vswitch button.active');
    await expect(view).toHaveCSS('background-color', 'rgb(211, 47, 58)');
    await expect(view).toHaveCSS('color', await probe('var(--ink-on-dark)'));

    await page.evaluate(() => window.__harness.emit('theme-changed', {
      bg: '#fdfdfb', surface: '#ffffff', text: '#1a1a1a',
      muted: '#6b6b70', accent: '#c04a2b', is_dark: false,
    }));
    await expect.poll(knobs).toEqual([...Array(10).fill(''), 'rgba(0,0,0,.025)']);
    // And neither of Daylight Dark's own survives: the mix is sRGB again and
    // the accent fills with the accent.
    await expect.poll(extra).toEqual(['', '#c04a2b', 'var(--ink-on-dark)']);
    await expect(view).toHaveCSS('background-color', 'rgb(192, 74, 43)');
  });
});

// The grid, the popover and the form must name the SAME day for an all-day
// event on a foreign-zone calendar — and it must be the **calendar's** day.
//
// Plan 6 deliberately did not write this spec: every app fixture was a UTC
// calendar in a UTC browser, where the stored midnight, the column it falls in
// and the date it reads back as are all one thing, so an agreement assertion
// would have been satisfied by the fixture rather than by the app. Plan 7's
// placement fix is what makes it a real claim, and this is where the three
// consumers of an all-day date meet: the chip's column comes from
// `commands::all_day_columns`, the popover's day from `EventDetail.start_date`,
// and the form's from `valueFromDetail` reading that same field. All three
// bottom out in `write::all_day_span_dates`.
//
// Both zones are load-bearing, and the pairing is asymmetric (see
// `crossZoneWeek` in fixtures.ts): `Pacific/Auckland` (+12) separates the
// *calendar* side, `Europe/Sofia` (+3) the *display* side, and a UTC browser
// separates neither — which is why this describe overrides the project's own
// `timezoneId` rather than reusing it.
test.describe('App: an all-day event on a calendar east of the display', () => {
  test.use({ timezoneId: 'Europe/Sofia' });

  test.beforeEach(async ({ page }) => {
    // Before `goto`, not after: `App` reads `Date.now()` on mount to pick the
    // week it opens on, and the harness refuses any week but the fixture's.
    await page.clock.setFixedTime(XZONE_NOW);
  });

  /** The same capture `callsTo` inside the `App` describe reads, redeclared
   *  here rather than hoisted: that one is scoped to its own describe, and a
   *  shared helper would have to move above both for one caller. */
  const weekRequests = (page: Page): Promise<any[]> =>
    page.evaluate(() =>
      window.__harness.calls.filter((c) => c.cmd === 'get_week').map((c) => c.args),
    );

  /** The columns the chip actually overlaps on screen, and each one's own
   *  `start_ms`.
   *
   *  Geometry, not `lane.start_col` read back out of the fixture: the claim is
   *  which day of the week the user sees the chip under, and the band and the
   *  body are two separate CSS grids that only line up because both reserve the
   *  same 44px gutter. Reading the number back would assert the fixture against
   *  itself and would not notice the two drifting apart.
   *
   *  A pixel of tolerance either side: a chip carries a 2px right margin and
   *  column edges are fractional, so a strict comparison would be reporting
   *  subpixel rounding rather than placement. It is far smaller than the ~176px
   *  column it would have to swallow to hide a one-column error. */
  const columnsUnderTheChip = (page: Page) =>
    page.evaluate(() => {
      const chip = document.querySelector('.chip')!.getBoundingClientRect();
      return [...document.querySelectorAll('.col')]
        .map((c) => ({
          startMs: Number((c as HTMLElement).dataset.startMs),
          box: c.getBoundingClientRect(),
        }))
        .filter(({ box }) => chip.left < box.right - 1 && chip.right > box.left + 1)
        .map(({ startMs }) => startMs);
    });

  test('the chip is drawn under the day its own calendar names, and its popover names that same day', async ({ page }) => {
    await page.goto('/tests/harness/index.html?c=App&f=cross-zone');
    await expect(page.locator('.chip')).toHaveText('Berlin trip');

    // The fixture's own premise, all four legs, read in the page so the
    // browser's real zone answers rather than Node's. Without every one of
    // these the assertions below are satisfied by the fixture rather than by
    // the app.
    const premise = await page.evaluate(
      ([stored, weekStart]) => {
        const dateIn = (ms: number, tz?: string) => {
          const p = Object.fromEntries(
            new Intl.DateTimeFormat('en-US',
              { timeZone: tz, year: 'numeric', month: '2-digit', day: '2-digit' })
              .formatToParts(new Date(ms)).map((x) => [x.type, x.value]));
          return `${p.year}-${p.month}-${p.day}`;
        };
        const wednesday = weekStart + 2 * 24 * 3_600_000;
        return {
          browserZone: Intl.DateTimeFormat().resolvedOptions().timeZone,
          calendarReadsTheEvent: dateIn(stored, 'Pacific/Auckland'),
          displayReadsTheEvent: dateIn(stored),
          displayReadsWednesday: dateIn(wednesday),
          utcReadsWednesday: dateIn(wednesday, 'UTC'),
        };
      },
      [XZONE_STORED_START, XZONE_WEEK_START],
    );
    // `test.use` actually took. Under the project's default UTC browser this
    // whole spec would still pass its grid half and prove nothing about the
    // display side, so it is checked rather than assumed.
    expect(premise.browserZone).toBe('Europe/Sofia');
    // The stored instant really is midnight on 12 Aug in the calendar's own
    // zone — i.e. this fixture describes an all-day event that can exist.
    expect(premise.calendarReadsTheEvent).toBe(XZONE_DAY);
    // …and the display reads that same instant as the day before. A calendar
    // zone that agreed with the display could not see this defect at all.
    expect(premise.displayReadsTheEvent).toBe(XZONE_DISPLAY_MISREADING);
    // The display side. Sofia's Wednesday midnight is still Tuesday in UTC, so
    // a column's date has to be read in the display zone — from a UTC browser
    // these two are the same string and nothing separates them.
    expect(premise.displayReadsWednesday).toBe(XZONE_DAY);
    expect(premise.utcReadsWednesday).toBe(XZONE_DISPLAY_MISREADING);

    // And the week on screen is the week the fixture describes: the harness
    // refuses any other, but a refusal surfaces as an error banner rather than
    // a failure, so the request is asserted here too.
    const weeks = await weekRequests(page);
    expect(weeks.map((a) => a.weekStartMs)).toEqual([XZONE_WEEK_START]);

    // The grid half: one column, and it is the calendar's day. The old
    // placement drew this chip across columns 1 and 2 — Tue *and* Wed, a
    // two-day bar for a one-day event — so "exactly one" is as load-bearing as
    // "which one".
    const columns = await columnsUnderTheChip(page);
    expect(columns).toHaveLength(1);
    const chipColumnMs = columns[0];

    // The popover half.
    await page.locator('.chip').click();
    await expect(page.getByRole('dialog', { name: 'Berlin trip' })).toBeVisible();

    const said = await page.evaluate(
      (ms) => ({
        popover: document.querySelector('.when')!.textContent!.trim(),
        column: new Date(ms).toLocaleDateString([],
          { weekday: 'short', month: 'short', day: 'numeric' }),
      }),
      chipColumnMs,
    );

    // The agreement itself: the day the popover names *is* the day the column
    // the chip sits in names, both spelled the way the app spells them.
    expect(said.popover).toBe(said.column);
    // And an absolute value on both, so two wrong-but-equal answers cannot
    // satisfy the line above.
    expect(said.popover).toBe('Wed, Aug 12');
    // Which is the *calendar's* date, not the display's reading of the stored
    // instant — the column the chip used to be drawn under.
    expect(said.popover).not.toContain('Aug 11');
  });

  test('the edit form opens on that same day too', async ({ page }) => {
    // The third consumer of the same date, and the one an edit actually saves
    // through: `valueFromDetail` reads `detail.start_date` rather than deriving
    // a day from an instant.
    await page.goto('/tests/harness/index.html?c=App&f=cross-zone');
    await expect(page.locator('.chip')).toHaveText('Berlin trip');

    await page.locator('.chip').click();
    await page.getByRole('button', { name: 'Edit' }).click();

    const form = page.getByRole('dialog', { name: 'Edit event' });
    await expect(form).toBeVisible();
    // `First day`/`Last day`, not `Date`/`End date`: those labels are the
    // all-day branch of the form, so finding them at all proves the branch
    // under test is the one on screen.
    await expect(form.getByLabel('First day', { exact: true })).toHaveValue(XZONE_DAY);
    // Inclusive, so a one-day event names the same date twice — never the
    // exclusive 13th the stored `end_ms` points at, which is what this line
    // catches (measured: replacing `end_date` with that exclusive date fails
    // here).
    //
    // What it cannot catch, in *this* zone pair, is `endDate` going back to a
    // reading of `end_ms` in the browser's zone. Auckland's exclusive end is
    // 2026-08-12T12:00Z; Sofia reads that as the 12th, which is also the answer
    // the inclusive-end derivation gives — the wrong zone and the missing
    // "one day back" cancel exactly. That is the UI-side mirror of the ledger's
    // rule that Auckland witnesses the calendar zone but never the end of a
    // span. `eventform.spec.ts`'s "a one-day trip on a calendar west of the
    // browser keeps its last day" (New York calendar, Tokyo browser) is the
    // test that does catch it, and it fails under exactly that mutation.
    await expect(form.getByLabel('Last day', { exact: true })).toHaveValue(XZONE_DAY);
  });
});

/**
 * Height, and who is entitled to it.
 *
 * Reported from the running app: on a tall display Big Year stopped about 95px
 * short of the bottom of the window. There was no flex chain — `main` had a
 * padding and nothing else, `html`/`body`/`#app` had no height rules at all,
 * and each view sized itself off the window with its own guess at what
 * surrounded it (`calc(100vh - 150px)` in three of them, `- 190px` in the
 * ribbon). Measured against `c76de53` at 1920x1080, every one of those guesses
 * was too big, and by a different amount: Week left 42px of the window
 * unclaimed, Month 69px, Year 79px and Big Year 123px with no legend on it.
 * None of the figures moved with the viewport, which is the signature of a
 * constant rather than a layout.
 *
 * These live at App level rather than in `components.spec.ts` because the
 * chrome is the whole subject: a view mounted on its own has no `Header` above
 * it and no `main` around it, so it is the one place the property cannot be
 * observed. `components.spec.ts`'s BigYearRibbon block covers what App's own
 * `get_big_year` stub cannot — a ribbon with a legend under its rows.
 */
test.describe('App: a view claims the height the window leaves it', () => {
  test.beforeEach(async ({ page }) => {
    await page.clock.setFixedTime(APP_NOW);
  });

  /**
   * The last y-coordinate a view is entitled to: the bottom of the *window*,
   * less `main`'s own `padding-bottom`, which is the only thing allowed to sit
   * below a view.
   *
   * Measured against `window.innerHeight`, and never against `main`'s own box.
   * A first pass at these specs did the latter — `main.getBoundingClientRect()
   * .bottom - paddingBottom`, which reads like the same thing and is not. With
   * the old rules reinstated `main` has no height of its own; it is a block
   * element sized by its contents, so "the bottom of `main`" is *defined* by
   * wherever the view happens to stop, and the difference between the two is
   * zero for any view whatsoever — including one leaving 123px of the window
   * empty underneath it. Measured, rather than reasoned about after the fact:
   * against that reference six of these seven specs passed with the defect
   * fully reinstated.
   */
  const mainContentBottom = (page: Page) =>
    page.locator('main').evaluate(
      (el) => window.innerHeight - parseFloat(getComputedStyle(el).paddingBottom),
    );

  const bottomOf = (page: Page, sel: string) =>
    page.locator(sel).evaluate((el) => el.getBoundingClientRect().bottom);

  /**
   * Open the app at `size` and switch to the view `key` selects.
   *
   * The `h1` wait is not decoration. `App` listens for keys on
   * `<svelte:window>`, so the listener does not exist until it has mounted, and
   * a `press` issued before that is delivered to a page that drops it — the
   * view never changes and the spec then times out waiting for a selector that
   * belongs to the view it asked for. Every other keyboard spec in this file
   * happens to await something first; these had nothing to await, which is how
   * it surfaced here rather than there.
   */
  async function open(page: Page, size: { width: number; height: number }, key: string) {
    await page.setViewportSize(size);
    await page.goto(app());
    await expect(page.locator('h1')).toBeVisible();
    await page.keyboard.press(key);
  }

  /** A tall window — the shape the defect was reported on. Any height well
   *  clear of what the old constants subtracted works; the point is that the
   *  slack below a view used to be the same number at every size. */
  const TALL = { width: 1280, height: 1600 };

  // Each view's last root element, which is the one that has to reach the
  // bottom, plus something inside it to wait on. `.body` for Week rather than
  // `.grid`, because WeekGrid has three roots and two of them carry `.grid` —
  // the day-name row and the scroller; the wait is on the inner selector for
  // the same reason, since `.grid` is ambiguous until Month is actually on
  // screen and a strict-mode violation is a confusing way to learn that.
  const LAST_ROOT: Array<[string, string, string, string]> = [
    ['Week', '2', '.body', '.col'],
    ['Month', '3', '.grid', '.mrow'],
    ['Year', '4', '.ygrid', '.ymonth'],
  ];

  for (const [name, key, sel, ready] of LAST_ROOT) {
    test(`${name} reaches the bottom of a tall window`, async ({ page }) => {
      await open(page, TALL, key);
      await expect(page.locator(ready).first()).toBeVisible();
      // Signed on purpose in the message: positive is the defect (a view
      // stopping short), negative would be a view overflowing `main`, and the
      // two want different fixes.
      const slack = (await mainContentBottom(page)) - (await bottomOf(page, sel));
      expect(Math.abs(slack)).toBeLessThanOrEqual(1);
    });
  }

  // The list is the fifth thing `main` can hold, and it hangs off the same
  // `flex: 1`. Not in the loop above because reaching it takes a second step —
  // the toggle — rather than a view key.
  //
  // Its own failure shape is the one Plan 11 fixed for the other four, one
  // direction over: a `.strip` that does not stretch is content-sized, so a
  // list longer than the window overflows `main` and the **window** scrolls by
  // however much it overran. `main` is `height: 100%` with `box-sizing:
  // border-box`, so that is a scrollbar on the whole app rather than on the
  // list.
  test('the list reaches the bottom of a tall window too', async ({ page }) => {
    await open(page, TALL, '2');
    await expect(page.locator('.col')).toHaveCount(7);
    await page.getByRole('button', { name: 'List view' }).click();
    await expect(page.locator('.strip')).toHaveCount(1);

    const slack = (await mainContentBottom(page)) - (await bottomOf(page, '.strip'));
    expect(Math.abs(slack)).toBeLessThanOrEqual(1);
    // And the app itself does not scroll — the list scrolls inside its own box.
    const overflowed = await page.evaluate(
      () => document.documentElement.scrollHeight > window.innerHeight + 1,
    );
    expect(overflowed, 'the window scrolls rather than the list').toBe(false);
  });

  // Big Year gets its own rather than joining the loop above, because reaching
  // the bottom is only half of it: `.ribbon` could fill the window while
  // `.rows` inside it stayed at its old 530px and left the slack one level
  // further in. This follows it all the way to the fourteenth row.
  test('Big Year fills a tall window down to its last row', async ({ page }) => {
    await open(page, TALL, '5');
    await expect(page.locator('.rrow')).toHaveCount(14);

    // `.ribbon`'s own padding is the one thing entitled to sit below the last
    // row. Read off the element rather than written here as a 4, so this says
    // "nothing but the padding" instead of "nothing but four pixels".
    const pad = await page.locator('.ribbon').evaluate(
      (el) => parseFloat(getComputedStyle(el).paddingBottom),
    );
    const lastRowBottom = await page.locator('.rrow').last().evaluate(
      (el) => el.getBoundingClientRect().bottom,
    );
    // 123px before this changed, at every window height; `pad` (4px) after.
    const unclaimed = (await mainContentBottom(page)) - lastRowBottom;
    expect(unclaimed).toBeLessThanOrEqual(pad + 1);
  });

  // Plan 4 settled this after a long argument and it is not to be traded away
  // for the fix above: a window too short for fourteen rows scrolls them
  // rather than squeezing them until the day strips disappear.
  //
  // 400px, and not the 720p the requirement is usually stated at, because at
  // 720p there is now nothing to observe. The ribbon used to be handed 530px
  // of rows there against fourteen rows' own 539px minimum, so every row sat
  // clamped at its minimum and 720p *was* the squeeze; claiming the real
  // height moves that to 649px and the rows simply fit. A 720p version of this
  // spec was written first and then deleted, because it could not fail:
  // measured against three separate mutations — `.ribbon` losing its
  // `min-height: 0`, `.rrow`/`.rdays` gaining one, and the pre-fix
  // `calc(100vh - 190px)` reinstated — it passed against all three. App's own
  // `get_big_year` stub returns a ribbon with no pills on it at all, so there
  // is nothing there that a row can be crushed *by*. That 720p still holds is
  // covered where the fixtures to make it bite live: `components.spec.ts`'s
  // "all fourteen rows fit on one screen with no scroll", against a mount box
  // this file's last spec pins to the app's own.
  //
  // Here the scroll is real, and this does fail — measured — the moment
  // `.ribbon` loses its `min-height: 0`: `.ribbon` refuses to shrink below its
  // fourteen rows, overflows `main`, and the rows run off the bottom of the
  // screen with no scroller to reach them.
  test('a window too short for the ribbon scrolls it rather than crushing it', async ({ page }) => {
    await open(page, { width: 1280, height: 400 }, '5');
    await expect(page.locator('.rrow')).toHaveCount(14);

    const overflow = await page.locator('.rows').evaluate((el) => el.scrollHeight - el.clientHeight);
    expect(overflow).toBeGreaterThan(0); // it genuinely has to scroll here

    await page.locator('.rows').evaluate((el) => { el.scrollTop = el.scrollHeight; });
    const reached = await page.evaluate(() => {
      const rows = document.querySelector('.rows')!.getBoundingClientRect();
      const last = document.querySelectorAll('.rrow')[13]!.getBoundingClientRect();
      return last.bottom - rows.bottom;
    });
    expect(Math.abs(reached)).toBeLessThanOrEqual(1);
    // Nothing here asserts the day strips are un-crushed as well, deliberately.
    // The obvious extra line — the strip being at least as tall as the day it
    // draws — could not be shown to fail on its own at this size: giving
    // `.rdays` a `min-height: 0` leaves it at 15px anyway, because `.rrow`
    // still refuses to shrink below its own contents, and giving `.rrow` one
    // too trips the reachability line above first. The crush has a spec that
    // does bite, against a fixture with pills in it to do the crushing:
    // `components.spec.ts`'s "a fully packed row keeps its day strip".
  });

  // `tests/harness/viewbox.ts` carries the one chrome constant left anywhere,
  // because a view mounted standalone has no `Header` to measure and `flex: 1`
  // against a bare `<div>` does nothing. This is what stops it going stale: the
  // app derives the same box at layout time and never states it, so the two can
  // only be compared by measuring the real thing. `.ribbon` is
  // `BigYearRibbon`'s only root and is `flex: 1`, so its height *is* the box
  // `main` leaves a view.
  //
  // If this fails, `Header` has changed height (a wrapped row, a new control)
  // and `APP_CHROME_PX` is the number to update — not this expectation.
  test('a standalone view gets the same box the app gives it', async ({ page }) => {
    await open(page, { width: 1280, height: 720 }, '5');
    await expect(page.locator('.rrow')).toHaveCount(14);
    const viewBox = await page.locator('.ribbon').evaluate(
      (el) => el.getBoundingClientRect().height,
    );
    expect(viewBox).toBeCloseTo(720 - APP_CHROME_PX, 0);
  });
});

/**
 * One band, not two.
 *
 * Reported from the running app, beside macOS Calendar: omacal had a dead
 * title strip with "omacal" centred in it and then its own header underneath,
 * where Calendar has a single band with the traffic lights inline. The fix is
 * `titleBarStyle: "Overlay"` plus `hiddenTitle` in `tauri.conf.json`, which
 * takes the strip away — and takes the only thing the window could be dragged
 * by with it, and leaves macOS drawing its three controls *over* the top-left
 * of the webview.
 *
 * So there are two properties here and they pull in opposite directions: on
 * macOS the header has to start clear of those controls, and on Linux it must
 * not, because `titleBarStyle` is a macOS-only key and Omarchy still has its
 * controls in a strip of their own. Reserving room there is a dead ~60px gap.
 * `status.overlay_titlebar` is the one thing `ui/src` knows about either
 * platform; `src-tauri/src/status.rs` decides it, and
 * `overlay_reserves_room_only_on_macos` there is the other half of this pair.
 *
 * At App level rather than in `components.spec.ts` because the geometry is the
 * subject: what has to clear the controls is the title's distance from the
 * *window's* left edge, and a `Header` mounted on its own has no `main` around
 * it and so no gutter to measure against.
 */
test.describe('App: one band, not two', () => {
  test.beforeEach(async ({ page }) => {
    await page.clock.setFixedTime(APP_NOW);
  });

  /**
   * How far into the webview macOS's own window controls reach, in CSS pixels
   * from its top-left corner.
   *
   * Measured, not taken on trust — the figure this replaced was a guess of 78.
   * An `NSWindow` built exactly as tao builds this app's (`.fullSizeContentView`
   * with `titlebarAppearsTransparent`, which is what tauri-runtime-wry maps
   * `TitleBarStyle::Overlay` to) reports its close, minimise and zoom buttons at
   * x 7..21, 27..41 and 47..61, all of them y 6..22, on macOS 26.3.1. So 61 is
   * where the last of them ends.
   *
   * Deliberately not read from `Header.svelte`'s own padding: that number is
   * what the fix *does*, and this one is the fact it has to be right about.
   */
  const CONTROLS_RIGHT_PX = 61;

  /** Close enough to touching the zoom button to read as a mistake. */
  const MIN_CLEARANCE_PX = 8;

  /** The x the app's own gutter puts content at — `main`'s padding, and on
   *  Linux the whole of what stands between the window edge and the title. */
  const gutterLeft = (page: Page) =>
    page.locator('main').evaluate((el) => {
      const box = el.getBoundingClientRect();
      return box.left + parseFloat(getComputedStyle(el).paddingLeft);
    });

  const leftOf = (page: Page, sel: string) =>
    page.locator(sel).evaluate((el) => el.getBoundingClientRect().left);

  test('the title clears the window controls drawn over it', async ({ page }) => {
    await page.goto(app('overlay-titlebar'));
    await expect(page.locator('h1')).toBeVisible();

    const titleLeft = await leftOf(page, 'h1');
    expect(
      titleLeft,
      `the month title starts at x=${titleLeft}, under macOS's own window controls`,
    ).toBeGreaterThanOrEqual(CONTROLS_RIGHT_PX + MIN_CLEARANCE_PX);

    // And the room is made *inside* the header rather than by indenting the
    // whole app: the grid below keeps the gutter every other view is drawn to.
    expect(titleLeft).toBeGreaterThan(await gutterLeft(page));
  });

  test('no room is reserved when the window controls have a strip of their own', async ({ page }) => {
    await page.goto(app());
    await expect(page.locator('h1')).toBeVisible();

    const gutter = await gutterLeft(page);
    // The premise, without which the assertion below is satisfied by an app
    // that insets *everything* by 76px and still leaves Omarchy a dead gap:
    // the gutter itself has to sit inside the span macOS's controls would
    // occupy, so "flush with the gutter" is genuinely "no room reserved".
    expect(gutter, 'the app gutter is already past where the controls would be')
      .toBeLessThan(CONTROLS_RIGHT_PX);
    expect(
      await leftOf(page, 'h1'),
      'Omarchy has a dead gap at the left of its header',
    ).toBeCloseTo(gutter, 1);
  });

  /**
   * With the title bar gone there is nothing left to move the window by except
   * what the DOM names. Tauri's injected handler (its own
   * `window/scripts/drag.js`) walks the composed path from whatever was
   * pressed and gives up at the first interactive element, so a drag handle is
   * only a handle if it is not itself a control — and a control that became one
   * would stop being clickable.
   */
  test('the header is a drag handle, and none of its controls is', async ({ page }) => {
    await page.goto(app());
    await expect(page.locator('h1')).toBeVisible();

    const handles = await page.evaluate(() => {
      const header = document.querySelector('header')!;
      const all = [
        ...(header.hasAttribute('data-tauri-drag-region') ? [header] : []),
        ...header.querySelectorAll<HTMLElement>('[data-tauri-drag-region]'),
      ];
      return all.map((el) => {
        const b = el.getBoundingClientRect();
        return { tag: el.tagName, width: b.width, height: b.height };
      });
    });

    // Tauri's own list of what blocks a drag, from the script named above.
    const CLICKABLE = ['A', 'BUTTON', 'INPUT', 'SELECT', 'TEXTAREA', 'LABEL', 'SUMMARY'];
    const draggable = handles.filter(
      (h) => !CLICKABLE.includes(h.tag) && h.width > 0 && h.height > 0,
    );
    expect(draggable.length, `the window cannot be moved: handles are ${JSON.stringify(handles)}`)
      .toBeGreaterThan(0);

    const controls = handles.filter((h) => CLICKABLE.includes(h.tag));
    expect(controls, 'a header control was turned into a drag handle and stopped clicking')
      .toEqual([]);

    // A press on the title's own text lands on the handle itself, not on a
    // part inside it: Tauri's script honours a bare attribute only on the
    // element pressed, and the title is drawn as parts so the year can take
    // a colour.
    // Every part is probed, not the box's centre, which can fall on a space.
    const missed = await page.locator('header h1').evaluate((h1) =>
      [...h1.querySelectorAll('span')].filter((s) => {
        const b = s.getBoundingClientRect();
        return document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2) !== h1;
      }).map((s) => s.textContent));
    expect(missed, 'a press on these parts of the title lands on something that is not the drag handle').toEqual([]);
  });

  /**
   * And it has to reach the very top of the window, which is a separate thing
   * from existing.
   *
   * A drag region covers its own box and nothing above it. `main` used to hold
   * 14px of `padding-top` above the header, so the topmost strip of the
   * window — the first place anyone puts the cursor to move a window, and on
   * macOS the strip the traffic lights themselves sit in — belonged to `main`
   * and did nothing. The header carries that padding now.
   *
   * The width half matters as much as the top half: a handle that reaches y=0
   * and is 120px wide is the title on its own, which is not a title bar.
   */
  test('a drag handle reaches the top edge of the window', async ({ page }) => {
    await page.goto(app());
    await expect(page.locator('h1')).toBeVisible();

    const CLICKABLE = ['A', 'BUTTON', 'INPUT', 'SELECT', 'TEXTAREA', 'LABEL', 'SUMMARY'];
    const { topmost, viewportWidth } = await page.evaluate((clickable) => {
      const header = document.querySelector('header')!;
      const all = [
        ...(header.hasAttribute('data-tauri-drag-region') ? [header] : []),
        ...header.querySelectorAll<HTMLElement>('[data-tauri-drag-region]'),
      ];
      const boxes = all
        .filter((el) => !clickable.includes(el.tagName))
        .map((el) => {
          const b = el.getBoundingClientRect();
          return { tag: el.tagName, top: b.top, width: b.width };
        })
        .sort((x, y) => x.top - y.top);
      return { topmost: boxes[0] ?? null, viewportWidth: window.innerWidth };
    }, CLICKABLE);

    expect(topmost, 'there is no non-interactive drag handle at all').not.toBeNull();
    expect(
      topmost!.top,
      `the top ${topmost!.top}px of the window cannot be grabbed to move it`,
    ).toBeLessThanOrEqual(0.5);
    // Not the full width: `main`'s horizontal gutter is still `main`'s, and the
    // outermost pixels of a window are its resize edge anyway. Half is enough
    // to tell a band from a label.
    expect(topmost!.width, 'the only handle reaching the top is too narrow to be a title bar')
      .toBeGreaterThan(viewportWidth / 2);
  });

  /**
   * The trap that `data-tauri-drag-region="deep"` would spring. `deep` hands
   * the whole subtree over, and `CalendarPopover`'s panel opens *inside* the
   * header — so its account labels, calendar names and hint text would drag
   * the window rather than be read. Only the panel's own buttons and
   * checkboxes would still work.
   *
   * `writable`, because the default scenario's `get_calendars` answers with an
   * empty list and the popover then never renders at all.
   */
  test('the calendar panel is text to read, not somewhere to drag the window from', async ({ page }) => {
    await page.goto(app('writable'));
    // Two clicks now: the picker moved behind the hamburger, and it moved
    // *into the menu* — which is still inside `<header>`, so this assertion is
    // about exactly the same ancestry it always was.
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: /^Calendars/ }).click();
    await expect(page.locator('.panel')).toBeVisible();

    const offenders = await page.locator('.panel').evaluate((panel) => {
      const named: string[] = [];
      // Up to and including <header>: an ancestor marked `deep` above the
      // panel is what would swallow it.
      for (let n: HTMLElement | null = panel as HTMLElement; n; n = n.parentElement) {
        if (n.getAttribute('data-tauri-drag-region') === 'deep') named.push(`deep on ${n.tagName}`);
        if (n.tagName === 'HEADER') break;
      }
      // And nothing inside the panel may be a handle in its own right.
      if (panel.hasAttribute('data-tauri-drag-region')) named.push('the panel itself');
      for (const el of panel.querySelectorAll('[data-tauri-drag-region]')) {
        named.push(`.panel ${el.tagName}`);
      }
      return named;
    });

    expect(offenders).toEqual([]);
  });
});

/**
 * The clock format, from the select in Settings to every place the app prints
 * a time.
 *
 * Deliberately end-to-end rather than a second table beside `timefmt.spec.ts`:
 * the arithmetic is proved there, and what can still be wrong here is the
 * wiring — a rune seeded at startup but not on change, a component still
 * carrying its own copy of `hhmm`, a ruler nobody remembered follows the same
 * preference. Each assertion below is a *different component* reading the same
 * setting, which is the only thing this file can say that the unit spec cannot.
 */
test.describe('App: the clock format', () => {
  test.beforeEach(async ({ page }) => {
    await page.clock.setFixedTime(APP_NOW);
  });

  /** The hour ruler down the left of Week, as a plain list of its labels. */
  const ruler = (page: Page) => page.locator('[data-testid="week-body"] .gutter span');

  const chooseFormat = async (page: Page, label: string) => {
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.locator('#time-format').selectOption({ label });
    await page.keyboard.press('Escape');
    await expect(modal).toHaveCount(0);
  };

  test('the ruler and the blocks start on the 24-hour clock', async ({ page }) => {
    await page.goto(app());
    await expect(ruler(page).first()).toHaveText('00');
    await expect(ruler(page).nth(13)).toHaveText('13');
  });

  /**
   * **Without a restart.** `App` seeds the rune once at startup, so a change
   * that only ever reached the database would still pass a test that reloaded
   * the page — and would leave the running app showing the old clock until it
   * was quit. That is what `onsettingschange` is for and what this asserts.
   */
  test('choosing the 12-hour clock repaints the ruler immediately', async ({ page }) => {
    await page.goto(app());
    await expect(ruler(page).first()).toHaveText('00');

    await chooseFormat(page, '1:30 PM');

    await expect(ruler(page).first()).toHaveText('12a');
    await expect(ruler(page).nth(11)).toHaveText('11a');
    await expect(ruler(page).nth(12)).toHaveText('12p');
    await expect(ruler(page).nth(13)).toHaveText('1p');
  });

  /** The choice is a stored preference, not a session variable — the same
   *  claim `listMode` earns its own spec for, and for the same reason: a
   *  variable and a row are indistinguishable until something reloads. */
  test('the chosen clock survives a reload', async ({ page }) => {
    await page.goto(app());
    await chooseFormat(page, '1:30 PM');
    await expect(ruler(page).first()).toHaveText('12a');

    await page.reload();
    await expect(ruler(page).first()).toHaveText('12a');
  });

  /** A second component, reading the same rune. The popover prints the
   *  occurrence's start and end, and it is opened from the grid rather than
   *  constructed here so the path is the one the app actually takes. */
  test('the popover prints its times in the chosen clock', async ({ page }) => {
    await page.goto(app());
    await chooseFormat(page, '1:30 PM');

    await page.locator('.col .ev').first().click();
    const when = page.locator('.pop .when');
    await expect(when).toContainText(/\b(AM|PM)\b/);
    await expect(when).not.toContainText(/\b\d{2}:\d{2}\s*–/);
  });

  /** And back again: a setting that could be turned on and not off is half a
   *  setting, and the 24-hour branch is the one every golden depends on. */
  test('choosing the 24-hour clock puts the ruler back', async ({ page }) => {
    await page.goto(app());
    await chooseFormat(page, '1:30 PM');
    await expect(ruler(page).first()).toHaveText('12a');

    await chooseFormat(page, '13:30');
    await expect(ruler(page).first()).toHaveText('00');
    await expect(ruler(page).nth(13)).toHaveText('13');
  });
});

/**
 * The temperature unit, from the select in Settings to the forecast high in
 * the day headings.
 *
 * Deliberately end-to-end rather than a second table beside
 * `temperature.spec.ts`: the arithmetic is proved there, and what can still be
 * wrong is the wiring. `App` seeds the `tempunit.svelte.ts` rune in **two**
 * places — once from the startup read of settings, once from the settings
 * modal's `onsettingschange` — and `components.spec.ts` reaches neither, since
 * it mounts `WeekGrid` alone and drives the rune directly through
 * `__setTemperatureUnit`. That proves the conversion and nothing about who
 * calls it.
 *
 * The two call sites need separate instruments, because the rune's own default
 * is Celsius: an `App` that never seeded it on startup draws exactly what one
 * that did draws, so the opening headers can witness nothing. Only a session
 * that *begins* with Fahrenheit already stored can tell those apart, which is
 * what the reload case below is for.
 */
test.describe('App: the temperature unit', () => {
  test.beforeEach(async ({ page }) => {
    await page.clock.setFixedTime(APP_NOW);
  });

  /** The forecast highs in Week's day headers. `APP_WEATHER` covers the Monday
   *  the app opens on and no other day, so the count is part of the claim: a
   *  lookup that painted every header the same sky would draw seven of these,
   *  not one. (`components.spec.ts` pins the same premise with `toHaveCount(3)`
   *  against its own three-day fixture.) */
  const highs = (page: Page) => page.locator('.head .wx');

  const chooseUnit = async (page: Page, label: string) => {
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Appearance', exact: true }).click();
    await modal.locator('#temperature-unit').selectOption({ label });
    await page.keyboard.press('Escape');
    await expect(modal).toHaveCount(0);
  };

  test('the headers open on Celsius, on the covered day alone', async ({ page }) => {
    await page.goto(app('weather'));
    await expect(highs(page)).toHaveCount(1);
    await expect(highs(page).first()).toHaveText('31°');
  });

  /**
   * **Without a restart.** 31°C is 87.8°F, so a header that converted an
   * already-rounded 31° would print 87° and redden here — the same pair
   * `components.spec.ts` pins, arriving through the settings modal rather
   * than through a direct call to the rune.
   */
  test('choosing Fahrenheit repaints the day header immediately', async ({ page }) => {
    await page.goto(app('weather'));
    await expect(highs(page).first()).toHaveText('31°');

    await chooseUnit(page, '72°F');

    await expect(highs(page).first()).toHaveText('88°');
  });

  /** And back again: a setting that could be turned on and not off is half a
   *  setting, the rule the clock format above earns its own case for. */
  test('choosing Celsius puts the headers back', async ({ page }) => {
    await page.goto(app('weather'));
    await chooseUnit(page, '72°F');
    await expect(highs(page).first()).toHaveText('88°');

    await chooseUnit(page, '22°C');
    await expect(highs(page).first()).toHaveText('31°');
  });

  /** The **startup** seed, which nothing above can fail against for the reason
   *  the block comment gives. A reload is the only way to begin a session with
   *  the preference already stored — the stub's settings outlive one on
   *  purpose (`loadSettings`, `harness/tauri.ts`). */
  test('the chosen unit survives a reload', async ({ page }) => {
    await page.goto(app('weather'));
    await chooseUnit(page, '72°F');
    await expect(highs(page).first()).toHaveText('88°');

    await page.reload();
    await expect(highs(page).first()).toHaveText('88°');
  });

  /** A second component, reading the same rune. Filmstrip prints the same
   *  forecast high beside its day heading and rounds it with a `formatTemp`
   *  call of its own, so Week being right says nothing about it — and
   *  `components.spec.ts` covers that heading in Celsius only. */
  test('the filmstrip heading follows the chosen unit too', async ({ page }) => {
    await page.goto(app('weather'));
    await chooseUnit(page, '72°F');

    await page.keyboard.press('f');
    await expect(page.locator('.sdate .wx').first()).toHaveText('88°');
  });

  /** The card (2026-09-07): the sky is a button now, and what it opens leads
   *  with the place the forecast is for and how that was decided — a
   *  detected place is a guess from the connection and can be a city off.
   *  `APP_MON` is the app's frozen today, so this is the "now" card. */
  test("clicking the day's sky opens the card, and the card names the place first", async ({ page }) => {
    await page.goto(app('weather'));
    await page.getByRole('button', { name: /^Weather for/ }).first().click();
    const card = page.getByRole('dialog', { name: /^Weather for/ });
    await expect(card).toBeVisible();
    await expect(card).toContainText('Gurugram');
    await expect(card).toContainText("from your connection's location, which may be a city off");
    await expect(card).toContainText('Now, as of 07:15');
    await expect(card).toContainText('26°C');
    await page.keyboard.press('Escape');
    await expect(card).toHaveCount(0);
  });

  test('the card follows the chosen unit, wind included', async ({ page }) => {
    await page.goto(app('weather'));
    await chooseUnit(page, '72°F');
    await page.getByRole('button', { name: /^Weather for/ }).first().click();
    const card = page.getByRole('dialog', { name: /^Weather for/ });
    await expect(card).toContainText('80°F');
    await expect(card).toContainText('3 mph');
  });

  /** The header's own signal: a stale forecast fades its sky, so somebody
   *  notices without opening anything — and the label says why, for a
   *  reader who never sees the fade. The app scenario is fresh, so this
   *  seeds an old fetch and reloads. */
  test('a stale forecast fades the sky in the header, and says why', async ({ page }) => {
    await page.goto(app('weather'));
    const sky = page.getByRole('button', { name: /^Weather for/ }).first();
    await expect(sky).toHaveCSS('opacity', '1');

    await page.evaluate(() => {
      const s = JSON.parse(sessionStorage.getItem('omacal-stub-weather') ?? '{}');
      sessionStorage.setItem('omacal-stub-weather', JSON.stringify({ ...s, staleFetch: true }));
    });
    await page.reload();

    const stale = page.getByRole('button', { name: /^Weather for/ }).first();
    await expect(stale).toHaveAttribute('aria-label', /possibly out of date$/);
    await expect(stale).toHaveCSS('opacity', '0.45');
  });

  /** The filmstrip's heading opens the same card. */
  test('the filmstrip heading opens the card too', async ({ page }) => {
    await page.goto(app('weather'));
    // The week's sky first: it says the forecast has landed and the app has
    // the keyboard, so `f` is heard.
    await expect(page.getByRole('button', { name: /^Weather for/ }).first()).toBeVisible();
    await page.keyboard.press('f');
    await page.locator('.sdate .wx').first().click();
    await expect(page.getByRole('dialog', { name: /^Weather for/ })).toContainText('Gurugram');
  });
});

/**
 * The keyboard sheet, and the table it and the handler both read.
 *
 * The point of the table is that it cannot drift from what the keys actually
 * do, and most of that guarantee is structural rather than testable: `App`
 * dispatches by looking a row up, and `SHORTCUT_ACTIONS` is typed
 * `Record<ShortcutId, …>`, so a row added without a handler does not compile.
 * What is left for a spec is the other end — that the sheet prints every row,
 * and that the keys it prints are the keys that work.
 */
test.describe('App: keyboard event navigation', () => {
  test.beforeEach(async ({ page }) => {
    // Before the first event, so the ordinary traversal specs still start at
    // the top. The late-today spec below advances this same clock to exercise
    // the time-aware entrance separately.
    await page.clock.setFixedTime(APP_MON + 8 * 3_600_000);
    await page.goto(app('keyboard-navigation'));
    // Gate on App having mounted before asserting the cursor's absence. An
    // empty pre-mount document also has no cursor, but does not yet have the
    // window key handler the next line of each test needs.
    await expect(page.locator('.vswitch button.active')).toBeVisible();
    await expect(page.locator('[data-kbd-selected-day]')).toHaveCount(0);
    await expect(page.locator('[data-kbd-selected-event]')).toHaveCount(0);
    await expect(page.locator('.kbd-status')).toHaveCount(0);
  });

  const selectedTitle = (page: Page) =>
    page.locator('[data-kbd-selected-event]');
  const deleteCalls = (page: Page) => page.evaluate(() =>
    window.__harness.calls.filter((call) => call.cmd === 'delete_event_cmd'),
  );

  test('the cursor appears only after keyboard navigation begins', async ({ page }) => {
    await page.keyboard.press('w');
    await expect(page.locator('[data-kbd-selected-day]')).toBeVisible();
    await expect(page.locator('.kbd-status')).toContainText('Selected Tuesday');
  });

  test('w and b select adjacent days', async ({ page }) => {
    await page.keyboard.press('w');
    await expect(page.locator('[data-kbd-selected-day]'))
      .toHaveAttribute('data-start-ms', String(APP_MON + 24 * 3_600_000));

    await page.keyboard.press('b');
    await expect(page.locator('[data-kbd-selected-day]'))
      .toHaveAttribute('data-start-ms', String(APP_MON));
  });

  test('j and k cross day boundaries in event order', async ({ page }) => {
    await page.keyboard.press('j');
    await expect(selectedTitle(page)).toContainText('Plan the launch');
    await page.keyboard.press('j');
    await expect(selectedTitle(page)).toContainText('Review notes');
    await page.keyboard.press('j');
    await expect(selectedTitle(page)).toContainText('Tuesday brief');
    await expect(page.locator('[data-kbd-selected-day]'))
      .toHaveAttribute('data-start-ms', String(APP_MON + 24 * 3_600_000));

    await page.keyboard.press('k');
    await expect(selectedTitle(page)).toContainText('Review notes');
    await page.keyboard.press('k');
    await expect(selectedTitle(page)).toContainText('Plan the launch');
  });

  test('entering a day through its first all-day item reveals its first timed event one hour down', async ({ page }) => {
    await page.keyboard.press('w');
    await page.keyboard.press('j');
    await expect(selectedTitle(page)).toContainText('Tuesday brief');
    await page.keyboard.press('k');
    await expect(selectedTitle(page)).toContainText('Review notes');
    await page.keyboard.press('k');
    await expect(selectedTitle(page)).toContainText('Plan the launch');

    const body = page.getByTestId('week-body');
    await body.evaluate((el) => { el.scrollTop = el.scrollHeight; });
    expect(await body.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);

    await page.keyboard.press('k');
    await expect(selectedTitle(page)).toContainText('All-day planning');
    await expect.poll(() => page.evaluate(() => {
      const viewport = document.querySelector<HTMLElement>('[data-testid="week-body"]')!;
      const firstTimed = [...viewport.querySelectorAll<HTMLElement>('.ev')]
        .find((event) => event.textContent?.includes('Plan the launch'))!;
      const oneHour = viewport.scrollHeight / 24;
      return Math.abs(firstTimed.getBoundingClientRect().top
        - viewport.getBoundingClientRect().top - oneHour);
    })).toBeLessThan(4);
  });

  test('j late today begins with tomorrow instead of replaying past events', async ({ page }) => {
    await page.clock.setFixedTime(APP_MON + 22 * 3_600_000);
    // This row is still visibly part of today, but has no clock position. It
    // must not keep the time-aware entrance on today after every timed event
    // has ended.
    await expect(page.getByText('All-day planning', { exact: true })).toBeVisible();

    await page.keyboard.press('j');
    await expect(selectedTitle(page)).toContainText('Tuesday brief');
    await expect(page.locator('[data-kbd-selected-day]'))
      .toHaveAttribute('data-start-ms', String(APP_MON + 24 * 3_600_000));
  });

  test('j on a future day starts with that day’s first event', async ({ page }) => {
    for (let i = 0; i < 3; i++) await page.keyboard.press('w');

    await page.keyboard.press('j');
    await expect(selectedTitle(page)).toContainText('Off-site');
    await expect(page.locator('[data-kbd-selected-day]'))
      .toHaveAttribute('data-start-ms', String(APP_MON + 3 * 24 * 3_600_000));
  });

  test('k from a selected day begins at its last event, then crosses backward', async ({ page }) => {
    await page.keyboard.press('w');
    await page.keyboard.press('k');
    await expect(selectedTitle(page)).toContainText('Tuesday brief');
    await page.keyboard.press('k');
    await expect(selectedTitle(page)).toContainText('Review notes');
  });

  test('j continues into the first event of the next loaded period', async ({ page }) => {
    for (let i = 0; i < 5; i++) await page.keyboard.press('j');
    await expect(selectedTitle(page)).toContainText('All-day planning');
    await expect(page.locator('[data-kbd-selected-day]'))
      .toHaveAttribute('data-start-ms', String(APP_MON + WEEK));
  });

  test('o and Enter open details, whose own keyboard interaction stays native', async ({ page }) => {
    await page.keyboard.press('j');
    await page.keyboard.press('o');

    const dialog = page.getByRole('dialog', { name: 'Plan the launch' });
    await expect(dialog).toBeVisible();
    await expect(dialog).toBeFocused();

    const join = dialog.getByRole('link', { name: 'Join video call' });
    await join.focus();
    await page.keyboard.press('Enter');
    await expect.poll(() => page.evaluate(() =>
      window.__harness.calls.filter((call) => call.cmd === 'open_conference').length,
    )).toBe(1);

    // `j` belongs to the dialog while its focus is inside: it must not move
    // the calendar cursor behind the still-open details.
    await page.keyboard.press('j');
    await expect(selectedTitle(page)).toContainText('Plan the launch');

    // A disabled control can briefly leave focus on body. The still-open
    // dialog owns bare keys even then; `n` must not create a form behind it.
    await page.evaluate(() => (document.activeElement as HTMLElement)?.blur());
    await page.keyboard.press('n');
    await expect(page.getByRole('dialog', { name: 'New event' })).toHaveCount(0);
    await expect(dialog).toBeVisible();

    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    await page.keyboard.press('Enter');
    await expect(page.getByRole('dialog', { name: 'Plan the launch' })).toBeVisible();
  });

  test('Backspace on the selected event asks before deleting', async ({ page }) => {
    await page.keyboard.press('j');
    await page.keyboard.press('j');
    await expect(selectedTitle(page)).toContainText('Review notes');
    await page.keyboard.press('Backspace');

    const confirm = page.getByRole('dialog', { name: 'Delete event' });
    await expect(confirm).toBeVisible();
    await expect(confirm.locator('h2')).toContainText('Review notes');
    expect(await deleteCalls(page)).toEqual([]);
  });

  /** An event opened from the keyboard gets the fresh copy a click gets:
   *  the popover is drawn from the store at once and then refreshed, so an
   *  answer or a move made elsewhere since the last sync shows. Opened from
   *  the keyboard (or search), it used to stay as the store had it. */
  test('an event opened from the keyboard is refreshed like a clicked one', async ({ page }) => {
    await page.keyboard.press('j');
    await page.keyboard.press('j');
    await page.keyboard.press('Enter');
    await expect(page.getByRole('dialog', { name: 'Review notes' })).toBeVisible();
    await expect.poll(() => page.evaluate(() =>
      window.__harness.calls.filter((c) => c.cmd === 'refresh_event').length)).toBe(1);
  });

  test('Backspace on an open event asks before deleting', async ({ page }) => {
    await page.keyboard.press('j');
    await page.keyboard.press('j');
    await page.keyboard.press('Enter');
    await expect(page.getByRole('dialog', { name: 'Review notes' })).toBeVisible();
    await page.keyboard.press('Backspace');

    const confirm = page.getByRole('dialog', { name: 'Delete event' });
    await expect(confirm).toBeVisible();
    await expect(confirm.locator('h2')).toContainText('Review notes');
    expect(await deleteCalls(page)).toEqual([]);
  });

  /* The ring belongs to the keyboard, so the mouse puts it away (2026-10-14,
     live): one stray `w` used to leave it up for the rest of the session,
     and paging a month carried it onto the same date, where it read as a
     second today. Today's day header is the click — inside the grid, with no
     handler of its own, so nothing but the hide can answer it. */
  test('a mouse click in the grid hides the keyboard selection', async ({ page }) => {
    await page.keyboard.press('w');
    await expect(page.locator('[data-kbd-selected-day]')).toBeVisible();

    await page.locator('.head.today').click();
    await expect(page.locator('[data-kbd-selected-day]')).toHaveCount(0);
    await expect(page.locator('.kbd-status')).toHaveCount(0);
  });

  /* The cursor is hidden, not forgotten, so the next key moves on from where
     it was — Tuesday, then Wednesday — exactly as the very first `w` moves off
     today rather than merely revealing it. */
  test('after a click, the next navigation key brings the selection back', async ({ page }) => {
    await page.keyboard.press('w');
    await page.locator('.head.today').click();
    await expect(page.locator('[data-kbd-selected-day]')).toHaveCount(0);

    await page.keyboard.press('w');
    await expect(page.locator('[data-kbd-selected-day]'))
      .toHaveAttribute('data-start-ms', String(APP_MON + 2 * 24 * 3_600_000));
  });

  test('the Today button hides the keyboard selection', async ({ page }) => {
    await page.keyboard.press('w');
    await expect(page.locator('[data-kbd-selected-day]')).toBeVisible();

    await page.getByRole('button', { name: 'Today', exact: true }).click();
    await expect(page.locator('[data-kbd-selected-day]')).toHaveCount(0);
  });

  /* The gesture in the report itself: a stray key, then the header's arrows
     to page — which carried the ring onto the same date a period on. */
  test('the header arrows hide the keyboard selection', async ({ page }) => {
    await page.keyboard.press('w');
    await page.getByRole('button', { name: 'Next week' }).click();
    await expect(page.locator('.kbd-status')).toHaveCount(0);
    await expect(page.locator('[data-kbd-selected-day]')).toHaveCount(0);

    await page.keyboard.press('w');
    await expect(page.locator('.kbd-status')).toContainText('Selected');
    await page.getByRole('button', { name: 'Previous week' }).click();
    await expect(page.locator('.kbd-status')).toHaveCount(0);
    await expect(page.locator('[data-kbd-selected-day]')).toHaveCount(0);
  });

  /* `h` and `l` are the keyboard's own arrows, so they page and keep it
     showing. Fails the moment the hide moves into `step`, which all four share. */
  /** `n` and `q` create on the day the keyboard has selected, not on the
   *  day the view is anchored to: moving the selection to Tuesday (`w`) and
   *  pressing `n` used to open a form for Monday, the anchor. */
  test('n and q create on the selected day', async ({ page }) => {
    await page.keyboard.press('w'); // next day: Tuesday 30 January
    await expect(page.locator('.kbd-status')).toContainText('Selected');
    await page.keyboard.press('n');
    const form = page.getByRole('dialog', { name: 'New event' });
    await expect(form.getByLabel('Date', { exact: true })).toHaveValue('2024-01-30');
  });

  /** A shortcut does nothing while a menu or a panel of the header is open:
   *  `n` opened a form behind the open menu, and the view keys moved the
   *  calendar under an open invitation tray or calendar list. */
  test('shortcuts wait while a header menu is open', async ({ page }) => {
    await page.getByRole('button', { name: 'Menu', exact: true }).click();
    await page.keyboard.press('n');
    await expect(page.getByRole('dialog', { name: 'New event' })).toHaveCount(0);
  });

  test('h and l keep the keyboard selection', async ({ page }) => {
    await page.keyboard.press('w');
    await page.keyboard.press('l');
    await expect(page.locator('.kbd-status')).toContainText('Selected');
    await page.keyboard.press('h');
    await expect(page.locator('.kbd-status')).toContainText('Selected');
  });

  /* `t` is the keyboard's own Today: it moves the selection home and keeps it
     showing. Fails the moment the hide moves into `goToday`, which both share. */
  test('t keeps the keyboard selection, back on today', async ({ page }) => {
    await page.keyboard.press('w');
    await page.keyboard.press('t');
    await expect(page.locator('[data-kbd-selected-day]'))
      .toHaveAttribute('data-start-ms', String(APP_MON));
  });

  /* A hidden selection must not be acted on. `deleteSelectedEvent` asks for
     the event's detail synchronously, before its first await, so by the time
     the following `w` has landed any such request is already in the log. */
  test('Backspace does nothing once a click has hidden the selection', async ({ page }) => {
    await page.keyboard.press('j');
    await expect(selectedTitle(page)).toContainText('Plan the launch');
    await page.locator('.head.today').click();
    await expect(page.locator('[data-kbd-selected-day]')).toHaveCount(0);

    await page.keyboard.press('Backspace');
    await page.keyboard.press('w');
    await expect(page.locator('[data-kbd-selected-day]')).toBeVisible();
    expect(await page.evaluate(() =>
      window.__harness.calls.filter((call) => call.cmd === 'event_detail').length,
    )).toBe(0);
    await expect(page.getByRole('dialog', { name: 'Delete event' })).toHaveCount(0);
  });
});

test.describe('App: week panning', () => {
  const callsTo = (page: Page, cmd: string): Promise<any[]> =>
    page.evaluate(
      (c) => window.__harness.calls.filter((call) => call.cmd === c).map((call) => call.args),
      cmd,
    );

  test.beforeEach(async ({ page }) => {
    await page.goto(app('writable'));
    await expect(page.locator('[data-testid="week-body"]')).toBeVisible();
  });

  test('a horizontal wheel slides the week by days and Today re-aligns it', async ({ page }) => {
    // The default scenario rather than the block's `writable`: its stub
    // echoes the week actually asked for, padding and all, which is what a
    // slide into the padding has to be seen against. `writable` answers one
    // fixed week whatever is asked, so it is served unpadded and the grid
    // shows it whole — right for its specs, blind for this one.
    await page.goto(app());
    // The aligned start is whatever the app itself first fetched — this
    // runs on the real clock, so a pinned constant here would be asserting
    // somebody else's week (it was, and failed).
    await expect(page.locator('.col')).toHaveCount(7);
    const [first] = await callsTo(page, 'get_week');
    const aligned = first.weekStartMs;
    // Padded by a week and two days either side (2026-09-03; +2 since a
    // strong swipe pages a whole week), so the slide has columns to reveal;
    // at rest only the window is on the track.
    expect(first.pad).toBe(9);
    await expect(page.locator('.col')).toHaveCount(7);
    const colWidth = (await page.locator('.col').first().boundingBox())!.width;

    await page.locator('[data-testid="week-body"]').hover();
    // Half a column's width of wheel is a day of track — the gain is two, so
    // a week is a swipe and not the width of a touchpad. 0.65 columns of
    // wheel: one day committed as its column is crossed, the rest settling
    // back after the lull. The test environment's zone is UTC, so day
    // arithmetic by constant is safe *here*; the app's own arithmetic goes
    // through Date, as the spec asks.
    await page.mouse.wheel(Math.round(colWidth * 0.65), 0);
    // Mid-gesture the whole payload is on the track, padding included.
    await expect(page.locator('.col')).toHaveCount(25);
    await expect
      .poll(async () => (await callsTo(page, 'get_range')).map((a) => a.dayStartMs))
      .toContain(aligned + 86_400_000);
    const ranges = await callsTo(page, 'get_range');
    // A panned fixed week still shows its full seven days (spec §3), padded.
    expect(ranges[ranges.length - 1]).toMatchObject({ dayCount: 7, pad: 9 });
    // Settled: the window alone again, a day on.
    await expect(page.locator('.col')).toHaveCount(7);
    expect(await page.locator('.col').first().getAttribute('data-start-ms'))
      .toBe(String(aligned + 86_400_000));

    // Today ends the peek: the very next week fetch is the aligned Monday
    // again, through get_week — the pre-pan path, byte for byte.
    const weeksBefore = (await callsTo(page, 'get_week')).length;
    await page.keyboard.press('t');
    await expect
      .poll(async () => (await callsTo(page, 'get_week')).length)
      .toBeGreaterThan(weeksBefore);
    const weeks = await callsTo(page, 'get_week');
    expect(weeks[weeks.length - 1].weekStartMs).toBe(aligned);
  });

  /** A strong swipe is the › button: exactly one week on, from where the
   *  gesture began, however far past a page its momentum would have
   *  carried. Plamen's proposal, 2026-09-15; also #118's week-by-week, with
   *  no setting needed, since a gentle swipe still moves by days. */
  test('a strong horizontal swipe pages exactly one week, as › does', async ({ page }) => {
    await page.goto(app());
    await expect(page.locator('.col')).toHaveCount(7);
    const [first] = await callsTo(page, 'get_week');
    const aligned = first.weekStartMs;
    await page.locator('[data-testid="week-body"]').hover();
    // A short, fast touchpad flick: four 60px wheels 8ms apart (under half a
    // week of travel), then the fingers lift. Its momentum would carry
    // weeks; it lands on the one week › steps. (A drag already past a whole
    // week before the flick lands on the next boundary beyond instead,
    // which `settleTarget`'s own table pins.)
    await page.evaluate(async () => {
      const body = document.querySelector('[data-testid="week-body"]')!;
      const r = body.getBoundingClientRect();
      // Spaced by a busy-wait, not `setTimeout`: CI's timers stretched an 8ms
      // sleep enough to drop the swipe under the strong speed (2 px/ms), and
      // it glided nine days instead of paging seven. The speed is what this
      // spec is about, so it must not depend on the runner's timer slack.
      for (let i = 0; i < 4; i++) {
        body.dispatchEvent(new WheelEvent('wheel', {
          deltaX: 60, deltaY: 0, clientX: r.left + r.width / 2, clientY: r.top + 100,
          bubbles: true, cancelable: true,
        }));
        const t = performance.now();
        while (performance.now() - t < 8) { /* busy-wait: exact spacing */ }
      }
    });
    await expect(page.locator('.col')).toHaveCount(7);
    await expect
      .poll(async () => Number(await page.locator('.col').first().getAttribute('data-start-ms')))
      .toBe(aligned + 7 * 86_400_000);
    await page.waitForTimeout(300);
    expect(Number(await page.locator('.col').first().getAttribute('data-start-ms'))).toBe(aligned + 7 * 86_400_000);
  });

  /** The first cut of the rule above paged on momentum counted in days, so
   *  in a half-width window a slow scroll paged a whole week at every pause
   *  and the events seemed to vanish (Plamen, 2026-09-15). A slow scroll
   *  glides; only the hand's speed pages. */
  test('a slow horizontal scroll in a half-width window never pages a week', async ({ page }) => {
    await page.setViewportSize({ width: 749, height: 900 });
    await page.goto(app());
    await expect(page.locator('.col')).toHaveCount(7);
    const [first] = await callsTo(page, 'get_week');
    const aligned = first.weekStartMs;
    await page.evaluate(async () => {
      const body = document.querySelector('[data-testid="week-body"]')!;
      const r = body.getBoundingClientRect();
      // 0.5 px/ms: a gentle touchpad scroll, well under the strong speed.
      for (let i = 0; i < 6; i++) {
        body.dispatchEvent(new WheelEvent('wheel', {
          deltaX: 8, deltaY: 0, clientX: r.left + 300, clientY: r.top + 100, bubbles: true, cancelable: true,
        }));
        await new Promise((res) => setTimeout(res, 16));
      }
    });
    await expect(page.locator('.col')).toHaveCount(7);
    await page.waitForTimeout(400);
    const moved = (Number(await page.locator('.col').first().getAttribute('data-start-ms')) - aligned) / 86_400_000;
    expect(moved).toBeGreaterThan(0);
    expect(moved).toBeLessThan(7);
  });

  /** A strong swipe lands on a whole week even after gentle swipes slid the
   *  window off its Monday. Counted from where the gesture began, the slide
   *  was kept, and a fast swipe landed, say, Thursday to Wednesday (Plamen,
   *  2026-11-20: "the strong swipe moves randomly to the next week"). The
   *  witness is the second step: the first leaves the week slid, which the
   *  spec checks, or a landing on a Monday would prove nothing. */
  test('a strong swipe after gentle ones lands on a whole week, not a slid one', async ({ page }) => {
    // On the paused clock of the Mac replays below (`openWeek`), with a Linux
    // wheel: neither this machine's load nor a Mac's give can bend it.
    const startDay = await openWeek(page, { platform: 'Linux x86_64' });
    await replay(page, Array.from({ length: 6 }, (): Wheel => [16, 8])); // the slow scroll above
    await rest(page);
    const slid = await startDay();
    expect(slid, 'the gentle scroll left the week slid off its Monday').toBeGreaterThan(0);
    expect(slid).toBeLessThan(7);
    await replay(page, [[0, 60], [8, 60], [8, 60], [8, 60]]); // the flick of "a strong horizontal swipe pages exactly one week"
    await rest(page);
    expect(await startDay(), 'next week, from its Monday').toBe(7);
  });

  /** A Mac's own momentum, replayed from a recording of Plamen's trackpad
   *  (`macos-trackpad.ts`). macOS keeps sending wheel events for a second
   *  after the hand lifts, so the settle, waiting for the lull, read the
   *  tail's speed: no Mac swipe was ever strong, and a flick stopped
   *  wherever the momentum ran out, ten, twenty, fifty days on (Plamen,
   *  2026-11-20: "stronger swipe moves random N of days, usually more than
   *  10-12"). The synthetic flick above has no momentum, which is why it
   *  passed on a build that failed on the Mac. */
  /** Each recorded event dispatched after the page's clock (Playwright's,
   *  installed and paused by `openWeek`) has run on by its recorded gap: the page's
   *  timers, frames and `performance.now()` all follow the recording exactly,
   *  however loaded the machine running it. Replayed on the wall clock, a busy
   *  WebKit fired its timers 75 ms late and the stream arrived in bursts. */
  const replay = async (page: Page, events: Wheel[], deltaY = 0) => {
    const prevented: boolean[] = [];
    let due = 0;
    let ran = 0;
    for (const [dt, deltaX] of events) {
      due += dt;
      const step = Math.round(due) - ran;
      if (step > 0) { await page.clock.runFor(step); ran += step; }
      prevented.push(await page.evaluate(([deltaX, deltaY]) => {
        const body = document.querySelector('[data-testid="week-body"]')!;
        const r = body.getBoundingClientRect();
        const e = new WheelEvent('wheel', {
          deltaX, deltaY, clientX: r.left + r.width / 2, clientY: r.top + 100, bubbles: true, cancelable: true,
        });
        body.dispatchEvent(e);
        return e.defaultPrevented;
      }, [deltaX, deltaY] as const));
    }
    return prevented;
  };
  /** Long enough for any settle to come to rest and any tail to have ended. */
  const rest = (page: Page) => page.clock.runFor(1_500);
  const swipe = (gesture: number, i: number) => MACOS_GESTURES[gesture - 1].swipes[i].events;
  /** The app on a Mac (or `platform`), counting days from the window's first
   *  day as it opened. The platform is set, not inherited from the machine
   *  the tests run on, so this Mac and Linux CI run the same thing. */
  const openWeek = async (
    page: Page,
    o: { platform?: string; settings?: Record<string, unknown>; dayView?: boolean } = {},
  ) => {
    await page.addInitScript(([platform, settings]) => {
      Object.defineProperty(Navigator.prototype, 'platform', { get: () => platform });
      if (settings) sessionStorage.setItem('omacal-stub-settings', JSON.stringify(settings));
    }, [o.platform ?? 'MacIntel', o.settings ?? null] as const);
    await page.clock.install({ time: APP_NOW });
    await page.goto(app());
    const cols = o.dayView ? 1 : 7;
    await expect(page.locator('.col')).toHaveCount(7);
    if (o.dayView) {
      await page.keyboard.press('1');
      await expect(page.locator('.col')).toHaveCount(1);
    }
    // Paused from here: after `install` the clock also flows with real time,
    // and a slow round trip between two events would stretch their gap.
    await page.clock.pauseAt(await page.evaluate(() => Date.now()) + 500);
    const first = Number(await page.locator('.col').first().getAttribute('data-start-ms'));
    // Read at rest only: while the track moves it also draws the padding,
    // and its first column is not the window's.
    const startDay = async () => {
      if ((await page.locator('.col').count()) !== cols) return NaN;
      return (Number(await page.locator('.col').first().getAttribute('data-start-ms')) - first) / 86_400_000;
    };
    return Object.assign(startDay, { first });
  };
  /** `replay`, and the farthest the track was ever drawn from where it began,
   *  in days, read off the column under the pane's left edge every frame. */
  const replayWatching = async (page: Page, first: number, events: Wheel[]) => {
    await page.evaluate((first) => {
      const w = window as unknown as { __reach: number[]; __watch: number };
      w.__reach = [];
      const look = () => {
        const track = document.querySelector('[data-testid="week-body"] .track');
        if (track) {
          const left = track.getBoundingClientRect().left + 0.5;
          for (const c of track.querySelectorAll<HTMLElement>('.col')) {
            const r = c.getBoundingClientRect();
            if (r.left <= left && left < r.right) {
              w.__reach.push((Number(c.dataset.startMs) - first) / 86_400_000 + (left - r.left) / r.width);
              break;
            }
          }
        }
        w.__watch = requestAnimationFrame(look);
      };
      look();
    }, first);
    await replay(page, events);
    await rest(page);
    return page.evaluate(() => {
      const w = window as unknown as { __reach: number[]; __watch: number };
      cancelAnimationFrame(w.__watch);
      return { max: Math.max(...w.__reach), min: Math.min(...w.__reach) };
    });
  };

  test('a Mac flick, momentum and all, turns exactly one week', async ({ page }) => {
    const startDay = await openWeek(page);
    // Rightward on the pad, content leftward: later days. Its momentum runs
    // down to 10 px an event, so a settle that waits for the lull reads it
    // as gentle and stops it 17 days on.
    await replay(page, swipe(2, 0));
    await rest(page);
    expect(await startDay()).toBe(7);

    await replay(page, swipe(7, 0)); // the other way, with a tail all the way down to 1 px
    await rest(page);
    expect(await startDay()).toBe(0);
  });

  test('a Mac flick there and back, as recorded, lands where it began', async ({ page }) => {
    // One hand: a flick, 83 ms without events while the fingers touch down
    // and stop the momentum, then a flick back. The second is a new swipe,
    // not more of the first one's tail.
    const startDay = await openWeek(page);
    await replay(page, MACOS_GESTURES[0].events);
    await rest(page);
    expect(await startDay()).toBe(0);
  });

  test('two Mac flicks the same way, a touch-down apart, turn two weeks', async ({ page }) => {
    // The second flick begins as small as the first one's tail has shrunk
    // to; only the 70 ms pause of the fingers landing tells it apart.
    const startDay = await openWeek(page);
    const [, ...rest2] = swipe(2, 2);
    await replay(page, [...swipe(2, 0), [70, swipe(2, 2)[0][1]], ...rest2]);
    await rest(page);
    expect(await startDay()).toBe(14);
  });

  test('a borderline Mac flick is judged on its speed as the hand lifted', async ({ page }) => {
    // The gentlest recorded flick at nine tenths: about 2.05 px/ms as its
    // momentum began, 1.9 by the time five shrinking events prove it is
    // momentum. Linux judges a swipe at the lift; so does this.
    const startDay = await openWeek(page);
    await replay(page, swipe(3, 0).map(([dt, dx]): Wheel => [dt, dx * 0.9]));
    await rest(page);
    expect(await startDay()).toBe(7);
  });

  test('a Mac tail with an empty event in it is still the tail', async ({ page }) => {
    const events = [...swipe(7, 0)];
    events.splice(30, 0, [16, 0]);
    const startDay = await openWeek(page);
    await replay(page, events);
    await rest(page);
    expect(await startDay()).toBe(-7);
  });

  test('a vertical scroll straight after a Mac flick scrolls the hours', async ({ page }) => {
    await openWeek(page);
    await replay(page, swipe(7, 0).slice(0, 30));
    const prevented = await replay(page, [[16, 0], [16, 0], [16, 0], [16, 0]], 40);
    expect(prevented, 'none of the vertical events is taken for the tail').toEqual([false, false, false, false]);
  });

  /** The hand alone carries a Mac flick five to thirteen days before it
   *  lifts; the settle then pulled the week back onto the page it landed on
   *  ("it visually goes forward and then comes back", Plamen, 2026-11-20).
   *  Now a fast swipe meets that line and gives only a little past it. */
  test('a hard Mac flick slows into the next week instead of flying past it', async ({ page }) => {
    const startDay = await openWeek(page);
    const reach = await replayWatching(page, startDay.first, swipe(7, 1)); // the hardest recorded
    expect(reach.max, 'never drawn more than the give past next Monday').toBeLessThanOrEqual(7.35);
    expect(await startDay()).toBe(7);
  });

  test('on Linux a fast swipe is not held at the line: its wheel is not accelerated', async ({ page }) => {
    const startDay = await openWeek(page, { platform: 'Linux x86_64' });
    const reach = await replayWatching(page, startDay.first, swipe(7, 1));
    expect(reach.max).toBeGreaterThan(8);
    expect(await startDay()).toBe(7);
  });

  test('a Mac flick in a rolling week turns exactly one week', async ({ page }) => {
    const startDay = await openWeek(page, { settings: { weekStartsToday: true } });
    const reach = await replayWatching(page, startDay.first, swipe(2, 0));
    expect(await startDay()).toBe(7);
    expect(reach.max).toBeLessThanOrEqual(7.35);
  });

  test('a Mac flick in Day view turns exactly one day', async ({ page }) => {
    const startDay = await openWeek(page, { dayView: true });
    await replay(page, swipe(2, 0));
    await rest(page);
    expect(await startDay()).toBe(1);
  });

  test('a slow Mac swipe still moves by days, not a week', async ({ page }) => {
    const startDay = await openWeek(page);
    const slow = MACOS_GESTURES[5].swipes.find((s) => s.kind === 'slow' && s.events.length === 24)!;
    await replay(page, slow.events);
    await rest(page);
    const moved = await startDay();
    expect(moved).toBeGreaterThan(0);
    expect(moved).toBeLessThan(7);
  });

  test('a vertical wheel scrolls and never pans', async ({ page }) => {
    await page.locator('[data-testid="week-body"]').hover();
    await page.mouse.wheel(0, 240);
    // Absence needs a beat to be meaningful — a fetch would have been issued
    // synchronously with the effect flush this wait outlives.
    await page.waitForTimeout(200);
    expect(await callsTo(page, 'get_range')).toEqual([]);
  });

  /**
   * **#127: a finger's swipe moves Day view one day, the way it went.**
   *
   * Replayed from what WebKitGTK 2.52.6 actually dispatched for a fast
   * one-finger swipe to the right, recorded with a virtual touchscreen: a
   * touch press, pointer moves each paired with a `deltaX -46` wheel, the
   * release, and then one more wheel of WebKit's own carrying the finger's
   * speed with the opposite sign (`+5512`). That last event, read as travel,
   * threw the view about three weeks the wrong way. The pointer moves are
   * here too because they are a sweep-to-create across the grid, and that
   * swept out a new all-day event under the swipe and opened its form.
   */
  test('a fast finger swipe in Day view moves exactly one day back, and creates nothing', async ({ page }) => {
    await page.goto(app());
    await expect(page.locator('.vswitch button')).toHaveCount(5);
    await page.keyboard.press('1');
    await expect(page.locator('.col')).toHaveCount(1);
    const startDay = Number(await page.locator('.col').first().getAttribute('data-start-ms'));

    await page.evaluate(async () => {
      const body = document.querySelector('[data-testid="week-body"]')!.getBoundingClientRect();
      let x = body.left + 60;
      const y = body.top + body.height / 2;
      const target = document.elementFromPoint(x, y)!;
      const pointer = (type: string) => new PointerEvent(type, {
        pointerType: 'touch', pointerId: 7, isPrimary: true, button: type === 'pointermove' ? -1 : 0,
        buttons: type === 'pointerup' ? 0 : 1, clientX: x, clientY: y, bubbles: true, cancelable: true,
      });
      const wheel = (dx: number) => new WheelEvent('wheel', {
        deltaX: dx, deltaY: 0, clientX: x, clientY: y, bubbles: true, cancelable: true,
      });
      const pause = () => new Promise((r) => setTimeout(r, 8));
      target.dispatchEvent(pointer('pointerdown'));
      for (let i = 0; i < 11; i++) {
        await pause();
        x += 46;
        target.dispatchEvent(pointer('pointermove'));
        target.dispatchEvent(wheel(-46));
      }
      target.dispatchEvent(pointer('pointerup'));
      target.dispatchEvent(wheel(5512));
    });

    // Settled on the day before, not three weeks on.
    await expect(page.locator('.col')).toHaveCount(1);
    await expect
      .poll(async () => Number(await page.locator('.col').first().getAttribute('data-start-ms')))
      .toBe(startDay - 86_400_000);
    await page.waitForTimeout(300);
    expect(Number(await page.locator('.col').first().getAttribute('data-start-ms'))).toBe(startDay - 86_400_000);
    // And the swipe was not also a sweep across the grid.
    await expect(page.getByRole('dialog', { name: 'New event' })).toHaveCount(0);
  });
});

test.describe('App: the keyboard sheet', () => {
  test.beforeEach(async ({ page }) => {
    await page.clock.setFixedTime(APP_NOW);
  });

  const sheet = (page: Page) => page.getByRole('dialog', { name: 'Keyboard shortcuts' });

  /**
   * Open the app **and wait for it to be listening**.
   *
   * Not ceremony: `<svelte:window onkeydown>` is attached when `App` mounts,
   * and a `page.goto` resolves well before that. Every test here presses a
   * bare key as its first act, so without this gate the press lands on a page
   * with no handler and the assertion that follows fails for a reason that has
   * nothing to do with what it is testing. Asserting the *absence* of the
   * sheet first does not gate anything — an empty page has no sheet either.
   */
  const openApp = async (page: Page) => {
    await page.goto(app());
    await expect(page.locator('.vswitch button.active')).toBeVisible();
  };

  /**
   * **`Shift+Slash`, not `'?'`.** Playwright will happily synthesise a bare
   * `?` with `shiftKey: false`, which no keyboard on the layouts this ships to
   * can produce — and a spec written that way passes with `e.shiftKey` added
   * to the handler's modifier bail, which would make the key dead for every
   * real user. The mutation sweep caught exactly that; this is the fixture
   * that can witness it (testing standard §6).
   */
  test('? opens the sheet and Escape closes it', async ({ page }) => {
    await openApp(page);
    await expect(sheet(page)).toHaveCount(0);

    await page.keyboard.press('Shift+Slash');
    await expect(sheet(page)).toBeVisible();

    await page.keyboard.press('Escape');
    await expect(sheet(page)).toHaveCount(0);
  });

  test('Ctrl+Comma opens General settings and Escape closes it', async ({ page }) => {
    await openApp(page);
    await page.keyboard.press('Control+Comma');

    const settings = page.getByRole('dialog', { name: 'Settings' });
    await expect(settings).toBeVisible();
    await expect(settings.getByRole('tab', { name: 'General' })).toHaveAttribute(
      'aria-selected', 'true',
    );

    await page.keyboard.press('Escape');
    await expect(settings).toHaveCount(0);
  });

  /**
   * **Every row, read from the table itself.** A sheet that hardcoded its own
   * list would pass a test that hardcoded the same list, and the two would
   * drift together — so the expectation here is imported from the module under
   * test, and what it proves is the rendering, not the contents.
   */
  test('the sheet prints every shortcut in the table', async ({ page }) => {
    await openApp(page);
    await page.keyboard.press('Shift+Slash');

    // Anchored, and escaped: the labels include `?` and `/`, and `1` through
    // `5` would otherwise be read as backreferences rather than as digits —
    // which fails in the direction that matters, but silently could not.
    const literal = (t: string) => new RegExp(`^${t.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}$`);

    for (const s of SHORTCUT_LIST) {
      await expect(
        sheet(page).locator('[data-shortcut-scope="calendar"] dt', { hasText: literal(s.label) }),
        `${s.label} (${s.id}) is bound but not listed`,
      ).toHaveCount(1);
      await expect(
        sheet(page).locator('.what', { hasText: literal(SHORTCUT_TEXT[s.id]) }),
        `${s.id} is listed under a key but not described`,
      ).toHaveCount(1);
    }
    for (const c of CHORDS) {
      await expect(
        sheet(page).locator('dt', { hasText: literal(c.label) }),
      ).toHaveCount(1);
      await expect(sheet(page).locator('.what', { hasText: literal(c.text) })).toHaveCount(1);
    }

    for (const s of EVENT_SHORTCUT_LIST) {
      await expect(
        sheet(page).locator('[data-shortcut-scope="event"] dt', { hasText: literal(s.label) }),
        `${s.label} (${s.id}) is scoped to event details but not listed`,
      ).toHaveCount(1);
      await expect(
        sheet(page).locator('.what', { hasText: literal(s.text) }),
        `${s.id} is listed under a key but not described`,
      ).toHaveCount(1);
    }

    for (const c of EDIT_CHORDS) {
      await expect(
        sheet(page).locator('[data-shortcut-scope="edit"] dt', { hasText: literal(c.label) }),
      ).toHaveCount(1);
      await expect(sheet(page).locator('.what', { hasText: literal(c.text) })).toHaveCount(1);
    }
  });

  /** The keys the sheet advertises are the keys that work — driven from the
   *  same array, so a row whose binding was never wired up is caught here
   *  rather than by a user pressing it. Only the five view keys can be
   *  asserted generically; the rest have their own specs above. */
  test('every view key in the table switches to its view', async ({ page }) => {
    await openApp(page);
    for (const s of SHORTCUT_LIST.filter((s) => s.view)) {
      await page.keyboard.press(s.key);
      await expect(
        page.locator('.vswitch button.active'),
        `${s.key} should select ${s.view}`,
      ).toHaveText(SHORTCUT_TEXT[s.id]);
    }
  });

  /** The sheet is a panel like the others: while it is open the bare keys
   *  behind it are dead, or `3` read through it would switch the view under a
   *  dialog the user is still reading. */
  test('a view key does nothing while the sheet is open', async ({ page }) => {
    await openApp(page);
    await page.keyboard.press('2');
    const before = await page.locator('.vswitch button.active').textContent();

    await page.keyboard.press('Shift+Slash');
    await page.keyboard.press('3');

    await expect(sheet(page)).toBeVisible();
    await expect(page.locator('.vswitch button.active')).toHaveText(before ?? '');
  });

  /** `?` is Shift-`/` on the layouts this ships to, so the modifier bail must
   *  not include Shift — and `/` itself must still open search, not the
   *  sheet. The two share a physical key and only `e.key` tells them apart. */
  test('/ still opens search, and does not open the sheet', async ({ page }) => {
    await openApp(page);
    await page.keyboard.press('/');
    await expect(page.getByRole('dialog', { name: 'Search' })).toBeVisible();
    await expect(sheet(page)).toHaveCount(0);
    // The `consumes` flag, witnessed. WebKitGTK runs the keydown's default
    // action *after* the overlay has mounted and focused its field, so an
    // unconsumed `/` becomes the first character of the query and "sync" is
    // searched as "/sync". Asserting only that the overlay opened cannot see
    // it — the sweep proved that by deleting the `preventDefault` and staying
    // green. This runs under webkit too, which is where the bug lives.
    await expect(page.getByRole('searchbox', { name: 'Search events and tasks' })).toHaveValue('');
  });

  test('F11 toggles full screen on and off (#241)', async ({ page }) => {
    await openApp(page);
    expect(await page.evaluate(() => window.__harness.isFullscreen())).toBe(false);

    await page.keyboard.press('F11');
    await expect.poll(() => page.evaluate(() => window.__harness.isFullscreen())).toBe(true);

    await page.keyboard.press('F11');
    await expect.poll(() => page.evaluate(() => window.__harness.isFullscreen())).toBe(false);
    const count = await page.evaluate(() =>
      window.__harness.calls.filter((c) => c.cmd === 'toggle_fullscreen').length,
    );
    expect(count).toBe(2);
  });

  test('Ctrl+F and Meta+F open search even from an input, while /, F1 and F11 are not stolen (#242)', async ({ page }) => {
    await openApp(page);

    await page.keyboard.press('Control+f');
    const search = page.getByRole('dialog', { name: 'Search' });
    await expect(search).toBeVisible();
    await expect(page.getByRole('searchbox', { name: 'Search events and tasks' })).toHaveValue('');
    await page.keyboard.press('Escape');
    await expect(search).toHaveCount(0);

    await page.keyboard.press('Meta+f');
    await expect(search).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(search).toHaveCount(0);

    // Focus a real non-modal text input in the Tasks sidebar.
    await page.keyboard.press('x');
    const taskInput = page.getByRole('textbox', { name: 'New task title' });
    await taskInput.click();
    await page.keyboard.type('/');
    await page.keyboard.press('F1');
    await page.keyboard.press('F11');

    await expect(taskInput).toHaveValue('/');
    await expect(search).toHaveCount(0);
    await expect(page.getByRole('dialog', { name: 'Settings' })).toHaveCount(0);
    expect(await page.evaluate(() => window.__harness.isFullscreen())).toBe(false);

    // Ctrl+F IS claimed while typing in that input.
    await page.keyboard.press('Control+f');
    await expect(search).toBeVisible();
  });

  test('F1 opens About and its Keyboard shortcuts button opens the ? list (#243, #244)', async ({ page }) => {
    await openApp(page);
    await page.keyboard.press('F1');

    const settings = page.getByRole('dialog', { name: 'Settings' });
    await expect(settings).toBeVisible();
    await expect(settings.getByRole('tab', { name: 'About' })).toHaveAttribute('aria-selected', 'true');
    const aboutPane = settings.getByRole('tabpanel', { name: 'About' });
    await expect(aboutPane).toBeVisible();

    await aboutPane.getByRole('button', { name: 'Keyboard shortcuts' }).click();
    await expect(settings).toHaveCount(0);
    await expect(sheet(page)).toBeVisible();

    await page.keyboard.press('Escape');
    await expect(sheet(page)).toHaveCount(0);

    // Subsequent Ctrl+, still lands on General rather than staying stuck on About.
    await page.keyboard.press('Control+Comma');
    await expect(settings.getByRole('tab', { name: 'General' })).toHaveAttribute('aria-selected', 'true');
  });
});

/**
 * The first day of the week, from the select in Settings to the four views
 * that draw a week-aligned row.
 *
 * The arithmetic is proved twice already — `weekstart.spec.ts` for the
 * browser's half and the Rust suite for the grids' — so what is left here is
 * the wiring: a rune seeded but not refreshed, a header still spelling its own
 * days, a grid asking the backend for one week and drawing another.
 */
test.describe('App: the first day of the week', () => {
  test.beforeEach(async ({ page }) => {
    await page.clock.setFixedTime(APP_NOW);
  });

  const openApp = async (page: Page) => {
    await page.goto(app());
    await expect(page.locator('.vswitch button.active')).toBeVisible();
  };

  /** Picks a row of the single Week view select — one control since issue
   *  #31, because the rolling view was unfindable behind two. `day` is the
   *  weekday name; `rollingDays` picks a "N days from today" row instead. */
  const chooseWeekView = async (page: Page, label: string) => {
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    await modal.locator('#week-view').selectOption({ label });
    await page.keyboard.press('Escape');
    await expect(modal).toHaveCount(0);
  };
  const chooseStart = (page: Page, day: string) =>
    chooseWeekView(page, `Whole week, from ${day}`);

  /** Month's own header row — the labels the user reads above the grid. */
  const monthHeader = (page: Page) => page.locator('.head span');

  test('Month opens on Monday, as it always has', async ({ page }) => {
    await openApp(page);
    await page.keyboard.press('3');
    await expect(monthHeader(page).first()).toHaveText('MON');
    await expect(monthHeader(page).last()).toHaveText('SUN');
  });

  /** **Without a restart**, the same claim the clock format earns: `App`
   *  seeds the rune once, so a change that only reached the database would
   *  still pass a test that reloaded. */
  test('choosing Sunday rotates the Month header immediately', async ({ page }) => {
    await openApp(page);
    await page.keyboard.press('3');
    await expect(monthHeader(page).first()).toHaveText('MON');

    await chooseStart(page, 'Sunday');

    await expect(monthHeader(page).first()).toHaveText('SUN');
    await expect(monthHeader(page).last()).toHaveText('SAT');
  });

  test('choosing Saturday rotates it again, and Monday puts it back', async ({ page }) => {
    await openApp(page);
    await page.keyboard.press('3');

    await chooseStart(page, 'Saturday');
    await expect(monthHeader(page).first()).toHaveText('SAT');
    await expect(monthHeader(page).last()).toHaveText('FRI');

    await chooseStart(page, 'Monday');
    await expect(monthHeader(page).first()).toHaveText('MON');
  });

  /** A stored preference, not a session variable. */
  test('the chosen first day survives a reload', async ({ page }) => {
    await openApp(page);
    await chooseStart(page, 'Sunday');
    await page.keyboard.press('3');
    await expect(monthHeader(page).first()).toHaveText('SUN');

    await page.reload();
    await page.keyboard.press('3');
    await expect(monthHeader(page).first()).toHaveText('SUN');
  });

  /**
   * The half a header test cannot see: Week asks the backend for a *week*,
   * and the day it names has to move with the setting too. If `weekStart` in
   * `api.ts` kept its own idea of Monday, the header above would rotate and
   * the seven columns below it would not.
   */
  test('Week asks for the week the setting names', async ({ page }) => {
    await openApp(page);
    const firstColumn = page.locator('[data-testid="week-body"] .col').first();
    const mondayMs = await firstColumn.getAttribute('data-start-ms');

    await chooseStart(page, 'Sunday');

    const sundayMs = await firstColumn.getAttribute('data-start-ms');
    expect(Number(sundayMs)).toBe(Number(mondayMs) - 24 * 3_600_000);
  });

  test('Today starts a rolling 3, 5, or 7-day Week view on the current day', async ({ page }) => {
    const day = 24 * 3_600_000;
    const wednesday = APP_NOW + 2 * day;
    await page.clock.setFixedTime(wednesday);
    await openApp(page);

    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    // The whole point of the one-control shape: the rolling sizes are on
    // the list you are already reading, not behind another answer.
    const weekView = modal.locator('#week-view');
    await expect(weekView.locator('option')).toHaveText([
      'Whole week, from Monday', 'Whole week, from Sunday', 'Whole week, from Saturday',
      '3 days from today', '5 days from today', '7 days from today',
    ]);
    await weekView.selectOption({ label: '3 days from today' });
    await page.keyboard.press('Escape');

    const columns = page.locator('[data-testid="week-body"] .col');
    await expect(columns).toHaveCount(3);
    await expect(columns.first()).toHaveAttribute('data-start-ms', String(wednesday - 12 * 3_600_000));
    await expect(page.getByRole('button', { name: 'Next 3 days' })).toBeVisible();

    await page.getByRole('button', { name: 'Next 3 days' }).click();
    await expect(columns.first()).toHaveAttribute(
      'data-start-ms', String(wednesday - 12 * 3_600_000 + 3 * day),
    );

    // All three supported sizes change the payload, not only the select.
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const reopened = page.getByRole('dialog', { name: 'Settings' });
    await reopened.getByRole('tab', { name: 'Appearance' }).click();
    await reopened.locator('#week-view').selectOption({ label: '5 days from today' });
    await expect(columns).toHaveCount(5);
    await reopened.locator('#week-view').selectOption({ label: '7 days from today' });
    await expect(columns).toHaveCount(7);

    // And back out of rolling through the same control: seven columns again,
    // but anchored on the weekday rather than on today. One select has to
    // carry the return trip as well as the way in.
    await reopened.locator('#week-view').selectOption({ label: 'Whole week, from Monday' });
    await expect(columns).toHaveCount(7);
    await expect(columns.first()).not.toHaveAttribute(
      'data-start-ms', String(wednesday - 12 * 3_600_000),
    );
  });

  test('a rolling range follows today across midnight but preserves Month alignment', async ({ page }) => {
    const day = 24 * 3_600_000;
    const wednesdayNoon = APP_NOW + 2 * day;
    await page.clock.setFixedTime(wednesdayNoon);
    await openApp(page);

    await chooseStart(page, 'Sunday');
    await chooseWeekView(page, '7 days from today');
    const first = page.locator('[data-testid="week-body"] .col').first();
    const wednesday = wednesdayNoon - 12 * 3_600_000;
    await expect(first).toHaveAttribute('data-start-ms', String(wednesday));

    await page.clock.setSystemTime(wednesdayNoon + day);
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await expect(first).toHaveAttribute('data-start-ms', String(wednesday + day));

    await page.keyboard.press('3');
    await expect(monthHeader(page).first()).toHaveText('SUN');
  });
});

/**
 * "I use OmaCal at work and don't need to see Saturday and Sunday" — Week
 * view drops the two columns entirely, and Day view's ‹/› arrows step past
 * them rather than landing on one. Month, Year and Big Year are untouched:
 * their rows would misalign if two of seven columns vanished.
 */
/**
 * Starting at login, asked rather than assumed (2026-10-08). Users objected to
 * a login entry nobody agreed to, and on Omarchy to the window it opened,
 * which Hyprland tiles across the whole workspace. Until the question is
 * answered the backend registers nothing; the card asks once.
 */
test.describe('App: the start-on-login question', () => {
  const seed = (page: Page, s: Record<string, unknown>) =>
    page.addInitScript(([k, v]) => sessionStorage.setItem(k, v), ['omacal-stub-settings', JSON.stringify(s)] as const);
  const card = (page: Page) => page.getByRole('region', { name: 'Start OmaCal when you log in?' });
  const sent = (page: Page) => page.evaluate(() => (window as any).__harness.settingValues('startOnLogin'));

  test('an answered install never sees it', async ({ page }) => {
    await page.goto(app());
    await expect(page.locator('.vswitch button.active')).toBeVisible();
    await expect(card(page)).toHaveCount(0);
  });

  for (const [button, mode] of [
    ['In the background', 'background'], ['With its window', 'open'], ["Don't start it", 'off'],
  ] as const) {
    // That an answer stays answered across launches is the backend's to keep
    // (settings::tests::answering_how_to_start_on_login_counts_as_asked).
    test(`"${button}" saves ${mode}, and the card goes`, async ({ page }) => {
      await seed(page, { startOnLoginAsked: false, startOnLogin: 'off' });
      await page.goto(app());
      await expect(card(page)).toBeVisible();

      await card(page).getByRole('button', { name: button }).click();
      await expect.poll(() => sent(page)).toEqual([mode]);
      await expect(card(page)).toHaveCount(0);
    });
  }

  test('on Omarchy it says the window would be tiled, elsewhere it does not', async ({ page }) => {
    await seed(page, { startOnLoginAsked: false, desktop: 'omarchy' });
    await page.goto(app());
    await expect(card(page)).toContainText('Omarchy tiles it like any other');
    await expect(card(page)).toContainText('the bar widget');

    await seed(page, { startOnLoginAsked: false, desktop: 'linux' });
    await page.reload();
    await expect(card(page)).toBeVisible();
    await expect(card(page)).not.toContainText('Omarchy');
  });

  test('answering in Settings answers the card too', async ({ page }) => {
    await seed(page, { startOnLoginAsked: false, startOnLogin: 'off' });
    await page.goto(app());
    await expect(card(page)).toBeVisible();
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByLabel('When you log in').selectOption('background');
    await expect.poll(() => sent(page)).toEqual(['background']);
    await page.keyboard.press('Escape');
    await expect(card(page)).toHaveCount(0);
  });
});

test.describe('App: hiding weekends', () => {
  test.beforeEach(async ({ page }) => {
    await page.clock.setFixedTime(APP_NOW); // noon, Monday 29 Jan 2024
  });

  const openApp = async (page: Page) => {
    await page.goto(app());
    await expect(page.locator('.vswitch button.active')).toBeVisible();
  };

  const setHideWeekends = async (page: Page, on: boolean) => {
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    const checkbox = modal.getByRole('checkbox', { name: 'Hide weekends' });
    if ((await checkbox.isChecked()) !== on) await checkbox.click();
    await page.keyboard.press('Escape');
    await expect(modal).toHaveCount(0);
  };

  test('Week view drops Saturday and Sunday, keeping Monday through Friday', async ({ page }) => {
    await openApp(page);
    const columns = page.locator('[data-testid="week-body"] .col');
    await expect(columns).toHaveCount(7);

    await setHideWeekends(page, true);
    await expect(columns).toHaveCount(5);
    await expect(columns.first()).toHaveAttribute('data-start-ms', String(APP_MON));
    await expect(columns.last()).toHaveAttribute('data-start-ms', String(APP_MON + 4 * 24 * 3_600_000)); // Friday
  });

  /** With weekends hidden a week is five columns, and a strong swipe crosses
   *  five; counted as five calendar days, the second swipe from a Monday
   *  landed on a Thursday (Gemini, 2026-11-20). Each flick turns the week. */
  test('strong swipes with weekends hidden turn whole weeks, Monday to Monday', async ({ page }) => {
    const day = 24 * 3_600_000;
    await openApp(page);
    await setHideWeekends(page, true);
    const columns = page.locator('[data-testid="week-body"] .col');
    await expect(columns).toHaveCount(5);
    await expect(columns.first()).toHaveAttribute('data-start-ms', String(APP_MON));
    const flick = () => page.evaluate(async () => {
      const body = document.querySelector('[data-testid="week-body"]')!;
      const r = body.getBoundingClientRect();
      for (let i = 0; i < 4; i++) {
        body.dispatchEvent(new WheelEvent('wheel', {
          deltaX: 60, deltaY: 0, clientX: r.left + r.width / 2, clientY: r.top + 100,
          bubbles: true, cancelable: true,
        }));
        const t = performance.now();
        while (performance.now() - t < 8) { /* busy-wait: exact spacing */ }
      }
    });
    await flick();
    await expect(columns.first()).toHaveAttribute('data-start-ms', String(APP_MON + 7 * day));
    await page.waitForTimeout(600);
    await flick();
    await expect(columns.first()).toHaveAttribute('data-start-ms', String(APP_MON + 14 * day));
    await page.waitForTimeout(600);
    await expect(columns.first()).toHaveAttribute('data-start-ms', String(APP_MON + 14 * day));
    await expect(columns).toHaveCount(5);
  });

  test('Day view\'s arrows step past Saturday and Sunday, landing on the weekday either side', async ({ page }) => {
    const day = 24 * 3_600_000;
    await openApp(page);
    await setHideWeekends(page, true);
    await page.keyboard.press('1'); // Day view

    const col = page.locator('[data-testid="week-body"] .col');
    await expect(col).toHaveAttribute('data-start-ms', String(APP_MON)); // Monday

    const next = page.getByRole('button', { name: 'Next day' });
    for (let i = 0; i < 4; i++) await next.click(); // Tue, Wed, Thu, Fri
    await expect(col).toHaveAttribute('data-start-ms', String(APP_MON + 4 * day)); // Friday

    await next.click(); // would be Saturday
    await expect(col).toHaveAttribute('data-start-ms', String(APP_MON + 7 * day)); // Monday

    await page.getByRole('button', { name: 'Previous day' }).click(); // would be Sunday
    await expect(col).toHaveAttribute('data-start-ms', String(APP_MON + 4 * day)); // back to Friday
  });

  /** Hiding weekends is about not walking through one, never about refusing
   *  a day reached on purpose. `WeekGrid` used to remap any weekend anchor
   *  to the Monday after it regardless of how Day view got there — so Today
   *  on a Saturday silently showed Monday instead. */
  test('Day view opens on today even when today falls on a weekend', async ({ page }) => {
    const day = 24 * 3_600_000;
    const saturday = APP_MON + 5 * day + 12 * 3_600_000; // noon, Sat 3 Feb 2024
    await page.clock.setFixedTime(saturday);
    await openApp(page);
    await setHideWeekends(page, true);
    await page.keyboard.press('1'); // Day view

    await expect(page.locator('[data-testid="week-body"] .col'))
      .toHaveAttribute('data-start-ms', String(APP_MON + 5 * day)); // the Saturday itself
  });

  /** Month still draws every weekday, so its keyboard cursor must not skip
   *  any when it steps off the grid's edge into the previous month — the
   *  weekend skip belongs to the views that hide weekends. The stub's Month
   *  grid is fixed and opens on Monday 27 July 2026, so the clock is put
   *  there; a step back off that first cell is Sunday 26 July, not Friday
   *  24. The cursor's status line names it, whichever grid is drawn. */
  test('Month view\'s keyboard cursor steps onto weekends across the grid edge', async ({ page }) => {
    const firstCell = Date.UTC(2026, 6, 27); // Mon 27 Jul 2026, the stub grid's first cell
    await page.clock.setFixedTime(firstCell + 12 * 3_600_000);
    await openApp(page);
    await setHideWeekends(page, true);
    await page.keyboard.press('3'); // Month view
    await expect(page.locator(`.mcell[data-start-ms="${firstCell}"]`)).toBeVisible();

    await page.keyboard.press('w'); // the cursor appears, on Tuesday
    await page.keyboard.press('b'); // back onto the grid's first cell
    await expect(page.locator('[data-kbd-selected-day]'))
      .toHaveAttribute('data-start-ms', String(firstCell));

    await page.keyboard.press('b'); // off the grid's edge
    await expect(page.locator('.kbd-status')).toContainText('Sunday');
    await expect(page.locator('.kbd-status')).toContainText('26');
  });

});

test.describe('App: zooming the hours', () => {
  test.beforeEach(async ({ page }) => {
    await page.clock.setFixedTime(APP_NOW);
  });
  const colHeight = (page: Page) =>
    page.locator('.col').first().evaluate((el) => el.getBoundingClientRect().height);
  const lastStored = (page: Page) => page.evaluate(() => {
    const writes = window.__harness.settingValues('hourHeight');
    return writes.length ? writes[writes.length - 1] : null;
  });

  test('Ctrl+= zooms the hours, and the height is kept for next time', async ({ page }) => {
    await page.goto(app());
    await expect(page.locator('.col')).toHaveCount(7);
    expect(await colHeight(page)).toBe(1680);

    await page.keyboard.press('Control+=');
    await expect.poll(() => colHeight(page)).toBe(88 * 24); // 70 x 1.25 = 87.5, drawn at 88
    await page.keyboard.press('Control+-');
    await expect.poll(() => colHeight(page)).toBe(1680);
    await page.keyboard.press('Control+=');
    await page.keyboard.press('Control+=');
    await expect.poll(() => colHeight(page)).toBe(109 * 24); // 109.375, drawn and stored at 109

    // Stored once the keys have gone quiet — whole pixels, the final value.
    await expect.poll(() => lastStored(page), { timeout: 3000 }).toBe(109);

    // And read back on the next launch: the stub keeps its settings for the tab.
    await page.reload();
    await expect(page.locator('.col')).toHaveCount(7);
    await expect.poll(() => colHeight(page)).toBe(109 * 24);

    // Ctrl+0 is the way back.
    await page.keyboard.press('Control+0');
    await expect.poll(() => colHeight(page)).toBe(1680);
  });

  test('the keys mean nothing where there is no hour grid', async ({ page }) => {
    await page.goto(app());
    await expect(page.locator('.col')).toHaveCount(7);
    await page.keyboard.press('3');
    await expect(page.locator('.mcell').first()).toBeVisible();
    await page.keyboard.press('Control+=');
    await page.keyboard.press('2');
    await expect(page.locator('.col')).toHaveCount(7);
    expect(await colHeight(page)).toBe(1680);
    expect(await lastStored(page)).toBeNull();
  });
});

test.describe('App: a click that cannot be answered says so', () => {
  test.beforeEach(async ({ page }) => {
    await page.clock.setFixedTime(APP_NOW);
  });

  test('an all-day chip whose detail will not load leaves an error, not silence', async ({ page }) => {
    // The shape of the 2026-09-04 report: pressing an all-day event did
    // nothing at all. The click was reaching the grid and the detail fetch
    // was failing, and the app kept that to itself.
    await page.goto(app('writable'));
    const chip = page.getByRole('button', { name: 'Diwali' });
    await expect(chip).toBeVisible();
    await page.evaluate((id) => window.__harness.failNextEventCall(
      'event_detail', id, 'that event is no longer here',
    ), APP_ALLDAY_ID);

    await chip.click();
    await expect(page.locator('.err')).toContainText('Could not open "Diwali"');
    await expect(page.locator('.err')).toContainText('no longer here');
    await expect(page.locator('.pop')).toHaveCount(0);

    // And the next click, with the failure spent, opens normally.
    await chip.click();
    await expect(page.getByRole('dialog', { name: 'Diwali' })).toBeVisible();
  });
});

test.describe("App: showing today's date", () => {
  test.beforeEach(async ({ page }) => {
    await page.clock.setFixedTime(APP_NOW);
  });

  test('the popup view reports its pending save beside the selector', async ({ page }) => {
    await page.goto(app('writable'));
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Menu bar' }).click();

    await page.evaluate(() => window.__harness.holdNextMenubarCall('menubarPreferences'));
    await modal.getByLabel('Popup view').selectOption('day');
    await expect(modal.getByTestId('menubar-view-note')).toHaveText('Applying…');
    await expect(modal.getByLabel('Popup view')).toBeDisabled();
    await expect(modal.getByLabel('Show meeting title and countdown')).toBeDisabled();
    await expect(modal.getByLabel('Show Join before a meeting')).toBeDisabled();

    await page.evaluate(() => window.__harness.releaseMenubarCall('menubarPreferences'));
    await expect(modal.getByTestId('menubar-view-note')).toHaveText('Saved');
    await expect(modal.getByLabel('Popup view')).toBeEnabled();
    await expect(modal.getByLabel('Popup view')).toHaveValue('day');
    await expect(modal.getByLabel('Show meeting title and countdown')).toBeChecked();
    await expect(modal.getByLabel('Show Join before a meeting')).toHaveValue('5');
    await expect(modal.getByTestId('settings-note')).toHaveCount(0);
  });

  /** #167: how far ahead the bar names the next meeting. A day unless
   *  chosen, saved with the other bar preferences. */
  test('Keep history uses the offered spans and remembers Everything as zero', async ({ page }) => {
    await page.goto(app('writable'));
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    const picker = modal.getByRole('combobox', { name: 'Keep history' });
    await expect(picker).toHaveText(/2 years/);
    expect(await picker.locator('.name').evaluate(el => el.clientWidth >= el.scrollWidth),
      'the chosen span must be readable, not squeezed to an arrow').toBe(true);
    expect(await picker.evaluate(el => el.tagName)).not.toBe('SELECT');
    for (const [label, value] of [['6 months', 6], ['5 years', 60], ['Everything', 0]] as const) {
      await picker.click();
      const list = page.getByRole('listbox', { name: 'Keep history' });
      const fieldBox = (await picker.boundingBox())!;
      const listBox = (await list.boundingBox())!;
      expect(Math.abs(listBox.x - fieldBox.x), 'the popup stays beside its field inside Settings').toBeLessThan(3);
      expect(listBox.y - fieldBox.y - fieldBox.height).toBeGreaterThanOrEqual(0);
      expect(listBox.y - fieldBox.y - fieldBox.height).toBeLessThan(12);
      await expect(list.getByRole('option')).toHaveText([/6 months/, /2 years/, /5 years/, /Everything/]);
      await list.getByRole('option', { name: label, exact: true }).click();
      await expect(picker).toHaveText(new RegExp(label));
      const calls = await page.evaluate(() => window.__harness.settingValues('historySpan'));
      expect(calls[calls.length - 1]).toBe(value);
    }
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    await expect(picker).toHaveText(/Everything/);
  });

  test('the bar names the next meeting only as far ahead as chosen', async ({ page }) => {
    await page.goto(app('writable'));
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Menu bar' }).click();
    const picker = modal.getByRole('combobox', { name: 'Show the next meeting within' });
    await expect(picker).toHaveText(/24 hours/);
    await picker.click();
    await page.getByRole('listbox', { name: 'Show the next meeting within' }).getByRole('option', { name: '4 hours', exact: true }).click();
    await expect(modal.getByTestId('menubar-horizon-note')).toHaveText('Saved');
    const calls = await page.evaluate(() => window.__harness.settingValues('menubarPreferences'));
    expect(calls).toEqual([{ dayView: false, label: true, joinMinutes: 5, labelHours: 4 }]);
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    await modal.getByRole('tab', { name: 'Menu bar' }).click();
    await expect(picker).toHaveText(/4 hours/);
  });

  test('menu bar label and Join timing are saved and remembered', async ({ page }) => {
    await page.goto(app('writable'));
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Menu bar' }).click();
    await modal.getByLabel('Show Join before a meeting').selectOption('15');
    await modal.getByLabel('Show meeting title and countdown').uncheck();
    const calls = await page.evaluate(() => window.__harness.settingValues('menubarPreferences'));
    expect(calls).toEqual([
      { dayView: false, label: true, joinMinutes: 15, labelHours: 24 },
      { dayView: false, label: false, joinMinutes: 15, labelHours: 24 },
    ]);
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    await modal.getByRole('tab', { name: 'Menu bar' }).click();
    await expect(modal.getByLabel('Show Join before a meeting')).toHaveValue('15');
    await expect(modal.getByLabel('Show meeting title and countdown')).not.toBeChecked();
  });


  test('menu bar view and Join timing are saved and remembered', async ({ page }) => {
    await page.goto(app('writable'));
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Menu bar' }).click();
    await modal.getByLabel('Popup view').selectOption('day');
    await modal.getByLabel('Show Join before a meeting').selectOption('15');
    await modal.getByLabel('Show meeting title and countdown').uncheck();
    const calls = await page.evaluate(() => window.__harness.settingValues('menubarPreferences'));
    expect(calls).toEqual([
      { dayView: true, label: true, joinMinutes: 5, labelHours: 24 },
      { dayView: true, label: true, joinMinutes: 15, labelHours: 24 },
      { dayView: true, label: false, joinMinutes: 15, labelHours: 24 },
    ]);
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    await modal.getByRole('tab', { name: 'Menu bar' }).click();
    await expect(modal.getByLabel('Popup view')).toHaveValue('day');
    await expect(modal.getByLabel('Show Join before a meeting')).toHaveValue('15');
    await expect(modal.getByLabel('Show meeting title and countdown')).not.toBeChecked();
  });

  /**
   * Reported 2026-09-11: the two controls here gave no sign that anything had
   * happened. The saves were real and the answer was going to the shared note
   * at the **foot of a scrolling modal** — the same defect the interval row
   * was fixed for on 2026-08-17, in a pane written after that fix and without
   * it. So: beside the control, every time.
   */
  test('the menu bar pane answers beside the control that was changed', async ({ page }) => {
    await page.goto(app('writable'));
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Menu bar' }).click();

    await modal.getByLabel('Show meeting title and countdown').uncheck();
    await expect(modal.getByTestId('menubar-label-note')).toHaveText('Saved');
    // Beside it, not at the foot: the shared note is what went unseen.
    await expect(modal.getByTestId('settings-note')).toHaveCount(0);

    await modal.getByLabel('Show Join before a meeting').selectOption('15');
    await expect(modal.getByTestId('menubar-join-note')).toHaveText('Saved');
  });

  /**
   * The pause is real work — the backend rewrites the feed and then pokes the
   * Omarchy widget over IPC, waiting up to two seconds — and a control that
   * looks inert for two seconds and then changes the bar by itself reads as
   * one that needed an Apply nobody could find.
   */
  test('a menu bar change says it is applying while it is', async ({ page }) => {
    await page.goto(app('writable'));
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Menu bar' }).click();

    await page.evaluate(() => window.__harness.holdNextMenubarCall('menubarPreferences'));
    await modal.getByLabel('Show meeting title and countdown').uncheck();

    await expect(modal.getByTestId('menubar-label-note')).toHaveText('Applying…');
    // And the controls are held while it is in flight, so a second change
    // cannot race the first.
    await expect(modal.getByLabel('Show Join before a meeting')).toBeDisabled();

    await page.evaluate(() => window.__harness.releaseMenubarCall('menubarPreferences'));
    await expect(modal.getByTestId('menubar-label-note')).toHaveText('Saved');
    await expect(modal.getByLabel('Show Join before a meeting')).toBeEnabled();
  });

  /**
   * The format box is the one control here that does not save on change, so
   * it is the one that has to say whether there is anything to save. Save
   * being lit *is* that statement.
   */
  test('Save format is lit only when the box holds something unsaved', async ({ page }) => {
    await page.goto(app('writable'));
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Menu bar' }).click();

    const save = modal.getByRole('button', { name: 'Save format' });
    const field = modal.getByLabel('Meeting label format');
    await expect(save, 'nothing has been typed yet').toBeDisabled();
    await expect(modal.getByTestId('menubar-format-dirty')).toHaveCount(0);

    await field.fill('{title} · {countdown}');
    await expect(save).toBeEnabled();
    await expect(modal.getByTestId('menubar-format-dirty')).toHaveText('Unsaved');

    await save.click();
    await expect(modal.getByTestId('menubar-format-note')).toHaveText('Saved');
    await expect(save, 'and there is nothing left to save').toBeDisabled();
    await expect(modal.getByTestId('menubar-format-dirty')).toHaveCount(0);
  });

  /**
   * A refusal is said once, on its own line, while the box still holds what
   * was refused. Edited back to the saved format, there is nothing refused
   * left to explain: the reason used to show twice then, once beside the
   * buttons and once below, and stayed as an alert over a valid format.
   */
  test('a refused format says why once, and not after the box is back to what is saved', async ({ page }) => {
    await page.goto(app('writable'));
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Menu bar' }).click();

    const field = modal.getByLabel('Meeting label format');
    const reason = modal.getByText('Use {title}, {time}, {end_time}, {countdown}, or {calendar}.');
    await field.fill('{title} in {room}');
    await modal.getByRole('button', { name: 'Save format' }).click();
    await expect(modal.getByRole('alert')).toContainText('Use {title}, {time}, {end_time}, {countdown}, or {calendar}.');
    await expect(reason).toHaveCount(1);
    await expect(modal.getByTestId('menubar-format-dirty')).toHaveText('Unsaved');

    await field.fill(DEFAULT_MEETING_FORMAT);
    await expect(modal.getByTestId('menubar-format-dirty')).toHaveCount(0);
    await expect(reason).toHaveCount(0);
    await expect(modal.getByRole('alert')).toHaveCount(0);
  });

  test('a Reset that fails over a saved format says why once', async ({ page }) => {
    // Nothing unsaved in the box, so the note beside the buttons is free to
    // speak; the failure still belongs to its own line alone.
    await page.goto(app('writable'));
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Menu bar' }).click();

    await modal.getByLabel('Meeting label format').fill('{title}');
    await modal.getByRole('button', { name: 'Save format' }).click();
    await expect(modal.getByTestId('menubar-format-note')).toHaveText('Saved');

    await page.evaluate(() => window.__harness.failNextSetting('menubarLabelFormat', 'The database is busy.'));
    await modal.getByRole('button', { name: 'Reset format' }).click();
    await expect(modal.getByRole('alert')).toContainText('The database is busy.');
    await expect(modal.getByText('The database is busy.')).toHaveCount(1);
    await expect(modal.getByLabel('Meeting label format')).toHaveValue('{title}');
  });

  test('Reset format is dead while the format already is the default', async ({ page }) => {
    await page.goto(app('writable'));
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Menu bar' }).click();

    const reset = modal.getByRole('button', { name: 'Reset format' });
    await expect(reset).toBeDisabled();

    await modal.getByLabel('Meeting label format').fill('{title}');
    await expect(reset).toBeEnabled();
    await reset.click();
    await expect(modal.getByLabel('Meeting label format')).toHaveValue(DEFAULT_MEETING_FORMAT);
    await expect(reset).toBeDisabled();
  });

  /**
   * What "Show the tray icon" takes with it differs by desktop, and the hint
   * has to say which: on macOS the icon *is* the agenda's only door, on
   * Omarchy the bar widget is separate and stays. v3.3.0–v3.5.0 coupled the
   * Omarchy widget to this switch; the wording is the user-facing half of
   * undoing that.
   */
  for (const [desktop, phrase] of [
    ['macos', 'the agenda popup, the meeting label and the Join button all go with it'],
    ['omarchy', 'The bar widget is separate and stays'],
    ['linux', 'Keep another way to access these actions'],
  ] as const) {
    test(`the tray-icon hint says what the switch does on ${desktop}`, async ({ page }) => {
      // The stub reads its settings from sessionStorage at install, so
      // seeding the desktop there is how a spec chooses one.
      await page.addInitScript(([k, d]) => sessionStorage.setItem(k, JSON.stringify({ desktop: d })), ['omacal-stub-settings', desktop] as const);
      await page.goto(app('writable'));
      await page.getByRole('button', { name: 'Menu' }).click();
      await page.getByRole('button', { name: 'Settings…' }).click();
      const modal = page.getByRole('dialog', { name: 'Settings' });
      await modal.getByRole('tab', { name: 'Menu bar' }).click();
      await expect(modal.getByTestId('tray-icon-hint')).toContainText(phrase);
    });
  }

  /** The three section choices save together, answer beside the control
   *  that asked, and are what the pane shows again afterwards. */
  test('the About tab says who made OmaCal and opens its two links through the backend', async ({ page }) => {
    await page.goto(app('writable'));
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'About' }).click();

    const pane = modal.getByRole('tabpanel', { name: 'About' });
    // The app icon (#128), and painted rather than merely present: a visible
    // box can still be clipped or covered, so ask what is at its centre.
    const mark = pane.getByRole('img', { name: 'OmaCal' });
    await expect(mark).toBeVisible();
    const box = await mark.boundingBox();
    expect(box!.width).toBeGreaterThanOrEqual(64);
    const painted = await page.evaluate(({ x, y }) =>
      document.elementFromPoint(x, y)?.closest('svg')?.getAttribute('aria-label') ?? null,
    { x: box!.x + box!.width / 2, y: box!.y + box!.height / 2 });
    expect(painted).toBe('OmaCal');
    await expect(pane).toContainText('Extreme Labs');
    await expect(pane).toContainText('open source');
    await expect(pane).toContainText('Pull requests, issues and feedback are all welcome.');
    // The running version is the footer's job, on every tab, so About does not repeat it.
    await expect(modal.getByTestId('app-version')).toBeVisible();

    // A name, never a URL: what the page can send is what the backend can refuse.
    await pane.getByRole('link', { name: 'GitHub repository' }).click();
    await pane.getByRole('link', { name: 'omacal.app' }).click();
    const asked = await page.evaluate(() => window.__harness.calls
      .filter((c) => c.cmd === 'open_project_link').map((c) => (c.args as { link: string }).link));
    expect(asked).toEqual(['repository', 'site']);
  });

  test('the agenda popup section choices save and answer beside the control', async ({ page }) => {
    await page.goto(app('writable'));
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Menu bar' }).click();

    await modal.getByLabel('Further days').selectOption('2');
    await expect(modal.getByTestId('menubar-sections-note')).toHaveText('Saved');
    await modal.getByLabel('Tomorrow', { exact: true }).uncheck();
    await expect(modal.getByTestId('menubar-sections-note')).toHaveText('Saved');
    await modal.getByLabel('Earlier today').selectOption('off');
    await expect(modal.getByTestId('menubar-sections-note')).toHaveText('Saved');

    const calls = await page.evaluate(() => window.__harness.settingValues('menubarSections'));
    expect(calls).toEqual([
      { earlier: 'folded', tomorrow: true, daysAhead: 2 },
      { earlier: 'folded', tomorrow: false, daysAhead: 2 },
      { earlier: 'off', tomorrow: false, daysAhead: 2 },
    ]);

    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    await modal.getByRole('tab', { name: 'Menu bar' }).click();
    await expect(modal.getByLabel('Further days')).toHaveValue('2');
    await expect(modal.getByLabel('Tomorrow', { exact: true })).not.toBeChecked();
    await expect(modal.getByLabel('Earlier today')).toHaveValue('off');
  });

  test('quiet titles save as a trimmed list with their match and switches, and are remembered', async ({ page }) => {
    // #216. One title per line; blank lines and surrounding spaces are the
    // form's to drop before it sends, because the backend refuses a blank
    // title rather than tidying one.
    await page.goto(app('writable'));
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Menu bar' }).click();

    const titles = modal.getByLabel('Titles', { exact: true });
    const save = modal.getByRole('button', { name: 'Save titles' });
    await expect(save).toBeDisabled();
    await titles.fill('  Unavailable \n\n Focus time\n');
    await expect(modal.getByTestId('quiet-dirty')).toHaveText('Unsaved');
    await save.click();
    await expect(modal.getByTestId('quiet-note')).toHaveText('Saved');
    await expect(titles).toHaveValue('Unavailable\nFocus time');
    await expect(save).toBeDisabled();

    await modal.getByLabel('Match', { exact: true }).selectOption('contains');
    await expect(modal.getByTestId('quiet-note')).toHaveText('Saved');
    await modal.getByLabel('Hide from reminders').uncheck();
    await expect(modal.getByTestId('quiet-note')).toHaveText('Saved');
    await modal.getByLabel('Hide from the menu bar').uncheck();
    await expect(modal.getByTestId('quiet-note')).toHaveText('Saved');

    expect(await page.evaluate(() => window.__harness.settingValues('quietEvents'))).toEqual([
      { titles: ['Unavailable', 'Focus time'], match: 'exact', menubar: true, reminders: true },
      { titles: ['Unavailable', 'Focus time'], match: 'contains', menubar: true, reminders: true },
      { titles: ['Unavailable', 'Focus time'], match: 'contains', menubar: true, reminders: false },
      { titles: ['Unavailable', 'Focus time'], match: 'contains', menubar: false, reminders: false },
    ]);

    // A refusal is said on its own line, and the box keeps what was typed.
    await titles.fill('x'.repeat(201));
    await save.click();
    await expect(modal.getByRole('alert').filter({ hasText: 'quiet title' }))
      .toContainText('Keep each quiet title to 200 characters or fewer.');
    await expect(modal.getByTestId('quiet-dirty')).toHaveText('Unsaved');

    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    await modal.getByRole('tab', { name: 'Menu bar' }).click();
    await expect(titles).toHaveValue('Unavailable\nFocus time');
    await expect(modal.getByLabel('Match', { exact: true })).toHaveValue('contains');
    await expect(modal.getByLabel('Hide from the menu bar')).not.toBeChecked();
    await expect(modal.getByLabel('Hide from reminders')).not.toBeChecked();
  });

  test('a refused quiet list says why once, and not after the box is back to what is saved', async ({ page }) => {
    // As the meeting label format: the reason has its own line while the box
    // holds what was refused, and edited back to the saved list there is
    // nothing refused left to explain.
    await page.goto(app('writable'));
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Menu bar' }).click();

    const titles = modal.getByLabel('Titles', { exact: true });
    await titles.fill('Unavailable');
    await modal.getByRole('button', { name: 'Save titles' }).click();
    await expect(modal.getByTestId('quiet-note')).toHaveText('Saved');

    const reason = modal.getByText('Keep each quiet title to 200 characters or fewer.');
    await titles.fill(`Unavailable\n${'x'.repeat(201)}`);
    await modal.getByRole('button', { name: 'Save titles' }).click();
    await expect(reason).toHaveCount(1);
    await expect(modal.getByTestId('quiet-dirty')).toHaveText('Unsaved');

    await titles.fill(' Unavailable \n');
    await expect(modal.getByTestId('quiet-dirty')).toHaveCount(0);
    await expect(reason).toHaveCount(0);
    await expect(modal.getByRole('alert')).toHaveCount(0);
  });

  /**
   * A click or a pick changes the control before anything is saved, so when
   * the save fails the control has to be put back, or it shows a choice
   * OmaCal does not have. Every switch, menu, slider and number in the
   * dialog, whatever pane it is in (they are all in the page at once), so one
   * added later is held to it too.
   *
   * Text boxes are the exception on purpose: they have a Save button, and what
   * somebody typed is theirs to try again with.
   */
  for (const desktop of ['linux', 'omarchy', 'macos'] as const) {
    test(`every control in Settings goes back when its save fails, on ${desktop}`, async ({ page }) => {
      await page.addInitScript(([k, d]) => sessionStorage.setItem(k, JSON.stringify({
        desktop: d, showDate: true, menubarDateFormat: 'general', fallbackReminderMinutes: [10],
      })), ['omacal-stub-settings', desktop] as const);
      await page.goto(app('writable'));
      await page.getByRole('button', { name: 'Menu' }).click();
      await page.getByRole('button', { name: 'Settings…' }).click();
      const modal = page.getByRole('dialog', { name: 'Settings' });
      await expect(modal.getByLabel('Show times as')).toBeEnabled();

      const { tried, wrong } = await modal.evaluate(async (el) => {
        type Control = HTMLInputElement & HTMLSelectElement;
        const settle = () => new Promise((r) => setTimeout(r, 60));
        const isMenu = (c: Control) => c.tagName === 'SELECT';
        const isSwitch = (c: Control) => ['checkbox', 'radio'].includes(c.type);
        const shown = (c: Control) => (isSwitch(c) ? String(c.checked) : c.value);
        const saves = () => window.__harness.calls.filter((c) => c.cmd === 'set_setting').length;
        const tried: string[] = [];
        const wrong: string[] = [];
        window.__harness.failEverySetting('Could not save.');
        for (const c of el.querySelectorAll<Control>(
          'select, input[type=checkbox], input[type=radio], input[type=range], input[type=number]')) {
          if (c.disabled) continue;
          const name = c.labels?.[0]?.textContent?.trim().replace(/\s+/g, ' ').slice(0, 40)
            || c.getAttribute('aria-label') || c.id;
          const before = shown(c);
          const asked = saves();
          if (isMenu(c)) {
            const other = [...c.options].find((o) => !o.disabled && o.value !== c.value);
            if (!other) continue;
            c.value = other.value;
          } else if (!isSwitch(c)) {
            c.value = String(Number(c.value) + Number(c.step || 1));
            c.dispatchEvent(new Event('input', { bubbles: true }));
          }
          if (isSwitch(c)) c.click();
          else c.dispatchEvent(new Event('change', { bubbles: true }));
          await settle();
          // The calendar list saves elsewhere and has its own specs; a radio
          // already chosen, and a box with a Save button, save nothing here.
          if (saves() === asked) continue;
          tried.push(name);
          if (shown(c) !== before) wrong.push(`${name}: stored ${before}, shows ${shown(c)}`);
        }
        return { tried, wrong };
      });
      expect(wrong).toEqual([]);
      // So that a renamed command or a page that never loaded cannot pass.
      expect(tried.length, tried.join(', ')).toBeGreaterThan(40);
    });
  }

  /** The same by hand, on a menu that keeps the keyboard focus: Svelte treats
   *  a focused menu apart. And the next pick, once saving works, is saved. */
  test('a focused menu goes back too, and the next pick is saved', async ({ page }) => {
    await page.goto(app('writable'));
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const times = page.getByRole('dialog', { name: 'Settings' }).getByLabel('Show times as');
    await expect(times).toHaveValue('24h');
    await page.evaluate(() => window.__harness.failNextSetting('timeFormat', 'Could not save.'));
    await times.focus();
    await times.selectOption('12h');
    await expect(page.getByText('Could not save.')).toBeVisible();
    await expect(times).toBeFocused();
    await expect(times).toHaveValue('24h');

    await times.selectOption('12h');
    await expect.poll(() => page.evaluate(() => window.__harness.settingValues('timeFormat'))).toEqual(['12h', '12h']);
    await expect(times).toHaveValue('12h');
  });

  /** #300. Named for what it does on each desktop: a Linux panel gets a white
   *  icon, and macOS picks white or black itself. */
  for (const [desktop, label, hint] of [
    ['linux', 'White tray icon', 'Leave it off if your panel is light'],
    ['omarchy', 'White tray icon', 'Leave it off if your panel is light'],
    ['macos', "Match the menu bar's color", 'white or black, like the icons beside it'],
  ] as const) {
    test(`the tray icon can be one colour on ${desktop}, and is remembered`, async ({ page }) => {
      await page.addInitScript(([k, d]) => {
        if (!sessionStorage.getItem(k)) sessionStorage.setItem(k, JSON.stringify({ desktop: d }));
      }, ['omacal-stub-settings', desktop] as const);
      await page.goto(app('writable'));
      const modal = page.getByRole('dialog', { name: 'Settings' });
      const openPane = async () => {
        await page.getByRole('button', { name: 'Menu' }).click();
        await page.getByRole('button', { name: 'Settings…' }).click();
        await modal.getByRole('tab', { name: 'Menu bar' }).click();
      };
      await openPane();
      const box = modal.getByLabel(label, { exact: true });
      await expect(box).not.toBeChecked();
      await expect(modal.getByTestId('tray-white-hint')).toContainText(hint);

      await box.check();
      expect(await page.evaluate(() => window.__harness.settingValues('trayIconWhite'))).toEqual([true]);
      await expect(modal.getByTestId('tray-white-note')).toHaveText('Saved');

      await page.keyboard.press('Escape');
      await expect(modal).toHaveCount(0);
      await openPane();
      await expect(modal.getByLabel(label, { exact: true })).toBeChecked();

      // A save that fails says so, and the box goes back to what is stored.
      await page.evaluate(() => window.__harness.failNextSetting('trayIconWhite', 'Could not save.'));
      await modal.getByLabel(label, { exact: true }).click();
      await expect(modal.getByTestId('tray-white-note')).toContainText('Could not save.');
      await expect(modal.getByLabel(label, { exact: true })).toBeChecked();
    });
  }

  test("today's date can be asked for, and is remembered", async ({ page }) => {
    // Asked for 2026-09-04. One switch dresses two surfaces: the tray icon
    // *becomes* the date, because a tray host draws icons and nothing else,
    // and the bar widget draws it beside its mark from the feed. Off by
    // default — the mark is what says which app it is.
    await page.goto(app('writable'));
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Menu bar' }).click();
    const box = modal.getByLabel("Show today's date");
    await expect(box).not.toBeChecked();

    await box.check();
    const calls = await page.evaluate(
      () => window.__harness.settingValues('showDate'),
    );
    expect(calls).toEqual([true]);
    // And it says so beside the box — the save was always real; the answer
    // went to the foot of the modal, which reads as no answer.
    await expect(modal.getByTestId('show-date-note')).toHaveText('Saved');

    // Reopened, the box shows what was stored rather than its own default.
    await page.keyboard.press('Escape');
    await expect(modal).toHaveCount(0);
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    await modal.getByRole('tab', { name: 'Menu bar' }).click();
    await expect(modal.getByLabel("Show today's date")).toBeChecked();
  });
});

/**
 * The tasks panel's list picker, which does two jobs (#68, @xmha97): it
 * chooses where a new task lands *and* filters the rows to that list.
 *
 * The panel had no coverage at all before this; these are its first specs,
 * so they pin the default view as well as the filtering, because "shows
 * every task until you say otherwise" is the behaviour a filter is most
 * likely to break.
 */
test.describe('the tasks sidebar', () => {
  const openTasks = async (page: import('@playwright/test').Page) => {
    // The groups are relative to now, so the clock is fixed to the same
    // Monday the fixtures are dated against.
    await page.clock.setFixedTime(APP_NOW);
    await page.goto(app());
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Tasks…' }).click();
    return page.getByRole('complementary', { name: 'Tasks' });
  };
  const lastCall = (page: import('@playwright/test').Page, cmd: string) => page.evaluate((c) =>
    (window as any).__harness.calls.filter((x: any) => x.cmd === c).pop()?.args, cmd);

  /** #145. A repeating task says so on its row, and a tick on it leaves
   *  the row open a week on, with a line saying when it is next due: a row
   *  that stayed after its tick would otherwise look like a tick that did
   *  not take. The occurrence done is on the Done list. A one-off has no
   *  mark, and its tick says nothing extra. */
  test('a repeating task says so, and a tick moves it on', async ({ page }) => {
    await page.clock.setFixedTime(APP_NOW);
    await page.goto(app('repeating-task'));
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Tasks…' }).click();
    const side = page.getByRole('complementary', { name: 'Tasks' });
    const row = side.locator('.row').filter({ hasText: 'Water the plants' }).first();
    await expect(row.getByRole('img', { name: 'Repeats' })).toBeVisible();
    await expect(side.locator('.row').filter({ hasText: 'Buy milk' }).getByRole('img', { name: 'Repeats' })).toHaveCount(0);
    const dueBefore = await row.locator('.due').textContent();

    await row.getByRole('checkbox', { name: 'Complete Water the plants' }).click();
    await expect(side.getByRole('status')).toHaveText(/^“Water the plants” is done\. Next one: .+\.$/);
    await expect(row.getByRole('checkbox', { name: 'Complete Water the plants' })).not.toBeChecked();
    await expect(row.locator('.due')).not.toHaveText(dueBefore!);
    await expect(side.getByRole('status')).toContainText((await row.locator('.due').textContent())!.trim());
    await expect(side.getByRole('checkbox', { name: 'Reopen Water the plants' }), 'the occurrence done is on Done').toHaveCount(1);
    await expect(side.getByRole('checkbox', { name: 'Complete Water the plants' }), 'and the task is open once').toHaveCount(1);

    await side.locator('.row').filter({ hasText: 'Buy milk' }).getByRole('checkbox').click();
    await expect(side.getByRole('status')).toHaveCount(0);
  });

  /** Deleting a task removes it from the server at once and there is no
   *  undo, so the × asks first: one click turns it into "Delete?", and only
   *  that deletes. Anything else (another row, Escape) leaves the task. */
  test('the × asks before a task is deleted', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByText('Buy milk').hover(); // the × shows on the row's hover
    await side.getByRole('button', { name: 'Delete Buy milk' }).click();
    expect(await lastCall(page, 'delete_task_cmd')).toBeUndefined();
    await expect(side.getByText('Buy milk')).toBeVisible();

    await side.getByRole('button', { name: 'Confirm delete Buy milk' }).click();
    await expect.poll(() => lastCall(page, 'delete_task_cmd')).toEqual({ id: 11 });
    await expect(side.getByText('Buy milk')).toHaveCount(0);
  });

  /** The sidebar sits beside the week rather than over it: tasks are worked
   *  next to the calendar, and a panel covering the grid hides the thing the
   *  dates refer to. */
  test('opens beside the calendar, leaving the week visible', async ({ page }) => {
    const side = await openTasks(page);
    await expect(side).toBeVisible();
    await expect(page.locator('.ev').first()).toBeVisible();

    const [sideBox, gridBox] = await Promise.all([
      side.boundingBox(), page.locator('.workspace .view').boundingBox(),
    ]);
    expect(sideBox!.x + sideBox!.width).toBeLessThanOrEqual(gridBox!.x + 1);
  });

  /** #130: the edge is the control, and what it leaves is kept. The width
   *  rides `AppSettings` the way the hour zoom does, so a panel widened
   *  once is that wide again tomorrow. Measured through the separator's own
   *  `aria-valuenow`: the panel's box carries its 1px border as well. */
  const widthCalls = (page: import('@playwright/test').Page) =>
    page.evaluate(() => (window as any).__harness.settingValues('tasksWidth'));

  test('the sidebar is resized by dragging its edge, and the width is stored', async ({ page }) => {
    const side = await openTasks(page);
    const grip = side.getByRole('separator', { name: 'Tasks width' });
    await expect(grip).toHaveAttribute('aria-valuenow', '288');
    const before = (await side.boundingBox())!.width;

    const g = (await grip.boundingBox())!;
    await page.mouse.move(g.x + g.width / 2, g.y + g.height / 2);
    await page.mouse.down();
    await page.mouse.move(g.x + g.width / 2 + 90, g.y + g.height / 2, { steps: 8 });
    await page.mouse.up();

    await expect(grip).toHaveAttribute('aria-valuenow', '378');
    expect(Math.round((await side.boundingBox())!.width - before)).toBe(90);
    // Written once it settles, not per move (the debounce is 400ms).
    await expect.poll(async () => await widthCalls(page)).toEqual([378]);
  });

  test('the arrow keys move the edge, and it is held to the range', async ({ page }) => {
    const side = await openTasks(page);
    const grip = side.getByRole('separator', { name: 'Tasks width' });
    await grip.focus();
    await page.keyboard.press('ArrowRight');
    await expect(grip).toHaveAttribute('aria-valuenow', '296');
    await page.keyboard.press('Shift+ArrowLeft');
    await expect(grip).toHaveAttribute('aria-valuenow', '264');
    // The ends: a hand that keeps going lands on the range, not past it.
    await page.keyboard.press('End');
    await expect(grip).toHaveAttribute('aria-valuenow', '560');
    await page.keyboard.press('Home');
    await expect(grip).toHaveAttribute('aria-valuenow', '220');
    await expect.poll(async () => (await widthCalls(page)).at(-1)).toBe(220);
  });

  /** **A Google-only install can still have tasks** (Plamen, 2026-09-16).
   *  Google keeps tasks in another product with another API, so such an
   *  install had a pane that could never hold one and no way to make a list.
   *  The empty state now offers one that lives on this machine. */
  test('with no task lists at all, the pane offers one on this device', async ({ page }) => {
    await page.clock.setFixedTime(APP_NOW);
    await page.goto(app());
    await page.evaluate(() => window.__harness.noTaskLists());
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Tasks…' }).click();
    const side = page.getByRole('complementary', { name: 'Tasks' });
    await expect(side).toContainText('No task lists yet');
    // The add field is not offered while there is nowhere to put a task.
    await expect(side.getByPlaceholder('Add a task…')).toHaveCount(0);

    await side.getByRole('button', { name: 'Create a list on this device' }).click();

    // The list arrives, the button goes, and the field is there to type in.
    await expect(side.getByPlaceholder('Add a task…')).toBeVisible();
    await expect(side.getByRole('button', { name: 'Create a list on this device' })).toHaveCount(0);
    await expect(side).toContainText('No tasks yet.');

    // And it is a working list: a task lands on it.
    await side.getByPlaceholder('Add a task…').fill('Water the plants');
    await side.getByPlaceholder('Add a task…').press('Enter');
    await expect(side.getByText('Water the plants')).toBeVisible();
    const created = await page.evaluate(() => window.__harness.calls
      .filter((c) => c.cmd === 'create_task')
      .map((c) => (c.args as { calendarId: number }).calendarId));
    expect(created).toEqual([77]);
  });

  /** One control, one job: the rows regroup and nothing else changes. */
  test('the grouping swaps between By when and By list', async ({ page }) => {
    const side = await openTasks(page);
    await expect(side.getByRole('button', { name: 'By when' })).toHaveAttribute('aria-pressed', 'true');
    await expect(side.locator('.hlabel', { hasText: /^Overdue$/ })).toBeVisible();
    await expect(side.locator('.hlabel', { hasText: /^Today$/ })).toBeVisible();

    await side.getByRole('button', { name: 'By list' }).click();
    await expect(side.getByRole('button', { name: 'By list' })).toHaveAttribute('aria-pressed', 'true');
    await expect(side.locator('.hlabel', { hasText: /^Overdue$/ })).toHaveCount(0);
    await expect(side.locator('.hlabel', { hasText: /^Work$/ })).toBeVisible();
    await expect(side.locator('.hlabel', { hasText: /^Personal$/ })).toBeVisible();

    // Same tasks either way — only the headings changed.
    for (const t of ['Buy milk', 'Ship the release', 'Answer the issue']) {
      await expect(side.getByText(t)).toBeVisible();
    }
  });

  test('an overdue task is marked, and a done one never is', async ({ page }) => {
    const side = await openTasks(page);
    await expect(side.locator('.due.overdue')).toHaveCount(1);
    await expect(side.locator('.hlabel', { hasText: /^Done today$/ })).toBeVisible();
    await expect(side.getByText('Old standup note')).toBeVisible();
  });

  /** The feature the panel never had: a task can be given a date, and the
   *  date can be changed afterwards. */
  test('a task takes a due date, and the row shows it', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('button', { name: 'Buy milk' }).click();
    await side.getByRole('button', { name: 'Tomorrow' }).click();
    await side.getByRole('button', { name: 'Save' }).click();

    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'update_task').pop()?.args,
    )).toMatchObject({ summary: 'Buy milk', dueAllDay: true });
    await expect(side.locator('.due', { hasText: /^Tomorrow$/ })).toHaveCount(1);
  });

  /** #222: the editor sets In progress or Cancelled. A cancelled task stays
   *  in its group, crossed out and labelled, and is never red; Open undoes
   *  it. In progress past its due date is still late. */
  test('a task can be set in progress or cancelled from its editor', async ({ page }) => {
    const side = await openTasks(page);
    const setStatus = async (title: string, choice: string) => {
      await side.getByRole('button', { name: title }).click();
      await side.getByRole('combobox', { name: 'Status' }).click();
      await side.getByRole('option', { name: choice, exact: true }).click();
      await side.getByRole('button', { name: 'Save' }).click();
    };
    const row = side.locator('.row', { has: page.getByRole('button', { name: 'Answer the issue' }) });
    const overdueHead = side.locator('.head', { has: page.locator('.hlabel', { hasText: /^Overdue$/ }) });

    await setStatus('Answer the issue', 'In progress');
    await expect(row.locator('.schip')).toHaveText('In progress');
    await expect(row.locator('.due.overdue')).toHaveCount(1);

    await setStatus('Answer the issue', 'Cancelled');
    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'set_task_status').pop()?.args,
    )).toMatchObject({ id: 14, status: 'cancelled' });
    await expect(row).toHaveClass(/cancelled/);
    await expect(row.locator('.schip')).toHaveText('Cancelled');
    await expect(row.locator('.due.overdue')).toHaveCount(0);
    await expect(overdueHead.locator('.count')).toHaveText('0');
    await expect(overdueHead.locator('.hlabel')).not.toHaveClass(/warn/);

    await setStatus('Answer the issue', 'Open');
    await expect(row.locator('.schip')).toHaveCount(0);
    await expect(row).not.toHaveClass(/cancelled/);
    await expect(row.locator('.due.overdue')).toHaveCount(1);
  });

  test('a repeating task is not cancelled, and the pane says why', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('textbox', { name: 'New task title' }).fill('Weekly review');
    await side.getByRole('textbox', { name: 'New task title' }).press('Enter');
    await side.getByRole('button', { name: 'Weekly review' }).click();
    await side.getByRole('combobox', { name: 'Status' }).click();
    await side.getByRole('option', { name: 'Cancelled', exact: true }).click();
    await side.getByRole('button', { name: 'Save' }).click();
    await expect(side.getByRole('alert')).toContainText('cannot cancel a single occurrence');
    expect(await page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'update_task').length)).toBe(0);
  });

  /** Priority: the editor sets it, the row shows the word (not just a
   *  colour), and the choice rides the same whole-state save. */
  test('a task takes a priority, and the row shows the word', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('button', { name: 'Buy milk' }).click();
    await side.getByRole('combobox', { name: 'Priority' }).click();
    await side.getByRole('option', { name: 'High' }).click();
    await side.getByRole('button', { name: 'Save' }).click();

    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'update_task').pop()?.args,
    )).toMatchObject({ summary: 'Buy milk', priority: 1 });
    await expect(side.locator('.pchip', { hasText: /^High$/ })).toHaveCount(1);
  });

  /** High, Medium and Low must be told apart in any theme. They used to be the
   *  error red, the theme's accent and the muted grey, so Daylight (red accent)
   *  drew High and Medium nearly alike. The mark is the text colour for an
   *  outlined chip and the fill for High's solid one; the text on that fill is
   *  held to the same 4.5:1 as the others (10px text). */
  test('the three priority levels are told apart in a light and a dark theme', async ({ page }) => {
    const side = await openTasks(page);
    for (const [task, level] of [['Buy milk', 'High'], ['Ship the release', 'Medium'], ['Answer the issue', 'Low']]) {
      await side.getByRole('button', { name: task, exact: true }).click();
      await side.getByRole('combobox', { name: 'Priority' }).click();
      await side.getByRole('option', { name: level }).click();
      await side.getByRole('button', { name: 'Save' }).click();
      await expect(side.locator('.pchip', { hasText: new RegExp(`^${level}$`) })).toHaveCount(1);
    }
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
      latte: { bg: '#eff1f5', surface: '#e9ebef', text: '#4c4f69', muted: '#5c5f77', accent: '#8839ef', is_dark: false },
      // A dark theme with the same red accent: the accent must not matter.
      redDark: { bg: '#1a1b26', surface: '#21222d', text: '#c0caf5', muted: '#a9b1d6', accent: '#ff5555', is_dark: true },
    };
    for (const [name, palette] of Object.entries(themes)) {
      await page.evaluate((p) => window.__harness.emit('theme-changed', p), palette);
      const marks = await side.evaluate((el, bgs) => {
        const rgb = (c: string) => c.startsWith('#')
          ? [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16))
          : (c.match(/[\d.]+/g) ?? []).slice(0, 3).map(Number);
        const lum = (c: number[]) => {
          const [r, g, b] = c.map((v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; });
          return 0.2126 * r + 0.7152 * g + 0.0722 * b;
        };
        const ratio = (a: number[], b: number[]) => {
          const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x);
          return (hi + 0.05) / (lo + 0.05);
        };
        return ['High', 'Medium', 'Low'].map((level) => {
          const cs = getComputedStyle(el.querySelector(`.pchip.${level.toLowerCase()}`)!);
          const text = rgb(cs.color), fill = rgb(cs.backgroundColor);
          const solid = cs.backgroundColor !== 'rgba(0, 0, 0, 0)';
          return {
            level, solid, mark: solid ? fill : text,
            // Text against what is behind it: the fill, or each theme background.
            text: solid ? ratio(text, fill) : Math.min(...bgs.map((b) => ratio(text, rgb(b)))),
            mark_vs_bg: Math.min(...bgs.map((b) => ratio(solid ? fill : text, rgb(b)))),
          };
        });
      }, [palette.bg, palette.surface]);
      const [hi, med, lo] = marks;
      expect(hi.solid, `${name}: High is the filled one`).toBe(true);
      expect(med.solid || lo.solid, `${name}: Medium and Low are outlined`).toBe(false);
      for (const m of marks) {
        expect(m.text, `${name}: ${m.level} text`).toBeGreaterThanOrEqual(4.5);
        expect(m.mark_vs_bg, `${name}: ${m.level} mark`).toBeGreaterThanOrEqual(3);
      }
      // Pairwise apart as the eye reads colour (CIE76 distance in Lab), which
      // a channel difference does not: dark red and dark orange are close in RGB.
      const lab = (c: number[]) => {
        const [r, g, b] = c.map((v) => { v /= 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; });
        const f = (t: number) => (t > 0.008856 ? Math.cbrt(t) : 7.787 * t + 16 / 116);
        const x = f((0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047);
        const y = f(0.2126 * r + 0.7152 * g + 0.0722 * b);
        const z = f((0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883);
        return [116 * y - 16, 500 * (x - y), 200 * (y - z)];
      };
      const apart = (a: number[], b: number[]) => Math.hypot(...lab(a).map((v, i) => v - lab(b)[i]));
      expect(apart(hi.mark, med.mark), `${name}: High vs Medium`).toBeGreaterThan(40);
      expect(apart(med.mark, lo.mark), `${name}: Medium vs Low`).toBeGreaterThan(40);
      expect(apart(hi.mark, lo.mark), `${name}: High vs Low`).toBeGreaterThan(40);
    }
  });

  /** The chip must not make the pane scroll sideways, however long the title
   *  — the row keeps `flex: 1; min-width: 0` so the title ellipsises instead. */
  test('a priority chip never widens the pane', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('button', { name: 'Answer the issue' }).click();
    await side.getByRole('textbox', { name: 'Task title', exact: true })
      .fill('Answer the issue about the quarterly reconciliation and the invoices');
    await side.getByRole('combobox', { name: 'Priority' }).click();
    await side.getByRole('option', { name: 'High' }).click();
    await side.getByRole('button', { name: 'Save' }).click();
    await expect(side.locator('.pchip', { hasText: /^High$/ })).toHaveCount(1);
    const overflow = await side.locator('.rows').evaluate((el) => el.scrollWidth - el.clientWidth);
    expect(overflow, 'nothing in the row is wider than the pane').toBeLessThanOrEqual(0);
  });

  /** The grid draws priority as marks (#190), the pane does not: there the
   *  word chip stays, red, amber and blue at 4.5:1, where the marks would
   *  only be as clear as the calendar's colour. A task on both shows each. */
  test('the pane keeps the word chip while the grid draws the marks', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('button', { name: 'Ship the release', exact: true }).click();
    await side.getByRole('combobox', { name: 'Priority' }).click();
    await side.getByRole('option', { name: 'High' }).click();
    await side.getByRole('button', { name: 'Save' }).click();
    // The grid has them, so their absence below is not a page without any.
    await expect(page.locator('.trow .tchip', { hasText: 'Ship the release' })
      .getByRole('img', { name: 'High priority' })).toHaveText('!!!');
    const row = side.locator('.row', { hasText: 'Ship the release' });
    await expect(row.locator('.pchip', { hasText: /^High$/ })).toHaveCount(1);
    await expect(row.getByRole('img', { name: /priority$/ })).toHaveCount(0);
    await expect(side.locator('.prio')).toHaveCount(0);
  });

  /** The order switch is a view choice: it repaints at once and persists. */
  test('the tasks order switches between date and priority, and is kept', async ({ page }) => {
    const side = await openTasks(page);
    await expect(side.getByRole('button', { name: 'Date', exact: true })).toHaveAttribute('aria-pressed', 'true');
    await side.getByRole('button', { name: 'Priority', exact: true }).click();
    await expect(side.getByRole('button', { name: 'Priority', exact: true })).toHaveAttribute('aria-pressed', 'true');
    await expect.poll(() => page.evaluate(() => (window as any).__harness.settingValues('taskSort')))
      .toEqual(['priority']);
  });

  test('a due date can be cleared again', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('button', { name: 'Ship the release' }).click();
    await side.getByRole('button', { name: 'Clear' }).click();
    await side.getByRole('button', { name: 'Save' }).click();

    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'update_task').pop()?.args.dueMs,
    )).toBe(null);
  });

  test('the title and the note are editable too', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('button', { name: 'Answer the issue' }).click();
    await side.getByRole('textbox', { name: 'Task title', exact: true }).fill('Answer #66');
    await side.getByRole('textbox', { name: 'Notes' }).fill('spec first');
    await side.getByRole('button', { name: 'Save' }).click();

    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'update_task').pop()?.args,
    )).toMatchObject({ summary: 'Answer #66', notes: 'spec first' });
    await expect(side.getByText('Answer #66')).toBeVisible();
  });

  test('a new task lands on the chosen list', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('combobox', { name: 'Task list' }).click();
    await side.getByRole('option', { name: 'Work' }).click();
    await side.getByRole('textbox', { name: 'New task title' }).fill('Cut 2.3.0');
    await side.getByRole('textbox', { name: 'New task title' }).press('Enter');
    await expect(side.getByText('Cut 2.3.0')).toBeVisible();

    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'create_task').pop()?.args.calendarId,
    )).toBe(2);
  });

  /** On "All lists" a task still has to land somewhere, and the input says
   *  where rather than leaving it to be discovered afterwards. */
  test('on every list, the input names where a new task will land', async ({ page }) => {
    const side = await openTasks(page);
    await expect(side.getByRole('textbox', { name: 'New task title' }))
      .toHaveAttribute('placeholder', 'Add to Personal…');
  });

  /** The list picker is the app's own, not GTK's (Plamen, 2026-09-18: "lists
   *  selection is not styled"): its rows are the page's, with each list's
   *  colour, and the keyboard walks them the way a select's would. */
  test('the list picker is drawn by the app and answers the keyboard', async ({ page }) => {
    const side = await openTasks(page);
    const field = side.getByRole('combobox', { name: 'Task list' });
    await expect(field).toHaveText('All lists');
    // Only the dot until it is opened: the name is for a screen reader.
    expect((await field.boundingBox())!.width).toBeLessThan(40);
    await field.focus();
    await page.keyboard.press('ArrowDown');
    const rows = side.getByRole('listbox', { name: 'Task list' }).getByRole('option');
    await expect(rows).toContainText(['All lists', 'Personal', 'Work']);
    await expect(side.getByRole('option', { name: 'All lists' })).toHaveAttribute('aria-selected', 'true');

    // Escape closes only the list: the pane stays.
    await page.keyboard.press('Escape');
    await expect(side.getByRole('listbox')).toHaveCount(0);
    await expect(side).toBeVisible();

    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Enter');
    await expect(field).toHaveText('Work');
    await expect(side.getByRole('textbox', { name: 'New task title' }))
      .toHaveAttribute('placeholder', 'Add to Work…');
    await expect(field).toBeFocused();
  });

  /** The editor says which list a task is on, and Save moves it to another
   *  with the rest of the edit (Plamen, 2026-09-18). */
  test('the editor shows a task\'s list, and Save moves it to another', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('button', { name: 'Answer the issue' }).click();
    const list = side.getByRole('combobox', { name: 'List', exact: true });
    await expect(list).toHaveText('Work');
    await list.click();
    await side.getByRole('option', { name: 'Personal' }).click();
    await expect(list).toHaveText('Personal');
    // Nothing moves until Save.
    expect(await lastCall(page, 'update_task')).toBeUndefined();
    await side.getByRole('button', { name: 'Save' }).click();

    await expect.poll(() => lastCall(page, 'update_task')).toMatchObject({ id: 14, calendarId: 1 });
    await side.getByRole('button', { name: 'By list' }).click();
    const personal = side.locator('.head', { hasText: 'Personal' });
    await expect(personal.locator('.count')).toHaveText('2');
  });

  /** A list's own line (Plamen, 2026-09-18): "Add a task" at the end of a
   *  list opens a row there, Enter adds the task to that list, and a fresh
   *  line waits for the next. */
  test('a list\'s own line adds a task to it and stays open for the next', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('button', { name: 'By list' }).click();
    await side.getByRole('button', { name: '+ Add a task' }).nth(1).click();
    const line = side.getByRole('textbox', { name: 'New task on Work' });
    await expect(line).toBeFocused();
    await line.fill('Tag 4.6.0');
    await line.press('Enter');

    await expect.poll(() => lastCall(page, 'create_task'))
      .toEqual({ calendarId: 2, summary: 'Tag 4.6.0', dueMs: null, dueAllDay: true, priority: 0 });
    await expect(side.locator('.head', { hasText: 'Work' }).locator('.count')).toHaveText('3');
    await expect(line).toHaveValue('');
    await expect(line).toBeFocused();

    // Escape closes it, and adds nothing.
    await line.press('Escape');
    await expect(line).toHaveCount(0);
    await expect(side).toBeVisible();
    await expect(side.getByRole('button', { name: '+ Add a task' })).toHaveCount(2);
  });

  test('leaving a line nobody wrote on closes it, and a written one stays', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('button', { name: 'By list' }).click();
    await side.getByRole('button', { name: '+ Add a task' }).first().click();
    const line = side.getByRole('textbox', { name: 'New task on Personal' });
    await expect(line).toBeFocused();
    // Its own controls are not leaving it.
    await side.getByRole('button', { name: 'Date and time' }).click();
    await expect(line).toBeVisible();
    await side.getByRole('heading', { name: 'Tasks' }).click();
    await expect(line).toHaveCount(0);

    // Once written on, a click elsewhere keeps it, typing and all.
    await side.getByRole('button', { name: '+ Add a task' }).first().click();
    await line.fill('Half a thought');
    await side.getByRole('heading', { name: 'Tasks' }).click();
    await expect(line).toHaveValue('Half a thought');
  });

  test('the line takes a date and an hour before it adds', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('button', { name: 'By list' }).click();
    await side.getByRole('button', { name: '+ Add a task' }).first().click();
    const line = side.getByRole('textbox', { name: 'New task on Personal' });
    await line.fill('Call the accountant');
    await side.getByRole('button', { name: 'Date and time' }).click();
    await side.getByRole('button', { name: 'Tomorrow' }).click();
    const time = side.getByRole('combobox', { name: 'Due time' });
    await time.fill('10:00');
    await time.press('Enter');
    // Folded away, the line still says when.
    await side.getByRole('button', { name: 'Date and time' }).click();
    await expect(side.locator('.newline .due')).toHaveText('Tomorrow 10:00');
    await line.press('Enter');

    await expect.poll(() => lastCall(page, 'create_task')).toEqual({
      calendarId: 1, summary: 'Call the accountant', dueMs: APP_MON + 34 * 3_600_000, dueAllDay: false,
      priority: 0,
    });
  });

  test('saving an edit without picking a list moves nothing', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('button', { name: 'Answer the issue' }).click();
    await side.getByRole('textbox', { name: 'Task title', exact: true }).fill('Answer #66');
    await side.getByRole('button', { name: 'Save' }).click();
    await expect.poll(() => lastCall(page, 'update_task')).toMatchObject({ summary: 'Answer #66', calendarId: null });
  });
});

/**
 * The drop itself (#67): Tauri hands the webview paths rather than HTML5
 * drag events, so the app listens for the runtime's own event. One `.ics`
 * opens the panel; anything else is ignored rather than refused, because a
 * dialog nobody asked for is worse than nothing happening.
 */
test.describe('dropping a file on the calendar', () => {
  const drop = (page: import('@playwright/test').Page, paths: string[]) =>
    page.evaluate((p) => (window as any).__harness.emit('tauri://drag-drop', { paths: p }), paths);

  test('one .ics opens the import panel', async ({ page }) => {
    await page.goto(app());
    await drop(page, ['/home/u/Downloads/work.ics']);
    await expect(page.getByRole('dialog', { name: 'Import work.ics' })).toBeVisible();
  });

  test('anything else is ignored', async ({ page }) => {
    await page.goto(app());
    await drop(page, ['/home/u/Pictures/shot.png']);
    await drop(page, ['/home/u/a.ics', '/home/u/b.ics']);
    await expect(page.getByRole('dialog', { name: /^Import / })).toHaveCount(0);
  });

  /** What an import did is news, not a dialog (2026-12-22): the panel closes,
   *  what landed is a toast that goes by itself, and what the server turned
   *  down stays in the header until dismissed. */
  const importing = async (page: import('@playwright/test').Page, file: string) => {
    await page.clock.install({ time: APP_NOW });
    await page.goto(app('writable'));
    await drop(page, [`/home/u/Downloads/${file}`]);
    const p = page.getByRole('dialog', { name: `Import ${file}` });
    await expect(p.getByRole('button', { name: 'Import 2' })).toBeEnabled();
    await page.keyboard.press('Enter');
    await expect(p).toHaveCount(0);
  };
  const toast = (page: import('@playwright/test').Page) =>
    page.getByRole('status').filter({ hasText: /imported into/ });

  test('an import closes the panel and says what landed in a toast that goes by itself', async ({ page }) => {
    await importing(page, 'work.ics');
    await expect(toast(page)).toContainText('2 events imported into Team');
    await page.clock.runFor(5_000);
    // Soon, and not the default five seconds: the installed clock keeps
    // running, and a toast twice as long would go within them.
    await expect(toast(page)).toHaveCount(0, { timeout: 1_000 });
  });

  test('what an import could not create stays on screen after the toast has gone', async ({ page }) => {
    await importing(page, 'partial.ics');
    await expect(toast(page)).toContainText('1 event imported into Team');
    const lost = page.getByText('1 event could not be imported: Standup');
    await expect(lost).toBeVisible();
    await page.clock.runFor(5_000);
    await expect(toast(page)).toHaveCount(0);
    await expect(lost).toBeVisible();
  });
});

/**
 * A guest's proposed new time. Google tells its own calendar and nobody
 * else's, so it reaches this app as the file on the email, by whichever of
 * the three ways a file does. It is shown as a question about the meeting it
 * is for, and accepting it is the write a drop makes, told to the guests.
 */
test.describe('a file that proposes a new time', () => {
  const H = 3_600_000;
  const DAY = 24 * H;
  const panel = (page: Page) => page.getByRole('dialog', { name: 'Proposed new time' });
  const callsTo = (page: Page, cmd: string): Promise<any[]> => page.evaluate(
    (c) => (window as any).__harness.calls.filter((call: any) => call.cmd === c).map((call: any) => call.args), cmd);
  const start = async (page: Page) => {
    await page.clock.setFixedTime(APP_NOW);
    await page.goto(app('writable'));
    await expect(page.locator('.vswitch button')).toHaveCount(5);
    await expect(page.locator('.ev').first()).toBeVisible();
  };
  const drop = (page: Page, file: string) => page.evaluate(
    (path) => (window as any).__harness.emit('tauri://drag-drop', { paths: [path] }), `/home/u/Downloads/${file}`);

  for (const way of ['dropped', 'opened', 'picked']) {
    test(`${way}, it asks about the meeting and imports nothing`, async ({ page }) => {
      await start(page);
      const path = '/home/u/Downloads/invite.ics';
      if (way === 'dropped') await drop(page, 'invite.ics');
      if (way === 'opened') await page.evaluate((p) => (window as any).__harness.emit('open-file', p), path);
      if (way === 'picked') {
        await page.evaluate((p) => (window as any).__harness.pickAnswers(p), path);
        await page.keyboard.press('n');
        await page.getByRole('dialog', { name: 'New event' }).getByRole('button', { name: 'Import .ics…' }).click();
        await expect(page.getByRole('dialog', { name: 'New event' })).toHaveCount(0);
      }
      await expect(panel(page)).toContainText('Client call');
      await expect(page.getByRole('dialog', { name: /^Import / })).toHaveCount(0);
      expect(await callsTo(page, 'plan_ics_import')).toEqual([]);
      expect(await callsTo(page, 'update_event')).toEqual([]);
    });
  }

  test('accepting moves the meeting to the proposed time and tells the guests', async ({ page }) => {
    await start(page);
    await drop(page, 'invite.ics');
    await panel(page).getByRole('button', { name: 'Move and notify guests' }).click();
    await expect(panel(page)).toHaveCount(0);
    await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);
    const [args] = await callsTo(page, 'update_event');
    expect(args).toMatchObject({
      id: APP_GUESTS_ID, scope: 'all', occurrenceStartMs: APP_MON + DAY + 10 * H, sendUpdates: 'all',
      fields: { when: { kind: 'timed', startMs: APP_MON + 2 * DAY + 15 * H, endMs: APP_MON + 2 * DAY + 16 * H } },
    });
  });

  test('accepting for a series moves that date alone, and shows the week it went to', async ({ page }) => {
    await start(page);
    await drop(page, 'series.ics');
    await panel(page).getByRole('button', { name: 'Move and notify guests' }).click();
    await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);
    expect((await callsTo(page, 'update_event'))[0]).toMatchObject({
      id: APP_SERIES_ID, scope: 'this', occurrenceStartMs: APP_SERIES_OCCURRENCE, sendUpdates: 'all',
      fields: { when: { startMs: APP_MON + 8 * DAY + 11 * H, endMs: APP_MON + 8 * DAY + 11.5 * H } },
    });
    await expect(page.locator('h1')).toHaveText('February 2024');
  });

  test('where nobody is emailed, the move asks for no email', async ({ page }) => {
    await start(page);
    await drop(page, 'caldav.ics');
    await panel(page).getByRole('button', { name: 'Move meeting' }).click();
    await expect.poll(() => callsTo(page, 'update_event')).toHaveLength(1);
    expect((await callsTo(page, 'update_event'))[0]).toMatchObject({ id: APP_ONE_OFF_ID, sendUpdates: 'none' });
  });

  test('keeping the current time writes nothing', async ({ page }) => {
    await start(page);
    await drop(page, 'invite.ics');
    await panel(page).getByRole('button', { name: 'Keep current time' }).click();
    await expect(panel(page)).toHaveCount(0);
    expect(await callsTo(page, 'update_event')).toEqual([]);
  });

  /** Refused by the backend in words for the user: said, and no panel of
   *  either kind, since importing the file would add a second copy. */
  test('one that cannot be shown says why, and offers no import', async ({ page }) => {
    await start(page);
    await drop(page, 'elsewhere.ics');
    await expect(page.getByText(PROPOSAL_REFUSED)).toBeVisible();
    await expect(panel(page)).toHaveCount(0);
    await expect(page.getByRole('dialog', { name: /^Import / })).toHaveCount(0);
  });

  /** The calendar behind an open question stays where it is, for a key and
   *  for a wheel. Month, whose wheel pages. */
  test('the month does not turn behind the panel', async ({ page }) => {
    await start(page);
    await page.keyboard.press('3');
    await expect(page.locator('h1')).toHaveText('January 2024');
    await drop(page, 'invite.ics');
    await expect(panel(page)).toBeVisible();
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('n');
    const wheel = () => page.locator('.view').dispatchEvent('wheel', { deltaY: 120, cancelable: true });
    await wheel();
    await expect(page.locator('h1')).toHaveText('January 2024');
    await expect(page.getByRole('dialog', { name: 'New event' })).toHaveCount(0);
    await page.keyboard.press('Escape');
    await expect(panel(page)).toHaveCount(0);
    await expect(page.locator('h1')).toHaveText('January 2024');
    // The question answered, the same wheel turns it.
    await wheel();
    await expect(page.locator('h1')).toHaveText('February 2024');
  });
});

/**
 * The visible way in (#180): drag-and-drop works, but nobody finds it without
 * being told, and a new event is where people look for a way to bring events
 * in. The button asks for a file and then hands it to the panel a drop opens,
 * so a picked file and a dropped one are imported the same way.
 */
test.describe('importing from the new-event form', () => {
  const newForm = (page: import('@playwright/test').Page) => page.getByRole('dialog', { name: 'New event' });
  const picks = (page: import('@playwright/test').Page) =>
    page.evaluate(() => (window as any).__harness.calls.filter((c: any) => c.cmd === 'pick_ics_file').length);
  /** Mounted, keys and all, before `n` is pressed: the keydown listener is
   *  attached on mount, and the view switcher is the mark that it has. */
  const openNew = async (page: import('@playwright/test').Page) => {
    await page.clock.setFixedTime(APP_NOW);
    await page.goto(app('writable'));
    await expect(page.locator('.vswitch button')).toHaveCount(5);
  };

  test('a picked file closes the form and opens the import panel', async ({ page }) => {
    await openNew(page);
    await page.keyboard.press('n');
    await newForm(page).getByRole('button', { name: 'Import .ics…' }).click();
    await expect(page.getByRole('dialog', { name: 'Import webinars.ics' })).toBeVisible();
    await expect(newForm(page)).toHaveCount(0);
    expect(await picks(page)).toBe(1);
  });

  test('a dismissed chooser leaves the form as it was', async ({ page }) => {
    await openNew(page);
    await page.evaluate(() => (window as any).__harness.pickAnswers(null));
    await page.keyboard.press('n');
    await newForm(page).getByLabel('Title', { exact: true }).fill('Half typed');
    await newForm(page).getByRole('button', { name: 'Import .ics…' }).click();
    await expect.poll(() => picks(page)).toBe(1);
    await expect(newForm(page)).toBeVisible();
    await expect(newForm(page).getByLabel('Title', { exact: true })).toHaveValue('Half typed');
    await expect(page.getByRole('dialog', { name: /^Import / })).toHaveCount(0);
  });

  test('an edit offers no import', async ({ page }) => {
    await page.clock.setFixedTime(APP_NOW);
    await page.goto(app('writable'));
    await page.locator('.ev').filter({ hasText: 'Standup' }).first().click();
    await page.getByRole('button', { name: 'Edit', exact: true }).click();
    const edit = page.getByRole('dialog', { name: 'Edit event' });
    await expect(edit).toBeVisible();
    await expect(edit.getByRole('button', { name: 'Import .ics…' })).toHaveCount(0);
  });
});

/**
 * Carrying a task from the Tasks pane onto the calendar (#115). Dropped on an
 * hour it becomes due then; dropped on a day's TASKS row it becomes due that
 * day. It stays a task, on its list, either way.
 */
test.describe('carrying a task from the pane onto the calendar', () => {
  const DAY = 24 * 3_600_000;
  const open = async (page: import('@playwright/test').Page) => {
    await page.clock.setFixedTime(APP_NOW);
    await page.goto(app());
    await expect(page.locator('.ev').first()).toBeVisible();
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Tasks…' }).click();
    return page.getByRole('complementary', { name: 'Tasks' });
  };
  const lastUpdate = (page: import('@playwright/test').Page) => page.evaluate(() =>
    (window as any).__harness.calls.filter((c: any) => c.cmd === 'update_task').pop()?.args);
  /** Presses a task's title in the pane and carries it to `(x, y)`. */
  const carry = async (page: import('@playwright/test').Page, title: string, x: number, y: number) => {
    const from = (await page.getByRole('complementary', { name: 'Tasks' })
      .getByRole('button', { name: title, exact: true }).boundingBox())!;
    await page.mouse.move(from.x + 10, from.y + from.height / 2);
    await page.mouse.down();
    await page.mouse.move(x, y, { steps: 12 });
  };

  test('dropped on an hour, a task becomes due then', async ({ page }) => {
    await open(page);
    const col = page.locator(`.col[data-start-ms="${APP_MON + DAY}"]`);
    const box = (await col.boundingBox())!;
    const y = box.y + box.height * (11 / 24) + 4;
    await carry(page, 'Buy milk', box.x + box.width / 2, y);
    // The grid draws the pin it will become, reading the time.
    await expect(col.locator('.tpin.landing')).toContainText('11:00');
    await expect(col.locator('.tpin.landing')).toContainText('Buy milk');
    await page.mouse.up();

    await expect.poll(() => lastUpdate(page)).toMatchObject({
      id: 11, summary: 'Buy milk', dueMs: APP_MON + DAY + 11 * 3_600_000, dueAllDay: false,
    });
    await expect(page.locator('.tpin.landing')).toHaveCount(0);
    await expect(page.locator('.carry')).toHaveCount(0);
  });

  test('dropped on a day\'s TASKS row, a task becomes due that day with no hour', async ({ page }) => {
    await open(page);
    const cell = page.locator(`.trow .tcell[data-start-ms="${APP_MON + 2 * DAY}"]`);
    const box = (await cell.boundingBox())!;
    await carry(page, 'Buy milk', box.x + box.width / 2, box.y + box.height / 2);
    await expect(cell).toHaveClass(/drop/);
    await expect(cell.locator('.tchip.landing')).toContainText('Buy milk');
    await page.mouse.up();

    await expect.poll(() => lastUpdate(page)).toMatchObject({
      id: 11, dueMs: APP_MON + 2 * DAY, dueAllDay: true,
    });
  });

  test('Escape, or a drop on nowhere, writes nothing, and a click still edits', async ({ page }) => {
    const side = await open(page);
    const box = (await page.locator(`.col[data-start-ms="${APP_MON + DAY}"]`).boundingBox())!;
    await carry(page, 'Buy milk', box.x + box.width / 2, box.y + box.height * (11 / 24));
    await expect(page.locator('.carry')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.locator('.carry')).toHaveCount(0);
    await page.mouse.up();
    // Escape ended the carry, not the pane.
    await expect(side).toBeVisible();

    const pane = (await side.boundingBox())!;
    await carry(page, 'Buy milk', pane.x + pane.width / 2, pane.y + pane.height - 20);
    await expect(page.locator('.carry')).toHaveClass(/nowhere/);
    await page.mouse.up();
    expect(await lastUpdate(page)).toBeUndefined();

    await side.getByRole('button', { name: 'Buy milk', exact: true }).click();
    await expect(side.getByRole('textbox', { name: 'Task title', exact: true })).toHaveValue('Buy milk');
  });
});

/**
 * Tasks on the week, and dragging one to another day.
 *
 * The row exists only when the visible week has something due: a strip of
 * chrome for a week with nothing in it is the cost this shape was warned
 * about, and it is avoidable.
 */
test.describe('tasks on the grid', () => {
  const openWeek = async (page: import('@playwright/test').Page, fixture = 'default') => {
    await page.clock.setFixedTime(APP_NOW);
    await page.goto(app(fixture));
    await expect(page.locator('.ev').first()).toBeVisible();
  };

  test('due tasks appear in a row of their own, and overdue ones on today', async ({ page }) => {
    await openWeek(page);
    const row = page.locator('.trow');
    await expect(row).toBeVisible();
    await expect(row.getByText('Ship the release')).toBeVisible();
    // The overdue one is drawn on today rather than off the week, and marked.
    await expect(row.locator('.tchip.over')).toHaveCount(1);
    await expect(row.locator('.tchip.over')).toContainText('Answer the issue');
    // A completed task is not on the grid at all.
    await expect(row.getByText('Old standup note')).toHaveCount(0);
  });

  /** #227: a day shows three tasks above the grid and folds the rest
   *  behind "+N more", so twenty overdue tasks cannot push the hours off the
   *  screen. "Show fewer" folds them again; the Tasks pane keeps the full list. */
  test('a day with many tasks shows three and a "+N more"', async ({ page }) => {
    await openWeek(page, 'many-tasks');
    const DAY = 24 * 3_600_000;
    const cell = (day: number) => page.locator(`.trow .tcell[data-start-ms="${APP_MON + day * DAY}"]`);
    const [today, tuesday, wednesday] = [cell(0), cell(1), cell(2)];
    await expect(today.locator('.tchip')).toHaveCount(3);
    // Exactly three fit: no "+0 more".
    await expect(tuesday.locator('.tchip')).toHaveCount(3);
    await expect(tuesday.locator('.tmore')).toHaveCount(0);
    await expect(wednesday.getByRole('button', { name: '+1 more' })).toBeVisible();

    // The button says which day it opens, to a screen reader.
    await today.getByRole('button', { name: '+19 more on Mon 29' }).click();
    await expect(today.locator('.tchip')).toHaveCount(22);
    await expect(wednesday.locator('.tchip')).toHaveCount(3);
    // Open, the row scrolls rather than taking the hours' room.
    const row = (await page.locator('.trow .track').boundingBox())!;
    expect(row.height).toBeLessThanOrEqual(page.viewportSize()!.height * 0.38 + 1);
    // And without a scrollbar that would narrow the columns under it.
    expect(await page.locator('.trow .track').evaluate((el) => getComputedStyle(el).scrollbarWidth)).toBe('none');
    expect((await page.locator('.body').first().boundingBox())!.height).toBeGreaterThan(200);

    await today.getByRole('button', { name: 'Show fewer' }).click();
    await expect(today.locator('.tchip')).toHaveCount(3);
    await expect(today.getByRole('button', { name: '+19 more' })).toBeVisible();
  });

  test('a day with three tasks or fewer has no "+N more"', async ({ page }) => {
    await openWeek(page);
    await expect(page.locator('.trow .tchip')).not.toHaveCount(0);
    await expect(page.locator('.trow .tmore')).toHaveCount(0);
  });

  test('dragging a task to another day moves its due date', async ({ page }) => {
    await openWeek(page);
    // The title is the grab handle; the checkbox beside it is not.
    const title = page.locator('.trow .tchip .tt', { hasText: 'Ship the release' });
    const from = (await title.boundingBox())!;
    const cell = (await page.locator('.trow .tcell').first().boundingBox())!;
    const y = from.y + from.height / 2;

    await page.mouse.move(from.x + 4, y);
    await page.mouse.down();
    await page.mouse.move(from.x + 4 + cell.width * 2, y, { steps: 8 });
    await page.mouse.up();

    // Two columns on: the day moves, the all-day flag is kept.
    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'update_task').pop()?.args,
    )).toMatchObject({ summary: 'Ship the release', dueAllDay: true });
    // `Date.UTC`, not `new Date(...)`: the suite fixes the browser to UTC
    // (playwright.config.ts) while this expression runs in the runner's own
    // zone, and the two disagree by the machine's offset.
    const moved = await page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'update_task').pop()?.args.dueMs);
    expect(moved).toBe(Date.UTC(2024, 0, 31));
  });

  /** Escape puts it back, the same escape an event drag honours. */
  test('escape during a drag writes nothing', async ({ page }) => {
    await openWeek(page);
    const title = page.locator('.trow .tchip .tt', { hasText: 'Ship the release' });
    const from = (await title.boundingBox())!;
    const cell = (await page.locator('.trow .tcell').first().boundingBox())!;
    const y = from.y + from.height / 2;

    await page.mouse.move(from.x + 4, y);
    await page.mouse.down();
    await page.mouse.move(from.x + 4 + cell.width * 2, y, { steps: 8 });
    await page.keyboard.press('Escape');
    await page.mouse.up();

    expect(await page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'update_task').length)).toBe(0);
  });

  test('the checkbox on a chip completes the task', async ({ page }) => {
    await openWeek(page);
    await page.locator('.trow').getByRole('checkbox', { name: 'Complete Ship the release' }).click();
    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'set_task_completed').pop()?.args,
    )).toMatchObject({ on: true });
    // Once done it leaves the grid: the row is what still needs doing.
    await expect(page.locator('.trow').getByText('Ship the release')).toHaveCount(0);
  });

  /** macOS Calendar's shape (2026-09-17): a task due at an hour is drawn at
   *  that hour, and shares it with the meeting it falls inside instead of
   *  covering the meeting's title. */
  test('a task due at an hour is drawn at it, beside the meeting it overlaps', async ({ page }) => {
    await openWeek(page, 'timed-task');
    await expect(page.locator('.trow').getByText('Call the bank')).toHaveCount(0);
    const body = page.getByTestId('week-body');
    const pin = body.locator('.tpin', { hasText: 'Call the bank' });
    await expect(pin).toBeVisible();

    const monday = body.locator('.col').first();
    const [p, m, col] = await Promise.all([
      pin.boundingBox(), monday.locator('.ev').first().boundingBox(), monday.boundingBox(),
    ]);
    // Half an hour into the 11:00 meeting, at the grid's 70px an hour.
    expect(Math.abs(p!.y - (m!.y + 35))).toBeLessThanOrEqual(2);
    // Side by side: the meeting gave up half its column, and the task is in
    // the half it gave up.
    expect(m!.width).toBeLessThan(col!.width / 2);
    expect(p!.x).toBeGreaterThanOrEqual(m!.x + m!.width);
    expect(p!.x + p!.width).toBeLessThanOrEqual(col!.x + col!.width);
  });

  /** Reported 2026-09-17 with a screenshot: with a second clock the row's
   *  chips sat half a column left of their days, because the row never had
   *  the gutter the grid below it widens. */
  test('the row lines up with the day columns, with one clock and with two', async ({ page }) => {
    await openWeek(page, 'timed-task');
    const lined = async () => {
      const cells = page.locator('.trow .tcell');
      const cols = page.getByTestId('week-body').locator('.col');
      await expect(cells).toHaveCount(7);
      for (const i of [0, 3, 6]) {
        const [c, d] = await Promise.all([cells.nth(i).boundingBox(), cols.nth(i).boundingBox()]);
        expect(Math.abs(c!.x - d!.x)).toBeLessThanOrEqual(1);
        expect(Math.abs(c!.width - d!.width)).toBeLessThanOrEqual(1);
      }
    };
    await lined();
    await page.evaluate(() => (window as any).__setSecondZone('Asia/Kolkata'));
    await expect(page.locator('.zl.z2')).toBeVisible();
    await lined();
  });

  test('dragging a task at an hour moves its due time', async ({ page }) => {
    await openWeek(page, 'timed-task');
    const title = page.getByTestId('week-body').locator('.tpin .tt', { hasText: 'Call the bank' });
    // Wait for the task to be actionable before measuring: the initial
    // grid scroll can still move it after the meeting first becomes visible.
    await title.hover();
    const from = (await title.boundingBox())!;
    const x = from.x + from.width / 2;
    const y = from.y + from.height / 2;

    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x, y + 70, { steps: 8 });
    // An hour down, and the chip says where it would land before the drop.
    await expect(page.locator('.tpin.dragging')).toContainText('12:30');
    await page.mouse.up();

    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'update_task').pop()?.args,
    )).toMatchObject({ summary: 'Call the bank', dueMs: APP_MON + 12.5 * 3_600_000, dueAllDay: false });
  });

  /* A press on a task at an hour is stopped short of the grid by its own drag
     (`startPinDrag`), so the keyboard's ring is put away on the way down —
     capture — or not at all. */
  test('grabbing a task at an hour hides the keyboard selection', async ({ page }) => {
    await openWeek(page, 'timed-task');
    const title = page.getByTestId('week-body').locator('.tpin .tt', { hasText: 'Call the bank' });
    await title.hover();
    await page.keyboard.press('w');
    await expect(page.locator('[data-kbd-selected-day]')).toBeVisible();

    await page.mouse.down();
    await expect(page.locator('[data-kbd-selected-day]')).toHaveCount(0);
    await page.keyboard.press('Escape');
    await page.mouse.up();
  });

  test('escape during a drag at an hour writes nothing', async ({ page }) => {
    await openWeek(page, 'timed-task');
    const title = page.getByTestId('week-body').locator('.tpin .tt', { hasText: 'Call the bank' });
    await title.hover();
    const from = (await title.boundingBox())!;
    const x = from.x + from.width / 2;
    const y = from.y + from.height / 2;

    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x, y + 70, { steps: 8 });
    await expect(page.locator('.tpin.dragging')).toHaveCount(1);
    await page.keyboard.press('Escape');
    await page.mouse.up();

    expect(await page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'update_task').length)).toBe(0);
    await expect(page.locator('.tpin.dragging')).toHaveCount(0);
  });

  /** The lift that reveals a squeezed title must not move the control the
   *  pointer is reaching for. A pin sharing its hour with a meeting sits in a
   *  half lane; lifting on the pin moved its left edge to the column's, which
   *  carried the checkbox 86px out from under the cursor and slid the title —
   *  the drag handle — into its place, so a tick became a drag. Keyed off the
   *  title instead, hovering the checkbox changes no geometry at all. */
  test('reaching for a task pin\'s checkbox does not move it', async ({ page }) => {
    await openWeek(page, 'timed-task');
    const pin = page.locator('.tpin').first();
    const box = page.getByTestId('week-body').getByRole('checkbox', { name: /^Complete/ });
    const before = (await box.boundingBox())!;

    await page.mouse.move(before.x + before.width / 2, before.y + before.height / 2);
    await page.waitForTimeout(150);
    const after = (await box.boundingBox())!;
    expect(after.x).toBeCloseTo(before.x, 0);

    // And the point the pointer went to is still the checkbox, not the title.
    const hit = await page.evaluate(({ x, y }) => {
      const el = document.elementFromPoint(x, y) as HTMLElement | null;
      return el?.tagName === 'INPUT' ? 'checkbox' : el?.className?.toString().includes('tt') ? 'title' : 'other';
    }, { x: before.x + before.width / 2, y: before.y + before.height / 2 });
    expect(hit).toBe('checkbox');

    // The lift itself still works — it just answers to the title now.
    const pinAt = (await pin.boundingBox())!;
    const title = page.locator('.tpin .tt').first();
    const t = (await title.boundingBox())!;
    await page.mouse.move(t.x + t.width - 4, t.y + t.height / 2);
    await page.waitForTimeout(150);
    expect((await pin.boundingBox())!.width).toBeGreaterThan(pinAt.width);
  });

  test('the checkbox on a task at an hour completes it', async ({ page }) => {
    await openWeek(page, 'timed-task');
    await page.getByTestId('week-body')
      .getByRole('checkbox', { name: 'Complete Call the bank' }).click();
    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'set_task_completed').pop()?.args,
    )).toMatchObject({ id: 15, on: true });
    await expect(page.locator('.tpin')).toHaveCount(0);
  });

  /** A task drawn in the part of the column the visible hours crop away is
   *  a task nobody sees. It keeps the row instead. */
  test('a task whose hour the visible hours leave out keeps the row', async ({ page }) => {
    await openWeek(page, 'timed-task');
    await expect(page.locator('.tpin', { hasText: 'Call the bank' })).toBeVisible();
    await page.getByRole('button', { name: 'Menu', exact: true }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    await modal.getByLabel('Visible hours start time').selectOption('12');
    await page.keyboard.press('Escape');

    await expect(page.locator('.tpin')).toHaveCount(0);
    await expect(page.locator('.trow').getByText('Call the bank')).toBeVisible();
  });

  /** No chrome for a week with nothing due. */
  test('a week with no due tasks has no row', async ({ page }) => {
    await page.clock.setFixedTime(APP_NOW);
    await page.goto(app());
    await expect(page.locator('.ev').first()).toBeVisible();
    await expect(page.locator('.trow')).toBeVisible();

    // Forward a year: nothing is due there.
    for (let i = 0; i < 5; i += 1) await page.keyboard.press('l');
    await expect(page.locator('.trow')).toHaveCount(0);
  });
});

/**
 * Priority on the grid (#190): Fantastical's marks, `!!!` High, `!!` Medium
 * and `!` Low, before the title on a TASKS row chip and an hour pin, and on
 * the landing chip a drag draws in their place. In the calendar's colour,
 * inked as an event's title is, so they are never a hue of their own.
 */
test.describe('priority marks on the grid', () => {
  const DAY = 24 * 3_600_000;
  const open = async (page: Page, fixture = 'default') => {
    await page.clock.setFixedTime(APP_NOW);
    await page.goto(app(fixture));
    await expect(page.locator('.ev').first()).toBeVisible();
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Tasks…' }).click();
    return page.getByRole('complementary', { name: 'Tasks' });
  };
  const RAW = { High: 1, Medium: 5, Low: 9 } as const;
  /** Gives a task a priority through the pane's editor, and optionally a new
   *  title or tomorrow's date, and waits for the save. */
  const prioritise = async (
    page: Page, title: string, level: keyof typeof RAW,
    opts: { rename?: string; tomorrow?: boolean } = {},
  ) => {
    const side = page.getByRole('complementary', { name: 'Tasks' });
    await side.getByRole('button', { name: title, exact: true }).click();
    if (opts.rename) await side.getByRole('textbox', { name: 'Task title', exact: true }).fill(opts.rename);
    if (opts.tomorrow) await side.getByRole('button', { name: 'Tomorrow' }).click();
    await side.getByRole('combobox', { name: 'Priority' }).click();
    await side.getByRole('option', { name: level }).click();
    await side.getByRole('button', { name: 'Save' }).click();
    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'update_task').pop()?.args,
    )).toMatchObject({ summary: opts.rename ?? title, priority: RAW[level] });
  };
  const rowChip = (page: Page, title: string) => page.locator('.trow .tchip', { hasText: title });

  test('a TASKS row chip draws !!!, !! or ! before its title, and nothing for none', async ({ page }) => {
    await open(page);
    await prioritise(page, 'Ship the release', 'High');
    await prioritise(page, 'Buy milk', 'Medium', { tomorrow: true });

    const ship = rowChip(page, 'Ship the release');
    const marks = ship.getByRole('img', { name: 'High priority' });
    await expect(marks).toHaveText('!!!');
    // The level is told to a screen reader once, not as "exclamation ...".
    await expect(marks.locator('[aria-hidden="true"]')).toHaveText('!!!');
    // Checkbox, marks, title.
    await expect(ship.locator('input + .prio + .tt')).toHaveCount(1);
    await expect(rowChip(page, 'Buy milk').getByRole('img', { name: 'Medium priority' })).toHaveText('!!');
    // The overdue one has none yet, and draws nothing.
    await expect(rowChip(page, 'Answer the issue').locator('.prio')).toHaveCount(0);
    await prioritise(page, 'Answer the issue', 'Low');
    await expect(rowChip(page, 'Answer the issue').getByRole('img', { name: 'Low priority' })).toHaveText('!');
  });

  /** The colour is an event title's: the calendar's colour mixed toward the
   *  text by `--event-ink` (Daylight's knob), else a chip's 60%. Held to 3:1
   *  (bold glyphs) over the chip in Daylight, Daylight Dark and the stock
   *  Light and Dark (3.5:1 at the lowest, teal on stock Light's overdue chip).
   *  Catppuccin Latte is checked for the mix only: teal there is 2.65:1 over
   *  its chip and 2.45:1 over an overdue one, from the same mix its all-day
   *  event titles take, and the marks cannot be clearer than those titles. */
  test('the marks take the calendar\'s colour, inked as an event title is', async ({ page }) => {
    await open(page);
    await prioritise(page, 'Ship the release', 'High');
    await prioritise(page, 'Buy milk', 'Medium', { tomorrow: true });
    await prioritise(page, 'Answer the issue', 'Low');
    const themes: Record<string, Record<string, unknown> & { bg: string }> = {
      daylight: { bg: '#ffffff', surface: '#f4f6f9', text: '#14161a', muted: '#5a6270',
                  accent: '#d32f3a', is_dark: false,
                  style: { tint: 22, spine: 3, title_weight: 600, ink: 48, sub: 85,
                           today: '#f2f2f4', heading_size: 24, heading_weight: 700 } },
      'daylight-dark': { bg: '#16171a', surface: '#1f2125', text: '#eceef1', muted: '#9aa1ab',
                         accent: '#ef5350', is_dark: true,
                         style: { tint: 10, spine: 3, title_weight: 600, ink: 42, sub: 85,
                                  today: '#1e2024', heading_size: 24, heading_weight: 700,
                                  tint_space: 'srgb-linear', accent_fill: '#d32f3a' } },
      light: { bg: '#fbfbfd', surface: '#f1f1f4', text: '#1b1b1f', muted: '#63636b', accent: '#3566d6', is_dark: false },
      dark: { bg: '#17171a', surface: '#1e1e22', text: '#e8e8ea', muted: '#8a8a90', accent: '#5b8def', is_dark: true },
      latte: { bg: '#eff1f5', surface: '#e9ebef', text: '#4c4f69', muted: '#5c5f77', accent: '#8839ef', is_dark: false },
    };
    const chips = [['Ship the release', 'high', '#2dd4bf'], ['Buy milk', 'medium', '#5b8def'],
                   ['Answer the issue', 'low', '#2dd4bf']] as const;
    for (const [name, palette] of Object.entries(themes)) {
      await page.evaluate((p) => window.__harness.emit('theme-changed', p), palette);
      const got = await page.evaluate((chips) => {
        // `color-mix` computes to `color(srgb 0.2 0.3 0.5)`, channels 0-1.
        const rgb = (c: string) => (c.match(/[\d.]+/g) ?? []).slice(0, 3).map(Number)
          .map((v) => (c.startsWith('color(') ? v * 255 : v));
        const lum = (c: number[]) => {
          const [r, g, b] = c.map((v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; });
          return 0.2126 * r + 0.7152 * g + 0.0722 * b;
        };
        const ratio = (a: number[], b: number[]) => {
          const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x);
          return (hi + 0.05) / (lo + 0.05);
        };
        const computed = (css: string) => {
          const probe = document.createElement('span');
          probe.style.color = css;
          document.body.append(probe);
          const c = getComputedStyle(probe).color;
          probe.remove();
          return c;
        };
        return chips.map(([title, level, cal]) => {
          const chip = [...document.querySelectorAll('.trow .tchip')].find((c) => c.textContent!.includes(title))!;
          const mark = getComputedStyle(chip.querySelector(`.prio[data-level="${level}"]`)!).color;
          return {
            title, mark,
            expected: computed(`color-mix(in srgb, ${cal} var(--event-ink, 60%), var(--text))`),
            at60: computed(`color-mix(in srgb, ${cal} 60%, var(--text))`),
            overChip: ratio(rgb(mark), rgb(getComputedStyle(chip).backgroundColor)),
          };
        });
      }, chips);
      for (const m of got) {
        expect(m.mark, `${name}: ${m.title} is its calendar's event ink`).toBe(m.expected);
        if (name !== 'latte') expect(m.overChip, `${name}: ${m.title} over its chip`).toBeGreaterThanOrEqual(3);
      }
      // The colour follows the calendar: Work's two alike, Personal's apart.
      expect(got[0].mark, `${name}: the colour follows the calendar`).not.toBe(got[1].mark);
      expect(got[0].mark).toBe(got[2].mark);
      // Daylight's knob is what tells it from the stock 60%.
      if (name.startsWith('daylight')) expect(got[0].mark).not.toBe(got[0].at60);
      else expect(got[0].mark).toBe(got[0].at60);
    }
  });

  /** A pin is one line in a column a meeting may have halved: the marks keep
   *  their width and it is the title that ellipsises, inside the pin. */
  test('an hour pin carries the marks, and a long title ellipsises before they do', async ({ page }) => {
    await open(page, 'timed-task');
    await prioritise(page, 'Call the bank', 'Medium',
      { rename: 'Call the bank about the quarterly reconciliation and the invoices' });
    const pin = page.getByTestId('week-body').locator('.tpin', { hasText: 'Call the bank' });
    await expect(pin.getByRole('img', { name: 'Medium priority' })).toHaveText('!!');
    await expect(pin.locator('input + .prio + .tt')).toHaveCount(1);
    const m = await pin.evaluate((el) => {
      const prio = el.querySelector('.prio')!, tt = el.querySelector('.tt')!;
      return { prio: prio.getBoundingClientRect().width, scroll: prio.scrollWidth,
               pin: el.getBoundingClientRect().right, tt: tt.getBoundingClientRect().right,
               clipped: tt.scrollWidth > tt.clientWidth };
    });
    expect(m.clipped, 'the title is what is cut').toBe(true);
    // scrollWidth rounds to whole pixels; the tight letter-spacing leaves a fraction.
    expect(m.prio, 'the marks keep their width').toBeGreaterThanOrEqual(m.scroll - 1);
    expect(m.tt, 'nothing runs past the pin').toBeLessThanOrEqual(m.pin);
  });

  /** A row chip never grows past its day for the marks either. */
  test('a long title on a row chip ellipsises, and the chip keeps to its day', async ({ page }) => {
    await open(page);
    await prioritise(page, 'Ship the release', 'High',
      { rename: 'Ship the release once the quarterly reconciliation and the invoices are in' });
    const chip = rowChip(page, 'Ship the release');
    await expect(chip.getByRole('img', { name: 'High priority' })).toHaveText('!!!');
    const m = await chip.evaluate((el) => {
      const prio = el.querySelector('.prio')!, tt = el.querySelector('.tt')!;
      return { prio: prio.getBoundingClientRect().width, scroll: prio.scrollWidth,
               chip: el.getBoundingClientRect().right, cell: el.parentElement!.getBoundingClientRect().right,
               tt: tt.getBoundingClientRect().right, clipped: tt.scrollWidth > tt.clientWidth };
    });
    expect(m.clipped, 'the title is what is cut').toBe(true);
    expect(m.prio, 'the marks keep their width').toBeGreaterThanOrEqual(m.scroll - 1);
    expect(m.tt, 'nothing runs past the chip').toBeLessThanOrEqual(m.chip);
    expect(m.chip, 'the chip keeps to its day').toBeLessThanOrEqual(m.cell);
  });

  /** Three to a column, a pin is ~37px: the checkbox, the gaps and `!!!`
   *  came to more than its inside, and the title, the one thing to point at
   *  or grab, went to 0px. A pin that narrow keeps its title as wide as a pin
   *  with no priority, keeps the level for a screen reader, and draws the
   *  marks again once the hover lift has widened it; it still drags. */
  test('an hour pin sharing its column three ways keeps its title to grab', async ({ page }) => {
    const side = await open(page, 'timed-task');
    await prioritise(page, 'Call the bank', 'High');
    // Buy milk at the same 11:30, no priority: the meeting, it and the bank.
    await side.getByRole('button', { name: 'Buy milk', exact: true }).click();
    await side.getByRole('combobox', { name: 'Due time' }).fill('11:30');
    await side.getByRole('combobox', { name: 'Due time' }).press('Enter');
    await side.getByRole('button', { name: 'Save' }).click();
    const body = page.getByTestId('week-body');
    const bank = body.locator('.tpin', { hasText: 'Call the bank' });
    const milk = body.locator('.tpin', { hasText: 'Buy milk' });
    await expect(milk).toHaveCount(1);
    const widths = async () => page.evaluate(() => {
      const pin = (t: string) => [...document.querySelectorAll('[data-testid="week-body"] .tpin')]
        .find((p) => p.textContent!.includes(t))!;
      const w = (el: Element | null) => el ? el.getBoundingClientRect().width : 0;
      const bank = pin('Call the bank'), milk = pin('Buy milk');
      return { pin: w(bank), other: w(milk), tt: w(bank.querySelector('.tt')),
               plain: w(milk.querySelector('.tt')), prio: w(bank.querySelector('.prio')) };
    });
    const m = await widths();
    expect(m.pin, 'three to a column').toBeLessThan(45);
    expect(m.pin, 'the two pins are the same width').toBeCloseTo(m.other, 0);
    expect(m.tt, 'the title is as wide as an unprioritised pin\'s').toBeCloseTo(m.plain, 0);
    expect(m.tt, 'and there is a title to grab').toBeGreaterThanOrEqual(8);
    expect(m.prio, 'the marks are out of the paint').toBeLessThanOrEqual(1);
    await expect(bank.getByRole('img', { name: 'High priority' })).toHaveCount(1);

    // Pointed at, the pin lifts to its column and the marks are back.
    await bank.locator('.tt').hover();
    await expect.poll(async () => (await widths()).pin).toBeGreaterThan(90);
    const lifted = await widths();
    expect(lifted.prio, 'the marks are drawn again').toBeGreaterThan(5);
    expect(lifted.tt).toBeGreaterThan(m.tt);

    // And the narrow title is still the drag handle.
    const t = (await bank.locator('.tt').boundingBox())!;
    await page.mouse.move(t.x + t.width / 2, t.y + t.height / 2);
    await page.mouse.down();
    await page.mouse.move(t.x + t.width / 2, t.y + t.height / 2 + 70, { steps: 8 });
    await page.mouse.up();
    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'update_task').pop()?.args,
    )).toMatchObject({ summary: 'Call the bank', dueMs: APP_MON + 12.5 * 3_600_000, priority: 1 });
  });

  /** The left lane's pin lifts rightward: its left edge is already the
   *  column's, so the marks come back where the title began and push it
   *  ~13px right, under a pointer that was on the title's first pixels. The
   *  lift was keyed off the title alone, so the pin shrank, the title slid
   *  back, and it lifted again: WebKit flipped 37px / 123px on every mouse
   *  move and Chromium never lifted. The lift holds over the marks, and a
   *  press there drags as the title does. */
  test('a left-lane pin lifted from its title\'s start stays lifted, and drags from the marks', async ({ page }) => {
    const side = await open(page, 'timed-task');
    const titles = ['Buy milk', 'Ship the release', 'Call the bank'];
    for (const t of titles) {
      await side.getByRole('button', { name: t, exact: true }).click();
      await side.getByRole('combobox', { name: 'Due time' }).fill('07:00');
      await side.getByRole('combobox', { name: 'Due time' }).press('Enter');
      await side.getByRole('combobox', { name: 'Priority' }).click();
      await side.getByRole('option', { name: 'High' }).click();
      await side.getByRole('button', { name: 'Save' }).click();
      await expect.poll(() => page.evaluate(() =>
        (window as any).__harness.calls.filter((c: any) => c.cmd === 'update_task').pop()?.args,
      )).toMatchObject({ summary: t, priority: 1 });
    }
    const body = page.getByTestId('week-body');
    await expect(body.locator('.tpin')).toHaveCount(3);
    // The left lane is whichever pin sits furthest left.
    const xs = await Promise.all(titles.map(async (t) =>
      (await body.locator('.tpin', { hasText: t }).boundingBox())!.x));
    const left = titles[xs.indexOf(Math.min(...xs))];
    const pin = body.locator('.tpin', { hasText: left });
    await pin.scrollIntoViewIfNeeded();
    const narrow = (await pin.boundingBox())!;
    expect(narrow.width, 'three to a column').toBeLessThan(45);

    // A frame after each move, so the hover the move set has been styled.
    const state = () => page.evaluate(async (title) => {
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      const p = [...document.querySelectorAll('[data-testid="week-body"] .tpin')]
        .find((e) => e.textContent!.includes(title))!;
      return { pin: p.getBoundingClientRect().width,
               prio: p.querySelector('.prio')!.getBoundingClientRect().width };
    }, left);

    const t = (await pin.locator('.tt').boundingBox())!;
    const x = t.x + 2, y = t.y + t.height / 2;
    await page.mouse.move(x, y);
    await expect.poll(async () => (await state()).pin, 'pointed at, it lifts').toBeGreaterThan(90);
    const widths: number[] = [];
    for (let i = 1; i <= 6; i += 1) {
      await page.mouse.move(x + i, y);
      const s = await state();
      widths.push(Math.round(s.pin));
      expect(s.prio, `the marks are drawn at +${i}px`).toBeGreaterThan(5);
    }
    expect(widths.every((w) => w > 90), `lifted on every move: ${widths.join(', ')}`).toBe(true);
    // The pointer is on the marks now, not the title.
    expect(await page.evaluate(([px, py]) =>
      !!document.elementFromPoint(px, py)?.closest('.tpin .prio'), [x + 6, y])).toBe(true);

    // And a press there drags the pin, keeping its priority.
    await page.mouse.down();
    await page.mouse.move(x + 6, y + 70, { steps: 8 });
    await page.mouse.up();
    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'update_task').pop()?.args,
    )).toMatchObject({ summary: left, dueMs: APP_MON + 8 * 3_600_000, priority: 1 });
  });

  /** A drop the drag completes (not Escaped) leaves the marks on what it
   *  becomes: the row chip on its new day, the pin at its new hour, and a
   *  task carried from the pane on the row. The write keeps the priority
   *  (the stacked fix), so the chip the grid redraws from it has the level. */
  test('the marks survive a completed drop', async ({ page }) => {
    const side = await open(page, 'timed-task');
    await prioritise(page, 'Ship the release', 'High');
    await prioritise(page, 'Call the bank', 'Medium');
    await prioritise(page, 'Buy milk', 'Low');
    const body = page.getByTestId('week-body');

    const title = page.locator('.trow .tchip .tt', { hasText: 'Ship the release' });
    const from = (await title.boundingBox())!;
    const w = (await page.locator('.trow .tcell').first().boundingBox())!.width;
    await page.mouse.move(from.x + 4, from.y + from.height / 2);
    await page.mouse.down();
    await page.mouse.move(from.x + 4 + w * 2, from.y + from.height / 2, { steps: 8 });
    await page.mouse.up();
    const wed = page.locator(`.trow .tcell[data-start-ms="${APP_MON + 2 * DAY}"]`);
    await expect(wed.locator('.tchip:not(.landing)', { hasText: 'Ship the release' })
      .getByRole('img', { name: 'High priority' })).toHaveText('!!!');

    const pinTitle = body.locator('.tpin .tt', { hasText: 'Call the bank' });
    await pinTitle.hover();
    const p = (await pinTitle.boundingBox())!;
    await page.mouse.move(p.x + p.width / 2, p.y + p.height / 2);
    await page.mouse.down();
    await page.mouse.move(p.x + p.width / 2, p.y + p.height / 2 + 70, { steps: 8 });
    await page.mouse.up();
    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'update_task').pop()?.args,
    )).toMatchObject({ summary: 'Call the bank', dueMs: APP_MON + 12.5 * 3_600_000 });
    await expect(body.locator('.tpin:not(.dragging):not(.landing)', { hasText: 'Call the bank' })
      .getByRole('img', { name: 'Medium priority' })).toHaveText('!!');

    const milk = (await side.getByRole('button', { name: 'Buy milk', exact: true }).boundingBox())!;
    const tue = page.locator(`.trow .tcell[data-start-ms="${APP_MON + DAY}"]`);
    const at = (await tue.boundingBox())!;
    await page.mouse.move(milk.x + 10, milk.y + milk.height / 2);
    await page.mouse.down();
    await page.mouse.move(at.x + at.width / 2, at.y + at.height / 2, { steps: 12 });
    await page.mouse.up();
    await expect(tue.locator('.tchip:not(.landing)', { hasText: 'Buy milk' })
      .getByRole('img', { name: 'Low priority' })).toHaveText('!');
  });

  /** The chip a drag draws where the task would land stands in for the chip
   *  or pin it will become, so it carries the marks too: a task carried from
   *  the pane (onto an hour, then a day's row) and a row chip dragged along. */
  test('the landing chips a drag draws carry the marks', async ({ page }) => {
    const side = await open(page);
    await prioritise(page, 'Buy milk', 'High');
    await prioritise(page, 'Ship the release', 'Low');

    const from = (await side.getByRole('button', { name: 'Buy milk', exact: true }).boundingBox())!;
    await page.mouse.move(from.x + 10, from.y + from.height / 2);
    await page.mouse.down();
    const col = page.locator(`.col[data-start-ms="${APP_MON + DAY}"]`);
    const box = (await col.boundingBox())!;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height * (11 / 24) + 4, { steps: 12 });
    await expect(col.locator('.tpin.landing').getByRole('img', { name: 'High priority' })).toHaveText('!!!');
    const cell = page.locator(`.trow .tcell[data-start-ms="${APP_MON + 2 * DAY}"]`);
    const at = (await cell.boundingBox())!;
    await page.mouse.move(at.x + at.width / 2, at.y + at.height / 2, { steps: 12 });
    await expect(cell.locator('.tchip.landing').getByRole('img', { name: 'High priority' })).toHaveText('!!!');
    await page.keyboard.press('Escape');
    await page.mouse.up();

    const title = page.locator('.trow .tchip .tt', { hasText: 'Ship the release' });
    const t = (await title.boundingBox())!;
    const w = (await page.locator('.trow .tcell').first().boundingBox())!.width;
    await page.mouse.move(t.x + 4, t.y + t.height / 2);
    await page.mouse.down();
    await page.mouse.move(t.x + 4 + w * 2, t.y + t.height / 2, { steps: 8 });
    await expect(page.locator('.trow .tchip.landing').getByRole('img', { name: 'Low priority' })).toHaveText('!');
    await page.keyboard.press('Escape');
    await page.mouse.up();
  });
});

/**
 * One list of tasks for the whole window (2026-09-17). The grid and the
 * sidebar used to hold a copy each, so a task ticked off on the week stayed
 * open in the sidebar until it was closed and opened again.
 */
test.describe('tasks, the grid and the sidebar agree', () => {
  const open = async (page: Page, fixture = 'default') => {
    await page.clock.setFixedTime(APP_NOW);
    await page.goto(app(fixture));
    await expect(page.locator('.ev').first()).toBeVisible();
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Tasks…' }).click();
    return page.getByRole('complementary', { name: 'Tasks' });
  };
  const openRows = (side: ReturnType<Page['getByRole']>) => side.locator('.row:not(.done)');
  const doneRows = (side: ReturnType<Page['getByRole']>) => side.locator('.row.done');

  test('a task ticked off in the grid is ticked off in the open sidebar', async ({ page }) => {
    const side = await open(page);
    await expect(openRows(side).getByText('Ship the release')).toBeVisible();

    await page.locator('.trow').getByRole('checkbox', { name: 'Complete Ship the release' }).click();

    await expect(openRows(side).getByText('Ship the release')).toHaveCount(0);
    await expect(doneRows(side).getByText('Ship the release')).toBeVisible();
    await expect(page.locator('.trow').getByText('Ship the release')).toHaveCount(0);
  });

  test('a task drawn at its hour, ticked off there, is done in the sidebar too', async ({ page }) => {
    const side = await open(page, 'timed-task');
    await page.getByTestId('week-body').getByRole('checkbox', { name: 'Complete Call the bank' }).click();
    await expect(doneRows(side).getByText('Call the bank')).toBeVisible();
    await expect(page.locator('.tpin')).toHaveCount(0);
  });

  /** Found 2026-09-17: a failed write left the box ticked over a task that
   *  was still open, and clicking again sent a second completion. */
  test('a tick that fails unticks, and says why', async ({ page }) => {
    await page.clock.setFixedTime(APP_NOW);
    await page.goto(app());
    const box = page.locator('.trow').getByRole('checkbox', { name: 'Complete Ship the release' });
    await page.evaluate(() => (window as any).__harness.failNextCalendarCall('set_task_completed', 'that task changed on the server'));
    await box.click();
    await expect(page.getByText('that task changed on the server')).toBeVisible();
    await expect(box).not.toBeChecked();
    await expect(box).toBeEnabled();
  });

  test('a tick waits for its write, and a second click sends nothing', async ({ page }) => {
    await page.clock.setFixedTime(APP_NOW);
    await page.goto(app());
    const box = page.locator('.trow').getByRole('checkbox', { name: 'Complete Ship the release' });
    await page.evaluate(() => (window as any).__harness.holdNextCalendarCall('set_task_completed'));
    await box.click();
    await expect(box).toBeDisabled();
    await box.click({ force: true });
    const writes = () => page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'set_task_completed').length);
    expect(await writes()).toBe(1);

    const rows = await page.evaluate(() => (window as any).__TAURI_INTERNALS__.invoke('list_tasks'));
    const done = rows.map((t: any) => (t.id === 12 ? { ...t, completed: true, completedMs: Date.now() } : t));
    await page.evaluate((v) => (window as any).__harness.releaseCalendarCall('set_task_completed', v), done);
    await expect(page.locator('.trow').getByText('Ship the release')).toHaveCount(0);
    expect(await writes()).toBe(1);
  });

  test('a task ticked off in the sidebar leaves the grid', async ({ page }) => {
    const side = await open(page);
    await openRows(side).getByRole('checkbox', { name: 'Complete Ship the release' }).click();
    await expect(page.locator('.trow').getByText('Ship the release')).toHaveCount(0);
  });

  test('a task reopened in the sidebar comes back to the grid', async ({ page }) => {
    const side = await open(page);
    await page.locator('.trow').getByRole('checkbox', { name: 'Complete Ship the release' }).click();
    await doneRows(side).getByRole('checkbox', { name: 'Reopen Ship the release' }).click();
    await expect(page.locator('.trow').getByText('Ship the release')).toBeVisible();
  });

  /** The audit's scenario: a drag on the grid, then an edit in the sidebar,
   *  must not send the date from before the drag. */
  test('a task moved on the grid is saved with its new date from the sidebar', async ({ page }) => {
    const side = await open(page);
    const title = page.locator('.trow .tchip .tt', { hasText: 'Ship the release' });
    const from = (await title.boundingBox())!;
    const cell = (await page.locator('.trow .tcell').first().boundingBox())!;
    await page.mouse.move(from.x + 4, from.y + from.height / 2);
    await page.mouse.down();
    await page.mouse.move(from.x + 4 + cell.width * 2, from.y + from.height / 2, { steps: 8 });
    await page.mouse.up();
    await expect(openRows(side).filter({ hasText: 'Ship the release' }).locator('.due')).toHaveText('Wed 31');

    await side.getByRole('button', { name: 'Ship the release' }).click();
    await side.getByRole('textbox', { name: 'Task title', exact: true }).fill('Ship 4.2');
    await side.getByRole('button', { name: 'Save' }).click();
    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'update_task').pop()?.args,
    )).toMatchObject({ summary: 'Ship 4.2', dueMs: Date.UTC(2024, 0, 31), dueAllDay: true });
  });

  /** A task completed on the phone arrives with a sync, and both places
   *  show it — neither keeps the list from when the window opened. */
  test('a sync brings task changes to the grid and the sidebar', async ({ page }) => {
    const side = await open(page);
    await expect(page.locator('.trow').getByText('Ship the release')).toBeVisible();
    // The server's change, made behind the window's back.
    await page.evaluate(() => (window as any).__TAURI_INTERNALS__.invoke('set_task_completed', { id: 12, on: true }));
    await page.evaluate(() => (window as any).__harness.emit('sync-finished', null));

    await expect(page.locator('.trow').getByText('Ship the release')).toHaveCount(0);
    await expect(doneRows(side).getByText('Ship the release')).toBeVisible();
  });
});

/**
 * A drag says when a task is due and nothing else, so everything else about
 * the task survives it. `update_task` takes the task whole, priority
 * included, and 0 there clears it on the server: a drag that sent no
 * priority used to clear a High task's level every time it moved (#152's
 * chip vanished from the pane). Each of the three drops — a TASKS row chip
 * to another day, an hour pin to another hour, a pane task onto the grid —
 * is completed for real (no Escape), and the level is asked of both the
 * write and the pane.
 */
test.describe('a drag keeps a task\'s priority', () => {
  const DAY = 24 * 3_600_000;
  const open = async (page: Page, fixture = 'default') => {
    await page.clock.setFixedTime(APP_NOW);
    await page.goto(app(fixture));
    await expect(page.locator('.ev').first()).toBeVisible();
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Tasks…' }).click();
    return page.getByRole('complementary', { name: 'Tasks' });
  };
  const updates = (page: Page) => page.evaluate(() =>
    (window as any).__harness.calls.filter((c: any) => c.cmd === 'update_task').map((c: any) => c.args));
  /** Makes a task High through the pane's editor and waits for the save. */
  const makeHigh = async (page: Page, side: ReturnType<Page['getByRole']>, title: string) => {
    await side.getByRole('button', { name: title, exact: true }).click();
    await side.getByRole('combobox', { name: 'Priority' }).click();
    await side.getByRole('option', { name: 'High' }).click();
    await side.getByRole('button', { name: 'Save' }).click();
    await expect.poll(async () => (await updates(page)).pop()).toMatchObject({ summary: title, priority: 1 });
    await expect(side.locator('.row', { hasText: title }).locator('.pchip', { hasText: /^High$/ })).toHaveCount(1);
    return (await updates(page)).length;
  };
  /** The write the drop made: the first `update_task` after the `n` before it. */
  const dropWrite = async (page: Page, n: number) => {
    await expect.poll(async () => (await updates(page)).length).toBe(n + 1);
    return (await updates(page))[n];
  };

  test('a TASKS row chip dropped on another day', async ({ page }) => {
    const side = await open(page);
    const n = await makeHigh(page, side, 'Ship the release');
    const title = page.locator('.trow .tchip .tt', { hasText: 'Ship the release' });
    const from = (await title.boundingBox())!;
    const cell = (await page.locator('.trow .tcell').first().boundingBox())!;
    const y = from.y + from.height / 2;
    await page.mouse.move(from.x + 4, y);
    await page.mouse.down();
    await page.mouse.move(from.x + 4 + cell.width * 2, y, { steps: 8 });
    await page.mouse.up();

    expect(await dropWrite(page, n)).toMatchObject({
      id: 12, dueMs: Date.UTC(2024, 0, 31), dueAllDay: true, priority: 1,
    });
    const row = side.locator('.row', { hasText: 'Ship the release' });
    await expect(row.locator('.due')).toHaveText('Wed 31');
    await expect(row.locator('.pchip', { hasText: /^High$/ })).toHaveCount(1);
  });

  test('an hour pin dropped on another hour', async ({ page }) => {
    const side = await open(page, 'timed-task');
    const n = await makeHigh(page, side, 'Call the bank');
    const title = page.getByTestId('week-body').locator('.tpin .tt', { hasText: 'Call the bank' });
    await title.hover();
    const from = (await title.boundingBox())!;
    const x = from.x + from.width / 2;
    const y = from.y + from.height / 2;
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x, y + 70, { steps: 8 });
    await expect(page.locator('.tpin.dragging')).toContainText('12:30');
    await page.mouse.up();

    expect(await dropWrite(page, n)).toMatchObject({
      summary: 'Call the bank', dueMs: APP_MON + 12.5 * 3_600_000, dueAllDay: false, priority: 1,
    });
    await expect(side.locator('.row', { hasText: 'Call the bank' })
      .locator('.pchip', { hasText: /^High$/ })).toHaveCount(1);
  });

  test('a pane task dropped on an hour', async ({ page }) => {
    const side = await open(page);
    const n = await makeHigh(page, side, 'Buy milk');
    const col = page.locator(`.col[data-start-ms="${APP_MON + DAY}"]`);
    const box = (await col.boundingBox())!;
    const from = (await side.getByRole('button', { name: 'Buy milk', exact: true }).boundingBox())!;
    await page.mouse.move(from.x + 10, from.y + from.height / 2);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height * (11 / 24) + 4, { steps: 12 });
    await expect(col.locator('.tpin.landing')).toContainText('11:00');
    await page.mouse.up();

    expect(await dropWrite(page, n)).toMatchObject({
      id: 11, dueMs: APP_MON + DAY + 11 * 3_600_000, dueAllDay: false, priority: 1,
    });
    await expect(side.locator('.row', { hasText: 'Buy milk' })
      .locator('.pchip', { hasText: /^High$/ })).toHaveCount(1);
  });
});

/**
 * The forecast's place, set in OmaCal (#117) — pressing since 2026-09-17,
 * when an IP that named no city put the forecast in the middle of India.
 */
test.describe('weather location in Settings', () => {
  const openAppearance = async (page: Page) => {
    await page.goto(app());
    await page.getByRole('button', { name: 'Menu', exact: true }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Appearance', exact: true }).click();
    return modal;
  };
  const lastCall = (page: Page) => page.evaluate(() =>
    (window as any).__harness.calls.filter((c: any) => c.cmd === 'set_weather_location').pop()?.args);

  test('a city is set, refused when unknown, and cleared back to the connection', async ({ page }) => {
    const modal = await openAppearance(page);
    const field = modal.getByLabel('Weather location');
    await expect(field).toHaveValue('');
    await expect(field).toHaveAttribute('placeholder', 'From your connection');
    await expect(modal.getByRole('button', { name: 'Use my connection' })).toHaveCount(0);

    // Unknown: refused where it can be fixed, and the typing stays.
    await field.fill('Nowhereville');
    await field.press('Enter');
    await expect(modal.getByTestId('weather-location-note')).toContainText('No place called “Nowhereville” was found');
    await expect(field).toHaveValue('Nowhereville');

    await field.fill('plovdiv');
    await modal.getByRole('button', { name: 'Set', exact: true }).click();
    await expect.poll(() => lastCall(page)).toEqual({ name: 'plovdiv' });
    await expect(modal.getByTestId('weather-location-note')).toHaveText('Forecast for Plovdiv');
    // The name the geocoder resolved, not the one typed.
    await expect(field).toHaveValue('Plovdiv');

    await modal.getByRole('button', { name: 'Use my connection' }).click();
    await expect.poll(() => lastCall(page)).toEqual({ name: null });
    await expect(field).toHaveValue('');
    await expect(modal.getByTestId('weather-location-note')).toHaveText('Back to your connection’s location');
  });
});

/**
 * Lists for the tasks kept on this machine (2026-09-17, Plamen): "New list",
 * a rename and a delete, for those lists only — a server's list is the
 * server's.
 */
test.describe('task lists on this device', () => {
  const openTasks = async (page: Page) => {
    await page.clock.setFixedTime(APP_NOW);
    await page.goto(app());
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Tasks…' }).click();
    return page.getByRole('complementary', { name: 'Tasks' });
  };
  const lastCall = (page: Page, cmd: string) => page.evaluate((c) =>
    (window as any).__harness.calls.filter((x: any) => x.cmd === c).pop()?.args, cmd);
  const heading = (side: ReturnType<Page['getByRole']>, name: string) =>
    side.locator('.listhead', { has: side.page().locator('.hlabel', { hasText: new RegExp(`^${name}$`) }) });

  test('New list makes a named list, and the next task lands on it', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('button', { name: 'New list', exact: true }).click();
    // Lists are what "By list" shows, so that is where the name is typed.
    await expect(side.getByRole('button', { name: 'By list' })).toHaveAttribute('aria-pressed', 'true');
    const field = side.getByRole('textbox', { name: 'New list name' });
    await expect(field).toBeFocused();
    await field.fill('Groceries');
    await field.press('Enter');

    await expect.poll(() => lastCall(page, 'create_task_list')).toEqual({ name: 'Groceries' });
    await expect(heading(side, 'Groceries')).toBeVisible();
    await expect(side.getByText('Nothing on this list.')).toBeVisible();
    // Where the next task goes: the list just made for it.
    await expect(side.getByRole('combobox', { name: 'Task list' })).toHaveText('Groceries');
    await side.getByRole('textbox', { name: 'New task title' }).fill('Milk');
    await side.getByRole('textbox', { name: 'New task title' }).press('Enter');
    const made = await lastCall(page, 'create_task');
    const lists = await page.evaluate(() => (window as any).__TAURI_INTERNALS__.invoke('task_lists'));
    expect(made.calendarId).toBe(lists.find((l: any) => l.name === 'Groceries').calendarId);
    await expect(side.getByText('Nothing on this list.')).toHaveCount(0);
  });

  test('a blank or taken name is refused, and the name stays to be fixed', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('button', { name: 'New list', exact: true }).click();
    const field = side.getByRole('textbox', { name: 'New list name' });
    await expect(side.getByRole('button', { name: 'Create' })).toBeDisabled();
    await field.fill('work');
    await field.press('Enter');
    await expect(side.getByRole('alert').filter({ hasText: 'there is already a list called work' })).toBeVisible();
    await expect(field).toHaveValue('work');
    await field.fill('Side projects');
    await field.press('Enter');
    await expect(heading(side, 'Side projects')).toBeVisible();
  });

  test('a list on this device can be renamed', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('button', { name: 'By list' }).click();
    await heading(side, 'Personal').hover(); // its actions take no room until then
    await side.getByRole('button', { name: 'Rename Personal' }).click();
    const field = side.getByRole('textbox', { name: 'List name' });
    await expect(field).toHaveValue('Personal');
    await field.fill('Home');
    await field.press('Enter');
    await expect.poll(() => lastCall(page, 'rename_task_list')).toEqual({ id: 1, name: 'Home' });
    await expect(heading(side, 'Home')).toBeVisible();
    await side.getByRole('combobox', { name: 'Task list' }).click();
    await expect(side.getByRole('option', { name: 'Home' })).toHaveCount(1);
  });

  test('deleting a list asks first, and takes its tasks with it', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('button', { name: 'By list' }).click();
    await heading(side, 'Personal').hover();
    await side.getByRole('button', { name: 'Delete Personal' }).click();
    await expect(side.getByText('Delete “Personal” and all its tasks, done ones too?')).toBeVisible();
    await side.getByRole('button', { name: 'Keep' }).click();
    await expect(heading(side, 'Personal')).toBeVisible();
    expect(await lastCall(page, 'delete_task_list')).toBeUndefined();

    await heading(side, 'Personal').hover();
    await side.getByRole('button', { name: 'Delete Personal' }).click();
    await side.getByRole('button', { name: 'Delete list' }).click();
    await expect.poll(() => lastCall(page, 'delete_task_list')).toEqual({ id: 1 });
    await expect(heading(side, 'Personal')).toHaveCount(0);
    await expect(side.getByText('Buy milk')).toHaveCount(0);
  });

  test('a server\'s list has no rename or delete here', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('button', { name: 'By list' }).click();
    await expect(heading(side, 'Work')).toBeVisible();
    await expect(side.getByRole('button', { name: 'Rename Work' })).toHaveCount(0);
    await expect(side.getByRole('button', { name: 'Delete Work' })).toHaveCount(0);
  });

  test('Escape leaves a name unsaved and the pane open', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('button', { name: 'By list' }).click();
    await heading(side, 'Personal').hover();
    await side.getByRole('button', { name: 'Rename Personal' }).click();
    await side.getByRole('textbox', { name: 'List name' }).fill('Nope');
    await page.keyboard.press('Escape');
    await expect(side.getByRole('textbox', { name: 'List name' })).toHaveCount(0);
    await expect(heading(side, 'Personal')).toBeVisible();
    await expect(side).toBeVisible();
    expect(await lastCall(page, 'rename_task_list')).toBeUndefined();
  });

  /** How many lines `el`'s text is drawn on: one line box, one rect. */
  const lineCount = (el: import('@playwright/test').Locator) => el.evaluate((node) => {
    const range = document.createRange();
    range.selectNodeContents(node);
    return range.getClientRects().length;
  });

  /** Plamen, 2026-10-06: once 5.4.0 added Date / Priority beside By when /
   *  By list, every label broke over two lines at the pane's default width.
   *  Now the switches take their own line under the title when the pane is
   *  narrow, join it when it is wide, and a label never wraps. */
  for (const [width, oneRow] of [[220, false], [288, false], [560, true]] as const) {
    test(`the header's switches keep each label on one line at ${width}px`, async ({ page }) => {
      await page.addInitScript(([k, v]) => sessionStorage.setItem(k, v),
        ['omacal-stub-settings', JSON.stringify({ tasksWidth: width })] as const);
      const side = await openTasks(page);
      for (const name of ['By when', 'By list', 'Date', 'Priority']) {
        expect(await lineCount(side.getByRole('button', { name, exact: true })), name).toBe(1);
      }
      const top = async (q: string) => (await side.locator(q).boundingBox())!.y;
      expect(Math.abs((await top('.top h2')) - (await top('.top .close'))), 'title and close share a line').toBeLessThan(4);
      const sameLine = Math.abs((await top('.views')) - (await top('.top .close'))) < 8;
      expect(sameLine, oneRow ? 'the switches join the title' : 'the switches take their own line').toBe(oneRow);
    });
  }

  /** The same day's second screenshot: "TASKS ON THIS DEVICE" on two lines
   *  with room to spare. The local list's Rename and Delete were invisible
   *  but still took their width; now they take none until pointed at. */
  test('a list\'s name keeps one line, and its hidden actions take no room', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('button', { name: 'By list' }).click();
    await heading(side, 'Personal').hover();
    await side.getByRole('button', { name: 'Rename Personal' }).click();
    await side.getByRole('textbox', { name: 'List name' }).fill('Tasks on this device');
    await side.getByRole('textbox', { name: 'List name' }).press('Enter');
    const label = heading(side, 'Tasks on this device').locator('.hlabel');
    await expect(label).toBeVisible();
    await page.mouse.move(1, 1); // off the heading: its actions fold away

    expect(await lineCount(label)).toBe(1);
    expect(await label.evaluate((el) => el.scrollWidth <= el.clientWidth), 'the whole name shows').toBe(true);
  });

  /** Folded is not unreachable: the actions are still in the tab order, and
   *  focus opens them as hovering does. */
  test('a list\'s folded actions open when the keyboard reaches them', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('button', { name: 'By list' }).click();
    await page.mouse.move(1, 1);
    const rename = side.getByRole('button', { name: 'Rename Personal' });
    await rename.focus();
    await expect(rename).toBeFocused();
    expect((await rename.boundingBox())!.width, 'drawn at its own width once focused').toBeGreaterThan(20);
    await page.keyboard.press('Enter');
    await expect(side.getByRole('textbox', { name: 'List name' })).toHaveValue('Personal');
  });
});

/**
 * The task editor's time field (2026-09-17, by request): the native one was
 * a small box whose empty state read as "12:30 PM", edited a segment at a
 * time. This one is typed or picked from a list, in the app's own clock.
 */
test.describe('the task time field', () => {
  const editor = async (page: Page, title: string, fixture = 'default') => {
    await page.clock.setFixedTime(APP_NOW);
    await page.goto(app(fixture));
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Tasks…' }).click();
    const side = page.getByRole('complementary', { name: 'Tasks' });
    await side.getByRole('button', { name: title }).click();
    return side;
  };
  const time = (side: ReturnType<Page['getByRole']>) => side.getByRole('combobox', { name: 'Due time' });
  const lastUpdate = (page: Page) => page.evaluate(() =>
    (window as any).__harness.calls.filter((c: any) => c.cmd === 'update_task').pop()?.args);

  test('an empty time reads as empty, not as a time', async ({ page }) => {
    const side = await editor(page, 'Ship the release');
    await expect(time(side)).toHaveValue('');
    await expect(time(side)).toHaveAttribute('placeholder', 'Add time');
    await expect(side.getByRole('listbox')).toHaveCount(0);
  });

  test('a time picked for a task with no date lands on today', async ({ page }) => {
    const side = await editor(page, 'Buy milk');
    await expect(side.getByRole('textbox', { name: 'Due date' })).toHaveValue('');
    await time(side).click();
    const list = side.getByRole('listbox', { name: 'Due time options' });
    await expect(list).toBeVisible();
    // Opened on the next half hour after noon, where "later today" starts.
    await expect(list.locator('[data-active]')).toHaveText('12:30');

    await list.getByRole('option', { name: '14:00' }).click();
    await expect(list).toHaveCount(0);
    await expect(time(side)).toHaveValue('14:00');
    await expect(side.getByRole('textbox', { name: 'Due date' })).toHaveValue('2024-01-29');

    await side.getByRole('button', { name: 'Save' }).click();
    await expect.poll(() => lastUpdate(page))
      .toMatchObject({ summary: 'Buy milk', dueMs: APP_MON + 14 * 3_600_000, dueAllDay: false });
  });

  test('a time can be typed in any spelling, and reads back in the app\'s clock', async ({ page }) => {
    const side = await editor(page, 'Ship the release');
    await time(side).fill('3pm');
    await time(side).press('Enter');
    await expect(time(side)).toHaveValue('15:00');
    await side.getByRole('button', { name: 'Save' }).click();
    await expect.poll(() => lastUpdate(page))
      .toMatchObject({ dueMs: APP_MON + 15 * 3_600_000, dueAllDay: false });
  });

  test('with a twelve-hour clock the list and the field say AM and PM', async ({ page }) => {
    await page.addInitScript(() =>
      sessionStorage.setItem('omacal-stub-settings', JSON.stringify({ timeFormat: '12h' })));
    const side = await editor(page, 'Ship the release');
    await time(side).click();
    await side.getByRole('option', { name: '2:00 PM', exact: true }).click();
    await expect(time(side)).toHaveValue('2:00 PM');
    await side.getByRole('button', { name: 'Save' }).click();
    await expect.poll(() => lastUpdate(page)).toMatchObject({ dueMs: APP_MON + 14 * 3_600_000 });
  });

  test('the list opens on the task\'s own time and follows the arrow keys', async ({ page }) => {
    const side = await editor(page, 'Call the bank', 'timed-task');
    await expect(time(side)).toHaveValue('11:30');
    await time(side).focus();
    await page.keyboard.press('ArrowDown');
    const list = side.getByRole('listbox', { name: 'Due time options' });
    await expect(list.locator('[data-active]')).toHaveText('11:30');
    await page.keyboard.press('ArrowDown');
    await expect(list.locator('[data-active]')).toHaveText('12:00');
    await expect(time(side)).toHaveAttribute('aria-activedescendant', /12:00$/);
    await page.keyboard.press('Enter');
    await expect(list).toHaveCount(0);
    await expect(time(side)).toHaveValue('12:00');
    await side.getByRole('button', { name: 'Save' }).click();
    await expect.poll(() => lastUpdate(page)).toMatchObject({ dueMs: APP_MON + 12 * 3_600_000, dueAllDay: false });
  });

  /** Saving around it would quietly make the task all-day. */
  test('something that is not a time is marked, and holds Save until fixed', async ({ page }) => {
    const side = await editor(page, 'Ship the release');
    await time(side).fill('soon');
    await time(side).press('Tab');
    await expect(time(side)).toHaveAttribute('aria-invalid', 'true');
    await expect(side.getByRole('button', { name: 'Save' })).toBeDisabled();

    await time(side).fill('9:30am');
    await time(side).press('Tab');
    await expect(time(side)).not.toHaveAttribute('aria-invalid', 'true');
    await expect(time(side)).toHaveValue('09:30');
    await expect(side.getByRole('button', { name: 'Save' })).toBeEnabled();
  });

  test('clearing the time keeps the day, all day', async ({ page }) => {
    const side = await editor(page, 'Call the bank', 'timed-task');
    await side.getByRole('button', { name: 'Clear due time' }).click();
    await expect(time(side)).toHaveValue('');
    await expect(side.getByRole('textbox', { name: 'Due date' })).toHaveValue('2024-01-29');
    await side.getByRole('button', { name: 'Save' }).click();
    await expect.poll(() => lastUpdate(page)).toMatchObject({ dueMs: APP_MON, dueAllDay: true });
  });

  /** Reported 2026-09-17 with a screenshot: in a narrowed pane the date
   *  calendar ran into the pane's edge and its last days were cut off. A
   *  point near a popup's far edge must land on the popup, not on the week. */
  test('the calendar and the time list are whole in the narrowest pane', async ({ page }) => {
    await page.addInitScript(() =>
      sessionStorage.setItem('omacal-stub-settings', JSON.stringify({ tasksWidth: 220 })));
    const side = await editor(page, 'Ship the release');
    const reachable = async (popup: ReturnType<Page['getByRole']>) => {
      const b = (await popup.boundingBox())!;
      const points = [[b.x + b.width - 6, b.y + b.height / 2], [b.x + 6, b.y + b.height - 6]];
      return page.evaluate(([pts, role]) => pts.every(([x, y]) =>
        (document.elementFromPoint(x, y) as HTMLElement | null)?.closest(`[role=${role}]`) !== null),
      [points, (await popup.getAttribute('role'))!] as const);
    };

    await side.getByRole('button', { name: 'Pick due date' }).click();
    const cal = page.getByRole('dialog', { name: 'Due date chooser' });
    await expect(cal).toBeVisible();
    const paneRight = (await side.boundingBox())!.x + 220;
    expect((await cal.boundingBox())!.x + (await cal.boundingBox())!.width).toBeGreaterThan(paneRight);
    expect(await reachable(cal)).toBe(true);
    // And still a working calendar out there: its last column picks a day.
    await cal.getByRole('gridcell', { name: '2024-02-04' }).click();
    await expect(side.getByRole('textbox', { name: 'Due date' })).toHaveValue('2024-02-04');

    await time(side).click();
    const list = side.getByRole('listbox', { name: 'Due time options' });
    await expect(list).toBeVisible();
    expect(await reachable(list)).toBe(true);
  });

  /** Drawn fixed, a popup has to follow its field when the pane scrolls
   *  under it rather than stay behind where the field was. */
  test('an open calendar follows its field when the pane scrolls', async ({ page }) => {
    await page.setViewportSize({ width: 1000, height: 460 });
    await page.clock.setFixedTime(APP_NOW);
    await page.goto(app());
    await page.evaluate(() => (window as any).__harness.seedDoneHistory(0));
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Tasks…' }).click();
    const side = page.getByRole('complementary', { name: 'Tasks' });
    await side.getByRole('button', { name: 'Buy milk' }).click();
    await side.getByRole('button', { name: 'Pick due date' }).click();
    const cal = page.getByRole('dialog', { name: 'Due date chooser' });
    await expect(cal).toBeVisible();
    const field = side.getByRole('textbox', { name: 'Due date' });
    const gap = async () => (await cal.boundingBox())!.y - (await field.boundingBox())!.y;
    const before = await gap();
    const moved = await field.boundingBox();
    await side.locator('.rows').evaluate((el) => { el.scrollTop = 40; });
    // The premise: the pane really scrolled, and the field moved with it.
    await expect.poll(async () => (await field.boundingBox())!.y).toBeLessThan(moved!.y - 20);
    await expect.poll(async () => Math.round(await gap())).toBe(Math.round(before));
  });

  test('Escape closes the list and leaves the editor open', async ({ page }) => {
    const side = await editor(page, 'Ship the release');
    await time(side).click();
    await expect(side.getByRole('listbox')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(side.getByRole('listbox')).toHaveCount(0);
    await expect(side.getByRole('textbox', { name: 'Task title', exact: true })).toBeVisible();
  });

  test('a press anywhere else closes the list without choosing', async ({ page }) => {
    const side = await editor(page, 'Ship the release');
    await time(side).click();
    await expect(side.getByRole('listbox')).toBeVisible();
    await page.mouse.click(600, 400);
    await expect(side.getByRole('listbox')).toHaveCount(0);
    await expect(time(side)).toHaveValue('');
  });
});

/**
 * The Done list (2026-09-17, by request): today's by default, the rest one
 * press away, searchable and a page at a time.
 */
test.describe('done tasks', () => {
  const openTasks = async (page: Page) => {
    await page.clock.setFixedTime(APP_NOW);
    await page.goto(app());
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Tasks…' }).click();
    return page.getByRole('complementary', { name: 'Tasks' });
  };
  const titles = (side: ReturnType<Page['getByRole']>) => side.locator('.row.done .title');

  test('the Done list shows today\'s, and the earlier ones on request', async ({ page }) => {
    const side = await openTasks(page);
    await expect(side.locator('.hlabel', { hasText: /^Done today$/ })).toBeVisible();
    await expect(titles(side)).toHaveText(['Old standup note']);
    // Done four days ago: still in `list_tasks`' week, but not today's.
    await expect(side.getByText('Renew the passport')).toHaveCount(0);

    await side.getByRole('button', { name: 'Show earlier done tasks' }).click();
    await expect(titles(side)).toHaveText([
      'Old standup note', 'Renew the passport', 'Close the Q4 books', 'Обади се на банката', 'Fix the bike',
    ]);
    await expect(side.locator('.row.done', { hasText: 'Renew the passport' }).locator('.due')).toHaveText('Jan 25');
    await expect(side.locator('.row.done', { hasText: 'Обади се на банката' }).locator('.due')).toHaveText('Dec 20, 2023');
    // Asked from today's midnight, so nothing of today's comes back as earlier.
    const ask = await page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'search_done_tasks').pop()?.args);
    expect(ask).toMatchObject({ query: '', beforeMs: APP_MON, offset: 0 });
  });

  test('the search matches every word, in the title or the note, in any case', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('button', { name: 'Show earlier done tasks' }).click();
    const search = side.getByRole('searchbox', { name: 'Search done tasks' });

    await search.fill('accountant');
    await expect(titles(side)).toHaveText(['Old standup note', 'Close the Q4 books']);
    await search.fill('q4 CLOSE');
    await expect(titles(side)).toHaveText(['Old standup note', 'Close the Q4 books']);
    await search.fill('банката');
    await expect(titles(side)).toHaveText(['Old standup note', 'Обади се на банката']);
    await search.fill('nothing like this');
    await expect(side.getByText('No done tasks match.')).toBeVisible();
  });

  test('reopening an earlier task puts it back among the open ones', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('button', { name: 'Show earlier done tasks' }).click();
    await side.getByRole('checkbox', { name: 'Reopen Close the Q4 books' }).click();

    await expect.poll(() => page.evaluate(() =>
      (window as any).__harness.calls.filter((c: any) => c.cmd === 'set_task_completed').pop()?.args,
    )).toMatchObject({ id: 21, on: false });
    await expect(side.locator('.row:not(.done)').getByText('Close the Q4 books')).toBeVisible();
    await expect(side.locator('.row.done').getByText('Close the Q4 books')).toHaveCount(0);
  });

  test('a task ticked off now joins Done today', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('checkbox', { name: 'Complete Buy milk' }).click();
    await expect(titles(side)).toContainText(['Buy milk']);
  });

  test('a long history comes a page at a time', async ({ page }) => {
    const side = await openTasks(page);
    await page.evaluate(() => (window as any).__harness.seedDoneHistory(45));
    await side.getByRole('button', { name: 'Show earlier done tasks' }).click();
    const chores = side.locator('.row.done .title', { hasText: /^Old chore \d+$/ });
    // Thirty to a page, and "Renew the passport" is one of them.
    await expect(chores).toHaveCount(29);
    await side.getByRole('button', { name: 'Show more' }).click();
    await expect(chores).toHaveCount(45);
    await expect(side.getByRole('button', { name: 'Show more' })).toHaveCount(0);
  });

  test('hiding the earlier list forgets its search', async ({ page }) => {
    const side = await openTasks(page);
    await side.getByRole('button', { name: 'Show earlier done tasks' }).click();
    await side.getByRole('searchbox', { name: 'Search done tasks' }).fill('bike');
    await expect(titles(side)).toHaveText(['Old standup note', 'Fix the bike']);
    await side.getByRole('button', { name: 'Hide earlier done tasks' }).click();
    await expect(titles(side)).toHaveText(['Old standup note']);
    await side.getByRole('button', { name: 'Show earlier done tasks' }).click();
    await expect(side.getByRole('searchbox', { name: 'Search done tasks' })).toHaveValue('');
    await expect(titles(side)).toHaveCount(5);
  });
});

test('abandoned Google sign-in can be cancelled and Add account retried', async ({ page }) => {
  await page.goto(app('abandoned-sign-in'));
  await page.getByRole('button', { name: 'Menu', exact: true }).click();
  await page.getByRole('button', { name: 'Settings…', exact: true }).click();
  let modal = page.getByRole('dialog', { name: 'Settings' });
  await modal.getByRole('tab', { name: 'Accounts', exact: true }).click();
  await modal.getByRole('button', { name: 'Add Google account', exact: true }).click();
  await expect(page.getByRole('status').filter({ hasText: 'Waiting for Google' })).toBeVisible();
  await page.getByRole('button', { name: 'Cancel sign-in', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Cancel sign-in', exact: true })).toHaveCount(0);
  await expect(page.locator('.err').filter({ hasText: 'Sign-in cancelled.' })).toHaveCount(0);
  await page.getByRole('button', { name: 'Menu', exact: true }).click();
  await page.getByRole('button', { name: 'Settings…', exact: true }).click();
  modal = page.getByRole('dialog', { name: 'Settings' });
  await modal.getByRole('tab', { name: 'Accounts', exact: true }).click();
  await expect(modal.getByRole('button', { name: 'Add Google account', exact: true })).toBeEnabled();
  await modal.getByRole('button', { name: 'Add Google account', exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.__harness.calls.filter(c => c.cmd === 'sign_in').length)).toBe(2);
  // Cancellation is also available after reopening Settings during consent.
  await page.getByRole('button', { name: 'Menu', exact: true }).click();
  await page.getByRole('button', { name: 'Settings…', exact: true }).click();
  await page.getByRole('dialog', { name: 'Settings' }).getByRole('tab', { name: 'Accounts', exact: true }).click();
  await page.getByRole('dialog', { name: 'Settings' }).getByRole('button', { name: 'Cancel sign-in', exact: true }).click();
  await expect(page.getByRole('dialog', { name: 'Settings' }).getByRole('button', { name: 'Add Google account', exact: true })).toBeEnabled();
});

test('date preference repaints event dates and survives a reload', async ({ page }) => {
  await page.clock.setFixedTime(APP_NOW);
  await page.goto(app());
  await page.getByRole('button', { name: 'Menu' }).click();
  await page.getByRole('button', { name: 'Settings…' }).click();
  const modal = page.getByRole('dialog', { name: 'Settings' });
  await modal.locator('#date-format').selectOption('dmy');
  await page.keyboard.press('Escape');
  await page.locator('.col .ev').first().click();
  await expect(page.locator('.pop .when')).toContainText(/\d{2}\/\d{2}\/2024/);
  await page.reload();
  await page.locator('.col .ev').first().click();
  await expect(page.locator('.pop .when')).toContainText(/\d{2}\/\d{2}\/2024/);
});

test('settings measures every pane at 650px and keeps its height across tabs', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 3000 });
  await page.goto(app());
  await page.getByRole('button', { name: 'Menu' }).click();
  await page.getByRole('button', { name: 'Settings…' }).click();
  const modal = page.getByRole('dialog', { name: 'Settings' });
  await expect(modal.locator('#sync-interval')).toBeEnabled();
  await expect.poll(() => modal.evaluate(el => {
    const tallest = Math.max(...Array.from(el.querySelectorAll('.pane-content'), pane => pane.getBoundingClientRect().height));
    return Math.abs(el.getBoundingClientRect().height - tallest - el.querySelector('.tabs')!.getBoundingClientRect().height - (el.querySelector('.version')?.getBoundingClientRect().height ?? 0) - 2);
  })).toBeLessThanOrEqual(2);
  const first = (await modal.boundingBox())!;
  expect(first.width).toBe(650);
  expect(first.height).toBeLessThan(2400);
  for (const name of ['Appearance', 'Menu bar', 'Calendars', 'Accounts', 'Notifications']) {
    await modal.getByRole('tab', { name, exact: true }).click();
    await expect(modal.getByRole('tabpanel')).toHaveCount(1);
    await expect(modal.getByRole('tabpanel')).toHaveAttribute('aria-label', name);
    expect(Math.abs((await modal.boundingBox())!.height - first.height)).toBeLessThanOrEqual(2);
  }
  await page.setViewportSize({ width: 420, height: 700 });
  await expect.poll(async () => (await modal.boundingBox())!.width).toBeLessThanOrEqual(388);
  await expect.poll(async () => (await modal.boundingBox())!.height).toBeLessThanOrEqual(560);
});


test('visible hours persist, shorten Day and Week, and keep click creation at the right time', async ({ page }) => {
  await page.clock.setFixedTime(APP_NOW);
  await page.goto(app('writable'));
  const body = page.getByTestId('week-body');
  await expect(body).toBeVisible();
  const before = await body.evaluate(el => el.scrollHeight);
  await page.getByRole('button', { name: 'Menu', exact: true }).click();
  await page.getByRole('button', { name: 'Settings…' }).click();
  const modal = page.getByRole('dialog', { name: 'Settings' });
  await modal.getByRole('tab', { name: 'Appearance' }).click();
  await modal.getByLabel('Visible hours start time').selectOption('5');
  await modal.getByLabel('Visible hours end time').selectOption('23');
  await page.keyboard.press('Escape');
  expect(Math.abs(await body.evaluate(el => el.scrollHeight) - (before - 6 * 70))).toBeLessThanOrEqual(8);
  await body.evaluate(el => { el.scrollTop = 0; });
  await page.evaluate(() => (window as any).__setSecondZone('Asia/Kolkata'));
  const clip = (await body.locator('.ruler').boundingBox())!;
  for (const label of [body.locator('.gutter span.z2').first(), body.locator('.gutter span:not(.z2)').first()]) {
    const bounds = (await label.boundingBox())!;
    expect(bounds.y).toBeGreaterThanOrEqual(clip.y);
  }
  const box = (await body.locator('.hour-crop').nth(1).boundingBox())!;
  await page.mouse.click(box.x + 20, box.y + 40);
  await expect(page.getByRole('dialog', { name: 'New event' }).getByLabel('Start', { exact: true })).toHaveValue('05:30');
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'Day', exact: true }).click();
  expect(Math.abs(await body.evaluate(el => el.scrollHeight) - (before - 6 * 70))).toBeLessThanOrEqual(8);
  await page.getByRole('button', { name: 'Menu', exact: true }).click();
  await page.getByRole('button', { name: 'Settings…' }).click();
  await modal.getByRole('tab', { name: 'Appearance' }).click();
  await expect(modal.getByLabel('Visible hours start time')).toHaveValue('5');
  await expect(modal.getByLabel('Visible hours end time')).toHaveValue('23');
});

test('fitted visible hours fill the pane, and the rest of the day is a scroll away', async ({ page }) => {
  await page.clock.setFixedTime(APP_NOW);
  await page.goto(app('writable'));
  const body = page.getByTestId('week-body');
  await expect(body).toBeVisible();
  const modal = page.getByRole('dialog', { name: 'Settings' });
  const openAppearance = async () => {
    await page.getByRole('button', { name: 'Menu', exact: true }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    await modal.getByRole('tab', { name: 'Appearance' }).click();
  };
  await openAppearance();
  await modal.getByLabel('Visible hours start time').selectOption('8');
  await modal.getByLabel('Visible hours end time').selectOption('18');
  await modal.getByLabel('Fit these hours to the window').check();
  await page.keyboard.press('Escape');

  // The pane less the first label's 8px of headroom, shared by ten hours.
  const fitted = () => body.evaluate((el) => Math.floor((el.clientHeight - 8) / 10));
  const colHeight = () => page.locator('.col').first().evaluate((el) => el.getBoundingClientRect().height);
  const scrolled = () => body.evaluate((el) => Math.round(el.scrollTop));
  const px = await fitted();
  // The whole day is drawn, 08:00 is at the top and 18:00 at the bottom.
  await expect.poll(colHeight).toBe(px * 24);
  await expect(body.locator('.gutter span')).toHaveCount(24);
  await expect.poll(scrolled).toBe(8 * px);
  const below = await body.evaluate((el, px) => el.clientHeight - (8 + 10 * px), px);
  expect(below).toBeGreaterThanOrEqual(0);
  expect(below).toBeLessThan(10);

  // A click lands where it is drawn: half an hour below 08:00 is 08:30.
  const top = (await body.boundingBox())!.y + 8;
  const col = (await body.locator('.hour-crop').nth(1).boundingBox())!;
  await page.mouse.click(col.x + 20, top + px / 2 + 2);
  const form = page.getByRole('dialog', { name: 'New event' });
  await expect(form.getByLabel('Start', { exact: true })).toHaveValue('08:30');
  await page.keyboard.press('Escape');
  await expect(form).toBeHidden();

  // Scrolled to midnight, Today puts the chosen hours back.
  await body.evaluate((el) => { el.scrollTop = 0; });
  await page.getByRole('button', { name: 'Today', exact: true }).click();
  await expect.poll(scrolled).toBe(8 * px);

  // A taller window refits them, still from the top.
  await page.setViewportSize({ width: 1280, height: 1000 });
  await expect.poll(fitted).toBeGreaterThan(px);
  const taller = await fitted();
  await expect.poll(colHeight).toBe(taller * 24);
  await expect.poll(scrolled).toBe(8 * taller);

  // Kept for next time.
  await page.reload();
  await expect.poll(scrolled).toBe(8 * taller);

  // They zoom like any grid, a key's step holding the first of them at the
  // top, and reopening the window fits them again.
  await page.keyboard.press('Control+=');
  const zoomed = Math.round(taller * 1.25);
  await expect.poll(colHeight).toBe(zoomed * 24);
  await expect.poll(async () => (await scrolled()) / zoomed).toBeCloseTo(8, 1);
  await body.hover();
  await page.keyboard.down('Control');
  await page.mouse.wheel(0, -300);
  await page.keyboard.up('Control');
  await expect.poll(colHeight).toBeGreaterThan(zoomed * 24);
  await page.evaluate(() => window.__harness.emit('app-opened', null));
  await expect.poll(colHeight).toBe(taller * 24);
  await expect.poll(scrolled).toBe(8 * taller);

  // Ctrl+0 fits them again too, and puts them back in place.
  await page.keyboard.press('Control+-');
  await expect.poll(colHeight).toBe(Math.round(taller / 1.25) * 24);
  await body.evaluate((el) => { el.scrollTop = 0; });
  await page.keyboard.press('Control+0');
  await expect.poll(colHeight).toBe(taller * 24);
  await expect.poll(scrolled).toBe(8 * taller);

  // Off again, the grid crops to ten hours at the stored zoom, which none
  // of that touched.
  await openAppearance();
  await expect(modal.getByLabel('Fit these hours to the window')).toBeChecked();
  await modal.getByLabel('Fit these hours to the window').uncheck();
  await page.keyboard.press('Escape');
  await expect(body.locator('.gutter span')).toHaveCount(10);
  await expect.poll(colHeight).toBe(70 * 24);
});

// The hint names the key this platform's users reach for, ⌘0 on a Mac and
// Ctrl+0 elsewhere, as the shortcut sheet does. The handler takes either.
for (const [platform, key] of [['Linux x86_64', 'Ctrl+0'], ['MacIntel', '⌘0']] as const) {
  test(`the fit switch's hint names ${key} on ${platform}`, async ({ page }) => {
    await page.addInitScript((p) => {
      Object.defineProperty(Navigator.prototype, 'platform', { get: () => p });
    }, platform);
    await page.goto(app('writable'));
    await page.getByRole('button', { name: 'Menu', exact: true }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await modal.getByRole('tab', { name: 'Appearance' }).click();
    await modal.getByLabel('Fit these hours to the window').check();
    await expect(modal.getByText(/fits them again/)).toContainText(`and ${key} fits them again`);
  });
}

  test('a menu bar quick-add request opens the NLP form without submitting', async ({ page }) => {
    await page.goto(app('writable'));
    await page.evaluate(() => window.__harness.emit('quick-add-requested', null));
    const quick = page.getByRole('dialog', { name: 'Quick add event' });
    await expect(quick).toBeVisible();
    const input = quick.getByRole('textbox', { name: 'Describe the event' });
    await expect(input).toBeFocused();
    await input.fill('30 min at 2pm Design sync');
    await expect(quick.getByText('Design sync', { exact: true })).toBeVisible();
    await page.evaluate(() => window.__harness.emit('quick-add-requested', null));
    await expect(input).toHaveValue('30 min at 2pm Design sync');
    const writes = await page.evaluate(() => window.__harness.calls.filter(c => c.cmd === 'create_event'));
    expect(writes).toHaveLength(0);
    await page.keyboard.press('Escape');
    await expect(quick).not.toBeVisible();
  });

  test('a fresh quick-add launch delivers its parked request once', async ({ page }) => {
    await page.goto(app('launched-with-quick-add'));
    const quick = page.getByRole('dialog', { name: 'Quick add event' });
    await expect(quick).toBeVisible();
    await expect(quick.getByRole('textbox', { name: 'Describe the event' })).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(quick).not.toBeVisible();
    expect(await page.evaluate(() => (window as any).__TAURI_INTERNALS__.invoke('take_quick_add', {}))).toBe(false);
  });


for (const cold of [true, false]) {
  test(`preferences request opens Settings on ${cold ? 'cold launch' : 'running app'}`, async ({ page }) => {
    await page.goto(app(cold ? 'launched-with-preferences' : 'default'));
    if (!cold) {
      await expect(page.getByRole('button', { name: 'Menu', exact: true })).toBeVisible();
      await page.evaluate(() => window.__harness.emit('preferences-requested', null));
    }
    await expect(page.getByRole('dialog', { name: 'Settings' })).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog', { name: 'Settings' })).toHaveCount(0);
    expect(await page.evaluate(() => (window as any).__TAURI_INTERNALS__.invoke('take_preferences'))).toBe(false);
  });
}

test('menu-bar date override and meeting template save and survive reopening', async ({ page }) => {
  await page.goto(app('writable'));
  await page.getByRole('button', { name: 'Menu', exact: true }).click();
  await page.getByRole('button', { name: 'Settings…' }).click();
  const modal = page.getByRole('dialog', { name: 'Settings' });
  await modal.getByRole('tab', { name: 'Menu bar', exact: true }).click();
  await modal.getByLabel("Show today's date", { exact: true }).check();
  await expect(modal.getByLabel('Menu-bar date format')).toHaveValue('general');
  await modal.getByLabel('Menu-bar date format').selectOption('custom');
  await expect(modal.getByLabel('Custom date format')).toHaveValue('%-d');
  await modal.getByLabel('Custom date format').fill('%b %-d');
  await modal.locator('#menubar-date-custom').locator('..').getByRole('button', { name: 'Save', exact: true }).click();
  await modal.getByRole('link', { name: 'Formatting guide' }).click();
  await modal.getByRole('tab', { name: 'Menu bar', exact: true }).click();
  await modal.getByLabel('Meeting label format').fill('{countdown} · {title}');
  await expect(modal.getByText(/^Preview: /)).toHaveText('Preview: in 5m · Design sync');
  await modal.getByRole('button', { name: 'Save format', exact: true }).click();
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'Menu', exact: true }).click();
  await page.getByRole('button', { name: 'Settings…' }).click();
  await modal.getByRole('tab', { name: 'Menu bar', exact: true }).click();
  await expect(modal.getByLabel('Custom date format')).toHaveValue('%b %-d');
  await modal.getByRole('tab', { name: 'Menu bar', exact: true }).click();
  await expect(modal.getByLabel('Meeting label format')).toHaveValue('{countdown} · {title}');
  await modal.getByRole('button', { name: 'Reset format', exact: true }).click();
  await expect(modal.getByLabel('Meeting label format')).toHaveValue('{title} @ {time}  {countdown}');
  await modal.getByRole('tab', { name: 'Menu bar', exact: true }).click();
  await modal.getByLabel('Menu-bar date format').selectOption('general');
  await expect(modal.getByLabel('Custom date format')).toHaveCount(0);
});

/**
 * Clicking an event's location (Settings → General): App hands the stored
 * choice to the popover and keeps it fresh, and the row offers what this
 * desktop can do — a map window only on Omarchy, where the backend can float
 * one, and Apple Maps by name on a Mac.
 */
test.describe('App: clicking a location', () => {
  const seed = (page: Page, s: Record<string, unknown>) =>
    page.addInitScript(([k, v]) => sessionStorage.setItem(k, v), ['omacal-stub-settings', JSON.stringify(s)] as const);
  async function general(page: Page) {
    await page.getByRole('button', { name: 'Menu' }).click();
    await page.getByRole('button', { name: 'Settings…' }).click();
    const modal = page.getByRole('dialog', { name: 'Settings' });
    await expect(modal.getByLabel('Clicking a location')).toBeEnabled();
    return modal;
  }

  test('the row offers the map window on Omarchy only, and Apple Maps on a Mac', async ({ context }) => {
    for (const [desktop, stored, offered, shown] of [
      ['omarchy', 'map-window', ['Opens a map window', 'Opens the default map', 'Copies it'], 'map-window'],
      ['linux', 'map-app', ['Opens the default map', 'Copies it'], 'map-app'],
      ['macos', 'copy', ['Opens Apple Maps', 'Copies it'], 'copy'],
      // A database moved off Omarchy: the window it stored opens the default
      // map there, and the row says so rather than showing a blank.
      ['linux', 'map-window', ['Opens the default map', 'Copies it'], 'map-app'],
    ] as const) {
      const page = await context.newPage();
      await seed(page, { desktop, locationClick: stored });
      await page.goto(app());
      const row = (await general(page)).getByLabel('Clicking a location');
      expect(await row.locator('option').allTextContents(), desktop).toEqual(offered);
      await expect(row, `${desktop} storing ${stored}`).toHaveValue(shown);
      await page.close();
    }
  });

  test('the choice reaches the popover from the start, and a change reaches the next click', async ({ page }) => {
    // The App specs' frozen clock, which the week's fixture events are drawn against.
    await page.clock.setFixedTime(APP_NOW);
    await seed(page, { desktop: 'omarchy', locationClick: 'map-window' });
    await page.goto(app('connected'));
    // The event the week draws, and then the same event at a place.
    await page.locator('.ev').click();
    await expect(page.locator('.pop')).toBeVisible();
    const id = await page.evaluate(() => {
      const details = window.__harness.calls.filter((c) => c.cmd === 'event_detail');
      return (details[details.length - 1]!.args as { id: number }).id;
    });
    await page.keyboard.press('Escape');
    await page.evaluate((i) => window.__harness.patchDetail(i, { location: 'Harbour Hall\n12 Quay St' }), id);
    await page.evaluate(() => {
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true,
        value: { writeText: async (v: string) => { (window as any).__fieldCopy = v; } },
      });
    });
    const asked = () => page.evaluate(() =>
      window.__harness.calls.filter((c) => c.cmd === 'open_location').map((c) => c.args));

    await page.locator('.ev').click();
    await page.getByRole('button', { name: 'Open location on a map' }).click();
    await expect.poll(asked).toEqual([{ id }]);
    await page.keyboard.press('Escape');

    const modal = await general(page);
    await modal.getByLabel('Clicking a location').selectOption('copy');
    expect(await page.evaluate(() => window.__harness.settingValues('locationClick'))).toEqual(['copy']);
    await page.keyboard.press('Escape');
    await expect(modal).toHaveCount(0);

    await page.locator('.ev').click();
    await page.getByRole('button', { name: 'Copy location' }).click();
    await expect.poll(() => page.evaluate(() => (window as any).__fieldCopy)).toBe('Harbour Hall\n12 Quay St');
    expect(await asked()).toEqual([{ id }]);
  });
});
