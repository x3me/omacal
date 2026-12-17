import { test, expect, type Page } from '@playwright/test';
import { APP_MON, APP_NOW } from './fixtures';
import { ADDED_CALENDAR_ID } from './harness/tauri';
import {
  buildAddCalendarRows, buildCalendarRows, buildPaletteRows, canAddCalendar, filterPaletteRows, foldPaletteText,
} from '../src/lib/palette';
import { MOD_LABEL, SHORTCUT_LIST, SHORTCUT_PALETTE } from '../src/lib/shortcuts';
import type { Calendar } from '../src/lib/calendars';

/** A calendar as the palette reads one: shown or hidden, tickable or not, and
 *  named. Google's on `me@x.com` unless a spec says otherwise. */
const cal = (o: Partial<Calendar> & { id: number; summary: string }): Calendar => ({
  account_id: 1, account_email: 'me@x.com', provider: 'google', color_hex: null,
  color_override: null, selected: true, sync_enabled: true, is_primary: false,
  access_role: 'owner', supports_events: true, ...o,
});

test.describe('command palette rows and filtering', () => {
  test('every ShortcutId has a palette rule and the expected commands appear per view', () => {
    expect(Object.keys(SHORTCUT_PALETTE).sort()).toEqual(
      SHORTCUT_LIST.map((s) => s.id).sort(),
    );

    const weekRows = buildPaletteRows({
      view: 'week',
      eventSelected: false,
      calendarGroups: [],
      calendars: [],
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
      const ids = buildPaletteRows({ view: v, eventSelected: false, calendarGroups: [], calendars: [] }).map((r) => r.id);
      expect(ids).toContain('shortcut:list');
    }
    for (const v of ['year', 'bigyear'] as const) {
      const ids = buildPaletteRows({ view: v, eventSelected: false, calendarGroups: [], calendars: [] }).map((r) => r.id);
      expect(ids).not.toContain('shortcut:list');
    }
  });

  test('event-only commands appear only when an event is selected', () => {
    const withoutSelection = buildPaletteRows({
      view: 'week',
      eventSelected: false,
      calendarGroups: [],
      calendars: [],
    }).map((r) => r.id);
    expect(withoutSelection).not.toContain('shortcut:openSelected');
    expect(withoutSelection).not.toContain('shortcut:deleteSelected');

    const withSelection = buildPaletteRows({
      view: 'week',
      eventSelected: true,
      calendarGroups: [],
      calendars: [],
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
      calendars: [],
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

  test('the calendars are one row among the commands, and only when there is a calendar to list', () => {
    const rowsFor = (calendars: Calendar[]) => buildPaletteRows({
      view: 'week',
      eventSelected: false,
      calendarGroups: [{ name: 'Work', calendarIds: [1] }],
      calendars,
    });

    const rows = rowsFor([cal({ id: 1, summary: 'Team' }), cal({ id: 2, summary: 'Dana Ivanova', selected: false })]);
    // One row however many calendars, ahead of the saved groups, and no
    // calendar of its own among the commands.
    expect(rows.slice(-3).map((r) => r.id)).toEqual(['chord:settings', 'calendars', 'group:0']);
    expect(rows.find((r) => r.id === 'calendars')).toMatchObject({
      group: 'Calendars',
      text: 'Show or hide a calendar…',
      label: null,
      action: { kind: 'calendars' },
    });
    expect(filterPaletteRows(rows, 'team')).toEqual([]);
    expect(filterPaletteRows(rows, 'cal')[0]?.id).toBe('calendars');

    // A removed calendar and an "On this device" list have a disabled box:
    // with only those, the row would open an empty list.
    const none = rowsFor([
      cal({ id: 3, summary: 'Old project', sync_enabled: false, selected: false }),
      cal({ id: 4, summary: 'Chores', provider: 'local', sync_enabled: false }),
    ]);
    expect(none.slice(-2).map((r) => r.id)).toEqual(['chord:settings', 'group:0']);
  });

  test('each calendar whose box can be ticked gets a row that says what choosing it does', () => {
    const rows = buildCalendarRows([
      cal({ id: 1, summary: 'Team' }),
      cal({ id: 2, summary: 'Dana Ivanova', selected: false }),
      // Drawn in Menu → Calendars with a disabled box, so there is nothing
      // for a row to do.
      cal({ id: 3, summary: 'Old project', sync_enabled: false, selected: false }),
      cal({ id: 4, summary: 'Chores', provider: 'local', sync_enabled: false }),
    ]);

    // The list's own order, and nothing but calendars.
    expect(rows).toEqual([
      {
        id: 'calendar:1', group: 'Calendars', text: 'Hide calendar: Team', label: null,
        keywords: ['me@x.com'], action: { kind: 'calendar', id: 1 },
      },
      {
        id: 'calendar:2', group: 'Calendars', text: 'Show calendar: Dana Ivanova', label: null,
        keywords: ['me@x.com'], action: { kind: 'calendar', id: 2 },
      },
    ]);
  });

  test('a name two calendars share says which account each is on, and no other name does', () => {
    const rows = buildCalendarRows([
      cal({ id: 1, summary: 'Birthdays' }),
      cal({ id: 2, summary: 'Team' }),
      cal({ id: 3, summary: 'Birthdays', account_id: 2, account_email: 'me@work.example' }),
      // Not tickable, so it gets no row and makes no name a shared one.
      cal({ id: 4, summary: 'Team', account_id: 2, account_email: 'me@work.example', sync_enabled: false }),
    ]);

    expect(rows.map((r) => r.text)).toEqual([
      'Hide calendar: Birthdays (me@x.com)',
      'Hide calendar: Team',
      'Hide calendar: Birthdays (me@work.example)',
    ]);
  });

  test('a calendar is found by its name, its account or the name its provider gave it', () => {
    const rows = buildCalendarRows([
      cal({ id: 1, summary: 'Dana', provider_summary: 'dana.ivanova@work.example', label_override: 'Dana' }),
      cal({ id: 2, summary: 'Équipe', selected: false, account_id: 2, account_email: 'me@home.example' }),
    ]);
    const found = (q: string) => filterPaletteRows(rows, q).map((r) => r.id);

    expect(found('dana')).toEqual(['calendar:1']);
    expect(found('ivanova')).toEqual(['calendar:1']);
    expect(found('equipe')).toEqual(['calendar:2']);
    expect(found('home.example')).toEqual(['calendar:2']);
    // The verb is the row's own text and nobody's keyword: "hide" lists what
    // can be hidden, and a hidden calendar is not among it.
    expect(found('hide')).toEqual(['calendar:1']);
    expect(found('show')).toEqual(['calendar:2']);
    expect(found('calendar')).toEqual(['calendar:1', 'calendar:2']);
  });

  test('an address typed into the calendar list is offered as a calendar to add, and nothing else typed is', () => {
    const calendars = [cal({ id: 1, summary: 'Team' })];
    const offered = (typed: string) => buildAddCalendarRows(calendars, typed);

    expect(offered('dana@work.example')).toEqual([{
      id: 'add-calendar:1', group: 'Calendars', text: 'Add calendar: dana@work.example', label: null,
      keywords: [], action: { kind: 'addCalendar', accountId: 1, address: 'dana@work.example' },
    }]);
    // What surrounds the address is not part of it.
    expect(offered('  dana@work.example ').map((r) => r.action)).toEqual([
      { kind: 'addCalendar', accountId: 1, address: 'dana@work.example' },
    ]);
    // A holiday calendar's id is an address too.
    expect(offered('en.usa#holiday@group.v.calendar.google.com').map((r) => r.text)).toEqual([
      'Add calendar: en.usa#holiday@group.v.calendar.google.com',
    ]);

    // The backend refuses each of these as no address (`is_calendar_address`).
    for (const typed of ['', 'dana', 'dana@', '@work.example', 'dana@work', 'dana@.example', 'dana@work.',
      'dana ivanova@work.example', 'dana@work.example@work.example']) {
      expect(offered(typed), typed).toEqual([]);
    }
  });

  test('a calendar is added to a Google account, and there has to be one', () => {
    const others = [
      cal({ id: 1, summary: 'Home', provider: 'caldav', account_email: 'me@dav.example' }),
      cal({ id: 2, summary: 'Chores', provider: 'local', account_id: 2, account_email: '', sync_enabled: false }),
    ];
    expect(buildAddCalendarRows(others, 'dana@work.example')).toEqual([]);
    expect(canAddCalendar(others)).toBe(false);
    expect(canAddCalendar([])).toBe(false);

    // The account is asked, not the calendar: one whose only calendar here
    // was removed still takes another.
    const google = [...others, cal({ id: 3, summary: 'Old', account_id: 3, sync_enabled: false })];
    expect(canAddCalendar(google)).toBe(true);
    expect(buildAddCalendarRows(google, 'dana@work.example').map((r) => r.action)).toEqual([
      { kind: 'addCalendar', accountId: 3, address: 'dana@work.example' },
    ]);
  });

  test('each Google account is offered the address, its own domain first, and named when there are several', () => {
    const calendars = [
      cal({ id: 1, summary: 'Personal', account_email: 'me@home.example' }),
      cal({ id: 2, summary: 'Birthdays', account_email: 'me@home.example' }),
      cal({ id: 3, summary: 'Home', provider: 'caldav', account_id: 2, account_email: 'me@dav.example' }),
      cal({ id: 4, summary: 'Work', account_id: 3, account_email: 'me@work.example' }),
    ];
    const offered = (typed: string) => buildAddCalendarRows(calendars, typed).map((r) => [r.id, r.text]);

    // A colleague's address: the account on their domain is the first row,
    // the one Enter takes. One row an account, however many calendars it has.
    expect(offered('Dana@WORK.example')).toEqual([
      ['add-calendar:3', 'Add calendar: Dana@WORK.example (on me@work.example)'],
      ['add-calendar:1', 'Add calendar: Dana@WORK.example (on me@home.example)'],
    ]);
    // Nobody's domain: the list's own order.
    expect(offered('dana@other.example')).toEqual([
      ['add-calendar:1', 'Add calendar: dana@other.example (on me@home.example)'],
      ['add-calendar:3', 'Add calendar: dana@other.example (on me@work.example)'],
    ]);
  });

  test('an account that already lists the address is not offered it again, unless that calendar was removed', () => {
    const listed = (over: Partial<Calendar> = {}) => [
      cal({ id: 1, summary: 'Personal' }),
      // Relabelled here, and still the address to Google.
      cal({ id: 2, summary: 'Dana', provider_summary: 'dana@work.example', label_override: 'Dana', ...over }),
      cal({ id: 3, summary: 'Work', account_id: 2, account_email: 'me@work.example' }),
    ];
    const accounts = (calendars: Calendar[], typed: string) =>
      buildAddCalendarRows(calendars, typed).map((r) => r.action.kind === 'addCalendar' && r.action.accountId);

    // Only the account that lacks it, still named: there are two accounts.
    expect(buildAddCalendarRows(listed(), 'Dana@Work.Example').map((r) => r.text)).toEqual([
      'Add calendar: Dana@Work.Example (on me@work.example)',
    ]);
    // With no label the name is the address itself.
    expect(accounts(listed({ summary: 'dana@work.example', provider_summary: undefined, label_override: null }),
      'dana@work.example')).toEqual([2]);
    // Removed here, its box cannot be ticked: adding it is how it comes back.
    expect(accounts(listed({ sync_enabled: false, selected: false }), 'dana@work.example')).toEqual([2, 1]);
    // Another address finds nothing listed.
    expect(accounts(listed(), 'eve@work.example')).toEqual([2, 1]);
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
      calendars: [],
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

  test('the calendars open as a list of their own, and choosing one hides it, then offers to show it', async ({ page }) => {
    await page.clock.setFixedTime(APP_NOW);
    await openReadyApp(page, 'calendar-groups');
    const toggles = () => page.evaluate(() =>
      window.__harness.calls
        .filter((c) => c.cmd === 'set_calendar_selected')
        .map((c) => c.args as { id: number; on: boolean }),
    );
    const calendarInput = palette(page).getByRole('combobox', { name: 'Type a calendar' });
    const options = palette(page).getByRole('option');
    /** Ctrl+K, then the row that opens the calendars, found by typing. */
    const openCalendars = async () => {
      await page.keyboard.press('Control+k');
      await paletteInput(page).fill('cal');
      await expect(options.first()).toHaveText(/Show or hide a calendar…/);
      await page.keyboard.press('Enter');
      await expect(calendarInput).toBeFocused();
    };

    // Among the commands a calendar's name finds nothing: the list is a step in.
    await page.keyboard.press('Control+k');
    await paletteInput(page).fill('team');
    await expect(palette(page).getByText('No commands')).toBeVisible();
    await page.keyboard.press('Escape');

    await openCalendars();
    // The same panel, emptied of what found the row, listing calendars and
    // nothing else. "Chores" is an On this device list, so it is not among them.
    await expect(palette(page)).toBeVisible();
    await expect(calendarInput).toHaveValue('');
    await expect(palette(page).getByRole('listbox', { name: 'Calendars' })).toBeVisible();
    await expect(options).toHaveText([
      /Hide calendar: Holidays in Bulgaria/, /Hide calendar: Team/, /Hide calendar: Personal/,
    ]);
    await expect(toggles()).resolves.toEqual([]);

    await calendarInput.fill('team');
    await expect(options).toHaveText([/Hide calendar: Team/]);
    await page.keyboard.press('Enter');
    await expect(palette(page)).toHaveCount(0);
    await expect.poll(toggles).toEqual([{ id: 8, on: false }]);

    // Opened again it is the commands again, and the calendar list, read
    // again since, offers the other half. A click works as Enter does.
    await openCalendars();
    await calendarInput.fill('chores');
    await expect(palette(page).getByText('No calendars')).toBeVisible();
    await calendarInput.fill('team');
    await expect(options).toHaveText([/Show calendar: Team/]);
    await options.first().click();
    await expect(palette(page)).toHaveCount(0);
    await expect.poll(toggles).toEqual([{ id: 8, on: false }, { id: 8, on: true }]);
  });

  test('the row that opens the calendars answers to a click, and Backspace on an empty field steps back', async ({ page }) => {
    await page.clock.setFixedTime(APP_NOW);
    await openReadyApp(page, 'calendar-groups');
    const calendarInput = palette(page).getByRole('combobox', { name: 'Type a calendar' });

    await page.keyboard.press('Control+k');
    await palette(page).getByRole('option', { name: /Show or hide a calendar…/ }).click();
    // The click took the focus to the row; typing has to land in the field.
    await expect(calendarInput).toBeFocused();
    await page.keyboard.press('Escape');

    // Reached with the arrows it is far down the commands, and the list it
    // opens still starts from its own top.
    await page.keyboard.press('Control+k');
    const at = await palette(page).getByRole('option').evaluateAll((rows) =>
      rows.findIndex((row) => row.textContent?.includes('Show or hide a calendar')));
    expect(at).toBeGreaterThan(2);
    for (let i = 0; i < at; i++) await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Enter');
    await expect(calendarInput).toBeFocused();
    await expect(calendarInput).toHaveAttribute('aria-activedescendant', 'command-palette-opt-0');

    // With something typed, Backspace is the field's own.
    await calendarInput.fill('t');
    await page.keyboard.press('Backspace');
    await expect(calendarInput).toHaveValue('');
    await expect(palette(page).getByRole('listbox', { name: 'Calendars' })).toBeVisible();

    // With nothing left, it takes back the step, to the commands from the top.
    await page.keyboard.press('ArrowDown');
    await expect(calendarInput).toHaveAttribute('aria-activedescendant', 'command-palette-opt-1');
    await page.keyboard.press('Backspace');
    await expect(paletteInput(page)).toBeFocused();
    await expect(palette(page).getByRole('listbox', { name: 'Commands' })).toBeVisible();
    await expect(paletteInput(page)).toHaveAttribute('aria-activedescendant', 'command-palette-opt-0');
    await expect(palette(page).locator('#command-palette-opt-0')).toHaveText(/Day/);

    // And there Backspace is nothing: the palette stays, on the commands.
    await page.keyboard.press('Backspace');
    await expect(palette(page).getByRole('listbox', { name: 'Commands' })).toBeVisible();
  });

  test('an address typed into the calendar list adds that calendar, shows it and syncs it', async ({ page }) => {
    await page.clock.setFixedTime(APP_NOW);
    await openReadyApp(page, 'calendar-groups');
    const calendarInput = palette(page).getByRole('combobox', { name: 'Type a calendar' });
    const options = palette(page).getByRole('option');
    const calls = (cmd: string) => page.evaluate((cmd) =>
      window.__harness.calls.filter((c) => c.cmd === cmd).map((c) => c.args), cmd);
    const openCalendars = async () => {
      await page.keyboard.press('Control+k');
      await paletteInput(page).fill('cal');
      await page.keyboard.press('Enter');
      await expect(calendarInput).toBeFocused();
    };

    // Among the commands an address is nothing: adding is the calendar list's.
    await page.keyboard.press('Control+k');
    await paletteInput(page).fill('dana@work.example');
    await expect(palette(page).getByText('No commands')).toBeVisible();
    await page.keyboard.press('Escape');

    await openCalendars();
    // The field is the one place that says an address can be typed.
    await expect(calendarInput).toHaveAttribute('placeholder', 'Type a calendar, or an address to add one…');
    // The offer comes after what the address found: every calendar of this
    // account answers to the account's address, and none is named by it.
    await calendarInput.fill('me@x.com');
    await expect(options).toHaveText([
      /Hide calendar: Holidays in Bulgaria/, /Hide calendar: Team/, /Hide calendar: Personal/,
      /Add calendar: me@x\.com\s*$/,
    ]);
    await calendarInput.fill('dana@work.example');
    await expect(options).toHaveText([/Add calendar: dana@work\.example\s*$/]);
    await expect(palette(page).getByText('No calendars')).toHaveCount(0);
    await expect(calls('add_google_calendar')).resolves.toEqual([]);

    // Held, so what the screen says in the meantime can be read.
    await page.evaluate(() => window.__harness.holdNextCalendarCall('add_google_calendar'));
    await page.keyboard.press('Enter');
    await expect(palette(page)).toHaveCount(0);
    await expect.poll(() => calls('add_google_calendar')).toEqual([{ accountId: 1, address: 'dana@work.example' }]);
    await expect(page.getByRole('img', { name: 'Syncing now' })).toBeVisible();
    await expect(calls('sync_now')).resolves.toEqual([]);

    // Added: that calendar is synced, alone, and the light goes back.
    await page.evaluate((id) => window.__harness.releaseCalendarCall('add_google_calendar', id), ADDED_CALENDAR_ID);
    await expect.poll(() => calls('sync_now')).toEqual([{ calendarId: ADDED_CALENDAR_ID }]);
    await expect(page.getByRole('img', { name: 'Syncing now' })).toHaveCount(0);
    await expect(page.locator('.err')).toHaveCount(0);

    // It is in the list now, shown, and its address is not offered again.
    await openCalendars();
    await calendarInput.fill('dana@work.example');
    await expect(options).toHaveText([/Hide calendar: dana@work\.example\s*$/]);
  });

  test('a refused add says which address and why, and syncs nothing', async ({ page }) => {
    await page.clock.setFixedTime(APP_NOW);
    await openReadyApp(page, 'calendar-groups');
    const calendarInput = palette(page).getByRole('combobox', { name: 'Type a calendar' });
    const options = palette(page).getByRole('option');
    const openCalendars = async () => {
      await page.keyboard.press('Control+k');
      await paletteInput(page).fill('cal');
      await page.keyboard.press('Enter');
      await expect(calendarInput).toBeFocused();
    };
    await page.evaluate(() => window.__harness.failNextCalendarCall(
      'add_google_calendar', 'Google has no calendar at that address that this account can see.'));

    await openCalendars();
    await calendarInput.fill('nobody@work.example');
    // A click works as Enter does.
    await options.filter({ hasText: 'Add calendar: nobody@work.example' }).click();

    await expect(palette(page)).toHaveCount(0);
    await expect(page.locator('.err')).toContainText(
      'nobody@work.example · Google has no calendar at that address that this account can see.');
    await expect(page.getByRole('img', { name: 'Syncing now' })).toHaveCount(0);
    expect(await page.evaluate(() => window.__harness.calls.filter((c) => c.cmd === 'sync_now').length)).toBe(0);

    // Nothing was added, so the address is still one to add.
    await openCalendars();
    await calendarInput.fill('nobody@work.example');
    await expect(options).toHaveText([/Add calendar: nobody@work\.example\s*$/]);
  });

  test('a first sync that fails is reported as a sync failure, and the calendar is kept', async ({ page }) => {
    await page.clock.setFixedTime(APP_NOW);
    await openReadyApp(page, 'calendar-groups');
    const calendarInput = palette(page).getByRole('combobox', { name: 'Type a calendar' });
    const openCalendars = async () => {
      await page.keyboard.press('Control+k');
      await paletteInput(page).fill('cal');
      await page.keyboard.press('Enter');
      await expect(calendarInput).toBeFocused();
    };

    await openCalendars();
    await calendarInput.fill('dana@work.example');
    await page.evaluate(() => window.__harness.holdNextSync());
    await page.keyboard.press('Enter');
    await expect.poll(() => page.evaluate(() => window.__harness.calls.filter((c) => c.cmd === 'sync_now').length)).toBe(1);
    // Still the one piece of work as far as the light goes.
    await expect(page.getByRole('img', { name: 'Syncing now' })).toBeVisible();
    await page.evaluate(() => window.__harness.rejectSync('The server answered 503 Service Unavailable'));

    // The sync's own words, without the address: the add did not fail.
    await expect(page.locator('.err')).toHaveText(/^\s*The server answered 503 Service Unavailable/);
    await openCalendars();
    await calendarInput.fill('dana@work.example');
    await expect(palette(page).getByRole('option')).toHaveText([/Hide calendar: dana@work\.example\s*$/]);
  });

  test('with no Google account the calendar list offers no address to add', async ({ page }) => {
    await page.clock.setFixedTime(APP_NOW);
    await openReadyApp(page, 'uncoloured-lists');
    const calendarInput = palette(page).getByRole('combobox', { name: 'Type a calendar', exact: true });

    await page.keyboard.press('Control+k');
    await paletteInput(page).fill('cal');
    await page.keyboard.press('Enter');
    await expect(calendarInput).toBeFocused();
    await expect(calendarInput).toHaveAttribute('placeholder', 'Type a calendar…');
    await calendarInput.fill('dana@work.example');
    await expect(palette(page).getByText('No calendars')).toBeVisible();
    await expect(palette(page).getByRole('option')).toHaveCount(0);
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
