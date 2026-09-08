<!-- ui/src/lib/SettingsModal.svelte -->
<script lang="ts">
  import { DEFAULT_MEETING_FORMAT, meetingLabel } from '../../../packaging/omarchy-plugin/Timeline.mjs';
  import { DATE_FORMATS, type DateFormat } from './datefmt';
  import { onMount, tick } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';

  import { escapeCloses } from './dismiss.svelte';
  import {
    applyAppearance, type AppearancePreferences, type EventCornerStyle,
  } from './appearance';
  import { REMINDER_UNITS, reminderAmountOf, reminderMax, reminderUnitOf } from './reminders';
  import CalendarList from './CalendarList.svelte';
  import TimezoneSelect from './TimezoneSelect.svelte';
  import { calendarColor, offerableCalendarId, writableCalendars, type Calendar } from './calendars';
  import { connectCaldav } from './tasks';
  import { ICLOUD_BASE, listAccounts, replacedServer, signOut, subscribeWebcal, type Account } from './accounts';
  import {
    connectZoom, disconnectZoom, getZoomStatus, type ZoomStatus,
  } from './zoomaccount';
  import {
    getSettings, setSetting, setDisplayTimezone, setWeatherLocation, listTimezones,
    minutesOf, msOfMinutes, DEFAULT_VIEW_OPTIONS, START_ON_LOGIN_OPTIONS, HISTORY_SPAN_OPTIONS,
    APPEARANCE_OPTIONS, WINDOW_FRAME_OPTIONS, locationClickOptions, type LocationClick, type DefaultViewChoice, type AppSettings,
    type Appearance, type HistorySpan, type StartOnLogin, type WeekViewDays, type WindowFrame,
  } from './settings';
  import { formatClock, type TimeFormat } from './timefmt';
  import { hiddenEvents, hiddenWhen, unhideEvent, type HiddenEvent } from './hidden';
  import ThemePicker from './ThemePicker.svelte';
  import ListPicker, { type ListChoice } from './ListPicker.svelte';
  import { appearancePreviews } from './settings';
  import type { Palette } from './theme';
  import type { TemperatureUnit } from './temperature';
  import type { WeekStartDay } from './weekstart';
  import { MOD_LABEL } from './shortcuts';
  import { checkForUpdate } from './status';

  async function changeVisibleHours(start: number, end: number) {
    try { settings = await setSetting('visibleHours', { start, end }); onsettingschange?.(settings); }
    catch (e) { note = { text: String(e), kind: "error" }; }
  }
  async function changeVisibleHoursFit(on: boolean) {
    try { settings = await setSetting('visibleHoursFit', on); onsettingschange?.(settings); }
    catch (e) { note = { text: String(e), kind: 'error' }; }
  }
  async function changeShowWeekNumbers(on: boolean) {
    try { settings = await setSetting('showWeekNumbers', on); onsettingschange?.(settings); }
    catch (e) { note = { text: String(e), kind: 'error' }; }
  }
  async function changeHideWeekends(on: boolean) {
    try { settings = await setSetting('hideWeekends', on); onsettingschange?.(settings); }
    catch (e) { note = { text: String(e), kind: 'error' }; }
  }

  /** The interface scale while the slider moves (#138). Applied only on
   *  release: zooming under a dragging hand would move the slider itself. */
  let scalePreview = $state<number | null>(null);
  async function saveInterfaceScale(percent: number) {
    try { settings = await setSetting('interfaceScalePercent', percent); onsettingschange?.(settings); }
    catch (e) { note = { text: String(e), kind: "error" }; }
    finally { scalePreview = null; }
  }
  async function changeShowDeclinedEvents(on: boolean) {
    try { settings = await setSetting('showDeclinedEvents', on); onsettingschange?.(settings); }
    catch (e) { note = { text: String(e), kind: 'error' }; settings = settings ? { ...settings } : null; }
  }
  /** What has been hidden (`hidden.ts`), read once as the modal opens.
   *  `null` until it lands. A failed read lists nothing rather than an
   *  error, as the tray keeps quiet about a failed read of its own. */
  let hidden = $state<HiddenEvent[] | null>(null);
  onMount(() => { hiddenEvents().then((v) => { hidden = v; }, () => { hidden = []; }); });
  async function showAgain(h: HiddenEvent) {
    try {
      await unhideEvent(h);
      hidden = (hidden ?? []).filter((x) => x !== h);
      oncalendarchange();
    } catch (e) {
      note = { text: String(e), kind: 'error' };
    }
  }
  async function changeCombineIdenticalEvents(on: boolean) {
    try { settings = await setSetting('combineIdenticalEvents', on); onsettingschange?.(settings); }
    catch (e) { note = { text: String(e), kind: 'error' }; }
  }
  let {
    accounts,
    version = '',
    busy,
    signingIn = false, onCancelSignIn = () => {},
    calendars,
    onclose,
    onshortcuts,
    onSignIn,
    oncalendarchange,
    onappearancechange,
    onsettingschange,
    initialTab = 'General',
    initialAccountForm = null,
    initialReconnect = null,
    selfUpdate = false, updating = false, updateError = null,
    onupdate = () => {}, onwhatsnew = () => {}, onupdatefound = () => {},
  }: {
    /** The connected accounts, from `AppStatus`. Read only — this modal adds
     *  one through `onSignIn` and cannot remove one, because nothing can yet. */
    accounts: string[];
    /** The running build's version, from `AppStatus` — the one place the app
     *  says what it is, which a bug report and the update notice both need
     *  the user able to find. Empty until status lands; the footer hides
     *  rather than claim "OmaCal " and nothing. */
    version?: string;
    busy: boolean;
    signingIn?: boolean;
    onCancelSignIn?: () => void;
    /** Every calendar the app knows about, handed straight to `CalendarList` —
     *  the same rows the header's popover shows, from the same component. */
    calendars: Calendar[];
    /** Told after every saved settings change, with the settings as the
     *  backend now holds them. `App` derives the create-default from these,
     *  and without this call its copy is stale until a restart. */
    onsettingschange?: (s: AppSettings) => void;
    /** The pane the modal opens on. Accounts, when it is opened to enter a
     *  CalDAV server's password again; General otherwise. */
    initialTab?: 'General' | 'Appearance' | 'Menu bar' | 'Calendars' | 'Accounts' | 'Notifications' | 'About';
    /** The connect form Accounts opens with, when the empty state's chooser
     *  sent the user here for one; none otherwise. */
    initialAccountForm?: 'icloud' | 'caldav' | 'webcal' | null;
    /** The CalDAV account to open the Reconnect form for, by email: the
     *  reconnect banner's account, when there is exactly one. */
    initialReconnect?: string | null;
    /** The header banner's own update state and actions, for the release
     *  "Check now" finds (#259). The header keeps them, so the banner and
     *  this pane can never be running two downloads. */
    selfUpdate?: boolean;
    updating?: boolean;
    updateError?: string | null;
    onupdate?: () => void;
    onwhatsnew?: () => void;
    /** A check by hand found a release: a banner dismissed earlier returns. */
    onupdatefound?: () => void;
    /** Live appearance preview. Separate from `onsettingschange`: dragging a
     *  range should repaint the calendar behind this modal without causing
     *  every unrelated settings reaction (including a weather cache read). */
    onappearancechange?: (s: AppearancePreferences) => void;
    onclose: () => void;
    /** Opens the `?` keyboard-shortcut sheet after closing this dialog (#244). */
    onshortcuts?: () => void;
    onSignIn: () => void;
    /** A calendar was shown, hidden, added or removed, or a hidden event
     *  was shown again: reload. Passed through untouched, exactly as the
     *  popover passes it. */
    oncalendarchange: () => void;
  } = $props();

  /** The settings as the backend holds them, or `null` until they land. */
  let settings = $state<AppSettings | null>(null);
  /** What is in the interval box, in minutes, as a string — a form value, not a
   *  number, so a half-typed "1" is not read as one minute mid-keystroke. */
  let intervalText = $state('');
  let durationText = $state('');
  let menuDateCustom = $state('%-d');
  let menuDateNote = $state('');
  let meetingFormat = $state(DEFAULT_MEETING_FORMAT);
  /** The menu-bar pane's own four notes, each beside the control it is
   *  about — the `rownote` rule below, which this section did not follow
   *  when it arrived. The shared `note` at the foot of the modal was
   *  reporting these saves, and the foot of a scrolling modal is exactly
   *  where "Saved." goes unseen.
   *
   *  They say *Applying…* first and *Saved* after, rather than only the
   *  second: a `menubarPreferences` write rewrites the feed and then pokes the
   *  Omarchy widget over IPC, waiting up to two seconds for it. That pause
   *  is real work, and a control that looks inert for two seconds and then
   *  changes the bar by itself reads as a control that needed an Apply
   *  nobody could find. */
  let labelNote = $state<{ text: string; kind: 'info' | 'error' } | null>(null);
  let formatNote = $state<{ text: string; kind: 'info' | 'error' } | null>(null);
  let viewNote = $state<{ text: string; kind: 'info' | 'error' } | null>(null);
  let joinNote = $state<{ text: string; kind: 'info' | 'error' } | null>(null);
  let horizonNote = $state<{ text: string; kind: 'info' | 'error' } | null>(null);
  let menubarBusy = $state(false);
  /** How far ahead the bar may name the next meeting (#167); the backend
   *  refuses any other span. */
  const HISTORY_SPANS: ListChoice[] = HISTORY_SPAN_OPTIONS.map(([id, name]) => ({ id, name, color: null }));
  const LABEL_HORIZONS: ListChoice[] = [
    { id: 1, name: '1 hour', color: null }, { id: 4, name: '4 hours', color: null },
    { id: 12, name: '12 hours', color: null }, { id: 24, name: '24 hours', color: null },
    { id: 72, name: '3 days', color: null }, { id: 168, name: 'A week', color: null },
    { id: 336, name: '2 weeks', color: null },
  ];
  /** The agenda popup's three section choices, saved together like the label
   *  and Join window: the backend stores them in one transaction. `where`
   *  puts the answer beside the control that asked. */
  let sectionsNote = $state<{ text: string; kind: 'info' | 'error' } | null>(null);
  let sectionsWhere = $state<'earlier' | 'tomorrow' | 'days'>('days');
  async function saveSections(patch: { earlier?: 'folded' | 'off'; tomorrow?: boolean; daysAhead?: number }, where: 'earlier' | 'tomorrow' | 'days') {
    const earlier = patch.earlier ?? settings?.menubarEarlier ?? 'folded';
    const tomorrow = patch.tomorrow ?? settings?.menubarTomorrow ?? true;
    const daysAhead = patch.daysAhead ?? settings?.menubarDaysAhead ?? 0;
    sectionsWhere = where;
    menubarBusy = true;
    sectionsNote = { text: 'Applying…', kind: 'info' };
    try {
      settings = await setSetting('menubarSections', { earlier, tomorrow, daysAhead });
      onsettingschange?.(settings);
      sectionsNote = { text: 'Saved', kind: 'info' };
    } catch (e) { sectionsNote = { text: String(e), kind: 'error' }; }
    finally { menubarBusy = false; }
  }
  /** #216's quiet titles: the list, how it matches, and its two switches,
   *  saved together like the sections above. The list is edited as text, one
   *  title per line, and trimmed of blank lines before it is sent; the
   *  backend refuses a blank title rather than tidying one. */
  let quietText = $state('');
  const quietList = $derived(quietText.split('\n').map((t) => t.trim()).filter((t) => t.length > 0));
  const quietDirty = $derived(!!settings && quietList.join('\n') !== (settings.quietTitles ?? []).join('\n'));
  let quietNote = $state<{ text: string; kind: 'info' | 'error' } | null>(null);
  let quietWhere = $state<'titles' | 'match' | 'menubar' | 'reminders'>('titles');
  async function saveQuiet(
    patch: { titles?: string[]; match?: 'exact' | 'contains'; menubar?: boolean; reminders?: boolean },
    where: 'titles' | 'match' | 'menubar' | 'reminders',
  ) {
    const titles = patch.titles ?? settings?.quietTitles ?? [];
    const match = patch.match ?? settings?.quietMatch ?? 'exact';
    const menubar = patch.menubar ?? settings?.quietMenubar ?? true;
    const reminders = patch.reminders ?? settings?.quietReminders ?? true;
    quietWhere = where;
    menubarBusy = true;
    quietNote = { text: 'Applying…', kind: 'info' };
    try {
      settings = await setSetting('quietEvents', { titles, match, menubar, reminders });
      if (where === 'titles') quietText = (settings.quietTitles ?? []).join('\n');
      onsettingschange?.(settings);
      quietNote = { text: 'Saved', kind: 'info' };
    } catch (e) { quietNote = { text: String(e), kind: 'error' }; }
    finally { menubarBusy = false; }
  }
  /** Whether the format box holds something the bar has not been told about.
   *  What makes Save mean "there is something to save" rather than being a
   *  button that is always there and usually does nothing. */
  const formatDirty = $derived(
    !!settings && meetingFormat !== (settings.menubarLabelFormat ?? DEFAULT_MEETING_FORMAT),
  );
  let note = $state<{ text: string; kind: 'info' | 'error' } | null>(null);
  /** The interval row's own feedback, rendered beside the field it is about.
   *  Not the shared `note` below: that one sits at the bottom of a modal
   *  that scrolls, so "Saved." was landing off-screen exactly when the
   *  General tab had enough content to scroll — reported as "no visual clue
   *  it saved" (2026-08-17), which for every practical purpose it was. */
  let intervalNote = $state<{ text: string; kind: 'info' | 'error' } | null>(null);
  let durationNote = $state<{ text: string; kind: 'info' | 'error' } | null>(null);

  $effect(() => {
    getSettings()
      .then((s) => {
        settings = s;
        menuDateCustom = s.menubarDateCustom ?? '%-d';
        meetingFormat = s.menubarLabelFormat ?? DEFAULT_MEETING_FORMAT;
        quietText = (s.quietTitles ?? []).join('\n');
        intervalText = String(minutesOf(s.syncIntervalMs));
        durationText = String(s.defaultEventDurationMinutes);
        applyAppearance(s);
        onappearancechange?.(s);
      })
      .catch((e) => (note = { text: String(e), kind: 'error' }));
  });

  async function saveMeetingFormat(template = meetingFormat) {
    menubarBusy = true;
    formatNote = { text: 'Applying…', kind: 'info' };
    try {
      settings = await setSetting('menubarLabelFormat', template);
      meetingFormat = settings.menubarLabelFormat;
      formatNote = { text: 'Saved', kind: 'info' };
      onsettingschange?.(settings);
    } catch (e) { formatNote = { text: String(e), kind: 'error' }; }
    finally { menubarBusy = false; }
  }

  async function saveMenuDate(format: AppSettings['menubarDateFormat'], custom = settings?.menubarDateCustom ?? '%-d') {
    try {
      settings = await setSetting('menubarDateFormat', { format, custom });
      menuDateCustom = settings.menubarDateCustom;
      menuDateNote = '';
      onsettingschange?.(settings);
    } catch (e) { menuDateNote = String(e); }
  }

  /** `where` names the control that asked, so the answer lands beside it. */
  async function saveMenubar(
    dayView = settings?.menubarDayView ?? false,
    label = settings?.menubarLabel ?? true,
    joinMinutes = settings?.menubarJoinMinutes ?? 5,
    where: 'label' | 'join' | 'view' | 'horizon' = 'label',
    labelHours = settings?.menubarLabelHours ?? 24,
  ) {
    const say = (n: { text: string; kind: 'info' | 'error' } | null) => {
      if (where === 'label') labelNote = n; else if (where === 'view') viewNote = n;
      else if (where === 'horizon') horizonNote = n; else joinNote = n;
    };
    menubarBusy = true;
    say({ text: 'Applying…', kind: 'info' });
    try {
      settings = await setSetting('menubarPreferences', { dayView, label, joinMinutes, labelHours });
      onsettingschange?.(settings);
      say({ text: 'Saved', kind: 'info' });
    } catch (e) { say({ text: String(e), kind: 'error' }); }
    finally { menubarBusy = false; }
  }

  const floorMinutes = $derived(settings ? minutesOf(settings.minSyncIntervalMs) : 1);

  /** 13:30 on an arbitrary day — the sample the two options are drawn with.
   *  A fixed instant rather than `Date.now()`: an option list that reads
   *  differently every time the modal opens is a control that looks broken,
   *  and a screenshot of it could never be compared. */
  const SAMPLE_MS = new Date(2026, 0, 1, 13, 30).getTime();

  /**
   * Stores the clock format and takes the settings as they now are.
   *
   * No optimistic local write: `settings` is replaced by what the backend
   * answers, the same as every other control here, so the select can only ever
   * show a value the database actually holds. `onsettingschange` is what
   * repaints the calendar behind the modal — `App` owns the rune, and this
   * modal deliberately does not reach past its own props to set it.
   */
  type WeekStartChoice = WeekStartDay | 'today';

  /**
   * What Week view shows, as **one** question.
   *
   * This used to be two controls, and the second only appeared once the
   * first said "Today" — so the rolling three-day view existed and could not
   * be found: someone looking for it read the whole panel, saw a row called
   * "Week view starts on", and concluded the app had no such thing (issue
   * #31). A setting nobody can discover is not a setting.
   *
   * The two stored values behind it stay two, because they are not the same
   * fact: `weekStart` still aligns the rows of Month, Year and Big Year even
   * while Week rolls from today, and `weekViewDays` only means anything while
   * it does (`App`: `days: weekStartsToday ? weekViewDays : 7`). This list is
   * the crossing of the two that the grid can actually draw — which is why a
   * "3 days from Monday" option is absent rather than disabled: there is no
   * such shape.
   */
  type WeekViewChoice =
    | { id: WeekStartDay; label: string; days?: never }
    | { id: `today-${WeekViewDays}`; label: string; days: WeekViewDays };

  const WEEK_VIEWS: WeekViewChoice[] = [
    { id: 'monday', label: 'Whole week, from Monday' },
    { id: 'sunday', label: 'Whole week, from Sunday' },
    { id: 'saturday', label: 'Whole week, from Saturday' },
    { id: 'today-3', label: '3 days from today', days: 3 },
    { id: 'today-5', label: '5 days from today', days: 5 },
    { id: 'today-7', label: '7 days from today', days: 7 },
  ];

  /** The fixed day on its own, for the rolling hint — which has to name the
   *  alignment Month and Year still use while the select is showing a
   *  rolling row and cannot say it. */
  const DAY_LABEL: Record<WeekStartDay, string> = {
    monday: 'Monday',
    sunday: 'Sunday',
    saturday: 'Saturday',
  };

  /** Which row the stored pair of settings is currently on. */
  const weekViewChoice = $derived(
    settings?.weekStartsToday
      ? (`today-${settings.weekViewDays}` as const)
      : (settings?.weekStart ?? 'monday'),
  );

  /** Stores the first day of the week. Same shape as `saveTimeFormat`: the
   *  backend's answer replaces `settings`, and `onsettingschange` is what
   *  repaints the calendar behind the modal. */
  /** The zone picker's option list, fetched once when General first shows a
   *  settings object — ~600 rows, not worth loading for a modal opened to
   *  toggle a reminder. */
  let timezones = $state<string[]>([]);
  $effect(() => {
    if (settings && timezones.length === 0) {
      listTimezones().then((z) => (timezones = z)).catch(() => {});
    }
  });
  /** The zone dropdown's selection — '' is "System default". Seeded from the stored
   *  setting once it arrives; a change to a *valid* value enables Apply. */
  let tzChoice = $state('');
  let tzSeeded = false;
  $effect(() => {
    if (settings && !tzSeeded) {
      tzSeeded = true;
      tzChoice = settings.displayTimezone ?? '';
    }
  });
  /** Only exactly a known zone (or blank) may be applied — the backend
   *  refuses garbage too, but a live Restart button over a half-typed name
   *  is an invitation to find that out the loud way. */
  const tzValid = $derived(tzChoice === '' || timezones.includes(tzChoice));
  const tzChanged = $derived(
    settings !== null && tzValid && tzChoice !== (settings.displayTimezone ?? ''));
  /** Applying restarts omacal — this is the one settings write with a
   *  deliberate confirmation step (the button), and the note is the last
   *  thing painted before the window goes. */
  let tzRestarting = $state(false);
  async function applyTimezone() {
    tzRestarting = true;
    try {
      await setDisplayTimezone(tzChoice === '' ? null : tzChoice);
    } catch (e) {
      tzRestarting = false;
      note = { text: String(e), kind: 'error' };
    }
  }

  /** The second-zone dropdown — the display zone's selection pattern over the same
   *  fetched list; '' is "Off". Its Apply carries no restart: nothing
   *  process-level captures this zone, so the settings that come back are
   *  already in force, and `onsettingschange` starts the second clock
   *  drawing behind the modal in the same breath. */
  let z2Choice = $state('');
  let z2Seeded = false;
  $effect(() => {
    if (settings && !z2Seeded) {
      z2Seeded = true;
      z2Choice = settings.secondTimezone ?? '';
    }
  });
  const z2Valid = $derived(z2Choice === '' || timezones.includes(z2Choice));
  const z2Changed = $derived(
    settings !== null && z2Valid && z2Choice !== (settings.secondTimezone ?? ''));
  async function applySecondZone() {
    try {
      settings = await setSetting('secondTimezone', z2Choice === '' ? null : z2Choice);
      onsettingschange?.(settings);
    } catch (e) {
      note = { text: String(e), kind: 'error' };
    }
  }

  /**
   * One choice, and for the rolling rows two writes — **in this order**.
   *
   * The day count goes first because it is invisible while the week is a
   * whole one: if that write lands and the second fails, the user sees
   * exactly what they saw before, plus the error. The other order would
   * leave Week rolling with the *old* count — a view they did not ask for
   * and no message explaining it.
   *
   * A whole-week row is one write: `weekStart` clears the rolling flag
   * itself, so there is no second call to half-apply.
   */
  async function saveWeekView(id: string) {
    const choice = WEEK_VIEWS.find((w) => w.id === id);
    if (!choice) return;
    try {
      if (choice.days !== undefined) {
        await setSetting('weekViewDays', choice.days);
        settings = await setSetting('weekStartsToday', true);
      } else {
        settings = await setSetting('weekStart', choice.id as WeekStartDay);
      }
      onsettingschange?.(settings);
    } catch (e) {
      note = { text: String(e), kind: 'error' };
    }
  }

  /** Stores which view OmaCal opens on next — `defaultCalendarId`'s shape,
   *  not `saveTimeFormat`'s: the view currently on screen is whatever the
   *  user navigated to, and this setting has no opinion about that.
   *
   *  One control, two backend writes — `saveWeekView`'s own shape: "Last
   *  view" is `defaultViewFollowsLast` turned on, and every other row is a
   *  fixed `defaultView` (which itself turns that flag back off, atomically,
   *  on the backend). */
  async function saveDefaultView(choice: DefaultViewChoice) {
    try {
      settings = choice === 'last'
        ? await setSetting('defaultViewFollowsLast', true)
        : await setSetting('defaultView', choice);
      onsettingschange?.(settings);
    } catch (e) {
      note = { text: String(e), kind: 'error' };
    }
  }

  async function saveDateFormat(format: DateFormat) {
    try { settings = await setSetting('dateFormat', format); onsettingschange?.(settings); }
    catch (e) { note = { text: String(e), kind: 'error' }; }
  }

  async function saveTimeFormat(format: TimeFormat) {
    try {
      settings = await setSetting('timeFormat', format);
      onsettingschange?.(settings);
    } catch (e) {
      note = { text: String(e), kind: 'error' };
    }
  }

  /** Range movement previews without an IPC round trip. Its `change` event
   *  persists once the pointer/key interaction commits; shape choices persist
   *  immediately because each click is already one complete choice. */
  function previewAppearance(next: Partial<AppearancePreferences>) {
    if (!settings) return;
    settings = { ...settings, ...next };
    applyAppearance(settings);
    onappearancechange?.(settings);
  }

  let appearanceWrite = 0;
  /** IPC commands are async and two fast slider/shape commits can overlap.
   *  Queue them so an older tuple can never finish after a newer one and
   *  become the database's final value. `appearanceWrite` separately keeps an
   *  older response from repainting while its newer request waits in line. */
  let appearanceQueue: Promise<void> = Promise.resolve();
  function saveAppearancePreferences() {
    if (!settings) return;
    const requested = {
      backgroundTransparency: settings.backgroundTransparency,
      inactiveBackgroundTransparency: settings.inactiveBackgroundTransparency,
      eventTransparency: settings.eventTransparency,
      eventCornerStyle: settings.eventCornerStyle,
    };
    const write = ++appearanceWrite;
    note = null;
    appearanceQueue = appearanceQueue.then(async () => {
      try {
        const stored = await setSetting('appearancePreferences', {
          backgroundTransparency: requested.backgroundTransparency,
          eventTransparency: requested.eventTransparency,
          eventCornerStyle: requested.eventCornerStyle,
          inactiveBackgroundTransparency: requested.inactiveBackgroundTransparency,
        });
        if (write !== appearanceWrite) return;
        settings = stored;
        applyAppearance(stored);
        onappearancechange?.(stored);
        onsettingschange?.(stored);
      } catch (e) {
        if (write !== appearanceWrite) return;
        note = { text: String(e), kind: 'error' };
        // The preview has already painted. Read the authoritative values back
        // so a refused/failed write does not leave an unsaved look on screen.
        try {
          const stored = await getSettings();
          if (write !== appearanceWrite) return;
          settings = stored;
          applyAppearance(stored);
          onappearancechange?.(stored);
        } catch { /* keep the useful error from the write itself */ }
      }
    });
  }

  function chooseEventCorners(style: EventCornerStyle) {
    previewAppearance({ eventCornerStyle: style });
    void saveAppearancePreferences();
  }

  /**
   * Saves the interval and shows whatever comes back.
   *
   * Spec §3: the floor still applies and the UI says so rather than silently
   * clamping — but **the refusal is the backend's, not this form's**,
   * and that is a decision the mutation sweep forced. A duplicate check here
   * refused with its own wording, which meant no test could tell which of the
   * two guards had fired: deleting the form's changed nothing anybody could
   * observe, which is the definition of a rule that is not being tested. One
   * authority, one message, and the form's job is to put it on screen.
   *
   * The integer check stays, because it is not a duplicate: the box is a
   * string, and "abc" never reaches a command that could refuse it.
   */
  async function saveInterval() {
    const minutes = Number(intervalText);
    if (!Number.isFinite(minutes) || !Number.isInteger(minutes)) {
      intervalNote = { text: 'Enter a whole number of minutes.', kind: 'error' };
      return;
    }
    intervalNote = null;
    try {
      // The answer is deliberately **not** kept. Nothing on screen is derived
      // from it — the box holds what was typed and the floor does not move —
      // so assigning it changed nothing observable, which the sweep proved by
      // deleting the assignment and reddening no test at all. What the save
      // has to guarantee is that the value was *stored*, and the spec asserts
      // that by reopening the modal, which re-fetches.
      await setSetting('syncIntervalMs', msOfMinutes(minutes));
      intervalNote = { text: 'Saved.', kind: 'info' };
    } catch (e) {
      intervalNote = { text: String(e), kind: 'error' };
    }
  }

  /** Saves a new fallback list, keeping what the backend still holds when it
   *  refuses — the same repair `toggleNotifications` makes. */
  async function saveFallback(minutes: number[]) {
    note = null;
    try {
      settings = await setSetting('fallbackReminderMinutes', minutes);
      if (settings) onsettingschange?.(settings);
    } catch (e) {
      note = { text: String(e), kind: 'error' };
      settings = settings ? { ...settings } : null;
    }
  }

  async function saveDefaultCalendar(id: number | null) {
    note = null;
    try {
      settings = await setSetting('defaultCalendarId', id);
      if (settings) onsettingschange?.(settings);
    } catch (e) {
      note = { text: String(e), kind: 'error' };
      settings = settings ? { ...settings } : null;
    }
  }

  async function saveDefaultEventDuration() {
    const minutes = Number(durationText);
    if (!Number.isSafeInteger(minutes) || minutes < 1 || minutes > 0xffff_ffff) {
      durationNote = { text: 'Enter a positive whole number of minutes.', kind: 'error' };
      return;
    }

    durationNote = null;
    try {
      settings = await setSetting('defaultEventDurationMinutes', minutes);
      durationText = String(settings.defaultEventDurationMinutes);
      onsettingschange?.(settings);
      durationNote = { text: 'Saved.', kind: 'info' };
    } catch (e) {
      durationNote = { text: String(e), kind: 'error' };
    }
  }

  /** What the unmade choice means, by name. The primary when there is one;
   *  the first writable otherwise — `offerableCalendarId`'s own order. */
  const primaryLabel = $derived.by(() => {
    const primary = calendars.find((c) => c.is_primary);
    const effective = primary ?? writableCalendars(calendars)[0];
    return effective ? `Your primary — ${effective.summary}` : 'Your primary calendar';
  });

  /** The colour the picker's dot wears: the calendar a create would actually
   *  land on — the stored choice through the same staleness guard the form
   *  uses, so the dot cannot promise a calendar a create cannot reach. */
  const defaultCalColor = $derived.by(() => {
    const id = offerableCalendarId(settings?.defaultCalendarId ?? null, calendars);
    return calendarColor(id, calendars) ?? 'var(--accent)';
  });

  /** Same repair as `toggleNotifications` when the backend refuses. */
  async function toggleWeather(on: boolean) {
    note = null;
    try {
      settings = await setSetting('weatherEnabled', on);
      if (settings) onsettingschange?.(settings);
    } catch (e) {
      note = { text: String(e), kind: 'error' };
      settings = settings ? { ...settings } : null;
    }
  }

  /** The forecast's place, typed (#117). What is in the field while it is
   *  being typed; the stored name comes back from the geocoder. */
  let weatherPlace = $state<string | null>(null);
  let weatherPlaceNote = $state<{ text: string; kind: 'info' | 'error' } | null>(null);
  let weatherPlaceBusy = $state(false);

  async function saveWeatherPlace(name: string | null) {
    if (weatherPlaceBusy) return;
    weatherPlaceBusy = true;
    weatherPlaceNote = null;
    try {
      settings = await setWeatherLocation(name && name.trim() ? name.trim() : null);
      if (settings) onsettingschange?.(settings);
      weatherPlace = null;
      weatherPlaceNote = settings?.weatherLocation
        ? { text: `Forecast for ${settings.weatherLocation}`, kind: 'info' }
        : { text: 'Back to your connection’s location', kind: 'info' };
    } catch (e) {
      // Left in the field: a misspelling is one letter from right.
      weatherPlaceNote = { text: String(e).replace(/^Error: /, ''), kind: 'error' };
    } finally {
      weatherPlaceBusy = false;
    }
  }

  async function toggleUpdateCheck(on: boolean) {
    aboutNote = null;
    try {
      settings = await setSetting('updateCheck', on);
      if (settings) onsettingschange?.(settings);
    } catch (e) {
      aboutNote = String(e);
      settings = settings ? { ...settings } : null;
    }
  }

  async function togglePhotonPlaces(on: boolean) {
    note = null;
    try {
      settings = await setSetting('photonPlaces', on);
      if (settings) onsettingschange?.(settings);
    } catch (e) {
      note = { text: String(e), kind: 'error' };
      settings = settings ? { ...settings } : null;
    }
  }

  /** Same shape as `saveTimeFormat`: nothing to refuse, `TemperatureUnit` has
   *  no third variant a select could send. */
  async function saveTemperatureUnit(unit: TemperatureUnit) {
    try {
      settings = await setSetting('temperatureUnit', unit);
      onsettingschange?.(settings);
    } catch (e) {
      note = { text: String(e), kind: 'error' };
    }
  }

  /** #137's switch, `toggleNotifications`' shape and its repair. */
  async function toggleTaskNotifications(on: boolean) {
    note = null;
    try {
      settings = await setSetting('taskNotificationsEnabled', on);
    } catch (e) {
      note = { text: String(e), kind: 'error' };
      settings = settings ? { ...settings } : null;
    }
  }

  /** #150's switch, the same shape and repair as the two above. */
  async function toggleKeepReminders(on: boolean) {
    note = null;
    try {
      settings = await setSetting('keepRemindersOnScreen', on);
    } catch (e) {
      note = { text: String(e), kind: 'error' };
      settings = settings ? { ...settings } : null;
    }
  }

  async function toggleNotifications(on: boolean) {
    note = null;
    try {
      settings = await setSetting('notificationsEnabled', on);
    } catch (e) {
      note = { text: String(e), kind: 'error' };
      // The click already flipped the checkbox; put it back to what the
      // backend still holds, the same repair `CalendarPopover` makes.
      settings = settings ? { ...settings } : null;
    }
  }

  /** The accounts with their ids and providers — richer than the `accounts`
   *  prop (emails only), which stays as the fallback while this loads. */
  let accountRows = $state<Account[] | null>(null);
  /** The account whose Sign out is one click from happening. */
  let confirmingSignOut = $state<number | null>(null);
  let signingOut = $state(false);
  /** Zoom authenticates independently of calendar accounts, but lives on the
   * same tab because this is where a user manages external connections. */
  let zoomConnection = $state<ZoomStatus | null>(null);
  let zoomBusy = $state(false);

  $effect(() => {
    listAccounts()
      .then((rows) => {
        accountRows = rows;
        // The banner sent the user here for one account: its form, filled
        // in, waiting for the password.
        const row = initialReconnect ? rows.find((r) => r.email === initialReconnect && r.provider === 'caldav') : undefined;
        if (row && reconnecting === null && caldavForm === null) openReconnect(row);
      })
      .catch(() => (accountRows = null));
    getZoomStatus()
      .then((status) => (zoomConnection = status))
      .catch((e) => (note = { text: String(e), kind: 'error' }));
  });

  async function doConnectZoom() {
    if (zoomBusy) return;
    note = null;
    zoomBusy = true;
    try {
      zoomConnection = await connectZoom();
      note = { text: 'Zoom connected. New events can now create a unique Zoom meeting.', kind: 'info' };
    } catch (e) {
      note = { text: String(e), kind: 'error' };
    } finally {
      zoomBusy = false;
    }
  }

  async function doDisconnectZoom() {
    if (zoomBusy) return;
    note = null;
    zoomBusy = true;
    try {
      zoomConnection = await disconnectZoom();
      note = { text: 'Zoom disconnected. Existing meeting links are unchanged.', kind: 'info' };
    } catch (e) {
      note = { text: String(e), kind: 'error' };
    } finally {
      zoomBusy = false;
    }
  }

  async function doSignOut(row: Account) {
    if (signingOut) return;
    note = null;
    signingOut = true;
    try {
      accountRows = await signOut(row.id);
      confirmingSignOut = null;
      oncalendarchange?.();
      note = {
        text:
          row.provider === 'caldav'
            ? `${row.email} signed out and its local data removed. To revoke the password itself, visit your provider (for iCloud: account.apple.com).`
            : row.provider === 'webcal'
              ? `${row.email} unsubscribed and its local data removed. The feed itself is untouched.`
              : `${row.email} signed out, its access revoked, and its local data removed.`,
        kind: 'info',
      };
    } catch (e) {
      note = { text: String(e), kind: 'error' };
    } finally {
      signingOut = false;
    }
  }

  // The CalDAV connect form's own little state machine: which form is open
  // (none, iCloud-worded, or generic), its fields, and its in-flight flag —
  // separate from `busy`, which belongs to the Google flow.
  let caldavForm = $state<null | 'icloud' | 'caldav'>(null);
  let caldavUrl = $state('');
  let caldavEmail = $state('');
  let caldavUser = $state('');
  let caldavPassword = $state('');
  let caldavBusy = $state(false);
  /** The account the form is reconnecting, by email, or null for a new one.
   *  Reconnecting is the same `connect_caldav` (it updates the account it
   *  already has under that address), with everything but the password
   *  filled in: re-adding the account was the only way back, and nothing
   *  said so. */
  let reconnecting = $state<string | null>(null);
  let caldavPasswordField = $state<HTMLInputElement | null>(null);
  /** The server this connection would replace, for the form to say so. */
  const replaces = $derived(caldavForm === null
    ? null
    : replacedServer(accountRows ?? [], caldavEmail, caldavForm === 'icloud' ? ICLOUD_BASE : caldavUrl));

  function openReconnect(row: Account) {
    note = null;
    webcalForm = false;
    const icloud = (row.serverUrl ?? '').replace(/\/?$/, '/') === ICLOUD_BASE;
    caldavForm = icloud ? 'icloud' : 'caldav';
    caldavUrl = icloud ? '' : (row.serverUrl ?? '');
    caldavEmail = row.email;
    caldavUser = row.username ?? '';
    caldavPassword = '';
    reconnecting = row.email;
    void tick().then(() => caldavPasswordField?.focus());
  }

  function openCaldavForm(kind: 'icloud' | 'caldav') {
    note = null;
    webcalForm = false;
    reconnecting = null;
    caldavForm = kind;
    caldavUrl = '';
    caldavEmail = '';
    caldavUser = '';
    caldavPassword = '';
  }

  async function submitCaldav() {
    if (caldavForm === null || caldavBusy) return;
    note = null;
    caldavBusy = true;
    try {
      const email = await connectCaldav({
        kind: caldavForm,
        serverUrl: caldavForm === 'caldav' ? caldavUrl : undefined,
        email: caldavEmail,
        username: caldavForm === 'caldav' ? caldavUser : undefined,
        password: caldavPassword,
      });
      const again = reconnecting !== null;
      caldavForm = null;
      reconnecting = null;
      note = { text: `${email} ${again ? 'reconnected' : 'connected'} — syncing…`, kind: 'info' };
      // The account's calendars are in the store already (connect wrote
      // them); the sync fills in their events and tasks.
      await invoke('sync_now').catch(() => {});
      oncalendarchange?.();
      accountRows = await listAccounts().catch(() => accountRows);
      note = again
        ? { text: `${email} reconnected. Its calendars sync again.`, kind: 'info' }
        : { text: `${email} connected. Its calendars are in the list — pick which to show under Calendars.`, kind: 'info' };
    } catch (e) {
      note = { text: String(e), kind: 'error' };
    } finally {
      caldavBusy = false;
    }
  }

  // The subscribed-feed form's own little state: a public WebCal URL plus an
  // optional display name. Separate busy flag like the CalDAV form's — the
  // Google `busy` belongs to the OAuth flow.
  let webcalForm = $state(false);
  let webcalUrl = $state('');
  let webcalName = $state('');
  let webcalBusy = $state(false);

  function openWebcalForm() {
    note = null;
    caldavForm = null;
    webcalUrl = '';
    webcalName = '';
    webcalForm = true;
  }
  onMount(() => {
    if (initialAccountForm === 'webcal') openWebcalForm();
    else if (initialAccountForm) openCaldavForm(initialAccountForm);
  });


  async function submitWebcal() {
    if (!webcalForm || webcalBusy) return;
    note = null;
    webcalBusy = true;
    try {
      await subscribeWebcal(webcalUrl, webcalName.trim() ? webcalName : undefined);
      webcalForm = false;
      webcalUrl = '';
      webcalName = '';
      accountRows = await listAccounts().catch(() => accountRows);
      oncalendarchange?.();
      note = { text: 'Subscribed. The feed syncs with everything else — pick which to show under Calendars.', kind: 'info' };
    } catch (e) {
      note = { text: String(e), kind: 'error' };
    } finally {
      webcalBusy = false;
    }
  }

  /** Beside the control, like the rest of this pane (2026-09-12, reported
   *  from macOS: "no Saved coming"). The save was real; the shared note only
   *  ever carried the error, so success looked identical to nothing. */
  let dateNote = $state<{ text: string; kind: 'info' | 'error' } | null>(null);
  async function toggleShowDate(on: boolean) {
    dateNote = { text: 'Applying…', kind: 'info' };
    try {
      settings = await setSetting('showDate', on);
      dateNote = { text: 'Saved', kind: 'info' };
    } catch (e) {
      dateNote = { text: String(e), kind: 'error' };
      // Same checkbox repair as `toggleTrayIcon`.
      settings = settings ? { ...settings } : null;
    }
  }

  async function toggleTrayIcon(on: boolean) {
    note = null;
    try {
      settings = await setSetting('trayIcon', on);
    } catch (e) {
      note = { text: String(e), kind: 'error' };
      // Same checkbox repair as `toggleNotifications`.
      settings = settings ? { ...settings } : null;
    }
  }

  /** `saveTimeFormat`'s shape: a closed set, so nothing to refuse, and the
   *  backend's answer replaces `settings`. The repaint is not this function's
   *  business — the backend emits `theme-changed` and `App`'s existing
   *  listener applies it, the same path an Omarchy theme switch takes. */
  /** The named themes are for a desktop with no theme of its own to
   *  follow: on Omarchy they are one `omarchy-theme-set` away, and a pinned
   *  choice here would fight it. */
  const NAMED_THEMES: ReadonlySet<Appearance> = new Set(['tokyo-night', 'catppuccin-mocha', 'catppuccin-latte', 'rose-pine-dawn', 'retro-bloom', 'daylight', 'daylight-dark']);
  /** And the plain Light and Dark are the other way round: kept on Omarchy,
   *  as the way out of a hard-to-read Omarchy theme, and retired everywhere
   *  else, where Daylight and Daylight Dark do their job better
   *  (`theme::Appearance::on_this_desktop`, which also moves a stored choice
   *  of either to its successor). */
  const PLAIN_THEMES: ReadonlySet<Appearance> = new Set(['light', 'dark']);
  const themeOptions = $derived(
    settings?.desktop === 'omarchy'
      ? APPEARANCE_OPTIONS.filter(([id]) => !NAMED_THEMES.has(id))
      : APPEARANCE_OPTIONS.filter(([id]) => !PLAIN_THEMES.has(id)),
  );
  /** Each card's colours, fetched when the pane opens: the backend resolves
   *  them, and "Follow the desktop" is whatever the desktop is right now. */
  let themePreviews = $state<ReadonlyMap<Appearance, Palette>>(new Map());
  function loadPreviews() {
    appearancePreviews()
      .then((list) => { themePreviews = new Map(list.map((p) => [p.appearance, p.palette])); })
      .catch(() => { /* cards draw in the app's own colours without it */ });
  }
  $effect(() => {
    if (tab !== 'Appearance') return;
    loadPreviews();
  });

  /** `ListPicker` names its rows by number, so a theme's row is its place in
   *  `APPEARANCE_OPTIONS`: one number per theme, whichever side lists it. */
  const themeIndex = (theme: Appearance) => APPEARANCE_OPTIONS.findIndex(([id]) => id === theme);

  /** The themes each side of "Follow the desktop" may wear: every pinned
   *  theme but the plain Light and Dark, retired wherever these rows show
   *  (`PLAIN_THEMES`), sorted onto the side its palette is by the backend's
   *  own `is_dark` in the previews, so a theme added there joins the right
   *  list with nothing to remember here. Until the previews arrive a side
   *  offers only its current choice, so the field never shows a blank. */
  const autoThemes = $derived.by(() => {
    const side = (dark: boolean, current: Appearance): ListChoice[] => {
      const fits = APPEARANCE_OPTIONS.filter(([id]) =>
        id !== 'auto' && !PLAIN_THEMES.has(id) && themePreviews.get(id)?.is_dark === dark);
      return (fits.length ? fits : APPEARANCE_OPTIONS.filter(([id]) => id === current))
        .map(([id, name]) => ({ id: themeIndex(id), name, color: null }));
    };
    return {
      light: side(false, settings?.autoLightTheme ?? 'daylight'),
      dark: side(true, settings?.autoDarkTheme ?? 'daylight-dark'),
    };
  });

  /** `saveAppearance`'s shape, for the row `ListPicker` hands back. A refusal
   *  (a stale form offering a theme of the other side) leaves the field on
   *  the stored choice, which it draws from and which has not changed. */
  async function saveAutoTheme(dark: boolean, row: number | null) {
    if (row === null) return;
    note = null;
    try {
      settings = await setSetting(dark ? 'autoDarkTheme' : 'autoLightTheme', APPEARANCE_OPTIONS[row][0]);
      onsettingschange?.(settings);
      // The "Follow the desktop" card is drawn in what it resolves to now.
      loadPreviews();
    } catch (e) {
      note = { text: String(e), kind: 'error' };
    }
  }

  async function saveAppearance(appearance: Appearance) {
    note = null;
    try {
      settings = await setSetting('appearance', appearance);
      onsettingschange?.(settings);
    } catch (e) {
      note = { text: String(e), kind: 'error' };
    }
  }

  /** `toggleTrayIcon`'s shape, with `onsettingschange`: the font is App's
   *  to wear, and App asks for it again when this switch moves. */
  async function toggleOmarchyFont(on: boolean) {
    note = null;
    try {
      settings = await setSetting('useOmarchyFont', on);
      onsettingschange?.(settings);
    } catch (e) {
      note = { text: String(e), kind: 'error' };
      // Same checkbox repair as `toggleNotifications`.
      settings = settings ? { ...settings } : null;
    }
  }

  async function saveWindowFrame(frame: WindowFrame) {
    note = null;
    try {
      settings = await setSetting('windowFrame', frame);
      onsettingschange?.(settings);
    } catch (e) {
      note = { text: String(e), kind: 'error' };
    }
  }

  async function saveLocationClick(choice: LocationClick) {
    note = null;
    try {
      settings = await setSetting('locationClick', choice);
      onsettingschange?.(settings);
    } catch (e) {
      note = { text: String(e), kind: 'error' };
      settings = settings ? { ...settings } : null;
    }
  }

  /** The row's value: a map window stored where none is offered (a database
   *  moved from Omarchy) opens the default map, so that is what it shows. */
  const locationClickShown = $derived.by((): LocationClick => {
    const c = settings?.locationClick ?? 'map-app';
    return c === 'map-window' && settings?.desktop !== 'omarchy' ? 'map-app' : c;
  });

  async function toggleQuitOnClose(on: boolean) {
    note = null;
    try {
      settings = await setSetting('quitOnClose', on);
    } catch (e) {
      note = { text: String(e), kind: 'error' };
      // Same checkbox repair as `toggleNotifications`.
      settings = settings ? { ...settings } : null;
    }
  }

  async function saveHistorySpan(months: HistorySpan) {
    note = null;
    try {
      settings = await setSetting('historySpan', months);
      onsettingschange?.(settings);
    } catch (e) {
      note = { text: String(e), kind: 'error' };
      settings = settings ? { ...settings } : null;
    }
  }

  async function saveStartOnLogin(mode: StartOnLogin) {
    note = null;
    try {
      settings = await setSetting('startOnLogin', mode);
      // App holds the first-run card, which this answers too.
      onsettingschange?.(settings);
    } catch (e) {
      note = { text: String(e), kind: 'error' };
      // Same repair as `toggleNotifications`: re-assign so the select snaps
      // back to what is actually stored rather than keeping the value the
      // browser already painted.
      settings = settings ? { ...settings } : null;
    }
  }

  // Group controls by what they affect. Menu-bar controls live together;
  // calendar appearance stays separate from provider/account management.
  const TABS = ['General', 'Appearance', 'Menu bar', 'Calendars', 'Accounts', 'Notifications', 'About'] as const;
  type Tab = (typeof TABS)[number];

  // Read once, at open: the modal is mounted fresh each time it opens.
  // svelte-ignore state_referenced_locally
  let tab = $state<Tab>(initialTab);

  /** The About pane's own answer, beside its own links, like every other pane's
   *  note. Only a failure has anything to say here: a browser coming up is its
   *  own confirmation. */
  let aboutNote = $state<string | null>(null);
  /** "Check now" (#259): in flight, then what it found. A failure is an
   *  answer of its own, never "you have the latest". */
  let checking = $state(false);
  let checked = $state<{ newer: string | null } | { failed: string } | null>(null);
  async function checkNow() {
    checking = true; checked = null;
    try {
      const found = await checkForUpdate();
      checked = { newer: found?.version ?? null };
      if (found) onupdatefound();
    } catch (e) {
      checked = { failed: String(e).replace(/^Error: /, '') };
    } finally {
      checking = false;
    }
  }
  /** The backend holds the addresses; this names which of the two it wants.
   *  `open_conference`'s rule, and `open_latest_release`'s before it: a page
   *  that can only name a link cannot point the browser somewhere of its own. */
  const openLink = (link: 'repository' | 'site') => {
    aboutNote = null;
    void invoke('open_project_link', { link }).catch(e => { aboutNote = String(e); });
  };
  const openNotificationSettings = () => {
    note = null;
    void invoke('open_notification_settings').catch((e) => {
      note = { text: String(e), kind: 'error' };
    });
  };

  let panelEl: HTMLDivElement | undefined = $state();
  let preferredHeight = $state<number | null>(null);
  $effect(() => {
    const panel = panelEl;
    if (!panel) return;
    // Every pane has the final dialog width, even while hidden/inert. Measure
    // natural contents so switching tabs cannot change the dialog's height.
    const measure = () => {
      const heights = Array.from(panel.querySelectorAll<HTMLElement>('.pane-content'), el => el.getBoundingClientRect().height);
      preferredHeight = Math.ceil(Math.max(0, ...heights) + (panel.querySelector('.tabs')?.getBoundingClientRect().height ?? 0) + (panel.querySelector('.version')?.getBoundingClientRect().height ?? 0) + 2);
    };
    const observer = new ResizeObserver(measure);
    panel.querySelectorAll('.pane-content, .tabs, .version').forEach(el => observer.observe(el));
    measure();
    return () => observer.disconnect();
  });

  onMount(() => {
    // The first tab, not the panel and not a close button. `role="dialog"` plus
    // `aria-modal` oblige focus to start inside, and the first tab is both
    // inside and the thing a keyboard user wants next — unlike `ConfirmPanel`,
    // where the safe end of a dialog with a write behind it is the one that
    // changes nothing. Nothing here writes on open.
    //
    // Found rather than bound, exactly as `ConfirmPanel` finds its cancel
    // button: `bind:this` inside an `{#each}` ends up holding the **last**
    // element it rendered, so a bound "first tab" would quietly be
    // Notifications.
    panelEl?.querySelector<HTMLButtonElement>('[role="tab"]')?.focus();
  });

  // Nothing opens over the settings modal, so it is always the topmost layer
  // while it exists. See `escapeCloses` for why this is a `window` listener.
  escapeCloses(() => true, () => onclose());
</script>

<!--
  **Not built on `ConfirmPanel`, and here is what genuinely differs.**

  It shares the parts that are cheap to share and were never the hard bit: a
  scrim, `role="dialog"` + `aria-modal`, Escape on `window`, focus moved inside
  on mount. It does not share the part that makes `ConfirmPanel` what it is —
  `placePopover` against an anchor rect. Every confirmation in this app sits
  *beside the thing it is about*: the block that was dropped, the chip that was
  clicked. Settings is about no particular thing, so there is no rect to sit
  beside, and the only way to reuse that component would be to fabricate an
  anchor that happens to centre it — a lie told to a function whose whole job is
  positioning.

  The other two differences are smaller and point the same way: a confirmation
  is a question with an answer row, and this has no actions at all because every
  control inside applies immediately; and a confirmation is one screen, while
  this is a tab list that has to keep its selection.

  What *is* worth noticing is that five components now write the same
  scrim-plus-Escape-plus-dialog preamble. That is a real duplication and the
  right time to extract it is once this modal has content — extracting against
  an empty shell would be guessing at what the fifth caller needs.
-->
<!-- A sibling of `.modal`, not a wrapper, so a click inside never reaches it.
     Spec §5: the modal does not close on a click inside itself. -->
<button class="scrim" aria-label="Close settings" onclick={onclose}></button>

<div
  class="modal"
  style:height={preferredHeight === null ? '80vh' : `${preferredHeight}px`}
  bind:this={panelEl}
  role="dialog"
  aria-modal="true"
  tabindex="-1"
  aria-label="Settings"
>
  <div class="tabs" role="tablist" aria-label="Settings sections">
    {#each TABS as t (t)}
      <button
        type="button"
        role="tab"
        aria-selected={tab === t}
        class:on={tab === t}
        onclick={() => (tab = t)}
      >{t}</button>
    {/each}
  </div>

  <div class="panes">
  {#each TABS as pane}
  <div class="body" class:inactive={pane !== tab} role="tabpanel" aria-label={pane} aria-hidden={pane !== tab} inert={pane !== tab}>
  <div class="pane-content">
    {#if pane === 'General'}
      <div class="row">
        <label class="lab" for="sync-interval">Sync every</label>
        <div class="inline">
          <input
            id="sync-interval"
            type="number"
            min={floorMinutes}
            step="1"
            bind:value={intervalText}
            oninput={() => (intervalNote = null)}
            onkeydown={(e) => {
              if (e.key === 'Enter') {
                e.preventDefault();
                saveInterval();
              }
            }}
          />
          <span class="unit">minutes</span>
          <button
            type="button"
            aria-label="Save sync interval"
            onclick={saveInterval}
            disabled={!settings}
          >Save</button>
          {#if intervalNote}
            <span
              class="rownote"
              class:err={intervalNote.kind === 'error'}
              data-testid="interval-note"
            >{intervalNote.text}</span>
          {/if}
        </div>
      </div>
      <!-- Said, not enforced silently. A value accepted and then quietly
           changed is worse than one refused. -->
      <p class="hint">
        Not less than {floorMinutes} minute{floorMinutes === 1 ? '' : 's'} — Google's quota is
        finite, and a desktop app has no business polling faster.
      </p>

      <div class="row section-start">
        <span class="lab" aria-hidden="true">Keep history</span>
        <div class="inline">
          <ListPicker compact noDot label="Keep history" choices={HISTORY_SPANS}
            value={settings?.historySpan ?? 24} disabled={!settings}
            onpick={(months) => saveHistorySpan((months ?? 24) as HistorySpan)} />
        </div>
      </div>
      <p class="hint">
        How far back events are fetched. A year ahead is kept either way.
        A longer span downloads more of a calendar when it changes, which
        takes longer on a large one, including after a CalDAV save.
      </p>

      <div class="row section-start">
        <label class="lab" for="default-cal">New events land on</label>
        <div class="inline">
          <span class="caldot" aria-hidden="true" style="background:{defaultCalColor}"></span>
          <select
            id="default-cal"
            disabled={!settings}
            value={settings?.defaultCalendarId ?? ''}
            onchange={(e) => {
              const v = (e.currentTarget as HTMLSelectElement).value;
              saveDefaultCalendar(v === '' ? null : Number(v));
            }}
          >
            <!-- Named, not alluded to: "your primary" is a fact the user
                 has to go look up, and the answer is one find() away. -->
            <option value="">{primaryLabel}</option>
            {#each writableCalendars(calendars) as c (c.id)}
              <option value={c.id} style="color: {c.color_hex ?? 'inherit'}">{c.summary}</option>
            {/each}
          </select>
        </div>
      </div>
      <p class="hint">
        Only calendars OmaCal can write to are offered; if the choice ever
        stops being writable, creates fall back to your primary.
      </p>

      <div class="row">
        <label class="lab" for="default-event-duration">Default meeting duration</label>
        <div class="inline">
          <input
            id="default-event-duration"
            type="number"
            min="1"
            step="1"
            disabled={!settings}
            bind:value={durationText}
            oninput={() => (durationNote = null)}
            onkeydown={(e) => {
              if (e.key === 'Enter') {
                e.preventDefault();
                saveDefaultEventDuration();
              }
            }}
          />
          <span class="unit">minutes</span>
          <button
            type="button"
            aria-label="Save default meeting duration"
            disabled={!settings}
            onclick={saveDefaultEventDuration}
          >Save</button>
          {#if durationNote}
            <span
              class="rownote"
              class:err={durationNote.kind === 'error'}
              data-testid="duration-note"
            >{durationNote.text}</span>
          {/if}
        </div>
      </div>
      <p class="hint">
        Used when a new event has a start time but no end time selected yet.
        Dragging a range still uses the range you chose.
      </p>

      <div class="row">
        <label class="lab" for="location-click">Clicking a location</label>
        <div class="inline">
          <select
            id="location-click"
            disabled={!settings}
            value={locationClickShown}
            onchange={(e) => saveLocationClick((e.currentTarget as HTMLSelectElement).value as LocationClick)}
          >
            {#each locationClickOptions(settings?.desktop ?? 'linux') as [id, label] (id)}
              <option value={id}>{label}</option>
            {/each}
          </select>
        </div>
      </div>
      <p class="hint">
        In an event's details.
        {#if settings?.desktop === 'omarchy'}A map window floats over the calendar, a quarter of the screen,
          on the web map your desktop opens map links with.
        {:else if settings?.desktop === 'macos'}Apple Maps opens at the place.
        {:else}The default map is whatever opens map links on this desktop, or
          OpenStreetMap in your browser when nothing does.{/if}
        Right-click a location to open it on a map or copy it, whichever a click does.
      </p>

      <div class="row section-start">
        <label class="lab" for="date-format">Show dates as</label>
        <div class="inline"><select id="date-format" disabled={!settings} value={settings?.dateFormat ?? 'locale'} onchange={(e) => saveDateFormat(e.currentTarget.value as DateFormat)}>
          {#each DATE_FORMATS as f}<option value={f.value}>{f.label}</option>{/each}
        </select></div>
      </div>
      <p class="hint">Used for displayed dates throughout OmaCal. Native date pickers follow your system’s format.</p>

      <div class="row">
        <label class="lab" for="time-format">Show times as</label>
        <div class="inline">
          <select
            id="time-format"
            disabled={!settings}
            value={settings?.timeFormat ?? '24h'}
            onchange={(e) =>
              saveTimeFormat((e.currentTarget as HTMLSelectElement).value as TimeFormat)}
          >
            <!-- Each option prints an actual time rather than naming the
                 convention, because "24-hour" is a word you have to translate
                 and `13:30` is the thing itself. Half past one on the sample
                 clock deliberately: it is the hour that reads differently in
                 the two formats, where 9am would not. -->
            {#each ['24h', '12h'] as const as f (f)}
              <option value={f}>{formatClock(SAMPLE_MS, f)}</option>
            {/each}
          </select>
        </div>
      </div>
      <p class="hint">
        Applies everywhere OmaCal prints a time, including the hour ruler down
        the side of Day and Week.
      </p>

      <div class="row section-start">
        <label class="lab" for="display-tz">Time zone</label>
        <div class="inline">
          <TimezoneSelect id="display-tz" label="Time zone" zones={timezones} bind:value={tzChoice}
            disabled={!settings || tzRestarting} emptyLabel="System default" />
          <button
            type="button"
            disabled={!tzChanged || tzRestarting}
            onclick={applyTimezone}
          >Apply &amp; restart</button>
          {#if tzRestarting}
            <span class="rownote" data-testid="tz-note">Restarting…</span>
          {/if}
        </div>
      </div>
      <p class="hint">
        Every time OmaCal shows reads in this zone — the grid, reminders, the
        bar widget's feed. Applying restarts OmaCal, which is what makes all
        of them agree.
      </p>

      <div class="row">
        <label class="lab" for="second-tz">Second time zone</label>
        <div class="inline">
          <TimezoneSelect id="second-tz" label="Second time zone" zones={timezones} bind:value={z2Choice}
            disabled={!settings} emptyLabel="Off" />
          <button
            type="button"
            disabled={!z2Changed}
            onclick={applySecondZone}
          >Apply</button>
        </div>
      </div>
      <p class="hint">
        A second clock beside the first — on the Week and Day hour ruler, and
        under the event form's times. Convenience only: events are still
        created and edited in the time zone above. Choose Off to turn it
        off; no restart either way.
      </p>

      <label class="check">
        <input
          type="checkbox"
          checked={settings?.quitOnClose ?? false}
          disabled={!settings}
          onchange={(e) => toggleQuitOnClose(e.currentTarget.checked)}
        />
        Closing the window quits OmaCal
      </label>
      <p class="hint">
        Off by default: closing hides the window and OmaCal keeps running, so
        reminders still arrive and the bar widget stays fed. Turn this on and
        a close ends the app — nothing will fire until you open it again.
      </p>

      <div class="row">
        <label class="lab" for="start-on-login">When you log in</label>
        <div class="inline">
          <select
            id="start-on-login"
            disabled={!settings}
            value={settings?.startOnLogin ?? 'off'}
            onchange={(e) =>
              saveStartOnLogin((e.currentTarget as HTMLSelectElement).value as StartOnLogin)}
          >
            {#each START_ON_LOGIN_OPTIONS as [mode, label] (mode)}
              <option value={mode}>{label}</option>
            {/each}
          </select>
        </div>
      </div>
      <p class="hint">
        Running in the background keeps reminders firing and the bar widget
        fed, without opening a window — open it any time from the widget, the
        tray, or your app launcher. Choosing not to start OmaCal means
        notifications arrive only once you have opened it yourself.
      </p>

    {:else if pane === 'Appearance'}
      <div class="row wide">
        <span class="lab">Theme</span>
        <ThemePicker
          value={settings?.appearance ?? 'auto'}
          options={themeOptions}
          previews={themePreviews}
          disabled={!settings}
          onchange={saveAppearance}
        />
      </div>
      <!-- Only while following the desktop, and never on Omarchy, where what
           the desktop wears is its own theme rather than a light or a dark.
           The app's own picker rather than a <select>: these rows show on
           Linux without Omarchy, where GTK would draw a select's list
           outside the theme. -->
      {#if settings?.appearance === 'auto' && settings.desktop !== 'omarchy'}
        {#each [false, true] as dark (dark)}
          {@const label = dark ? 'In dark mode' : 'In light mode'}
          <div class="row wide">
            <span class="lab" aria-hidden="true">{label}</span>
            <div class="inline">
              <ListPicker noDot wide {label} choices={dark ? autoThemes.dark : autoThemes.light}
                value={themeIndex(dark ? settings.autoDarkTheme : settings.autoLightTheme)}
                onpick={(row) => saveAutoTheme(dark, row)} />
            </div>
          </div>
        {/each}
      {/if}
      <p class="hint">
        {#if settings?.desktop === 'omarchy'}Following the desktop wears your Omarchy theme and follows it as you switch.
        {:else}Following the desktop wears your light or dark theme as the system is set, and switches when that changes.{/if}
        Any other choice replaces the whole palette, including the accent, without a restart.
      </p>

      <!-- Omarchy only (#179): it is Omarchy's font, chosen with `omarchy
           font set`, and nowhere else is there one to follow. Off unless
           turned on, as promised on the issue. -->
      {#if settings?.desktop === 'omarchy'}
        <label class="check">
          <input type="checkbox" checked={settings.useOmarchyFont}
            onchange={(e) => toggleOmarchyFont(e.currentTarget.checked)} />
          Use the Omarchy font
        </label>
        <p class="hint">
          Draws OmaCal in the font you chose for Omarchy. Omarchy's fonts are
          monospace, which is wider, so titles in narrow event blocks cut off
          sooner.
        </p>
      {/if}

      <!-- Only where there is a choice: on macOS the backend reports none,
           because the overlay title bar *is* the frame. While settings are
           still loading the row shows disabled like its neighbours. -->
      {#if settings?.windowFrame !== null}
        <div class="row">
          <label class="lab" for="window-frame">Window frame</label>
          <div class="inline">
            <select
              id="window-frame"
              disabled={!settings}
              value={settings?.windowFrame ?? 'auto'}
              onchange={(e) =>
                saveWindowFrame((e.currentTarget as HTMLSelectElement).value as WindowFrame)}
            >
              {#each WINDOW_FRAME_OPTIONS as [id, label] (id)}
                <option value={id}>{label}</option>
              {/each}
            </select>
          </div>
        </div>
        <p class="hint">
          Hyprland tiles OmaCal and closes or moves it from the keyboard, so a
          title bar there only repeats the compositor and costs a bar's height
          of calendar. Following the desktop hides the frame there and shows
          it on any other desktop, where the frame is what you grab. Takes
          effect at once.
        </p>
      {/if}

      <div class="row">
        <label class="lab" for="default-view">Open OmaCal on</label>
        <div class="inline">
          <select
            id="default-view"
            disabled={!settings}
            value={settings?.defaultViewFollowsLast ? 'last' : (settings?.defaultView ?? 'week')}
            onchange={(e) =>
              saveDefaultView((e.currentTarget as HTMLSelectElement).value as DefaultViewChoice)}
          >
            {#each DEFAULT_VIEW_OPTIONS as [id, label] (id)}
              <option value={id}>{label}</option>
            {/each}
          </select>
        </div>
      </div>
      <p class="hint">
        Which of the five views OmaCal opens next time. Last view reopens
        wherever you left off instead of a fixed one.
      </p>

      <div class="row">
        <label class="lab" for="week-view">Week view</label>
        <div class="inline">
          <select
            id="week-view"
            disabled={!settings}
            value={weekViewChoice}
            onchange={(e) => saveWeekView((e.currentTarget as HTMLSelectElement).value)}
          >
            {#each WEEK_VIEWS as w (w.id)}
              <option value={w.id}>{w.label}</option>
            {/each}
          </select>
        </div>
      </div>
      {#if settings?.weekStartsToday}
        <p class="hint">
          Today is the first column, and the view rolls forward with it. Month,
          Year and Big Year keep their rows aligned to {DAY_LABEL[settings.weekStart]}
          — pick a whole week above to change that.
        </p>
      {:else}
        <p class="hint">
          Week, Month, Year and Big Year all start their rows on this day.
        </p>
      {/if}

      <label class="check">
        <input type="checkbox" checked={settings?.showWeekNumbers ?? false} disabled={!settings}
          onchange={(e) => changeShowWeekNumbers(e.currentTarget.checked)} />
        Show week numbers
      </label>

      <label class="check">
        <input type="checkbox" checked={settings?.hideWeekends ?? false} disabled={!settings}
          onchange={(e) => changeHideWeekends(e.currentTarget.checked)} />
        Hide weekends
      </label>
      <p class="hint">
        Saturday and Sunday drop out of Week and Day view entirely. Month,
        Year and Big Year still show them.
      </p>

      <!-- The canvas can only fade where the window can be seen through, and
           macOS's cannot (AppSettings.transparentWindow); a slider that moved
           nothing would read as broken, so there is no slider there. -->
      <section class="appearance-section" aria-labelledby="interface-scale-heading">
        <h2 id="interface-scale-heading">Interface scale</h2>
        <div class="range-row">
          <label for="interface-scale">Size</label>
          <input
            id="interface-scale"
            aria-label="Interface scale"
            type="range"
            min="75"
            max="200"
            step="5"
            value={scalePreview ?? settings?.interfaceScalePercent ?? 100}
            disabled={!settings}
            oninput={(e) => (scalePreview = e.currentTarget.valueAsNumber)}
            onchange={(e) => void saveInterfaceScale(e.currentTarget.valueAsNumber)}
          />
          <output for="interface-scale">{scalePreview ?? settings?.interfaceScalePercent ?? 100}%</output>
        </div>
        <p class="hint">
          Text, controls and the calendar together, applied when you let go.
          Useful where the screen's own scaling doesn't reach OmaCal, as when
          it runs on Windows under WSL.
          {#if (settings?.interfaceScalePercent ?? 100) !== 100}
            <button type="button" class="scale-reset" onclick={() => void saveInterfaceScale(100)}>Back to 100%</button>
          {/if}
        </p>
      </section>

      <section class="appearance-section" aria-labelledby="visible-hours-heading">
        <h2 id="visible-hours-heading">Visible hours</h2>
        <div class="visible-hours-controls">
          <label>Start time <select aria-label="Visible hours start time" value={settings?.visibleStartHour ?? 0} disabled={!settings} onchange={(e) => changeVisibleHours(Number(e.currentTarget.value), settings?.visibleEndHour ?? 24)}>
            {#each Array.from({ length: 24 }, (_, h) => h) as h}<option value={h} disabled={h >= (settings?.visibleEndHour ?? 24)}>{formatClock(new Date(2020, 0, 1, h).getTime(), settings?.timeFormat ?? '24h')}</option>{/each}
          </select></label>
          <label>End time <select aria-label="Visible hours end time" value={settings?.visibleEndHour ?? 24} disabled={!settings} onchange={(e) => changeVisibleHours(settings?.visibleStartHour ?? 0, Number(e.currentTarget.value))}>
            {#each Array.from({ length: 24 }, (_, h) => h + 1) as h}<option value={h} disabled={h <= (settings?.visibleStartHour ?? 0)}>{h === 24 ? 'Midnight (end of day)' : formatClock(new Date(2020, 0, 1, h).getTime(), settings?.timeFormat ?? '24h')}</option>{/each}
          </select></label>
        </div>
        <label class="check">
          <input type="checkbox" checked={settings?.visibleHoursFit ?? false} disabled={!settings}
            onchange={(e) => changeVisibleHoursFit(e.currentTarget.checked)} />
          Fit these hours to the window
        </label>
        {#if settings?.visibleHoursFit}
          <p class="hint">Day and Week size these hours to fill the window, and the rest of the day is a scroll away. Zooming works as usual until the window is closed, and {MOD_LABEL === '⌘' ? '⌘0' : 'Ctrl+0'} fits them again. The menu-bar day view shows these hours only.</p>
        {:else}
          <p class="hint">Hours shown in Day, Week, and the menu-bar day view. Events outside this range remain in the agenda and search.</p>
        {/if}
      </section>
      {#if settings?.transparentWindow ?? true}
      <section class="appearance-section" aria-labelledby="background-style-heading">
        <h2 id="background-style-heading">Calendar background</h2>
        <div class="range-row">
          <label for="background-transparency">Active window</label>
          <input
            id="background-transparency"
            aria-label="Active background transparency"
            type="range"
            min="0"
            max="50"
            step="0.1"
            value={settings?.backgroundTransparency ?? 0}
            disabled={!settings}
            oninput={(e) => previewAppearance({
              backgroundTransparency: e.currentTarget.valueAsNumber,
            })}
            onchange={() => { void saveAppearancePreferences(); }}
          />
          <output for="background-transparency">
            {settings?.backgroundTransparency ?? 0}%
          </output>
        </div>
        <div class="range-row">
          <label for="inactive-background-transparency">Inactive window</label>
          <input
            id="inactive-background-transparency"
            aria-label="Inactive background transparency"
            type="range"
            min="0"
            max="50"
            step="0.1"
            value={settings?.inactiveBackgroundTransparency ?? 0}
            disabled={!settings}
            oninput={(e) => previewAppearance({
              inactiveBackgroundTransparency: e.currentTarget.valueAsNumber,
            })}
            onchange={() => { void saveAppearancePreferences(); }}
          />
          <output for="inactive-background-transparency">
            {settings?.inactiveBackgroundTransparency ?? 0}%
          </output>
        </div>
        <p class="hint">
          0% is opaque; 50% is as clear as the canvas goes, in 0.1% steps.
          Inactive applies when another window has focus.
          {#if settings?.desktop === 'omarchy'}Omarchy blends every window a little on its own, so OmaCal starts at 4% to match, and the compositor's share stays on top.{/if}
        </p>
      </section>
      {/if}

      <section class="appearance-section" aria-labelledby="event-style-heading">
        <h2 id="event-style-heading">Event styling</h2>
        <label class="check">
          <input type="checkbox" checked={settings?.combineIdenticalEvents ?? false} disabled={!settings}
            onchange={(e) => changeCombineIdenticalEvents(e.currentTarget.checked)} />
          Combine identical events
        </label>
        <p class="hint">Show matching events once, with a bottom color segment for each calendar. Hover to choose a copy, or select it in the event details.</p>
        <label class="check">
          <input type="checkbox" checked={settings?.showDeclinedEvents ?? false} disabled={!settings}
            onchange={(e) => changeShowDeclinedEvents(e.currentTarget.checked)} />
          Show meetings I've declined
        </label>
        <p class="hint">Struck through, rather than hidden. Removing somebody else's meeting from your calendar declines it, so with this off it disappears.</p>
        <!-- Under declined meetings because it is the other way an event
             leaves the views, and the one a declined meeting is confused
             with: hiding answers nobody, so the switch above never brings a
             hidden event back. This list is the only way back. -->
        <div class="hidden-events" data-testid="hidden-events">
          <span class="hidden-heading" id="hidden-events-heading">Hidden events</span>
          {#if hidden && hidden.length > 0}
            <ul aria-labelledby="hidden-events-heading">
              {#each hidden as h (`${h.calendar_id}:${h.gid}`)}
                <li>
                  <span class="hidden-text">
                    <span class="hidden-title">{h.title ?? '(no title)'}</span>
                    <span class="hidden-meta">{hiddenWhen(h, settings?.timeFormat ?? '24h')} · {h.calendar}{h.organizer_email ? ` · ${h.organizer_email}` : ''}</span>
                  </span>
                  <button type="button" aria-label={`Show “${h.title ?? '(no title)'}” again`} onclick={() => showAgain(h)}>Show again</button>
                </li>
              {/each}
            </ul>
          {/if}
          <p class="hint">
            {#if hidden && hidden.length > 0}Shown nowhere in OmaCal: not the views, reminders, search or the invitation tray. Nobody was told.
            {:else}None.{/if}
            Hide an invitation from its details to take it off OmaCal without replying.
          </p>
        </div>
        <!-- Offered only where the window can be seen through, like the
             canvas slider above (2026-09-12, reported from macOS as "not
             doing anything"). The fade goes toward `transparent`, and on
             the Day and Week grid the fill it fades is a 7% tint of the
             calendar colour over `--bg` — with an opaque `--bg` behind it,
             the slider's whole range turns 7% into 5.25%, which nobody can
             see. Only Big Year's full-colour fills ever showed it there,
             and a control that visibly does nothing on the surfaces people
             live in is worse than its absence. Corner shape stays: it is
             not about transparency. -->
        {#if settings?.transparentWindow ?? true}
        <div class="range-row">
          <label for="event-transparency">Transparency</label>
          <input
            id="event-transparency"
            aria-label="Event transparency"
            type="range"
            min="0"
            max="25"
            step="0.1"
            value={settings?.eventTransparency ?? 0}
            disabled={!settings}
            oninput={(e) => previewAppearance({
              eventTransparency: e.currentTarget.valueAsNumber,
            })}
            onchange={() => { void saveAppearancePreferences(); }}
          />
          <output for="event-transparency">
            {settings?.eventTransparency ?? 0}%
          </output>
        </div>
        <p class="hint">
          Only event fills fade; titles, colour spines, outlines and controls
          remain visible.
        </p>
        {/if}

        <fieldset class="shape" disabled={!settings}>
          <legend>Corner shape</legend>
          <label class:chosen={settings?.eventCornerStyle === 'rounded'}>
            <input
              type="radio"
              name="event-corner-style"
              value="rounded"
              checked={(settings?.eventCornerStyle ?? 'rounded') === 'rounded'}
              onchange={() => chooseEventCorners('rounded')}
            />
            <span class="event-sample rounded" aria-hidden="true"></span>
            Rounded
          </label>
          <label class:chosen={settings?.eventCornerStyle === 'square'}>
            <input
              type="radio"
              name="event-corner-style"
              value="square"
              checked={settings?.eventCornerStyle === 'square'}
              onchange={() => chooseEventCorners('square')}
            />
            <span class="event-sample square" aria-hidden="true"></span>
            Square
          </label>
        </fieldset>
      </section>

      <label class="check section-start">
        <input
          type="checkbox"
          checked={settings?.weatherEnabled ?? true}
          disabled={!settings}
          onchange={(e) => toggleWeather(e.currentTarget.checked)}
        />
        Weather in the day headers
      </label>
      <p class="hint">
        A small forecast icon and the day's high, from Open-Meteo.
        {#if settings?.desktop === 'omarchy'}The location is the city set below, else your Omarchy weather widget's setting, else your IP address.
        {:else}The location is the city set below, else your IP address.{/if}
        Turning this off stops forecast requests.
      </p>

      <label class="check section-start">
        <input
          type="checkbox"
          checked={settings?.photonPlaces ?? false}
          disabled={!settings}
          onchange={(e) => togglePhotonPlaces(e.currentTarget.checked)}
        />
        Suggest places from OpenStreetMap (Photon)
      </label>
      <p class="hint">
        Sends what you type to photon.komoot.io. Recent locations stay on
        this machine either way. Photon's public server asks for light
        personal use.
      </p>

      {#if settings?.weatherEnabled}
        <div class="row">
          <label class="lab" for="temperature-unit">Show temperature as</label>
          <div class="inline">
            <select
              id="temperature-unit"
              disabled={!settings}
              value={settings?.temperatureUnit ?? 'celsius'}
              onchange={(e) =>
                saveTemperatureUnit(
                  (e.currentTarget as HTMLSelectElement).value as TemperatureUnit,
                )}
            >
              <!-- Each option prints a temperature rather than naming the
                   scale, `time-format`'s reason: "Celsius" is a word you have
                   to translate and `22°C` is the thing itself. -->
              <option value="celsius">22°C</option>
              <option value="fahrenheit">72°F</option>
            </select>
          </div>
        </div>
        <p class="hint">
          The day headers stay a bare number, same as always — this only
          decides which scale it's read in.
        </p>

        <!-- #117, and the country-only guess that made it pressing: an IP
             that names no city puts the forecast at the country's middle. -->
        <div class="row">
          <label class="lab" for="weather-location">Weather location</label>
          <div class="inline">
            <input id="weather-location" type="text" autocomplete="off" spellcheck="false"
                   placeholder="From your connection"
                   disabled={!settings || weatherPlaceBusy}
                   value={weatherPlace ?? settings?.weatherLocation ?? ''}
                   oninput={(e) => { weatherPlace = e.currentTarget.value; weatherPlaceNote = null; }}
                   onkeydown={(e) => { if (e.key === 'Enter') { e.preventDefault(); void saveWeatherPlace(weatherPlace ?? settings?.weatherLocation ?? ''); } }} />
            <button type="button" disabled={!settings || weatherPlaceBusy || (weatherPlace ?? '').trim() === ''}
                    onclick={() => void saveWeatherPlace(weatherPlace)}>Set</button>
            {#if settings?.weatherLocation}
              <button type="button" disabled={weatherPlaceBusy}
                      onclick={() => void saveWeatherPlace(null)}>Use my connection</button>
            {/if}
          </div>
          {#if weatherPlaceNote}
            <span class="rownote" class:err={weatherPlaceNote.kind === 'error'}
                  data-testid="weather-location-note">{weatherPlaceNote.text}</span>
          {/if}
        </div>
        <p class="hint">
          A city name, looked up once with Open-Meteo. Leave it empty to use
          your {settings?.desktop === 'omarchy' ? "Omarchy widget's setting or your " : ''}connection's location.
        </p>
      {/if}

    {:else if pane === 'Menu bar'}
      <label class="check section-start">
        <input
          type="checkbox"
          checked={settings?.trayIcon ?? true}
          disabled={!settings}
          onchange={(e) => toggleTrayIcon(e.currentTarget.checked)}
        />
        Show the tray icon
      </label>
      <!-- What the switch takes with it differs by desktop, and the hint says
           which — because on macOS the icon *is* the agenda's only door,
           while on Omarchy the bar widget is a separate thing that stays
           (v3.3.0–v3.5.0 hid it too, which the widget's README calls a
           mistake). A single sentence for all three would be wrong on two
           of them. -->
      <p class="hint" data-testid="tray-icon-hint">
        {#if settings?.desktop === 'macos'}
          On macOS this is the menu-bar item itself: the agenda popup, the
          meeting label and the Join button all go with it. The app window
          and its shortcuts stay.
        {:else if settings?.desktop === 'omarchy'}
          The bar widget is separate and stays — the tray icon is the
          redundant one once the widget is there. Add or remove the widget
          itself in the bar's own settings.
        {:else}
          The tray provides Quit and Sync. Keep another way to access these
          actions available when hiding it.
        {/if}
      </p>

      <div class="inline">
        <label class="check">
          <input
            type="checkbox"
            checked={settings?.showDate ?? false}
            disabled={!settings}
            onchange={(e) => toggleShowDate(e.currentTarget.checked)}
          />
          Show today's date
        </label>
        {#if dateNote}
          <span class="rownote" class:err={dateNote.kind === 'error'} data-testid="show-date-note">{dateNote.text}</span>
        {/if}
      </div>
      <p class="hint">Show the date beside the menu-bar icon. Existing day-only displays use Custom (%-d).</p>
      {#if settings?.showDate}
      <div class="row">
        <label class="lab" for="menubar-date-format">Menu-bar date format</label>
        <select id="menubar-date-format" disabled={!settings} value={settings?.menubarDateFormat ?? 'general'}
          onchange={e => saveMenuDate(e.currentTarget.value as AppSettings['menubarDateFormat'])}>
          <option value="general">Follow General date format</option>
          {#each DATE_FORMATS as f}<option value={f.value}>{f.label}</option>{/each}
          <option value="custom">Custom</option>
        </select>
      </div>
      {#if settings?.menubarDateFormat === 'custom'}
        <div class="row">
          <label class="lab" for="menubar-date-custom">Custom date format</label>
          <div class="inline">
            <input id="menubar-date-custom" type="text" maxlength="128" bind:value={menuDateCustom} />
            <button type="button" onclick={() => saveMenuDate('custom', menuDateCustom)}>Save</button>
          </div>
        </div>
        <p class="hint">%-d → 7 · %d → 07 · %b %-d → Sep 7.
          <a href="https://docs.rs/jiff/latest/jiff/fmt/strtime/index.html#conversion-specifications"
            onclick={e => { e.preventDefault(); void invoke('open_date_format_guide').catch(e => { menuDateNote = String(e); }); }}>Formatting guide</a>
        </p>
      {/if}
      {#if menuDateNote}<p class="note err" role="alert">{menuDateNote}</p>{/if}
      {/if}
      <section class="appearance-section" aria-labelledby="menubar-heading">
        <h2 id="menubar-heading">Menu bar calendar</h2>
        <div class="inline">
          <label class="check"><input type="checkbox" disabled={!settings || menubarBusy}
            checked={settings?.menubarLabel ?? true}
            onchange={(e) => saveMenubar(undefined, e.currentTarget.checked, undefined, 'label')} />
            Show meeting title and countdown</label>
          {#if labelNote}
            <span class="rownote" class:err={labelNote.kind === 'error'}
                  data-testid="menubar-label-note">{labelNote.text}</span>
          {/if}
        </div>
        <!-- #167: a quiet week read "in 212h 23m". The spans are the ones the
             backend accepts; the feed carries two weeks, so nothing reaches
             further. -->
        <span class="lab" aria-hidden="true">Show the next meeting within</span>
        <div class="inline">
          <ListPicker noDot label="Show the next meeting within" choices={LABEL_HORIZONS}
            value={settings?.menubarLabelHours ?? 24}
            disabled={!settings || menubarBusy || !(settings?.menubarLabel ?? true)}
            onpick={(hours) => saveMenubar(undefined, undefined, undefined, 'horizon', hours ?? 24)} />
          {#if horizonNote}
            <span class="rownote" class:err={horizonNote.kind === 'error'}
                  data-testid="menubar-horizon-note">{horizonNote.text}</span>
          {/if}
        </div>
        <p class="hint">A meeting you are in, or can already join, shows either way.</p>
        <label class="lab" for="meeting-format">Meeting label format</label>
        <!-- Back to the saved format, a refusal is about text no longer here. -->
        <input id="meeting-format" class="format-template" type="text" maxlength="256"
               bind:value={meetingFormat} disabled={!settings || menubarBusy}
               oninput={(e) => {
                 if (formatNote?.kind === 'error'
                     && e.currentTarget.value === (settings?.menubarLabelFormat ?? DEFAULT_MEETING_FORMAT)) formatNote = null;
               }} />
        <div class="inline">
          <!-- Disabled when there is nothing to save, which is the button
               saying so. Reset likewise: at the default it would write the
               value already stored. -->
          <button type="button" disabled={!settings || menubarBusy || !formatDirty}
                  onclick={() => saveMeetingFormat()}>Save format</button>
          <button type="button" disabled={!settings || menubarBusy
                    || (meetingFormat === DEFAULT_MEETING_FORMAT
                        && settings?.menubarLabelFormat === DEFAULT_MEETING_FORMAT)}
                  onclick={() => saveMeetingFormat(DEFAULT_MEETING_FORMAT)}>Reset format</button>
          <!-- A refusal has its own line below, so this note never repeats one. -->
          {#if formatDirty}
            <span class="rownote unsaved" data-testid="menubar-format-dirty">Unsaved</span>
          {:else if formatNote && formatNote.kind !== 'error'}
            <span class="rownote" data-testid="menubar-format-note">{formatNote.text}</span>
          {/if}
        </div>
        <p class="hint">Reorder or omit placeholders: {'{title}'}, {'{time}'}, {'{end_time}'}, {'{countdown}'}, {'{calendar}'}. Add your own separators.</p>
        <p class="hint">Preview: {meetingLabel(meetingFormat, {
          title: 'Design sync', time: formatClock(SAMPLE_MS, settings?.timeFormat ?? '24h'),
          end_time: formatClock(SAMPLE_MS + 30 * 60000, settings?.timeFormat ?? '24h'), countdown: 'in 5m', calendar: 'Work'
        })}</p>
        {#if formatNote?.kind === 'error'}<p class="note err" role="alert">{formatNote.text}</p>{/if}
        <label class="lab" for="menubar-view">Popup view</label>
        <div class="inline">
          <select id="menubar-view" disabled={!settings || menubarBusy} value={settings?.menubarDayView ? 'day' : 'agenda'}
            onchange={(e) => saveMenubar(e.currentTarget.value === 'day', undefined, undefined, 'view')}>
            <option value="agenda">Agenda list</option><option value="day">Full day view</option>
          </select>
          {#if viewNote}
            <span class="rownote" class:err={viewNote.kind === 'error'}
                  data-testid="menubar-view-note">{viewNote.text}</span>
          {/if}
        </div>
        <label class="lab" for="menubar-join">Show Join before a meeting</label>
        <div class="inline">
          <select id="menubar-join" disabled={!settings || menubarBusy} value={settings?.menubarJoinMinutes ?? 5}
            onchange={(e) => saveMenubar(undefined, undefined, Number(e.currentTarget.value), 'join')}>
            {#each [0, 1, 5, 10, 15, 30, 60] as minutes}
              <option value={minutes}>{minutes === 0 ? 'At start time' : `${minutes} minutes before`}</option>
            {/each}
          </select>
          {#if joinNote}
            <span class="rownote" class:err={joinNote.kind === 'error'}
                  data-testid="menubar-join-note">{joinNote.text}</span>
          {/if}
        </div>
        <p class="hint">Join stays available while the meeting is running. These preferences apply to the {settings?.desktop === 'macos' ? 'macOS menu bar' : settings?.desktop === 'omarchy' ? 'Omarchy widget' : 'menu bar'}.</p>
      </section>

      <!-- What the agenda popup shows. Today is not a choice — it is the
           reason the popup exists and is never cut. These are the three
           things worth deciding around it, and the defaults are a glance:
           finished events folded to one line, tomorrow on, nothing further.
           The whole-week list the popups showed from v3.3.0 was the Week
           view's day count leaking through, not anybody's choice. -->
      <section class="appearance-section" aria-labelledby="agenda-popup-heading">
        <h2 id="agenda-popup-heading">Agenda popup</h2>
        <p class="hint">Today is always shown in full. When today is over, the next day with anything takes its place.</p>
        <div class="inline">
          <label class="lab" for="menubar-earlier">Earlier today</label>
          <select id="menubar-earlier" disabled={!settings || menubarBusy} value={settings?.menubarEarlier ?? 'folded'}
            onchange={(e) => saveSections({ earlier: e.currentTarget.value as 'folded' | 'off' }, 'earlier')}>
            <option value="folded">Folded into one line</option>
            <option value="off">Hidden</option>
          </select>
          {#if sectionsNote && sectionsWhere === 'earlier'}<span class="rownote" class:err={sectionsNote.kind === 'error'} data-testid="menubar-sections-note">{sectionsNote.text}</span>{/if}
        </div>
        <div class="inline">
          <label class="check"><input type="checkbox" disabled={!settings || menubarBusy}
            checked={settings?.menubarTomorrow ?? true}
            onchange={(e) => saveSections({ tomorrow: e.currentTarget.checked }, 'tomorrow')} />
            Tomorrow</label>
          {#if sectionsNote && sectionsWhere === 'tomorrow'}<span class="rownote" class:err={sectionsNote.kind === 'error'} data-testid="menubar-sections-note">{sectionsNote.text}</span>{/if}
        </div>
        <div class="inline">
          <label class="lab" for="menubar-days-ahead">Further days</label>
          <select id="menubar-days-ahead" disabled={!settings || menubarBusy} value={settings?.menubarDaysAhead ?? 0}
            onchange={(e) => saveSections({ daysAhead: Number(e.currentTarget.value) }, 'days')}>
            {#each [0, 1, 2, 3, 4, 5, 6] as n}
              <option value={n}>{n === 0 ? 'None' : n === 1 ? '1 day' : `${n} days`}</option>
            {/each}
          </select>
          {#if sectionsNote && sectionsWhere === 'days'}<span class="rownote" class:err={sectionsNote.kind === 'error'} data-testid="menubar-sections-note">{sectionsNote.text}</span>{/if}
        </div>
        <p class="hint">Days after today show up to six events, then "+N more" opens OmaCal on that day.</p>
      </section>
      <!-- #216: blocks kept on the calendar so nobody books the hour, which
           should not be named as the next meeting or remind anybody. One
           switch for the label and the popups together: a label and a popup
           that disagreed would be harder to explain than they are worth. -->
      <section class="appearance-section" aria-labelledby="quiet-heading">
        <h2 id="quiet-heading">Quiet events</h2>
        <p class="hint">Events with these titles stay on your calendar and in search; the menu bar and reminders leave them out. One title per line. Capitals, accents and surrounding spaces don't matter.</p>
        <label class="lab" for="quiet-titles">Titles</label>
        <!-- Back to the saved list, a refusal is about text no longer here. -->
        <textarea id="quiet-titles" class="format-template" rows="3" spellcheck="false"
                  placeholder="Unavailable" bind:value={quietText} disabled={!settings || menubarBusy}
                  oninput={(e) => {
                    const typed = e.currentTarget.value.split('\n').map((t) => t.trim()).filter((t) => t.length > 0);
                    if (quietNote?.kind === 'error' && quietWhere === 'titles'
                        && typed.join('\n') === (settings?.quietTitles ?? []).join('\n')) quietNote = null;
                  }}></textarea>
        <div class="inline">
          <button type="button" disabled={!settings || menubarBusy || !quietDirty}
                  onclick={() => saveQuiet({ titles: quietList }, 'titles')}>Save titles</button>
          {#if quietDirty}
            <span class="rownote unsaved" data-testid="quiet-dirty">Unsaved</span>
          {:else if quietNote && quietWhere === 'titles' && quietNote.kind !== 'error'}
            <span class="rownote" data-testid="quiet-note">{quietNote.text}</span>
          {/if}
        </div>
        <!-- A refused list leaves the box as typed, and so still Unsaved: the
             reason gets its own line, as the label format's does, and the
             note beside Save titles never repeats it. -->
        {#if quietNote?.kind === 'error' && quietWhere === 'titles'}<p class="note err" role="alert">{quietNote.text}</p>{/if}
        <div class="inline">
          <label class="lab" for="quiet-match">Match</label>
          <select id="quiet-match" disabled={!settings || menubarBusy} value={settings?.quietMatch ?? 'exact'}
            onchange={(e) => saveQuiet({ match: e.currentTarget.value as 'exact' | 'contains' }, 'match')}>
            <option value="exact">Exact title</option>
            <option value="contains">Title contains</option>
          </select>
          {#if quietNote && quietWhere === 'match'}<span class="rownote" class:err={quietNote.kind === 'error'} data-testid="quiet-note">{quietNote.text}</span>{/if}
        </div>
        <div class="inline">
          <label class="check"><input type="checkbox" disabled={!settings || menubarBusy}
            checked={settings?.quietMenubar ?? true}
            onchange={(e) => saveQuiet({ menubar: e.currentTarget.checked }, 'menubar')} />
            Hide from the menu bar</label>
          {#if quietNote && quietWhere === 'menubar'}<span class="rownote" class:err={quietNote.kind === 'error'} data-testid="quiet-note">{quietNote.text}</span>{/if}
        </div>
        <div class="inline">
          <label class="check"><input type="checkbox" disabled={!settings || menubarBusy}
            checked={settings?.quietReminders ?? true}
            onchange={(e) => saveQuiet({ reminders: e.currentTarget.checked }, 'reminders')} />
            Hide from reminders</label>
          {#if quietNote && quietWhere === 'reminders'}<span class="rownote" class:err={quietNote.kind === 'error'} data-testid="quiet-note">{quietNote.text}</span>{/if}
        </div>
        <p class="hint">The menu bar means its label and its popup.</p>
      </section>
    {:else if pane === 'Calendars'}
      <!-- **The same rows the header's popover shows, from the same
           component.** Extracted rather than reimplemented, which is what
           makes "rehomed, not rewritten" checkable: `CalendarPopover`'s own
           specs pass unchanged, because what they assert is `CalendarList`
           now.

           Per-calendar colour lands here next, on the row — which is why the
           row is a component with its own file rather than markup written out
           twice in two hosts. -->
      {#if calendars.length > 0}
        <div class="cals"><CalendarList {calendars} spacious onchange={oncalendarchange} /></div>
      {:else}
        <p class="soon">No calendars yet. Connect an account first.</p>
      {/if}

    {:else if pane === 'Accounts'}
      <ul class="accounts">
        {#each accountRows ?? accounts.map((email, i): Account => ({ id: -1 - i, email, provider: 'google' })) as row (row.id)}
          <li class="account-row">
            <span class="acct-email">{row.email}</span>
            <span class="acct-prov">{row.provider === 'caldav' ? 'CalDAV' : row.provider === 'webcal' ? 'WebCal' : 'Google'}</span>
            {#if row.id >= 0}
              {#if confirmingSignOut === row.id}
                <button
                  type="button"
                  class="danger"
                  disabled={signingOut}
                  onclick={() => doSignOut(row)}
                >{signingOut ? 'Signing out…' : 'Really sign out'}</button>
                <button type="button" disabled={signingOut} onclick={() => (confirmingSignOut = null)}>
                  Keep
                </button>
              {:else}
                {#if row.provider === 'caldav'}
                  <button type="button" class:primary={row.needsReconnect}
                          aria-label="Reconnect {row.email}"
                          onclick={() => openReconnect(row)}
                          disabled={busy || caldavBusy || webcalBusy}>Reconnect…</button>
                {/if}
                <button type="button" onclick={() => (confirmingSignOut = row.id)}>Sign out…</button>
              {/if}
            {/if}
          </li>
        {/each}
      </ul>
      {#if (accountRows ?? accounts).length === 0}
        <p class="soon">No account is connected.</p>
      {/if}
      <div class="provider-row">
        <button type="button" onclick={onSignIn} disabled={busy}>Add Google account</button>
        <button type="button" onclick={() => openCaldavForm('icloud')} disabled={busy || caldavBusy || webcalBusy}>Add iCloud account</button>
        <button type="button" onclick={() => openCaldavForm('caldav')} disabled={busy || caldavBusy || webcalBusy}>Add CalDAV account</button>
        <button type="button" onclick={openWebcalForm} disabled={busy || caldavBusy || webcalBusy}>Add WebCal account</button>
        {#if signingIn}
          <button type="button" onclick={onCancelSignIn}>Cancel sign-in</button>
        {/if}
      </div>
      {#if signingIn}<p class="hint" role="status">Waiting for Google sign-in in your browser.</p>{/if}
      <p class="hint">
        Signing out removes the account's local data (its calendars, events
        and tasks re-sync if you connect again). For Google, the app's access
        is revoked too; for iCloud and CalDAV, the password stays valid until
        you revoke it at your provider. Removing a subscription only deletes
        its local copy — the feed itself is untouched.
      </p>

      <!-- CalDAV: the auth story with no OAuth in it. One form serves both —
           "iCloud" only fixes the server address and words the fields. -->
      <div class="caldav" class:empty={caldavForm === null} role="group" aria-label="Connect a CalDAV account">
        {#if caldavForm !== null}
          <form
            class="caldav-form"
            onsubmit={(e) => {
              e.preventDefault();
              void submitCaldav();
            }}
          >
            {#if caldavForm === 'caldav'}
              <input
                type="url"
                placeholder="https://dav.example.com/"
                aria-label="Server address"
                bind:value={caldavUrl}
                disabled={caldavBusy}
              />
            {/if}
            <!-- `text`, not `email`, for a plain CalDAV server: the backend
                 asks for "an email (or account name)" and a self-hosted
                 Radicale account is normally a bare username, which the
                 browser's own email validation would refuse to submit
                 (issue #28). An Apple ID is always an address, so iCloud
                 keeps the check. -->
            {#if reconnecting !== null}
              <p class="hint">Enter the password again for {reconnecting}.</p>
            {/if}
            <!-- Read-only when reconnecting: the address is which account this
                 is, and changing it would connect another one instead. -->
            <input
              type={caldavForm === 'icloud' ? 'email' : 'text'}
              placeholder={caldavForm === 'icloud' ? 'Apple ID' : 'Email or account name'}
              aria-label={caldavForm === 'icloud' ? 'Apple ID' : 'Email or account name'}
              bind:value={caldavEmail}
              readonly={reconnecting !== null}
              disabled={caldavBusy}
            />
            {#if caldavForm === 'caldav'}
              <input
                type="text"
                placeholder="Username (when it differs from the email)"
                aria-label="Username"
                bind:value={caldavUser}
                disabled={caldavBusy}
              />
            {/if}
            <input
              type="password"
              placeholder={caldavForm === 'icloud' ? 'App-specific password' : 'Password'}
              aria-label="Password"
              bind:value={caldavPassword}
              bind:this={caldavPasswordField}
              disabled={caldavBusy}
            />
            {#if caldavForm === 'icloud'}
              <p class="hint">
                Not your Apple ID password: create an app-specific password at
                appleid.apple.com → Sign-In and Security.
              </p>
            {/if}
            <!-- Said before the attempt rather than after it: the same rule
                 the transport enforces, at the moment the address is typed. -->
            {#if caldavForm === 'caldav' && /^\s*http:\/\//i.test(caldavUrl)}
              <p class="hint">
                Plain http is accepted only for a server on this machine or
                your own network — the password travels unencrypted, so a
                server reachable from the internet needs https.
              </p>
            {/if}
            <!-- Also before the attempt: there is one account per email, so
                 this is the last moment the first server's calendars are
                 still here. -->
            {#if replaces !== null}
              <p class="hint" data-testid="caldav-replaces">
                {caldavEmail.trim()} is connected to {replaces} now. This
                replaces it: calendars that are only there leave OmaCal.
                Nothing is deleted on that server.
                {#if reconnecting === null && caldavForm === 'caldav'}
                  To keep both, use another account name here.
                {/if}
              </p>
            {/if}
            <div class="provider-row">
              <button type="submit" disabled={caldavBusy}>
                {caldavBusy ? 'Connecting…' : reconnecting !== null ? 'Reconnect' : 'Connect'}
              </button>
              <button type="button" onclick={() => { caldavForm = null; reconnecting = null; }} disabled={caldavBusy}>
                Cancel
              </button>
            </div>
          </form>
        {/if}
      </div>

      <!-- Read-only WebCal subscription: a public feed URL, no credentials.
           Read-only by construction — the calendar lands as `reader`, so
           every write path refuses it the way subscribed holiday calendars
           are refused. -->
      <div class="caldav" class:empty={!webcalForm} role="group" aria-label="Subscribe to a calendar URL">
        {#if webcalForm}
          <form
            class="caldav-form"
            onsubmit={(e) => {
              e.preventDefault();
              void submitWebcal();
            }}
          >
            <input
              type="text"
              placeholder="webcal://example.com/calendar.ics"
              aria-label="Calendar URL"
              bind:value={webcalUrl}
              disabled={webcalBusy}
            />
            <input
              type="text"
              placeholder="Name (optional)"
              aria-label="Name"
              bind:value={webcalName}
              disabled={webcalBusy}
            />
            {#if /^\s*http:\/\//i.test(webcalUrl)}
              <p class="hint">
                Plain http is accepted only for a server on this machine or
                your own network — a feed reachable from the internet needs
                https.
              </p>
            {/if}
            <p class="hint">
              Read-only: the feed syncs with everything else and cannot be
              edited from OmaCal.
            </p>
            <div class="provider-row">
              <button type="submit" disabled={webcalBusy}>
                {webcalBusy ? 'Subscribing…' : 'Subscribe'}
              </button>
              <button type="button" onclick={() => (webcalForm = false)} disabled={webcalBusy}>
                Cancel
              </button>
            </div>
          </form>
        {/if}
      </div>

      <div class="zoom-account" role="group" aria-label="Zoom connection">
        <div class="account-row">
          <span class="acct-email">Zoom meetings</span>
          <span class="acct-prov">Zoom</span>
          {#if zoomConnection?.connected}
            <button type="button" disabled={zoomBusy} onclick={doDisconnectZoom}>
              {zoomBusy ? 'Disconnecting…' : 'Disconnect'}
            </button>
          {:else}
            <button
              type="button"
              disabled={zoomBusy || zoomConnection === null || !zoomConnection.configured}
              onclick={doConnectZoom}
            >{zoomBusy ? 'Connecting…' : 'Connect Zoom'}</button>
          {/if}
        </div>
        {#if zoomConnection && !zoomConnection.configured}
          <p class="hint">
            Add <code>zoom_public_client_id</code> to config.toml, then restart omacal.
          </p>
        {:else if zoomConnection?.connected}
          <p class="hint">
            Connected with Zoom’s native PKCE sign-in. Omacal stores the rotating token in your OS keyring.
          </p>
        {:else}
          <p class="hint">
            Connect once to let omacal create meetings. Existing pasted Zoom links never require access.
          </p>
        {/if}
      </div>

    {:else if pane === 'About'}
      <div class="about">
        <!-- The app icon (#128), drawn inline rather than as an <img>: Vite
             inlines a file this small as a data: URI, which the CSP's
             `img-src 'self'` refuses, so an import would paint nothing. The
             shapes are src-tauri/icons/icon.svg's; change both together. -->
        <svg class="mark" viewBox="0 0 512 512" role="img" aria-label="OmaCal">
          <rect x="16" y="16" width="480" height="480" rx="112" fill="#0F1420" />
          <rect x="112" y="150" width="288" height="48" rx="24" fill="#8DA9F0" />
          <circle cx="136" cy="256" r="24" fill="#F97316" />
          <rect x="184" y="232" width="216" height="48" rx="24" fill="#8DA9F0" />
          <rect x="112" y="314" width="192" height="48" rx="24" fill="#8DA9F0" />
        </svg>
        <p>
          OmaCal is a native desktop calendar for Google Calendar, iCloud and
          any CalDAV server. Your events live in a database on this machine and
          your account tokens in your keyring, so nothing of yours passes
          through a server of ours.
        </p>
        <p>
          It is made by Extreme Labs and it is open source, under the MIT
          licence. Pull requests, issues and feedback are all welcome.
        </p>
        <p>
          The Tokyo Night, Catppuccin and Rosé Pine themes are their authors'
          palettes — folke's Tokyo Night, and the Catppuccin and Rosé Pine
          projects — used with thanks.
        </p>
        <div class="links">
          <a href="https://github.com/x3me/omacal" onclick={e => { e.preventDefault(); openLink('repository'); }}>GitHub repository</a>
          <a href="https://omacal.app" onclick={e => { e.preventDefault(); openLink('site'); }}>omacal.app</a>
          <button type="button" onclick={() => { onclose(); onshortcuts?.(); }}>Keyboard shortcuts</button>
        </div>
        <div class="updates section-start">
          <label class="check">
            <input
              type="checkbox"
              checked={settings?.updateCheck ?? true}
              disabled={!settings}
              onchange={(e) => toggleUpdateCheck(e.currentTarget.checked)}
            />
            Check for updates
          </label>
          <!-- Live with the box unticked: that turns off the checks OmaCal
               makes by itself, and pressing this is asking. -->
          <button type="button" disabled={checking} onclick={checkNow}>
            {checking ? 'Checking…' : 'Check now'}
          </button>
        </div>
        <!-- Always in the page, so a screen reader hears the answer land. -->
        <div class="found" role="status" data-testid="update-answer">
          {#if checked && 'failed' in checked}
            <span class="failed">{checked.failed}</span>
          {:else if checked?.newer && selfUpdate}
            <span class:failed={updateError}>{updateError ?? `OmaCal ${checked.newer} is available.`}</span>
            <button type="button" disabled={updating} onclick={() => onupdate()}>
              {updating ? 'Updating…' : 'Update'}
            </button>
            <button type="button" onclick={() => onwhatsnew()}>What's new</button>
          {:else if checked?.newer}
            <span>OmaCal {checked.newer} is available. Re-run the install command to update.</span>
            <button type="button" onclick={() => onwhatsnew()}>What's new</button>
          {:else if checked}
            <span>You have the latest version.</span>
          {/if}
        </div>
        <p class="hint">
          Once a day, or when you press Check now, asks GitHub's public
          release list whether a newer version is out. GitHub sees the version
          and your IP address.
        </p>
        {#if aboutNote}<p class="note err" role="alert" data-testid="about-note">{aboutNote}</p>{/if}
      </div>

    {:else}
      <label class="check">
        <input
          type="checkbox"
          checked={settings?.notificationsEnabled ?? true}
          disabled={!settings}
          onchange={(e) => toggleNotifications(e.currentTarget.checked)}
        />
        Show reminders
      </label>
      <!-- Its own switch (#137): meeting reminders and task announcements are
           different interruptions, and somebody may want one without the
           other. -->
      <label class="check">
        <input
          type="checkbox"
          checked={settings?.taskNotificationsEnabled ?? true}
          disabled={!settings}
          onchange={(e) => toggleTaskNotifications(e.currentTarget.checked)}
        />
        Announce tasks when they are due
      </label>
      <p class="hint">
        A task with a time announces itself once, when it is due — or when its
        own alarm asks, for one made on a phone. Tasks due on a date rather
        than at a time say nothing.
      </p>
      <!-- #150. Not on macOS: Notification Center takes no "stay" request
           from an app; whether a toast lingers is the user's alert style for
           OmaCal in System Settings, so a checkbox here would move nothing.
           New installs default to Alerts via Info.plist; existing installs get
           pointed straight at the pane that controls it. -->
      {#if settings?.desktop !== 'macos'}
        <label class="check">
          <input
            type="checkbox"
            checked={settings?.keepRemindersOnScreen ?? false}
            disabled={!settings}
            onchange={(e) => toggleKeepReminders(e.currentTarget.checked)}
          />
          Keep reminders on screen until dismissed
        </label>
        <p class="hint">
          Reminders and task announcements stay until you click or close them,
          rather than fading after a few seconds. Do not disturb still holds
          them back.
        </p>
      {:else}
        <div class="alert-style-hint" data-testid="macos-notifications-hint">
          <p class="hint">
            To keep notifications on screen until you act, choose Alerts for
            OmaCal in System Settings &gt; Notifications.
          </p>
          <button type="button" onclick={openNotificationSettings}>Open</button>
        </div>
      {/if}
      <!-- What fires is still each event's own Google reminders — with one
           addition this tab owns (fallback spec §1): when a timed event
           follows its calendar's defaults and the calendar has none, the rows
           below apply. That is exactly the shape of a shared calendar
           received from someone else, where this account sees no reminders
           at all and every meeting was silent. -->
      <div class="fallback" role="group" aria-label="Fallback reminders">
        <p class="hint">
          When an event has no reminders of its own and its calendar offers no
          defaults, notify:
        </p>
        {#each settings?.fallbackReminderMinutes ?? [] as m, i}
          <div class="frow">
            <span>Notify me</span>
            <input
              type="number"
              min="0"
              max={reminderMax(reminderUnitOf(m))}
              aria-label="Fallback amount"
              value={reminderAmountOf(m)}
              disabled={!settings}
              onchange={(e) => {
                const n = (e.currentTarget as HTMLInputElement).valueAsNumber;
                if (!Number.isFinite(n) || n < 0 || !settings) return;
                const next = [...settings.fallbackReminderMinutes];
                next[i] = Math.round(n) * REMINDER_UNITS[reminderUnitOf(m)];
                saveFallback(next);
              }}
            />
            <select
              aria-label="Fallback unit"
              value={reminderUnitOf(m)}
              disabled={!settings}
              onchange={(e) => {
                if (!settings) return;
                const unit = (e.currentTarget as HTMLSelectElement).value;
                const next = [...settings.fallbackReminderMinutes];
                next[i] = reminderAmountOf(m) * REMINDER_UNITS[unit];
                saveFallback(next);
              }}
            >
              <option value="minutes">minutes</option>
              <option value="hours">hours</option>
              <option value="days">days</option>
              <option value="weeks">weeks</option>
            </select>
            <span>before</span>
            <button
              type="button"
              class="unremind"
              aria-label="Remove fallback reminder"
              disabled={!settings}
              onclick={() => settings && saveFallback(settings.fallbackReminderMinutes.filter((_, j) => j !== i))}
            >×</button>
          </div>
        {/each}
        {#if (settings?.fallbackReminderMinutes.length ?? 5) < 5}
          <button
            type="button"
            class="remind"
            disabled={!settings}
            onclick={() => settings && saveFallback([...settings.fallbackReminderMinutes, 15])}
          >+ Add notification</button>
        {/if}
        <p class="hint">
          Timed events only, and never over an event's or calendar's own
          reminders — clear the list to turn this off.
        </p>
      </div>
    {/if}

    {#if note && pane === tab}
      <p class="note" class:err={note.kind === 'error'} data-testid="settings-note">{note.text}</p>
    {/if}

  </div>
  </div>
  {/each}
  </div>
  {#if version}<p class="version" data-testid="app-version">OmaCal {version}</p>{/if}
</div>

<style>
  .visible-hours-controls { display: flex; flex-wrap: wrap; gap: 12px; }
  .visible-hours-controls label { display: flex; flex-direction: column; gap: 8px; }
  .format-template { box-sizing: border-box; width: 100%; min-width: 0; }
  .hint a { color: var(--accent); }
  /* Prose, not controls: a reading measure and room to breathe, unlike the
     dense label-and-field rows every other pane is made of. */
  /* One centred column under the icon, the shape the request drew. */
  .about { max-width: 52ch; margin: 0 auto; }
  .about .mark { display: block; width: 96px; height: 96px; margin: 8px auto 20px; }
  .about p { margin: 0 0 14px; line-height: 1.55; }
  .about .links { display: flex; flex-wrap: wrap; align-items: center; gap: 18px; margin-top: 4px; }
  .about .links button:hover { color: var(--text); }
  .about .links button:focus-visible { outline: 1px solid var(--accent); outline-offset: -1px; }
  .about a { color: var(--accent); }
  .about .updates, .about .found { display: flex; flex-wrap: wrap; align-items: center; gap: 10px; }
  .about .updates { margin-top: 24px; }
  .about .found { font-size: 12px; margin: 6px 0; }
  .about .found:empty { margin: 0; }
  .about .found .failed { color: var(--error); }
  .appearance-section { align-self: stretch; display: flex; flex-direction: column;
                        gap: 14px; padding: 8px 0 16px; margin-top: 16px; }
  .appearance-section + .appearance-section {
    border-top: 1px solid var(--hairline); padding-top: 24px;
  }
  .appearance-section h2 { margin: 0; font-size: 13px; font-weight: 600;
                           color: var(--text); }
  .range-row { align-self: stretch; display: grid;
               grid-template-columns: 82px minmax(120px, 1fr) 42px;
               align-items: center; gap: 10px; }
  .range-row label { font-size: 12.5px; color: var(--text); }
  .scale-reset { appearance: none; -webkit-appearance: none; font: inherit; color: var(--accent);
                 background: none; border: 0; padding: 0; cursor: pointer; }
  .scale-reset:hover { text-decoration: underline; }
  .range-row input[type='range'] { width: 100%; margin: 0; accent-color: var(--accent);
                                   cursor: pointer; }
  .range-row input[type='range']:disabled { cursor: default; opacity: .5; }
  .range-row output { color: var(--muted); font-size: 12px; text-align: right;
                      font-variant-numeric: tabular-nums; }

  .shape { align-self: stretch; border: 0; padding: 0; margin: 2px 0 0;
           display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px; }
  .shape legend { grid-column: 1 / -1; padding: 0; margin: 0 0 6px;
                  font-size: 10.5px; color: var(--muted); letter-spacing: .05em; }
  .shape label { display: flex; align-items: center; gap: 8px; cursor: pointer;
                 border: 1px solid var(--hairline); border-radius: 7px;
                 padding: 8px 10px; color: var(--muted); }
  .shape label.chosen { border-color: color-mix(in srgb, var(--accent) 60%, var(--hairline));
                        color: var(--text);
                        background: color-mix(in srgb, var(--accent) 8%, transparent); }
  .shape:disabled label { cursor: default; opacity: .5; }
  .event-sample { width: 34px; height: 16px; flex: none;
                  background: color-mix(in srgb, var(--accent) var(--event-fill-opacity, 100%), transparent);
                  box-shadow: inset 2px 0 0 var(--accent); }
  .event-sample.rounded { border-radius: 6px; }
  .event-sample.square { border-radius: 0; }

  /* A colophon, not a control: the quietest text in the modal, at the very
     bottom, on every tab — where "what version am I on?" goes looking. */
  .version { flex: none; margin: 0; padding: 16px 24px 20px; font-size: 11.5px; color: var(--muted);
             text-align: left; }
  .fallback { display: flex; flex-direction: column; gap: 20px; margin-top: 0; align-items: flex-start; }
  .frow { display: flex; align-items: center; gap: 5px; font-size: 13px; }
  .frow input[type='number'] { width: 56px; }
  .unremind { font: inherit; font-size: 14px; color: var(--muted); cursor: pointer;
              background: none; border: 0; padding: 0 2px; }
  .unremind:hover { color: var(--text); }
  .remind { font: inherit; font-size: 12px; color: var(--muted); cursor: pointer;
            background: none; border: 1px solid var(--hairline); border-radius: 5px;
            padding: 2px 7px; }

  .scrim { position: fixed; inset: 0;  background: rgba(0, 0, 0, .35);
           border: 0; cursor: default; z-index: 60; }

  /* Centred rather than anchored — see the comment above the markup. `fixed`
     plus a translate keeps it centred without knowing its own size, which is
     what lets the body grow as the tabs are filled in. */
  .modal { box-sizing: border-box; position: fixed; z-index: 61; top: 50%; left: 50%;
           transform: translate(-50%, -50%);
           width: 650px; max-width: calc(100vw - 32px);
           max-height: min(80vh, calc(100vh - 64px));
           display: flex; flex-direction: column;
           background: var(--surface); border: 1px solid var(--hairline);
           border-radius: 10px; box-shadow: 0 12px 40px rgba(0, 0, 0, .5);
           font-size: 13px; color: var(--text); overflow: hidden; }
  .modal:focus { outline: none; }

  .tabs { display: flex; flex-wrap: wrap; gap: 2px; padding: 8px 8px 0;
          border-bottom: 1px solid var(--hairline); flex: none; }
  .tabs button { font: inherit; font-size: 12.5px; color: var(--muted); cursor: pointer;
                 background: none; border: 0; border-radius: 6px 6px 0 0;
                 padding: 6px 12px; }
  .tabs button.on { color: var(--text);
                    background: color-mix(in srgb, var(--text) 7%, transparent); }
  .tabs button:focus-visible { outline: 1px solid var(--accent); outline-offset: -1px; }

  .panes { flex: 1; min-height: 0; position: relative; }
  .body { position: absolute; inset: 0; overflow-y: auto; }
  .body.inactive { visibility: hidden; pointer-events: none; }
  .pane-content { padding: 24px; display: flex; flex-direction: column; gap: 12px; align-items: flex-start; }
  .pane-content > * { flex-shrink: 0; }
  .soon { font-size: 12px; color: var(--muted); margin: 0; }

  .row { display: flex; flex-direction: column; gap: 8px; }
  /* The pane lays rows out at their content's width; the theme cards need
     the pane's, to wrap into as many columns as fit. */
  .row.wide { align-self: stretch; }
  .pane-content > .hint + .row, .pane-content > .hint + .check { margin-top: 8px; }
  .pane-content > .section-start, .pane-content > .hint + .section-start { margin-top: 24px; }
  .pane-content > .row, .pane-content > .check, .pane-content > .hint, .pane-content > .alert-style-hint, .appearance-section { flex-shrink: 0; }
  .alert-style-hint { align-self: stretch; display: flex; align-items: center;
                      justify-content: space-between; gap: 12px; }
  .alert-style-hint .hint { flex: 1; }
  .alert-style-hint button { flex: none; }
  .alert-style-hint button:hover { color: var(--text); }
  .alert-style-hint button:focus-visible { outline: 1px solid var(--accent); outline-offset: -1px; }
  .lab { font-size: 10.5px; color: var(--muted); letter-spacing: .05em; }
  .inline { display: flex; align-items: center; gap: 6px; }
  .unit { font-size: 12px; color: var(--muted); }
  /* No max-width: the 40ch cap that used to sit here wrapped every hint at
     about half the modal and left the right side conspicuously empty
     (reported 2026-08-17). Hints follow the responsive modal width. */
  .hint { font-size: 11px; color: var(--muted); opacity: .85; line-height: 1.45; margin: 0;
          align-self: stretch; }

  /* Text boxes too, not only number boxes: the two time-zone fields were the
     one kind of input this rule missed, and they rendered as the platform's
     own widget — bigger type, a different border — beside styled neighbours
     (reported 2026-09-02). */
  input[type='number'], input[type='text'], select, textarea {
    font: inherit; font-size: 13px; color: var(--text);
    background-color: color-mix(in srgb, var(--text) 5%, transparent);
    border: 1px solid var(--hairline); border-radius: 5px; padding: 4px 6px;
  }
  /* Scoped selectors outweigh app.css, so the shorthand above just undid the
     global chevron clearance — the text ran under the arrow. Restated here;
     any component that restyles a select's padding owes the right side 22px. */
  select { padding-right: 22px; }
  input[type='number'] { width: 72px; }
  input:focus, select:focus, textarea:focus { outline: 1px solid var(--accent); outline-offset: -1px; }
  textarea { resize: vertical; }

  .caldot { width: 10px; height: 10px; border-radius: 3px; flex: none; }

  .check { display: flex; align-items: center; gap: 7px; font-size: 12.5px; cursor: pointer; }

  .account-row { display: flex; align-items: center; gap: 12px; padding: 6px 0; }
  .acct-email { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; }
  .acct-prov { color: var(--muted); font-size: 11px; letter-spacing: 0.04em;
    text-transform: uppercase; }
  .account-row .danger { color: var(--danger, #e66); border-color: var(--danger, #e66); }
  /* The account whose password the server rejected: its Reconnect is the
     thing to do, filled the way the header's own primary buttons are. */
  .account-row .primary { background: var(--accent-fill); color: var(--on-accent); font-weight: 600; }

  .zoom-account { align-self: stretch; min-width: 0; display: flex; flex-direction: column; gap: 8px; margin-top: 16px;
    padding-top: 16px; border-top: 1px solid var(--hairline); }
  .zoom-account .account-row { padding: 0; }
  .zoom-account code { color: var(--text); }

  .caldav { align-self: stretch; min-width: 0; display: flex; flex-direction: column; gap: 16px; margin-top: 24px; }
  .caldav.empty { display: none; }
  .provider-row { display: flex; flex-wrap: wrap; gap: 8px; }
  .caldav-form { display: flex; flex-direction: column; gap: 6px; }
  .caldav-form input { box-sizing: border-box; width: 100%; min-width: 0; font: inherit; font-size: 12.5px; color: var(--text);
    background: var(--bg); border: 1px solid var(--hairline); border-radius: 5px;
    padding: 5px 8px; }
  .caldav-form input:focus-visible { outline: 1px solid var(--accent); outline-offset: -1px; }

  .hidden-events { display: flex; flex-direction: column; gap: 6px; }
  .hidden-heading { font-size: 12.5px; }
  .hidden-events ul { list-style: none; margin: 0; padding: 0; display: flex;
                      flex-direction: column; gap: 4px; }
  .hidden-events li { display: flex; align-items: center; gap: 10px; }
  .hidden-text { display: flex; flex-direction: column; min-width: 0; flex: 1; }
  .hidden-title { font-size: 12.5px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .hidden-meta { font-size: 11px; color: var(--muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .hidden-events li button { flex: none; }

  .accounts { list-style: none; margin: 0; padding: 0; display: flex;
              flex-direction: column; gap: 3px; font-size: 12.5px; }

  /* Full width, unlike the other tabs' left-aligned controls: this is a list
     of rows whose right-hand Add/Remove buttons have to line up. */
  .cals { align-self: stretch; }

  .body button { font: inherit; font-size: 12px; color: var(--muted); cursor: pointer;
                 background: color-mix(in srgb, var(--text) 6%, transparent);
                 border: 0; border-radius: 6px; padding: 4px 10px; }
  .body button:disabled { opacity: .5; cursor: default; }

  /* Beside the Save button, where the eye already is when it lands. The
     accent for success, so "Saved." reads as a state change and not as one
     more piece of muted hint text. */
  .rownote { font-size: 11.5px; color: var(--accent); white-space: nowrap; }
  /* Not the accent: "Unsaved" is a state to notice, not an outcome to
     celebrate, and it sits beside a Save button that is lit for the same
     reason. */
  .rownote.unsaved { color: var(--muted); font-style: italic; }
  .rownote.err { color: var(--error); white-space: normal; }

  .note { font-size: 11.5px; color: var(--muted); line-height: 1.4; margin: 0;
          padding: 6px 8px; border-radius: 5px;
          background: color-mix(in srgb, var(--text) 6%, transparent); }
  .note.err { color: var(--error); background: color-mix(in srgb, var(--error) 9%, transparent); }
</style>
