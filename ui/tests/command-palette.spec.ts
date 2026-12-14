import { test, expect, type Page } from '@playwright/test';
import { APP_MON, APP_NOW } from './fixtures';
import { buildPaletteRows, filterPaletteRows, foldPaletteText } from '../src/lib/palette';
import { MOD_LABEL, SHORTCUT_LIST, SHORTCUT_PALETTE } from '../src/lib/shortcuts';

test.describe('command palette rows and filtering', () => {
  test('every ShortcutId has a palette rule and the expected commands appear per view', () => {
    expect(Object.keys(SHORTCUT_PALETTE).sort()).toEqual(
      SHORTCUT_LIST.map((s) => s.id).sort(),
    );

    const weekRows = buildPaletteRows({
      view: 'week',
      eventSelected: false,
      calendarGroups: [],
    });
    expect(weekRows.map((r) => r.id)).toEqual([
      'shortcut:day',
      'shortcut:week',
      'shortcut:month',
      'shortcut:year',
      'shortcut:bigyear',
      'shortcut:prev',
      'shortcut:next',
      'shortcut:today',
      'shortcut:search',
      'shortcut:create',
      'shortcut:quickCreate',
      'shortcut:list',
      'shortcut:tasks',
      'shortcut:fullscreen',
      'shortcut:about',
      'shortcut:help',
      'chord:settings',
    ]);

    const settingsRow = weekRows.find((r) => r.id === 'chord:settings');
    expect(settingsRow).toMatchObject({
      group: 'Doing things',
      text: 'Settings',
      label: `${MOD_LABEL} ,`,
    });

    for (const v of ['day', 'week', 'month'] as const) {
      const ids = buildPaletteRows({ view: v, eventSelected: false, calendarGroups: [] }).map((r) => r.id);
      expect(ids).toContain('shortcut:list');
    }
    for (const v of ['year', 'bigyear'] as const) {
      const ids = buildPaletteRows({ view: v, eventSelected: false, calendarGroups: [] }).map((r) => r.id);
      expect(ids).not.toContain('shortcut:list');
    }
  });

  test('event-only commands appear only when an event is selected', () => {
    const withoutSelection = buildPaletteRows({
      view: 'week',
      eventSelected: false,
      calendarGroups: [],
    }).map((r) => r.id);
    expect(withoutSelection).not.toContain('shortcut:openSelected');
    expect(withoutSelection).not.toContain('shortcut:deleteSelected');

    const withSelection = buildPaletteRows({
      view: 'week',
      eventSelected: true,
      calendarGroups: [],
    });
    expect(withSelection.find((r) => r.id === 'shortcut:openSelected')).toMatchObject({
      group: 'Doing things',
      text: 'Open the selected event',
      label: 'o / Enter',
    });
    expect(withSelection.find((r) => r.id === 'shortcut:deleteSelected')).toMatchObject({
      group: 'Doing things',
      text: 'Delete the selected event (asks first)',
      label: 'Backspace',
    });
  });

  test('calendar group rows carry Calendars group and chord labels for the first nine only', () => {
    const groups = Array.from({ length: 10 }, (_, i) => ({
      name: `Group ${i + 1}`,
      calendarIds: [1],
    }));
    const groupRows = buildPaletteRows({
      view: 'week',
      eventSelected: false,
      calendarGroups: groups,
    }).filter((r) => r.action.kind === 'calendarGroup');

    expect(groupRows).toHaveLength(10);
    for (let i = 0; i < 9; i++) {
      expect(groupRows[i]).toMatchObject({
        group: 'Calendars',
        text: `Calendar group: Group ${i + 1}`,
        label: `${MOD_LABEL}${i + 1}`,
        action: { kind: 'calendarGroup', index: i },
      });
    }
    expect(groupRows[9]).toMatchObject({
      group: 'Calendars',
      text: 'Calendar group: Group 10',
      label: null,
      action: { kind: 'calendarGroup', index: 9 },
    });
  });

  test('filtering ranks word-prefix matches ahead of mid-word matches and preserves table order on ties', () => {
    const sample = [
      { id: 'today', group: 'Getting around', text: 'Back to today', keywords: [] },
      { id: 'day', group: 'Views', text: 'Day', keywords: [] },
      { id: 'year', group: 'Views', text: 'Year', keywords: [] },
      { id: 'bigyear', group: 'Views', text: 'Big Year', keywords: [] },
      { id: 'work', group: 'Calendars', text: 'Calendar group: Work', keywords: [] },
    ];

    expect(filterPaletteRows(sample, '   ').map((r) => r.id)).toEqual([
      'today', 'day', 'year', 'bigyear', 'work',
    ]);
    // "today" contains "day" mid-word and sits earlier in `sample`, yet "Day"
    // starts a word and must rank first.
    expect(filterPaletteRows(sample, 'day').map((r) => r.id)).toEqual(['day', 'today']);
    // Both "Year" and "Big Year" match "year" as a word prefix, so table order holds.
    expect(filterPaletteRows(sample, 'year').map((r) => r.id)).toEqual(['year', 'bigyear']);
    expect(filterPaletteRows(sample, 'cal work').map((r) => r.id)).toEqual(['work']);
    expect(filterPaletteRows(sample, 'zzzz')).toEqual([]);
  });

  test('filtering is case- and accent-insensitive across text, group, and keywords', () => {
    expect(foldPaletteText('Équipe Café — Łódź')).toBe('equipe cafe — lodz');

    const rows = buildPaletteRows({
      view: 'week',
      eventSelected: false,
      calendarGroups: [{ name: 'Équipe Café', calendarIds: [1] }],
    });

    expect(filterPaletteRows(rows, 'equipe').map((r) => r.id)).toEqual(['group:0']);
    expect(filterPaletteRows(rows, 'CAFE').map((r) => r.id)).toEqual(['group:0']);
    expect(filterPaletteRows(rows, 'préférences').map((r) => r.id)).toEqual(['chord:settings']);
    expect(filterPaletteRows(rows, 'todo').map((r) => r.id)).toEqual(['shortcut:tasks']);
    expect(filterPaletteRows(rows, 'today')[0]?.id).toBe('shortcut:today');
  });
});

const app = (fixture = 'default') => `/tests/harness/index.html?c=App&f=${fixture}`;
const palette = (page: Page) => page.getByRole('dialog', { name: 'Command palette' });
const paletteInput = (page: Page) => palette(page).getByRole('combobox', { name: 'Type a command' });

async function openReadyApp(page: Page, fixture = 'default') {
  await page.goto(app(fixture));
  await expect(page.locator('.vswitch button.active')).toBeVisible();
}

test.describe('command palette in the app', () => {
  test('Ctrl+K and Meta+K toggle the palette, even from an input, and typing month + Enter switches to Month', async ({ page }) => {
    await openReadyApp(page);
    await expect(page.locator('.vswitch button.active')).toHaveText('Week');

    // Works while typing in a plain non-modal field (Tasks sidebar).
    await page.keyboard.press('x');
    const taskInput = page.getByRole('textbox', { name: 'New task title' });
    await taskInput.click();
    await expect(taskInput).toBeFocused();

    await page.keyboard.press('Control+k');
    await expect(palette(page)).toBeVisible();
    await expect(paletteInput(page)).toBeFocused();
    await expect(paletteInput(page)).toHaveValue('');
    await expect(paletteInput(page)).toHaveAttribute('aria-activedescendant', 'command-palette-opt-0');
    await expect(palette(page).locator('#command-palette-opt-0')).toHaveAttribute('aria-selected', 'true');

    // Pressing the chord again closes it and puts focus back in the field.
    await page.keyboard.press('Control+k');
    await expect(palette(page)).toHaveCount(0);
    await expect(taskInput).toBeFocused();

    await page.keyboard.press('Meta+k');
    await expect(palette(page)).toBeVisible();
    await paletteInput(page).fill('xyznonexistent');
    await expect(palette(page).getByText('No commands')).toBeVisible();

    await paletteInput(page).fill('month');
    await expect(palette(page).locator('#command-palette-opt-0')).toContainText('Month');
    await page.keyboard.press('Enter');

    await expect(palette(page)).toHaveCount(0);
    await expect(page.locator('.vswitch button.active')).toHaveText('Month');
  });

  test('Escape closes the palette and restores focus where it came from', async ({ page }) => {
    await openReadyApp(page);
    await page.keyboard.press('x');
    const taskInput = page.getByRole('textbox', { name: 'New task title' });
    await taskInput.click();
    await expect(taskInput).toBeFocused();

    await page.keyboard.press('Control+k');
    await expect(paletteInput(page)).toBeFocused();

    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowDown');
    await expect(paletteInput(page)).toHaveAttribute('aria-activedescendant', 'command-palette-opt-2');
    await expect(palette(page).locator('#command-palette-opt-2')).toHaveAttribute('aria-selected', 'true');

    await page.keyboard.press('Escape');
    await expect(palette(page)).toHaveCount(0);
    await expect(taskInput).toBeFocused();
  });

  test('Ctrl+Shift+P opens the palette, including on a non-Latin keyboard layout (#38)', async ({ page }) => {
    await openReadyApp(page);

    await page.keyboard.press('Control+Shift+P');
    await expect(palette(page)).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(palette(page)).toHaveCount(0);

    // Bulgarian phonetic Shift+P writes Cyrillic 'П' on physical KeyP.
    await page.evaluate(() => {
      window.dispatchEvent(new KeyboardEvent('keydown', {
        key: 'П',
        code: 'KeyP',
        ctrlKey: true,
        shiftKey: true,
        bubbles: true,
        cancelable: true,
      }));
    });
    await expect(palette(page)).toBeVisible();
  });

  test('does not open over an open event form or another modal, and blocks chords behind itself', async ({ page }) => {
    await openReadyApp(page, 'writable');

    await page.keyboard.press('n');
    const form = page.getByRole('dialog', { name: 'New event' });
    await expect(form).toBeVisible();

    await page.keyboard.press('Control+k');
    await expect(palette(page)).toHaveCount(0);
    await page.keyboard.press('Control+Shift+P');
    await expect(palette(page)).toHaveCount(0);
    await expect(form).toBeVisible();

    // Blocked, the chord is not claimed either: in the form's field Ctrl+K is
    // still the field's own (on macOS, delete to the end of the line).
    const title = form.getByLabel('Title');
    await expect(title).toBeFocused();
    const claimed = await title.evaluate((el) => {
      const ev = new KeyboardEvent('keydown', {
        key: 'k', code: 'KeyK', ctrlKey: true, bubbles: true, cancelable: true,
      });
      el.dispatchEvent(ev);
      return ev.defaultPrevented;
    });
    expect(claimed).toBe(false);

    await page.keyboard.press('Escape');
    await expect(form).toHaveCount(0);

    // Conversely, while the palette is open, Ctrl+F and Ctrl+, do not stack over it.
    await page.keyboard.press('Control+k');
    await expect(palette(page)).toBeVisible();
    await page.keyboard.press('Control+f');
    await page.keyboard.press('Control+Comma');
    await expect(page.getByRole('dialog', { name: 'Search' })).toHaveCount(0);
    await expect(page.getByRole('dialog', { name: 'Settings' })).toHaveCount(0);
    await expect(palette(page)).toBeVisible();
  });

  test('choosing a calendar group row applies that group', async ({ page }) => {
    await page.clock.setFixedTime(APP_NOW);
    await openReadyApp(page, 'calendar-groups');

    // Save [7, 8, 9] as "Everything", then hide Team so the active set becomes Custom.
    await page.getByRole('button', { name: 'Menu', exact: true }).click();
    await page.getByRole('button', { name: /Calendars/ }).click();
    const calsPanel = page.getByRole('group', { name: 'Calendars', exact: true });
    await calsPanel.getByRole('button', { name: 'Save current as group…' }).click();
    await page.getByLabel('New group name').fill('Everything');
    await page.getByLabel('New group name').press('Enter');
    await calsPanel.getByRole('checkbox', { name: /Team/ }).first().click();
    await page.keyboard.press('Escape');
    await page.keyboard.press('Escape');

    await expect(page.locator('button.cg-trigger')).toContainText('Custom');

    await page.keyboard.press('Control+k');
    await paletteInput(page).fill('Everything');
    const opt = palette(page).getByRole('option', { name: /Calendar group: Everything/ });
    await expect(opt).toBeVisible();
    await opt.click();

    await expect(palette(page)).toHaveCount(0);
    await expect(page.locator('button.cg-trigger')).toContainText('Everything');
    const calls = await page.evaluate(() =>
      window.__harness.calls
        .filter((c) => c.cmd === 'set_calendars_shown')
        .map((c) => (c.args as { ids: number[] }).ids),
    );
    expect(calls[calls.length - 1]).toEqual([7, 8, 9]);
  });

  test('New event from the palette opens the form with no palette left behind', async ({ page }) => {
    await openReadyApp(page, 'writable');

    await page.keyboard.press('Control+k');
    await expect(palette(page)).toBeVisible();
    await paletteInput(page).fill('New event');
    await page.keyboard.press('Enter');

    await expect(palette(page)).toHaveCount(0);
    const form = page.getByRole('dialog', { name: 'New event' });
    await expect(form).toBeVisible();
    await expect(form.getByLabel('Title')).toBeFocused();
  });

  test('fits within a small window and scrolls the active option into view', async ({ page }) => {
    await page.setViewportSize({ width: 480, height: 260 });
    await page.clock.setFixedTime(APP_MON + 8 * 3_600_000);
    await openReadyApp(page, 'keyboard-navigation');

    // Select an event first so the event-scoped rows appear in the live palette too.
    await page.keyboard.press('j');
    await expect(page.locator('[data-kbd-selected-event]')).toHaveCount(1);

    await page.keyboard.press('Control+k');
    await expect(palette(page)).toBeVisible();
    await expect(palette(page).getByRole('option', { name: /Open the selected event/ })).toHaveCount(1);

    const box = await palette(page).boundingBox();
    expect(box).not.toBeNull();
    expect(box!.y).toBeGreaterThanOrEqual(0);
    expect(box!.y + box!.height).toBeLessThanOrEqual(260);
    expect(box!.x).toBeGreaterThanOrEqual(0);
    expect(box!.x + box!.width).toBeLessThanOrEqual(480);

    // Arrow down to the bottom option and verify the listbox scrolled it into view.
    for (let i = 0; i < 18; i++) {
      await page.keyboard.press('ArrowDown');
    }
    const scrolled = await palette(page).locator('#command-palette-list').evaluate((el) => el.scrollTop);
    expect(scrolled).toBeGreaterThan(0);
  });
});
