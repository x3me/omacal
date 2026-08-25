<!-- ui/src/lib/EventForm.svelte -->
<script lang="ts">
  import { dateFormat } from './date.svelte';
  import { onMount } from 'svelte';
  import { clockFormat } from './clock.svelte';
  import { secondZone } from './secondzone.svelte';
  import { zoneAbbrev, zoneClock } from './timefmt';
  import TimeField from './TimeField.svelte';
  import { durationNote } from './timepicker';
  import { knownGuests, type KnownGuest } from './people';
  import { containsHttpUrl } from './location';
  import { searchPlaces, type PlaceHit } from './places';
  import { escapeCloses } from './dismiss.svelte';
  import { clampToViewport, placePopover, type Rect } from './position';
  import { REMINDER_UNITS, reminderAmountOf, reminderMax, reminderUnitOf } from './reminders';
  import { offerableCalendarId, writableCalendars, type Calendar } from './calendars';
  import CalendarPicker from './CalendarPicker.svelte';
  import DateField from './DateField.svelte';
  import SaveConfirm from './SaveConfirm.svelte';
  import { getZoomStatus, type ZoomStatus } from './zoomaccount';
  import { editReach, type SendUpdates } from './eventdetail';
  import { zoneName } from './zonename.svelte';
  import { openLink } from './api';
  import { guestRoleSuffix, isOrganizerGuest } from './organizer';
  import {
    CUSTOM_REPEAT, INTERVAL_UNITS, REPEAT_OPTIONS, WEEKDAY_OPTIONS, addGuest, endAfterStart, isAddress,
    isCalendarAddress, mailableGuests, normalizedWeeklyDays, onlyShowAsChanged, previewSpan, removableGuest,
    removeGuest, renamedGuest, ruleInWords, takesInterval,
    dateOf, timeOf,
    repeatEndProblem, repeatIntervalProblem, shiftedEndDate, toEventInput, toggledGuestOptional,
    toggledWeeklyDay, timeProblem,
    toggledAllDay, videoCallProblem, weekdayCodeForDate,
    type EventFormResult, type EventFormValue, type Scope,
  } from './eventform';

  let {
    anchor,
    initial,
    calendars,
    onsave,
    oncancel,
    onvaluechange,
    chooseCalendar = false,
    onimport,
  }: {
    /** The rect to sit beside: the clicked block, or the clicked grid cell. */
    anchor: Rect;
    /** The whole starting state. Built by `blankValue` for a create and
     *  `valueFromDetail` for an edit — see `eventform.ts`, which is also where
     *  the "next half hour" default lives. */
    initial: EventFormValue;
    /** Every calendar the app knows about. Filtered here, not by the caller:
     *  `writableCalendars` is the one place that decides what a create can land on. */
    calendars: Calendar[];
    onsave: (result: EventFormResult) => void;
    oncancel: () => void;
    /** Fired with a snapshot of the working value on every edit, so the grid
     *  behind this form can draw the event being described — the block that
     *  moves as the times are typed (2026-08-20, by request). Optional and
     *  advisory: nothing here waits on it, and the save path never reads it. */
    onvaluechange?: (v: EventFormValue) => void;
    /** A duplicate starts by choosing where the new event should live. */
    chooseCalendar?: boolean;
    /** "Import .ics…" (#180): offered only when given, which the caller does
     *  for a new event and not for an edit or a duplicate. Drag-and-drop imports too, but
     *  nobody finds it without being told; a new event is where people look
     *  for a way to bring events in. What it opens is the caller's. */
    onimport?: () => void;
  } = $props();

  // A working copy. Every field the user can change lives here; the facts they
  // cannot change (`isEdit`, `isRecurring`, `recurrence`) are read off
  // `initial` below, so it is obvious at each use that they are not editable
  // state that happens to be unchanged.
  //
  // `initial` is also kept whole for `toEventInput`, which needs the original
  // `repeat` to tell "the user did not touch Repeat" from "the user chose the
  // same thing" — the difference between leaving a rule alone and rewriting it.
  const offerable = $derived(writableCalendars(calendars));
  /**
   * Where an edit may re-file this event: writable, and on the **same
   * account**.
   *
   * A create can land anywhere writable, so this narrows nothing there. An
   * edit is different in kind — across accounts there is no move, only a copy
   * and a delete, which takes a new event id and re-invites every guest, so
   * `update_event` refuses it outright (`MOVE_ACROSS_ACCOUNTS`). Offering
   * those calendars here would be offering a Save that can only be turned
   * down, which is exactly what `writableCalendars` exists to prevent one
   * layer up.
   */
  const account = $derived(calendars.find((c) => c.id === initial.calendarId)?.account_id);
  const movable = $derived(
    initial.isEdit && account !== undefined
      ? offerable.filter((c) => c.account_id === account)
      : offerable,
  );
  /** The selected calendar's provider, which decides what the attendee editor
   *  is. On Google it is a guest list and Save asks whether to mail it; on
   *  CalDAV (#114) it is a list of participants, it takes any calendar user
   *  address, the name beside each one is the editor's to write, and Save
   *  never asks because nothing is sent. An edit that does not touch the list
   *  still leaves every ATTENDEE line on the server exactly as it found it. */
  const provider = $derived(
    calendars.find((c) => c.id === value.calendarId)?.provider ?? 'google',
  );
  // A snapshot, deliberately, which is what the `svelte-ignore` below says out
  // loud: `value` must stop tracking `initial` the moment the user types, or
  // every keystroke would be competing with the prop. Nothing re-renders this
  // component with a different `initial` anyway — a fresh form is mounted per
  // open, exactly as `EventPopover` is — so there is no later value to miss.
  // svelte-ignore state_referenced_locally
  let value = $state<EventFormValue>({
    ...initial,
    // Normalised, not merely defaulted: the seed comes from the caller, and a
    // calendar this app cannot write to must never survive into the value —
    // see `offerableCalendarId` for what a blank-but-saving select looked like.
    calendarId: offerableCalendarId(initial.calendarId, calendars),
    // A copy, not the same array. `{ ...initial }` above is shallow, so
    // without this `value.guests` would be a proxy over `initial.guests`
    // itself — nothing writes through it today (every guest-list change
    // reassigns `value.guests` wholesale) but `mailableGuests` below unions
    // `value.guests` with `initial.guests`, and that union is only honest
    // while `initial.guests` stays exactly what the form opened with.
    guests: [...initial.guests],
    weeklyDays: [...initial.weeklyDays],
    repeatEnd: { ...initial.repeatEnd },
  });
  /** The value as the form opened, normalised as above: what "changed"
   *  is measured against. Read once on purpose, at open. */
  // svelte-ignore state_referenced_locally
  const opened = JSON.stringify(value);
  /** Whether anything in the form differs from how it opened. */
  const changed = $derived(JSON.stringify(value) !== opened);

  /** A click beside the form. With nothing changed it is a way out, as it
   *  always was. With changes it is a missed click, not a decision to throw
   *  them away: Cancel and Escape are the explicit ways to discard. */
  function clickedOutside() {
    if (!changed) oncancel();
  }
  // The Zoom URL gets its own draft because the choice can be switched away
  // from and back to without throwing away a link somebody just pasted. The
  // actual event value is still updated on every keystroke, so the grid
  // preview and save validation never read a stale second source of truth.
  // svelte-ignore state_referenced_locally
  let zoomDraft = $state(initial.videoCall?.provider === 'zoom' ? initial.videoCall.uri ?? '' : '');
  let zoomStatus = $state<ZoomStatus | null>(null);
  const zoomCanCreate = $derived(zoomStatus?.configured === true && zoomStatus.connected === true);
  const videoChoice = $derived(value.videoCall?.provider ?? 'none');
  /** Whether this Save also re-files the event. Drives the scope rule below:
   *  a series moves whole or not at all. Declared here rather than beside
   *  `movable` because it reads `value`, which is seeded above it. */
  const movingCalendar = $derived(initial.isEdit && value.calendarId !== initial.calendarId);
  let scope = $state<Scope>('this');

  // The grid's live preview rides on this: a snapshot per change, so the
  // block behind the form tracks the times as they are typed. An effect
  // rather than per-input calls, because `value` is edited from a dozen
  // controls and a callback each of them must remember is a callback one of
  // them will forget.
  $effect(() => {
    onvaluechange?.($state.snapshot(value) as EventFormValue);
  });

  /**
   * The draft's times, set from outside — the grid dragging or resizing the
   * ghost this form is drawing (2026-09-02, by request: a new event should be
   * placeable by hand the way a saved one is).
   *
   * An exported method rather than a prop the form watches, and the
   * distinction is the one `value`'s own comment makes: `value` stops
   * tracking `initial` the moment the user types, so a second prop it *did*
   * keep tracking would be a second author of the same fields, racing the
   * keyboard. A call says what happened once, at the moment it happened.
   *
   * Ignored for an all-day draft: its ghost is a ribbon over whole days, and
   * the gesture that places it is the sideways sweep, not this.
   */
  export function applySpan(span: { startMs: number; endMs: number }) {
    if (value.isAllDay) return;
    value.date = dateOf(span.startMs);
    value.start = timeOf(span.startMs);
    value.end = timeOf(span.endMs);
    // Kept in step for a span that crosses midnight, the same field the drag
    // path in `App` writes for a saved event.
    value.endDate = dateOf(span.endMs);
    error = null;
    invalidField = null;
  }
  /** The convenience clock under the time fields: the working span read in
   *  the second zone, when one is set. Derived from `previewSpan` — the
   *  grid ghost's own derivation — so this line and the ghost can never
   *  describe different spans, and its `null`s (all-day, half-typed, end
   *  before start) silence the line for the same reasons they hide the
   *  ghost. Display only, exactly like the setting it reads. */
  const zwhen = $derived.by(() => {
    const tz = secondZone();
    if (!tz) return null;
    const span = previewSpan(value);
    if (!span) return null;
    const start = zoneClock(span.startMs, tz, clockFormat());
    const end = zoneClock(span.endMs, tz, clockFormat());
    // Both or neither: a zone the engine refuses renders nothing, not "–".
    return start && end ? { start, end, label: zoneAbbrev(tz, span.startMs) } : null;
  });

  /** Set by a refused save, cleared by the next edit. Deliberately not derived
   *  from `value`: a form that reddens while you are still typing the end time
   *  is telling you off for a sentence you have not finished. */
  let error = $state<string | null>(null);
  /** Which time input the current `error` is about, so it can be marked rather
   *  than only described. Cleared with `error` on any input. */
  let invalidField = $state<
    'start' | 'end' | 'guest' | 'video' | 'repeatInterval' | 'repeatEnd' | null
  >(null);

  /** What is in the add-a-guest box. Not part of `value`: an address nobody has
   *  pressed Add on is not on the guest list, and a save must not quietly
   *  invite whoever is half-typed there. */
  let draft = $state('');

  // --- Autocomplete over the user's own meeting history (2026-08-23) -----
  //
  // Loaded once per form open; the corpus is local and the query is one
  // SELECT, so there is nothing to debounce or cache beyond this.
  let people = $state<KnownGuest[]>([]);
  /** Escape closed the list without closing the form; typing re-opens it. */
  let listDismissed = $state(false);
  /** The keyboard's row in the list, `-1` when the pointer owns it. */
  let hi = $state(-1);

  onMount(() => {
    getZoomStatus().then((status) => (zoomStatus = status)).catch(() => (zoomStatus = null));
  });

  /**
   * Who to offer for what is typed so far: substring match on address or
   * name, the same rule the timezone picker settled on ("typing a capital
   * must find Europe/Sofia"). Two characters before anything shows — one
   * letter of an address matches half the corpus and reads as noise.
   * People already on the guest list are not offered again, and a fully
   * typed known address gets no list under it — the same "a picked value
   * has no list" rule, so Enter lands on `addTyped` unambiguously.
   */
  const guestMatches = $derived.by(() => {
    const q = draft.trim().toLowerCase();
    if (listDismissed || q.length < 2) return [];
    if (people.some((p) => p.email === q)) return [];
    const taken = new Set(value.guests.map((g) => g.email.toLowerCase()));
    return people
      .filter((p) => !taken.has(p.email))
      .filter((p) => p.email.includes(q) || (p.display_name ?? '').toLowerCase().includes(q))
      .slice(0, 6);
  });

  /**
   * The one person on offer, when there is exactly one — what Return (and
   * Add) take without the user first walking the list, because there is
   * nothing to choose between: "if autocomplete shows 1 entry, ENTER key
   * should select it and apply it" (2026-08-31, by request).
   *
   * `undefined` while several are offered — picking one of those would be
   * this form deciding who gets invited — and `undefined` when what is typed
   * is *already* a whole address: the row under it is then some other address
   * that merely contains what was typed, and a Return that swapped the
   * user's own spelling for it would invite the wrong person.
   */
  const soleMatch = $derived(
    guestMatches.length === 1 && !isAddress(draft.trim()) && !isCalendarAddress(draft.trim())
      ? guestMatches[0]
      : undefined,
  );

  function pickGuest(p: KnownGuest) {
    value.guests = addGuest(value.guests, p.email);
    draft = '';
    hi = -1;
    error = null;
    invalidField = null;
  }

  // --- Location autocomplete (recent places, then Photon) -----------------
  //
  // Same clothes as guests: listbox, arrows, Escape dismisses the list not
  // the form, Enter applies a highlighted or sole match and never Saves.
  // Search is debounced and generation-counted because Photon is a network
  // hop on the Rust side; guests are a local SELECT and need neither.
  //
  // Driven from `input`, never from the bound value: opening edit on an
  // event that already has a location used to send that location to Photon
  // 300 ms later without a keystroke. A URL in the field (Zoom passcode,
  // map pin) is not searched at all.
  let locHits = $state<PlaceHit[]>([]);
  let locDismissed = $state(false);
  let locHi = $state(-1);
  let locGen = 0;
  let locTimer: ReturnType<typeof setTimeout> | undefined;

  function schedulePlaceSearch() {
    const q = (value.location ?? '').trim();
    if (locTimer) {
      clearTimeout(locTimer);
      locTimer = undefined;
    }
    if (locDismissed || q.length < 2 || containsHttpUrl(q)) {
      locHits = [];
      return;
    }
    const gen = ++locGen;
    locTimer = setTimeout(() => {
      searchPlaces(q)
        .then((hits) => {
          if (gen !== locGen) return;
          locHits = hits.some((h) => h.label === q) ? [] : hits;
        })
        .catch(() => {
          if (gen !== locGen) return;
          locHits = [];
        });
    }, 300);
  }

  function pickPlace(h: PlaceHit) {
    value.location = h.label;
    locDismissed = true;
    locHi = -1;
    locHits = [];
  }

  /** One row rewritten from its two controls. A number the input cannot parse
   *  (`valueAsNumber` is `NaN` for an emptied field) leaves the row alone
   *  rather than writing garbage into a value a save would send. */
  function setReminder(i: number, amount: number, unit: string) {
    if (!Number.isFinite(amount) || amount < 0) return;
    const minutes = Math.round(amount) * REMINDER_UNITS[unit];
    value.popupReminders = value.popupReminders.map((m, j) => (j === i ? minutes : m));
  }

  /** The notify choice, open. `null` while the form is being filled in.
   *
   *  Held here rather than handed up because everything the choice needs is
   *  already here and nothing about it is the caller's business — the same
   *  reason the scope radios live in this form rather than in `App`. */
  let asking = $state<{ result: Omit<EventFormResult, 'notify'> } | null>(null);
  /** When and where, as one comparable value: the fields a guest acts on. */
  const whenAndWhere = (v: EventFormValue) => JSON.stringify([
    v.date, v.endDate, v.start, v.end, v.isAllDay,
    v.repeat, v.weeklyDays, v.repeatInterval, v.repeatEnd, v.recurrence,
    v.location.trim(), v.videoCall,
  ]);
  /** An edit that moved the event, changed how it repeats, or changed where it
   *  is: notifying is then the save's default answer (`SaveConfirm`), as it
   *  is for a drag. A title or description fix keeps not notifying first. */
  const rescheduled = $derived(initial.isEdit && whenAndWhere(value) !== whenAndWhere(initial));

  /** The event arrived carrying a rule omacal cannot express. Read from
   *  `initial`, not `value`: once the user picks something else the entry stays
   *  on offer (greyed) so they can see what they are replacing, and picking it
   *  back is impossible — which is the point. */
  const isCustom = $derived(initial.repeat === CUSTOM_REPEAT);
  const customWords = $derived(ruleInWords(initial.recurrence, dateFormat()));
  /** How many people Save could mail — see `mailableGuests`. Derived from the
   *  working copy as well as `initial`, unlike everything else in this block:
   *  the answer changes as the user edits the list, which is the whole point.
   *  It is what decides whether Save asks at all. */
  const guests = $derived(mailableGuests(value, initial));
  /** Whether the signed-in user is on the event, which is what makes "removing
   *  yourself" a thing that can be explained rather than a hypothetical. */
  const selfOnEvent = $derived(
    value.guests.some((g) => g.email.toLowerCase() === (value.selfEmail ?? '').toLowerCase()),
  );
  /** "Save" on an edit, "Create" on a create — computed once so the submit
   *  button, the `SaveConfirm` mount's own `verb` prop and the guest notice
   *  above it cannot say three different things about the same save. A
   *  hardcoded "Save" is the exact defect this branch fixed elsewhere: see
   *  `SaveConfirm`'s doc comment on why a wrong word here is a lie about
   *  whether other people are about to be mailed. */
  const verb = $derived<'Save' | 'Create'>(initial.isEdit ? 'Save' : 'Create');
  /** Who the save reaches — from the value's two facts rather than a detail,
   *  because a create has no detail and is the user's own by definition. */
  const reach = $derived(
    editReach({ is_organizer: value.isOrganizer, guests_can_modify: value.guestsCanModify }),
  );
  const showScope = $derived(initial.isEdit && initial.isRecurring);

  /** Whether the calendar dot's list is open — bindable into the picker so
   *  the Escape guard below can subordinate the form to it. */
  // A fresh form owns this initial choice; closing the list must stay closed.
  // svelte-ignore state_referenced_locally
  let calOpen = $state(chooseCalendar);
  // One per date field, so `escapeCloses` above can peel a chooser without
  // taking the form with it. See `CalendarPicker`'s `open` for the pattern.
  let startDateOpen = $state(false);
  let endDateOpen = $state(false);
  let repeatEndOpen = $state(false);
  // And one per time field, for the same reason.
  let startTimeOpen = $state(false);
  let endTimeOpen = $state(false);
  /** A time field holds something that is not a time (`TimeField`'s own
   *  judgement). A save refuses around it rather than keeping the last good
   *  time without a word. */
  let startTimeBad = $state(false);
  let endTimeBad = $state(false);

  let panelEl: HTMLDivElement | undefined = $state();
  let dragbarEl: HTMLDivElement | undefined = $state();
  let formEl: HTMLFormElement | undefined = $state();
  let titleEl: HTMLInputElement | undefined = $state();
  // A neutral default so the panel renders — and is measurable — before
  // `onMount` places it. `anchor` never changes for this component's lifetime
  // — a fresh form is mounted per open rather than reused, exactly as
  // `EventPopover` is — but the panel's own SIZE does: adding a guest makes
  // the notify section exist, and each guest row makes the form taller. One
  // placement clamped a height that then grew, and on Linux font metrics the
  // grown bottom — the Create button — sat below the viewport with nothing
  // to scroll it into view. So the placement follows the size.
  let pos = $state<{ top: number; left: number }>({ top: 0, left: 0 });
  /** Once dragged, the panel stays where the user put it — a size change or
   *  window resize only nudges it back inside the viewport rather than jumping
   *  it back beside `anchor`. Never persisted across opens. */
  let moved = false;
  let dragging = $state(false);
  let drag: {
    pointerId: number;
    startX: number;
    startY: number;
    originTop: number;
    originLeft: number;
  } | null = null;

  function closeChoosers() {
    calOpen = false;
    startDateOpen = false;
    endDateOpen = false;
    repeatEndOpen = false;
    startTimeOpen = false;
    endTimeOpen = false;
  }

  function place() {
    if (!panelEl) return;
    const size = { width: panelEl.offsetWidth, height: panelEl.offsetHeight };
    const viewport = { width: window.innerWidth, height: window.innerHeight };
    pos = moved
      ? clampToViewport(pos, size, viewport)
      : placePopover(anchor, size, viewport);
  }

  function startDrag(e: PointerEvent) {
    if (asking || e.button !== 0 || !e.isPrimary || !dragbarEl) return;
    e.preventDefault();
    closeChoosers();
    drag = {
      pointerId: e.pointerId,
      startX: e.clientX,
      startY: e.clientY,
      originTop: pos.top,
      originLeft: pos.left,
    };
    dragging = true;
    try {
      dragbarEl.setPointerCapture(e.pointerId);
    } catch {
      // Synthetic pointer events without an active pointer cannot be captured.
    }
  }

  function moveDrag(e: PointerEvent) {
    if (!drag || e.pointerId !== drag.pointerId || !panelEl) return;
    const dx = e.clientX - drag.startX;
    const dy = e.clientY - drag.startY;
    if (dx === 0 && dy === 0) return;
    moved = true;
    pos = clampToViewport(
      { top: drag.originTop + dy, left: drag.originLeft + dx },
      { width: panelEl.offsetWidth, height: panelEl.offsetHeight },
      { width: window.innerWidth, height: window.innerHeight },
    );
  }

  function endDrag(e: PointerEvent) {
    if (!drag || e.pointerId !== drag.pointerId) return;
    const active = drag;
    drag = null;
    dragging = false;
    if (dragbarEl?.hasPointerCapture(active.pointerId)) {
      dragbarEl.releasePointerCapture(active.pointerId);
    }
  }

  /** An open date, time or calendar chooser puts a full-window `.scrim` over
   *  the panel so any outside press closes it. When that press lands on the
   *  grip strip (and not on the popup itself), close the chooser and start
   *  moving in the same gesture so the popup is never left floating behind. */
  function onPanelPointerDownCapture(e: PointerEvent) {
    if (asking || e.button !== 0 || !e.isPrimary || !dragbarEl) return;
    if (!(e.target instanceof HTMLButtonElement) || !e.target.classList.contains('scrim')) return;
    const r = dragbarEl.getBoundingClientRect();
    if (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom) return;
    e.stopPropagation();
    startDrag(e);
  }

  onMount(() => {
    place();
    // Fire-and-forget: a form with no corpus is yesterday's form, not an
    // error — and the harness's stub answers instantly either way.
    knownGuests().then((p) => (people = p)).catch(() => {});
    // Re-clamp whenever the panel's box changes — `placePopover` is pure and
    // already prefers the anchor, so a form that fits stays put and only a
    // form that grew slides up enough to keep its buttons reachable.
    const ro = new ResizeObserver(place);
    if (panelEl) ro.observe(panelEl);
    const onResize = () => {
      if (!moved) return;
      const prevTop = pos.top;
      const prevLeft = pos.left;
      place();
      if (pos.top !== prevTop || pos.left !== prevLeft) closeChoosers();
    };
    window.addEventListener('resize', onResize);
    // The first field, not the panel: this is a form, and the first thing
    // anybody does with it is type a title. `role="dialog"` + `aria-modal`
    // still oblige focus to start *inside*, which this satisfies.
    if (chooseCalendar) {
      const option = panelEl?.querySelector<HTMLElement>('[role="option"][aria-selected="true"]')
        ?? panelEl?.querySelector<HTMLElement>('[role="option"]');
      (option ?? titleEl)?.focus();
    } else titleEl?.focus();
    return () => {
      ro.disconnect();
      window.removeEventListener('resize', onResize);
      if (locTimer) clearTimeout(locTimer);
    };
  });

  /** Moving the start date takes the end date with it, keeping the span.
   *  Without this, changing the date of an ordinary one-hour meeting leaves
   *  the end date on the old day, and the Save guard then refuses an edit the
   *  user has no reason to think is wrong — a correct refusal of a range they
   *  never asked for. Bound one-way plus `onchange` rather than `bind:value`,
   *  because both fields have to move in the same update. */
  function moveStartDate(next: string) {
    const previousDate = value.date;
    const previousDay = weekdayCodeForDate(value.date);
    const nextDay = weekdayCodeForDate(next);
    value.endDate = shiftedEndDate(previousDate, next, value.endDate);
    if (value.repeatEnd.kind === 'on') {
      value.repeatEnd = {
        kind: 'on',
        date: shiftedEndDate(previousDate, next, value.repeatEnd.date),
      };
    }
    value.date = next;
    // Keep the hidden default on the date the form now shows. Once a weekly
    // pattern is visible, a one-day pattern follows a moved DTSTART; a
    // multi-day pattern keeps its choices and includes the new first day so
    // the series cannot begin with a stray occurrence outside its cadence.
    if (value.repeat !== 'weekly'
        || (value.weeklyDays.length === 1 && value.weeklyDays[0] === previousDay)) {
      value.weeklyDays = [nextDay];
    } else if (!value.weeklyDays.includes(nextDay)) {
      value.weeklyDays = normalizedWeeklyDays([...value.weeklyDays, nextDay]);
    }
  }

  function chooseRepeatEnd(kind: string) {
    if (kind === 'on') {
      value.repeatEnd = value.repeatEnd.kind === 'on'
        ? value.repeatEnd
        : { kind: 'on', date: value.date };
    } else if (kind === 'after') {
      value.repeatEnd = value.repeatEnd.kind === 'after'
        ? value.repeatEnd
        : { kind: 'after', count: 10 };
    } else {
      value.repeatEnd = { kind: 'never' };
    }
  }

  /** Selects the conferencing provider. Google Meet is created through the
   * calendar account; a blank Zoom value asks the independently-connected
   * Zoom account to create one, while a pasted URL remains the fallback.
   * Restoring the provider the form opened with restores its URI and source
   * too, which makes switching away and back a no-op on the wire. */
  function chooseVideoCall(choice: string) {
    if (choice === videoChoice || choice === 'other') return;
    if (choice === 'none') {
      value.videoCall = null;
      return;
    }
    if (choice === 'googleMeet') {
      value.videoCall = initial.videoCall?.provider === 'googleMeet'
        ? { ...initial.videoCall }
        : { provider: 'googleMeet', uri: null, source: 'new' };
      return;
    }
    if (choice === 'zoom') {
      const opened = initial.videoCall?.provider === 'zoom' ? initial.videoCall : null;
      const uri = zoomDraft.trim() || opened?.uri || null;
      value.videoCall = {
        provider: 'zoom',
        uri,
        source: opened && opened.uri === uri ? opened.source : 'new',
      };
    }
  }

  function updateZoomCall(raw: string) {
    zoomDraft = raw;
    const uri = raw.trim() || null;
    const opened = initial.videoCall?.provider === 'zoom' ? initial.videoCall : null;
    value.videoCall = {
      provider: 'zoom',
      uri,
      source: opened && opened.uri === uri ? opened.source : 'new',
    };
  }

  function save() {
    error = null;
    invalidField = null;
    // An address typed and not yet added is a guest the user meant: add it
    // the way Return and Add do, and stop on one that is not an address.
    // It used to be dropped, and the meeting saved without that person.
    if (draft.trim() !== '') {
      addTyped();
      if (invalidField === 'guest') return;
    }
    if (value.calendarId === null) {
      error = 'There is no calendar here you can write to.';
      return;
    }
    // First: a time field holding something that is not a time. The last
    // good time is still in `value`, and saving it would quietly ignore what
    // the user typed over it.
    if (!value.isAllDay && (startTimeBad || endTimeBad)) {
      error = 'Type a time like 9:30 or 21:30, or pick one from the list.';
      invalidField = startTimeBad ? 'start' : 'end';
      return;
    }
    const videoProblem = videoCallProblem(value, provider, zoomCanCreate);
    if (videoProblem) {
      error = videoProblem;
      invalidField = 'video';
      return;
    }
    // Before `endAfterStart`, because it is the *reason* that check fails and
    // the reason is what the user needs. A time typed into an hour the clocks
    // skip is normalised forward by `toMs` without a word: when the shifted
    // start lands on the instant the end already names, the span is zero and
    // the generic "end must be after the start" is worse than unhelpful — both
    // fields show times in the right order, so it describes a form the user
    // cannot see. See `timeProblem`, and §7.3.
    const problem = timeProblem(value);
    if (problem) {
      error = problem.message;
      invalidField = problem.field;
      return;
    }
    // Refused, never corrected: silently swapping the two ends, or nudging the
    // end past the start, saves something the user did not ask for — and on an
    // event with guests it mails that to all of them.
    if (!endAfterStart(value)) {
      error = value.isAllDay
        ? 'The last day cannot be before the first day.'
        : 'The end time must be after the start time.';
      return;
    }
    const intervalProblem = repeatIntervalProblem(value);
    if (intervalProblem) {
      error = intervalProblem;
      invalidField = 'repeatInterval';
      return;
    }
    const repeatProblem = repeatEndProblem(value);
    if (repeatProblem) {
      error = repeatProblem;
      invalidField = 'repeatEnd';
      return;
    }
    const result = { calendarId: value.calendarId, scope, value: $state.snapshot(value), fields: toEventInput(value, initial, zoneName()) };

    // **Spec §3: whether to mail the guests is a choice, not a consequence.**
    //
    // This form used to warn "Saving will notify N guests" and pass `all`
    // unconditionally, and that was sound while a save could only change the
    // event itself — a time typed on purpose is what guests need to hear about.
    // It stopped being sound the moment the form could edit the guest list:
    // correcting a typo in an address would mail the whole room about a change
    // that concerns one person.
    //
    // The same reasoning reaches a create now that one can invite people. On
    // that path `guests` counts whoever was typed in, so a create with nobody
    // on it still goes straight out and a create with somebody on it asks.
    //
    // Nobody to tell means nothing to choose between, so a save with no guests
    // goes straight out — with `'none'`, so that `all` appears only where
    // somebody chose it. Same rule as the drag path's.
    //
    // A change to "Show as" or visibility alone goes straight out too, and
    // for the same reason from the other side: there is somebody to tell, but
    // nothing they need to hear (`onlyShowAsChanged`) — unless the scope makes
    // it a new event, which it says when.
    if (guests === 0 || provider !== 'google' || onlyShowAsChanged(value, initial, zoneName(), scope)) {
      onsave({ ...result, notify: 'none' });
      return;
    }
    asking = { result };
  }

  /** Save an edit from whichever field has focus. `requestSubmit` is the
   * important part: it takes the form's ordinary submit handler, so validation
   * and the guest-notification choice cannot be skipped by the shortcut. */
  function saveEditKey(e: KeyboardEvent) {
    if (!initial.isEdit || asking || e.defaultPrevented
        || e.key !== 'Enter' || !(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey) return;
    if (!(e.target instanceof Node) || !panelEl?.contains(e.target)) return;
    e.preventDefault();
    formEl?.requestSubmit();
  }

  /** The answer. The save happens here and nowhere else, which is what makes
   *  Cancel witnessable by the absence of one. */
  function confirmSave(notify: SendUpdates) {
    const pending = asking;
    asking = null;
    if (pending) onsave({ ...pending.result, notify });
  }

  // --- The guest list ------------------------------------------------------
  //
  // Every rule here is `eventform.ts`'s, with a table under it: which addresses
  // are addresses, what a duplicate does, who cannot be removed. Nothing below
  // decides any of that — it renders the answers and hands the clicks on.

  /** Adds whatever is in the box — or the one person it completes to — or
   *  explains why it cannot. */
  function addTyped() {
    const typed = draft.trim();
    if (typed === '') return;
    // A fragment with exactly one person under it *is* that person. Both this
    // form's ways of saying "add" go through here, so Return and the Add
    // button cannot come to mean different things about the same list.
    if (soleMatch) {
      pickGuest(soleMatch);
      return;
    }
    // §5: refused **here**, before Save, the way every other invalid field is —
    // never by a 400 coming back from Google after the user has stopped
    // looking.
    // CalDAV takes any calendar user address, which is what an ATTENDEE line
    // holds; Google takes a mailbox, because it has to mail it.
    if (provider === 'caldav' ? !isCalendarAddress(typed) : !isAddress(typed)) {
      error = provider === 'caldav'
        ? `${typed} is not an address. Use an email address, or a URI such as urn:uuid:….`
        : `${typed} is not an email address.`;
      invalidField = 'guest';
      return;
    }
    // §5: a duplicate is a no-op. `addGuest` returns the identical array when
    // there is nothing to do, so the box is cleared either way and no error
    // appears — the user asked for a state the list is already in.
    value.guests = addGuest(value.guests, typed);
    draft = '';
    error = null;
    invalidField = null;
  }

  // **Silent while the notify choice is open**, and that guard is load bearing:
  // the confirmation is a `ConfirmPanel`, which listens on `window` too and has
  // to, so without this one Escape would dismiss the choice *and* close the
  // form behind it — losing everything typed into it, for a keystroke that
  // meant "not that dialog".
  // One listener owns both layers. Splitting this across the form and the
  // picker was tried and is exactly the double-close the dismiss module
  // warns about: the child's effect flushes before the parent's, so its
  // listener ran first, closed the picker, and this guard — reading state,
  // not history — then closed the form off the same press.
  escapeCloses(() => !asking, () => {
    if (calOpen) {
      calOpen = false;
      return;
    }
    // The date choosers are this form's layers too, for the reason above:
    // owning their Escape here is what stops one press closing a chooser and
    // the form behind it. Closing all three is right because at most one is
    // ever open — opening a second would have closed the first.
    if (startDateOpen || endDateOpen || repeatEndOpen || startTimeOpen || endTimeOpen) {
      startDateOpen = endDateOpen = repeatEndOpen = startTimeOpen = endTimeOpen = false;
      return;
    }
    oncancel();
  });
</script>

<svelte:window onkeydown={saveEditKey} />

<!-- A sibling of `.pop`, not a wrapper, so a click inside the panel never
     reaches this button. -->
<button class="scrim" aria-label="Cancel" onclick={clickedOutside}></button>

<div
  class="pop"
  class:dragging
  bind:this={panelEl}
  role="dialog"
  aria-modal="true"
  aria-label={initial.isEdit ? 'Edit event' : 'New event'}
  style="top:{pos.top}px; left:{pos.left}px"
  onpointerdowncapture={onPanelPointerDownCapture}
>
  <!-- Quiet grip strip along the top edge: sticky so it stays reachable when
       the form scrolls, hidden from screen readers and keyboard focus. -->
  <div
    class="dragbar"
    class:dragging
    bind:this={dragbarEl}
    aria-hidden="true"
    onpointerdown={startDrag}
    onpointermove={moveDrag}
    onpointerup={endDrag}
    onpointercancel={endDrag}
    onlostpointercapture={endDrag}
  ></div>
  <form
    bind:this={formEl}
    onsubmit={(e) => {
      e.preventDefault();
      save();
    }}
    oninput={() => {
      error = null;
      invalidField = null;
    }}
  >
    <!-- The reference's headline gesture (macOS Calendar, 2026-08-28): the
         title reads as a heading and the calendar is the colour dot at its
         right, expanding to the account-grouped list. `aria-label` keeps the
         name the visible "Title" label used to provide. -->
    <div class="titlerow">
      <input class="title" aria-label="Title" bind:this={titleEl} bind:value={value.title}
             placeholder="Add a title" />
      <CalendarPicker
        calendars={movable}
        value={value.calendarId}
        disabled={initial.isEdit && movable.length < 2}
        disabledReason="There is no other calendar on this account to move this event to"
        bind:open={calOpen}
        onpick={(id) => {
          value.calendarId = id;
          // A series moves whole or not at all — `update_event` refuses any
          // other scope (`MOVE_ONE_OCCURRENCE`), because neither Google's
          // move nor a CalDAV collection can re-file one occurrence and
          // leave its siblings behind. Chosen here rather than refused after
          // Save: the radios below go with it, so what is on screen is what
          // will happen.
          if (showScope && id !== initial.calendarId) scope = 'all';
        }}
      />
    </div>

    <div class="card">
    <label class="allday">
      <!-- Not `bind:checked`: what a flick does is a rule with specs on it,
           and it lives in `toggledAllDay` so those specs exercise the real
           thing rather than a copy of it. See §7.2. -->
      <input
        type="checkbox"
        checked={value.isAllDay}
        onchange={(e) => (value = toggledAllDay(value, e.currentTarget.checked))}
      />
      All day
    </label>

    <div class="when">
      <label class="field">
        <span class="lab">{value.isAllDay ? 'First day' : 'Date'}</span>
        <DateField label={value.isAllDay ? 'First day' : 'Date'} bind:open={startDateOpen} value={value.date} onchange={(v) => moveStartDate(v)} />
      </label>
      {#if !value.isAllDay}
        <label class="field">
          <span class="lab">Start</span>
          <!-- Marked, not only described: `aria-invalid` puts the answer on the
               field it is about, which for a time that does not exist is the
               whole difficulty — nothing else on the form looks wrong. -->
          <!-- `TimeField`, the task editor's own (#111): one time picker for
               the calendar and the tasks. Typed in either clock or picked
               from the list, shown in the app's clock setting, stored as
               `HH:MM`; `live` so the grid's draft follows the typing. -->
          <TimeField label="Start" bind:value={value.start} bind:open={startTimeOpen}
                     bind:invalid={startTimeBad} required live
                     flagged={invalidField === 'start'} />
        </label>
      {/if}
      <label class="field">
        <!-- Always present, in both modes. Without it a multi-day all-day
             event — a trip, somebody's leave — collapses to a single day the
             moment it is saved, and `sendUpdates=all` mails everyone about it.
             For an all-day event this is the *inclusive* last day; see
             `EventFormValue.endDate`. -->
        <span class="lab">{value.isAllDay ? 'Last day' : 'End date'}</span>
        <DateField label={value.isAllDay ? 'Last day' : 'End date'} bind:open={endDateOpen} bind:value={value.endDate} />
      </label>
      {#if !value.isAllDay}
        <label class="field">
          <span class="lab">End</span>
          <!-- Each time in the list says how long the event would be, while
               it ends on the day it starts. -->
          <TimeField label="End" bind:value={value.end} bind:open={endTimeOpen}
                     bind:invalid={endTimeBad} required live
                     flagged={invalidField === 'end'}
                     note={value.endDate === value.date ? (slot) => durationNote(value.start, slot) : null} />
        </label>
      {/if}
    </div>

    {#if zwhen}
      <!-- What these times read as on the second clock, when settings name
           one — the other half of the gutter's feature, at the moment it
           matters most: typing a time for somebody who lives in that zone. -->
      <p class="zwhen" data-testid="second-zone">
        {zwhen.start}–{zwhen.end} <span>{zwhen.label}</span>
      </p>
    {/if}
    </div>

    <div class="card">
    <label class="field addplace">
      <span class="lab">Location</span>
      <input
        bind:value={value.location}
        placeholder="Add a location"
        oninput={() => {
          locDismissed = false;
          locHi = -1;
          schedulePlaceSearch();
        }}
        onkeydown={(e) => {
          if (e.key === 'ArrowDown' && locHits.length > 0) {
            e.preventDefault();
            locHi = (locHi + 1) % locHits.length;
            return;
          }
          if (e.key === 'ArrowUp' && locHits.length > 0) {
            e.preventDefault();
            locHi = (locHi - 1 + locHits.length) % locHits.length;
            return;
          }
          if (e.key === 'Escape' && locHits.length > 0) {
            e.stopPropagation();
            locDismissed = true;
            locHi = -1;
            locHits = [];
            return;
          }
          if (e.key === 'Enter' && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey) {
            const typed = (value.location ?? '').trim();
            const picked = locHi >= 0
              ? locHits[locHi]
              : locHits.length === 1 && locHits[0].label !== typed
                ? locHits[0]
                : undefined;
            if (picked) {
              e.preventDefault();
              pickPlace(picked);
            }
          }
        }}
      />
      {#if locHits.length > 0}
        <div class="lsuggest" role="listbox" aria-label="Places">
          {#each locHits as h, i (h.label)}
            <button type="button" role="option" aria-selected={i === locHi}
                    class:hi={i === locHi} onclick={() => pickPlace(h)}>
              {h.label}
            </button>
          {/each}
        </div>
      {/if}
    </label>

    <div class="field video" role="group" aria-label="Video call">
      <span class="lab">Video call</span>
      <div class="videorow">
        <select
          aria-label="Add video call"
          value={videoChoice}
          onchange={(e) => chooseVideoCall(e.currentTarget.value)}
        >
          <option value="none">Add Video Call</option>
          <option value="googleMeet" disabled={provider !== 'google'}>Google Meet</option>
          <option value="zoom">Zoom</option>
          {#if videoChoice === 'other'}
            <option value="other">Existing video call</option>
          {/if}
        </select>
        {#if value.videoCall?.uri}
          <a href={value.videoCall.uri} target="_blank" rel="noopener noreferrer"
             onclick={(e) => { e.preventDefault(); if (value.videoCall?.uri) void openLink(value.videoCall.uri).catch(() => {}); }}>Open ↗</a>
        {/if}
      </div>
      {#if videoChoice === 'googleMeet' && value.videoCall?.uri === null}
        <p class="videohint">A unique Google Meet link will be generated when you save.</p>
      {:else if videoChoice === 'zoom'}
        <div class="zoomrow">
          <input
            type="url"
            aria-label="Zoom meeting link"
            aria-invalid={invalidField === 'video' ? 'true' : undefined}
            placeholder={zoomCanCreate ? 'Existing Zoom link (optional)' : 'https://zoom.us/j/…'}
            value={zoomDraft}
            oninput={(e) => updateZoomCall(e.currentTarget.value)}
          />
          <a href="https://zoom.us/meeting/schedule" target="_blank" rel="noopener noreferrer"
             onclick={(e) => { e.preventDefault(); void openLink('https://zoom.us/meeting/schedule').catch(() => {}); }}
            >Schedule ↗</a
          >
        </div>
        {#if zoomCanCreate && zoomDraft.trim() === ''}
          <p class="videohint">A unique Zoom meeting will be created when you save.</p>
        {:else if zoomCanCreate}
          <p class="videohint">This existing Zoom link will be used; clear it to create a new meeting.</p>
        {:else if zoomStatus?.configured}
          <p class="videohint">Connect Zoom in Settings → Accounts, or paste an existing link.</p>
        {:else}
          <p class="videohint">Configure Zoom in Settings → Accounts, or paste an existing link.</p>
        {/if}
      {:else if videoChoice === 'other'}
        <p class="videohint">This event’s existing video call will be preserved.</p>
      {/if}
    </div>
    </div>

    <!-- The event's popup reminders, as rows (reminders spec §3). Whether a
         save carries them at all is `toEventInput`'s unchanged-means-absent
         rule; nothing here decides that. The `email` rows are deliberately
         not rendered — Google sends those — but they count toward Google's
         cap of 5, which is why the add control reads the sum. -->
    <div class="field card" role="group" aria-label="Reminders">
      <span class="lab">Notify</span>
      <div class="reminders">
        {#each value.popupReminders as _, i}
          <div class="reminder">
            <span>Notify me</span>
            <input
              type="number"
              min="0"
              max={reminderMax(reminderUnitOf(value.popupReminders[i]))}
              aria-label="Reminder amount"
              value={reminderAmountOf(value.popupReminders[i])}
              onchange={(e) => setReminder(i, (e.currentTarget as HTMLInputElement).valueAsNumber,
                                           reminderUnitOf(value.popupReminders[i]))}
            />
            <select
              aria-label="Reminder unit"
              value={reminderUnitOf(value.popupReminders[i])}
              onchange={(e) => setReminder(i, reminderAmountOf(value.popupReminders[i]),
                                           (e.currentTarget as HTMLSelectElement).value)}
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
              aria-label="Remove reminder"
              onclick={() => {
                value.popupReminders = value.popupReminders.filter((_, j) => j !== i);
              }}
            >⊗</button>
          </div>
        {/each}
        {#if value.popupReminders.length + value.emailReminders.length < 5}
          <button
            type="button"
            class="remind"
            onclick={() => {
              value.popupReminders = [...value.popupReminders, 15];
            }}
          >+ Add notification</button>
        {/if}
        {#if !initial.isEdit && value.popupReminders.length === 0}
          <!-- Untouched means absent means the calendar's defaults (spec §3)
               — said, rather than left to be guessed. -->
          <span class="remhint">Your calendar’s default reminders apply</span>
        {/if}
      </div>
    </div>

    <!-- How the event shows to others: whether it blocks time on a free/busy
         lookup, and who may see its details. Saved only when changed, by the
         same rule as every other field (`toEventInput`). Confidential is a
         visibility other apps can set and this one cannot, so it is offered
         disabled, the Repeat select's Custom pattern below: visible, kept on
         save, and left behind only by choosing something else. -->
    <div class="card showas">
      <label class="field">
        <span class="lab">Show as</span>
        <select aria-label="Show as" bind:value={value.showAs}>
          <option value="busy">Busy</option>
          <option value="free">Free</option>
        </select>
      </label>
      <label class="field">
        <span class="lab">Visibility</span>
        <select aria-label="Visibility" bind:value={value.visibility}>
          {#if initial.visibility === 'confidential'}
            <option value="confidential" disabled>Confidential</option>
          {/if}
          <option value="default">Default</option>
          <option value="public">Public</option>
          <option value="private">Private</option>
        </select>
      </label>
    </div>

    <label class="field card">
      <span class="lab">Description</span>
      <!-- A textarea, and never anything rendered. Descriptions arrive from
           whoever created the event — anyone who knows the user's email can put
           one on their calendar — and this one round-trips byte for byte:
           stripping or unescaping it on the way in would quietly rewrite what
           the user typed and then save the rewrite back. -->
      <textarea rows="3" bind:value={value.description}></textarea>
    </label>

    <div class="card">
    <label class="field">
      <!-- `aria-label`, even though the wrapping `<label>` already names it:
           a label that wraps a `<select>` also wraps every `<option>`, so its
           text content would carry the whole list with it. -->
      <span class="lab">Repeat</span>
      <select aria-label="Repeat" bind:value={value.repeat}>
        {#if isCustom}
          <!-- Disabled, not absent: the user has to be able to see the rule
               they would be replacing. It cannot be chosen because OmaCal has
               no way to author it — `write::rrule_for` has no entry for it —
               so picking anything else is the only way out, and doing so is an
               explicit overwrite. The select itself stays enabled for exactly
               that reason. -->
          <option value={CUSTOM_REPEAT} disabled>Custom · {customWords}</option>
        {/if}
        {#each REPEAT_OPTIONS as [key, label] (key)}
          <option value={key}>{label}</option>
        {/each}
      </select>
    </label>
    {#if takesInterval(value.repeat)}
      <!-- "Every 2 weeks" (#181). Not for Every weekday, which is already a
           cadence: every other week on weekdays is Weekly with five days. No
           `min`/`max` on the input, as with the count below — the browser's
           own bubble would refuse the save in its words instead of ours. -->
      <div class="repeatendfield">
        <span class="lab">Every</span>
        <label class="aftercount">
          <input
            type="number"
            step="1"
            aria-label="Repeat every"
            aria-invalid={invalidField === 'repeatInterval' ? 'true' : undefined}
            bind:value={value.repeatInterval}
          />
          <span>{INTERVAL_UNITS[value.repeat][value.repeatInterval === 1 ? 0 : 1]}</span>
        </label>
      </div>
    {/if}
    {#if value.repeat === 'weekly'}
      <div class="weekdayfield">
        <span class="lab">Repeat on</span>
        <div class="weekdayrow" role="group" aria-label="Repeat on">
          {#each WEEKDAY_OPTIONS as day (day.code)}
            <button
              type="button"
              class:active={value.weeklyDays.includes(day.code)}
              aria-label={day.name}
              aria-pressed={value.weeklyDays.includes(day.code)}
              title={day.name}
              onclick={() => (value = toggledWeeklyDay(value, day.code))}
            >{day.short}</button>
          {/each}
        </div>
      </div>
    {/if}
    {#if value.repeat !== 'never' && value.repeat !== CUSTOM_REPEAT}
      <div class="repeatendfield">
        <span class="lab">Ends</span>
        <div class="repeatendrow">
          <select
            aria-label="Repeat ends"
            value={value.repeatEnd.kind}
            onchange={(e) => chooseRepeatEnd(e.currentTarget.value)}
          >
            <option value="never">Never</option>
            <option value="on">On date</option>
            <option value="after">After</option>
          </select>
          {#if value.repeatEnd.kind === 'on'}
            <DateField label="Repeat end date" bind:open={repeatEndOpen} bind:value={value.repeatEnd.date} />
          {:else if value.repeatEnd.kind === 'after'}
            <label class="aftercount">
              <input
                type="number"
                step="1"
                aria-label="Number of occurrences"
                aria-invalid={invalidField === 'repeatEnd' ? 'true' : undefined}
                bind:value={value.repeatEnd.count}
              />
              <span>occurrences</span>
            </label>
          {/if}
        </div>
      </div>
    {/if}
    {#if isCustom}
      <p class="hint">
        OmaCal cannot write this rule. Choosing any other option replaces it.
      </p>
    {/if}
    </div>

    {#if showScope}
      <div class="scope" role="radiogroup" aria-label="Apply to">
        <label>
          <input type="radio" name="scope" checked={scope === 'this'} disabled={movingCalendar}
                 onchange={() => (scope = 'this')} />
          This event
        </label>
        <label>
          <input type="radio" name="scope" checked={scope === 'following'} disabled={movingCalendar}
                 onchange={() => (scope = 'following')} />
          This and following
        </label>
        <label>
          <input type="radio" name="scope" checked={scope === 'all'} onchange={() => (scope = 'all')} />
          All events
        </label>
      </div>
      {#if movingCalendar}
        <p class="hint" data-testid="move-series-note">
          Another calendar was chosen, and a series moves whole: this applies
          to every occurrence.
        </p>
      {:else if scope === 'all'}
        <p class="hint" data-testid="all-events-note">
          All events shifts the whole series: moving this one from 09:00 to
          10:00 moves every occurrence an hour later, earlier ones included. It
          does not move them all onto this date.
        </p>
      {/if}
    {/if}

    <!-- **Both paths.** This was edit-only for as long as `create_impl`
         refused a create carrying guests — a form offering what the write path
         refuses can only disappoint. Both are gone: the create path builds its
         attendee array through the same `attendees_for_edit` the edit path
         uses, and Save asks the same notify question.

         On a create `organizerEmail` and `selfEmail` are null, so every row is
         removable and neither the "(you)" marker nor the self-removal hint
         appears. All three are right — there is no organizer row and no self
         row on an event that does not exist yet. -->
    <!-- CalDAV shows the same editor under its own name (issue #114). What
         differs is not the list but what happens to it: Google mails an
         invitation, CalDAV writes an ATTENDEE line and tells nobody, which is
         what the note below the list says out loud. -->
    <div class="guests card" data-testid="guests">
      <span class="lab">{provider === 'caldav' ? 'Attendees' : 'Guests'}</span>
      <ul>
        {#each value.guests as g (g.email)}
          {@const isSelf = g.email.toLowerCase() === (value.selfEmail ?? '').toLowerCase()}
          {@const isOrg = isOrganizerGuest(g.email, value.organizerEmail)}
          <li class="guest" data-guest={g.email}>
            <span class="addr" title={g.email}>{g.email}{guestRoleSuffix(isSelf, isOrg)}</span>
            {#if provider === 'caldav'}
              <!-- §114: `CN` is separate from the address, and on an address
                   with no readable half (`urn:uuid:…`) it is the only thing
                   anybody can read. Editable per row, because a name typed
                   once is a name that can be got wrong once. -->
              <input
                class="cn"
                aria-label="Name: {g.email}"
                placeholder="Name"
                value={g.displayName ?? ''}
                oninput={(e) => (value.guests = renamedGuest(value.guests, g.email, e.currentTarget.value))}
              />
            {:else if g.displayName}
              <span class="cn-shown">{g.displayName}</span>
            {/if}
            <label class="opt">
              <!-- §4. The one field of somebody else's row this form may
                   author — everything else about them is echoed back from
                   what is stored. -->
              <input
                type="checkbox"
                aria-label="Optional: {g.email}"
                checked={g.optional}
                onchange={() => (value.guests = toggledGuestOptional(value.guests, g.email))}
              />
              Optional
            </label>
            <!-- §5: the organizer is absent from this control rather than
                 disabled in it. Google refuses the removal, so offering it
                 produces a save that fails for a reason nothing explains. -->
            {#if removableGuest(g.email, value.organizerEmail)}
              <button
                type="button"
                class="x"
                aria-label={isSelf ? 'Remove yourself from this event' : `Remove ${g.email}`}
                onclick={() => (value.guests = removeGuest(value.guests, g.email))}
              >×</button>
            {/if}
          </li>
        {/each}
      </ul>
      <div class="addguest">
        <input
          aria-label={provider === 'caldav' ? 'Add attendee' : 'Add guest'}
          placeholder={provider === 'caldav' ? 'name@example.com or urn:uuid:…' : 'name@example.com'}
          bind:value={draft}
          aria-invalid={invalidField === 'guest' ? 'true' : undefined}
          oninput={() => {
            listDismissed = false;
            hi = -1;
          }}
          onkeydown={(e) => {
            // The list's keys first, so arrows walk it and Escape closes it
            // rather than the whole form (`stopPropagation` is what keeps
            // the window-level `escapeCloses` from hearing the same press).
            if (e.key === 'ArrowDown' && guestMatches.length > 0) {
              e.preventDefault();
              hi = (hi + 1) % guestMatches.length;
              return;
            }
            if (e.key === 'ArrowUp' && guestMatches.length > 0) {
              e.preventDefault();
              hi = (hi - 1 + guestMatches.length) % guestMatches.length;
              return;
            }
            if (e.key === 'Escape' && guestMatches.length > 0) {
              e.stopPropagation();
              listDismissed = true;
              hi = -1;
              return;
            }
            // This field is inside the `<form>`, so an unhandled Return
            // submits it — saving an event with a half-typed guest list, and
            // on an event with guests opening the notify choice for a change
            // nobody had finished making. With a row highlighted, Return is
            // that row; otherwise `addTyped` decides — the sole offer if
            // there is one, and what was typed if there is not.
            if (e.key === 'Enter' && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey) {
              e.preventDefault();
              const picked = hi >= 0 ? guestMatches[hi] : undefined;
              if (picked) pickGuest(picked);
              else addTyped();
            }
          }}
        />
        <button type="button" onclick={addTyped}>Add</button>
        {#if guestMatches.length > 0}
          <!-- The same shape as Settings' timezone list, for the same job:
               what is typed, completed from what is known — here, the
               people this calendar has already met. -->
          <div class="gsuggest" role="listbox" aria-label="People and contacts">
            {#each guestMatches as p, i (p.email)}
              <button type="button" role="option" aria-selected={i === hi}
                      class:hi={i === hi} onclick={() => pickGuest(p)}>
                {#if p.display_name}<b>{p.display_name}</b> <span class="gmail">{p.email}</span>{:else}{p.email}{/if}
              </button>
            {/each}
          </div>
        {/if}
      </div>
      {#if selfOnEvent}
        <!-- §5. Removing yourself takes you off the event; declining keeps
             you on it and tells the organizer. The control above names what
             it does, and this says what it is not — between them, nothing on
             this form reads as an RSVP. -->
        <p class="hint" data-testid="self-guest-hint">
          Removing yourself takes you off the event. That is not the same as
          declining — to say you cannot come, use the event's RSVP buttons.
        </p>
      {/if}
      {#if provider === 'caldav'}
        <!-- The sentence this feature stands or falls on. Adding somebody here
             records that they are a participant; it does not tell them. A
             server doing CalDAV scheduling (RFC 6638) may send the invitation
             itself, which is the server's decision and not this app's, and
             saying so is better than letting a user find out either way. -->
        <p class="hint" data-testid="attendee-hint">
          Attendees are recorded on the event. OmaCal does not send
          invitations; a server that handles scheduling may.
        </p>
      {/if}
    </div>

    {#if guests > 0 && provider === 'google'}
      <!-- What used to say "Saving will notify N guests." It cannot say that
           any more: §3 makes it a choice, and the buttons on the panel Save
           opens are where the choice is made. -->
      <p class="notice" data-testid="guest-notice">
        {guests} guest{guests === 1 ? '' : 's'} can be told by email, or not. {verb} asks.
      </p>
    {/if}

    {#if error}<p class="err" data-testid="form-error">{error}</p>{/if}

    <div class="actions">
      {#if onimport}
        <button type="button" class="ghost import" onclick={onimport}>Import .ics…</button>
      {/if}
      <button type="button" class="ghost" onclick={oncancel}>Cancel</button>
      <!-- Deliberately never disabled by validity. A Save that does nothing
           when clicked leaves the user guessing which field is wrong; a Save
           that answers is the whole point of refusing inline. -->
      <button type="submit" class="primary">{verb}</button>
    </div>
  </form>
</div>

<!-- Over the form, not instead of it: Cancel returns to a panel with
     everything still typed into it, which is why the form stays mounted. -->
{#if asking}
  <SaveConfirm
    guests={guests}
    {reach}
    {verb}
    notifyFirst={verb === 'Create' || rescheduled}
    title={value.title.trim() === '' ? '(no title)' : value.title}
    {anchor}
    onconfirm={confirmSave}
    oncancel={() => (asking = null)}
  />
{/if}

<style>
  .scrim { position: fixed; inset: 0; background: none; border: 0; cursor: default; z-index: 40; }

  /* `scroll-padding-top` is the strip's height plus a little air: without it
     Shift+Tab up a scrolled form parks the field it lands on under the strip.
     WebKit reveals a text field's caret rather than its box, hence the 8px. */
  .pop { position: fixed; z-index: 41; width: 348px; max-height: 80vh; overflow-y: auto;
         scroll-padding-top: 26px;
         background: var(--surface); border: 1px solid var(--hairline);
         border-radius: 10px; padding: 0; box-shadow: 0 8px 28px rgba(0, 0, 0, .45);
         font-size: 12px; color: var(--text); }
  .pop.dragging { user-select: none; -webkit-user-select: none; }

  .dragbar { position: sticky; top: 0; z-index: 2; height: 18px;
             display: flex; align-items: center; justify-content: center;
             background: var(--surface); cursor: grab;
             touch-action: none; user-select: none; -webkit-user-select: none; }
  .dragbar::before { content: ''; width: 32px; height: 3px; border-radius: 999px;
                     background: color-mix(in srgb, var(--muted) 40%, transparent); }
  .dragbar:hover::before, .dragbar.dragging::before {
    background: color-mix(in srgb, var(--muted) 75%, transparent); }
  .dragbar.dragging { cursor: grabbing; }

  /* A brief entrance, not a production: the panel settles rather than pops.
     Transform only, so the placement measured in onMount is never disturbed. */
  @media (prefers-reduced-motion: no-preference) {
    .pop { animation: pop-in .12s ease-out; }
  }
  @keyframes pop-in {
    from { opacity: 0; transform: scale(.98) translateY(3px); }
  }

  form { display: flex; flex-direction: column; gap: 8px; padding: 2px 14px 12px; }

  /* The reference's grouped blocks: each card is one question the form asks
     — when, where, notify, how it shows, what, how often, who. Wrappers and paint only;
     every control inside keeps its name and its rules. */
  .card { display: flex; flex-direction: column; gap: 8px; padding: 9px 10px;
          border-radius: 8px;
          background: color-mix(in srgb, var(--text) 4%, transparent); }

  .titlerow { display: flex; align-items: center; gap: 8px; }
  .titlerow .title { flex: 1; font-size: 15px; font-weight: 600;
                     background: none; border: 0; border-radius: 0;
                     padding: 2px 0; }
  .titlerow .title:focus { outline: none;
                           box-shadow: inset 0 -1.5px 0 var(--accent); }

  .field { display: flex; flex-direction: column; gap: 3px; min-width: 0; }
  /* Two short selects, side by side: each holds a word or two, and a row
     apiece would make the card taller than the question it asks. */
  .card.showas { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; }
  .lab { font-size: 9.5px; color: var(--muted); letter-spacing: .05em; }

  .reminders { display: flex; flex-direction: column; gap: 4px; align-items: flex-start; }
  .reminder { display: flex; align-items: center; gap: 5px; width: 100%; font-size: 12px; }
  .reminder input[type='number'] { width: 56px; flex: none; }
  .reminder select { width: auto; flex: none; }
  .unremind { font: inherit; font-size: 13px; color: var(--muted); cursor: pointer;
              background: none; border: 0; padding: 0 2px; margin-left: auto; }
  .unremind:hover { color: var(--text); }
  .remind { font: inherit; font-size: 11px; color: var(--muted); cursor: pointer;
            background: none; border: 1px solid var(--hairline); border-radius: 5px;
            padding: 2px 7px; }
  .remhint { font-size: 10px; color: var(--muted); opacity: .8; }

  /* Not the checkboxes or radios: those are drawn app-wide in app.css, and
     a scoped rule outranks it — this one, left to match every input, turned
     the all-day box into a padded pill with no tick (2026-09-02). The
     exemption sits in `:where()` so it weighs nothing: as two `:not()`s it
     raised this rule to (0,3,1), and the defaults it sets beat every
     narrower rule below that tied or trailed it — the reminder's amount and
     the repeat's count went full width, and the form scrolled sideways
     (2026-10-01). */
  input:where(:not([type='checkbox'], [type='radio'])), select, textarea {
    font: inherit; font-size: 12px; color: var(--text);
    background: color-mix(in srgb, var(--text) 5%, transparent);
    border: 1px solid var(--hairline); border-radius: 5px;
    padding: 4px 6px; min-width: 0; width: 100%; box-sizing: border-box;
  }
  input:where(:not([type='checkbox'], [type='radio'])):focus, select:focus, textarea:focus { outline: 1px solid var(--accent); outline-offset: -1px; }
  /* The appearance/chevron rule is global now — App.svelte, and fix/56's
     commit message for why. Only the background shorthand's reset needs
     compensating here: it clears the global background-image, so the chevron
     longhands are restated after it. */
  select {
    padding-right: 22px;
    background-image:
      linear-gradient(45deg, transparent 50%, var(--muted) 50%),
      linear-gradient(135deg, var(--muted) 50%, transparent 50%);
    background-position: calc(100% - 13px) 55%, calc(100% - 8px) 55%;
    background-size: 5px 5px, 5px 5px;
    background-repeat: no-repeat;
  }
  select:disabled { opacity: .6; }

  textarea { resize: vertical; line-height: 1.45; }

  .weekdayfield { display: flex; flex-direction: column; gap: 4px; }
  .weekdayrow { display: grid; grid-template-columns: repeat(7, 1fr); gap: 4px; }
  /* `font: inherit` and then the longhands: a single `font: 600 11px/1 inherit`
     is dropped by every engine, `inherit` being a whole value and never a
     family, which left these days in the engine's button font (2026-12-16). */
  .weekdayrow button { min-width: 0; height: 28px; padding: 0; border-radius: 999px;
                       border: 1px solid var(--hairline); color: var(--muted);
                       background: color-mix(in srgb, var(--text) 3%, transparent);
                       font: inherit; font-size: 11px; font-weight: 600; line-height: 1;
                       cursor: pointer; }
  .weekdayrow button:hover { color: var(--text); border-color: var(--muted); }
  .weekdayrow button.active { color: var(--on-accent); border-color: var(--accent-fill);
                              background: var(--accent-fill); }

  .repeatendfield { display: flex; flex-direction: column; gap: 4px; }
  .repeatendrow { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1.5fr);
                  align-items: center; gap: 6px; }
  .repeatendrow > select:only-child { grid-column: 1 / -1; }
  .aftercount { display: flex; align-items: center; gap: 5px; min-width: 0;
                color: var(--muted); font-size: 10px; }
  .aftercount input { width: 58px; flex: none; }

  .videorow, .zoomrow { display: flex; align-items: center; gap: 7px; }
  .videorow select, .zoomrow input { flex: 1; min-width: 0; }
  .videorow a, .zoomrow a { flex: none; color: var(--muted); font-size: 10.5px;
                            text-decoration: none; }
  .videorow a:hover, .zoomrow a:hover { color: var(--text); }
  .videohint { margin: 0; color: var(--muted); font-size: 9.5px; line-height: 1.4; }

  .allday { display: flex; align-items: center; gap: 6px; font-size: 11.5px; color: var(--muted); cursor: pointer; }

  /* Two per row, so a date and its time read as one thing. */
  .when { display: grid; grid-template-columns: 1fr 1fr; gap: 6px 8px; }

  /* The second clock's reading, in the hint's own quiet voice — information
     beside the fields, never a field. Tabular digits so the line holds still
     while the times under it are typed. */
  .zwhen { margin: 0; font-size: 11px; color: var(--muted);
           font-variant-numeric: tabular-nums; }
  .zwhen span { font-size: 9px; letter-spacing: .04em; opacity: .85; }

  .scope { display: flex; flex-direction: column; gap: 4px; font-size: 11px; color: var(--muted); }
  .scope label { display: flex; align-items: center; gap: 6px; cursor: pointer; }

  .hint { font-size: 10px; color: var(--muted); opacity: .85; line-height: 1.45; margin: 0; }

  .guests { display: flex; flex-direction: column; gap: 4px; min-width: 0; }
  .guests ul { list-style: none; margin: 0; padding: 0; display: flex;
               flex-direction: column; gap: 3px; }
  .guest { display: flex; align-items: center; gap: 6px; font-size: 11px; min-width: 0; }
  /* The address takes what is left and truncates rather than wrapping: a long
     one would otherwise push the two controls beside it off the panel. */
  /* The name sits beside the address it names, and gives way to it when the
     row is narrow: an address identifies, a name only helps. */
  .cn { min-width: 0; flex: 1 1 7rem; }
  .cn-shown { color: var(--muted); overflow: hidden; text-overflow: ellipsis; }
  .addr { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis;
          white-space: nowrap; }
  .opt { display: flex; align-items: center; gap: 4px; color: var(--muted);
         font-size: 10px; cursor: pointer; flex: none; }
  .x { flex: none; font: inherit; font-size: 13px; line-height: 1; cursor: pointer;
       background: none; border: 0; color: var(--muted); padding: 0 2px; }
  .x:hover { color: var(--text); }

  .addguest { display: flex; gap: 6px; position: relative; }
  /* The timezone list's clothes (see SettingsModal's .tzlist), floated:
     inside a popover the list must overlay the rows beneath it rather than
     push the footer's buttons out of reach. */
  .gsuggest { position: absolute; top: calc(100% + 2px); left: 0; right: 0;
              z-index: 5; display: flex; flex-direction: column; gap: 1px;
              padding: 3px; border: 1px solid var(--hairline); border-radius: 6px;
              background: var(--surface); box-shadow: 0 8px 24px rgba(0, 0, 0, .35); }
  .gsuggest button { font: inherit; font-size: 12px; color: var(--text); cursor: pointer;
                     background: none; border: 0; border-radius: 4px;
                     padding: 4px 8px; text-align: left; }
  .gsuggest button:hover, .gsuggest button.hi {
    background: color-mix(in srgb, var(--text) 7%, transparent); }
  .gsuggest b { font-weight: 600; }
  .gsuggest .gmail { color: var(--muted); margin-left: 4px; }
  .addplace { position: relative; }
  .lsuggest { position: absolute; top: calc(100% + 2px); left: 0; right: 0;
              z-index: 5; display: flex; flex-direction: column; gap: 1px;
              padding: 3px; border: 1px solid var(--hairline); border-radius: 6px;
              background: var(--surface); box-shadow: 0 8px 24px rgba(0, 0, 0, .35); }
  .lsuggest button { font: inherit; font-size: 12px; color: var(--text); cursor: pointer;
                     background: none; border: 0; border-radius: 4px;
                     padding: 4px 8px; text-align: left; }
  .lsuggest button:hover, .lsuggest button.hi {
    background: color-mix(in srgb, var(--text) 7%, transparent); }
  .addguest button { flex: none; font: inherit; font-size: 11px; cursor: pointer;
                     border-radius: 5px; padding: 4px 10px;
                     border: 1px solid var(--hairline); background: none; color: var(--muted); }

  .notice { font-size: 10.5px; color: var(--text); line-height: 1.4; margin: 0;
            padding: 6px 8px; border-radius: 5px;
            background: color-mix(in srgb, var(--text) 6%, transparent); }

  .err { font-size: 10.5px; line-height: 1.4; margin: 0; padding: 6px 8px; border-radius: 5px;
         color: var(--error); background: color-mix(in srgb, var(--error) 9%, transparent); }

  .actions { display: flex; gap: 6px; justify-content: flex-end; margin-top: 2px; }
  .actions button { font: inherit; font-size: 11.5px; cursor: pointer;
                    border-radius: 6px; padding: 5px 12px; border: 1px solid var(--hairline); }
  .ghost { background: none; color: var(--muted); }
  /* Not a step of saving this event, so it stands apart from Cancel and Save
     at the row's other end. */
  .actions .import { margin-right: auto; border-color: transparent; padding-left: 4px; }
  .primary { background: var(--accent-fill); border-color: var(--accent-fill); color: var(--on-accent); }
</style>
