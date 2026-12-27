<!-- ui/src/lib/EventPopover.svelte -->
<script lang="ts">
  import { formatDate } from './datefmt';
  import { dateFormat } from './date.svelte';
  import { meetingUrl } from './location';
  import type { EventCopy } from './api';
  import { calendarInk, type Calendar } from './calendars';
  import { eventLink, exportEvent, openConference, openEventLink, openLink, openLocation } from './api';
  import { locationClick } from './locationclick.svelte';
  import { clockFormat } from './clock.svelte';
  import { formatClock, secondClock } from './timefmt';
  import { secondZone } from './secondzone.svelte';
  import { onDestroy, onMount, tick } from 'svelte';
  import { escapeCloses } from './dismiss.svelte';
  import { placePopover, type Rect } from './position';
  import { descriptionSegments } from './sanitize';
  import { occurrenceDate, ruleInWords } from './eventform';
  import { guestRoleSuffix, humanOrganizerEmail, isOrganizerGuest } from './organizer';
  import { leftOutByYourNo } from './owndecline';
  import { respondToEvent, type Attendee, type EventDetail } from './eventdetail';
  import { pendingResponse, responsePending, responseFailure, dismissResponseFailure, showResponseFailuresHere } from './responses.svelte';
  import { isPending } from './pending.svelte';
  import { focusInitialChoice, handleChoiceKey } from './choicefocus';
  import { EVENT_SHORTCUT_LIST, type EventShortcutId, shortcutKeyFor } from './shortcuts';
  import { canHide } from './hidden';

  let {
    detail,
    anchor,
    occurrenceStartMs,
    occurrenceEndMs,
    onclose,
    onresponded,
    onedit,
    ondelete,
    onhide,
    oncopy,
    ondone,
    onduplicate,
    copies = [],
    calendars = [],
    onchoosecopy = null,
  }: {
    detail: EventDetail;
    anchor: Rect;
    /** The clicked block's own `start_ms` — see `eventdetail.ts`'s
     *  `respondToEvent` doc comment for why this can never be
     *  `detail.start_ms`. Threaded through from `WeekGrid` alongside
     *  `anchor`, both sourced from the same `UiEvent`. */
    occurrenceStartMs: number;
    /** The clicked block's own `end_ms`, and here for the same reason its
     *  start is: `detail.end_ms` is the **master's** for a series, so a
     *  standup shown from `detail` reads the DTSTART's clock — an hour out
     *  from the block on the grid beside it for every occurrence on the far
     *  side of a daylight-saving transition, and on the master's date for
     *  every occurrence at all. Both call sites already hold this value; they
     *  build an `{ detail, startMs, endMs }` occurrence out of it for Edit and
     *  Delete. Required, not optional, so a third call site cannot quietly
     *  reintroduce the master's times by omission. */
    occurrenceEndMs: number;
    onclose: () => void;
    /** Told the response that just landed, so the caller can restyle the
     *  block that was clicked without waiting for the next sync — the
     *  backend deliberately leaves `detail` itself unchanged after a "this
     *  one" RSVP against a bare master (see `respond_to_event`'s own
     *  comment), so nothing here can be read back off `detail`. Required,
     *  not optional: it is the only channel the clicked block ever gets
     *  told a response landed, and a caller that silently omits it gets a
     *  grid that never restyles — the exact staleness this task exists to
     *  close. */
    onresponded: (response: 'accepted' | 'tentative' | 'declined') => void;
    /** Asked to open the event form on the block this popover was opened for.
     *  This component deliberately neither owns the form nor calls
     *  `updateEvent` itself: both need the *clicked block's* own `start_ms`,
     *  which lives one layer out with the `UiEvent` it came from, and
     *  `detail.start_ms` — the only start this component has — is precisely
     *  the value that must never reach a write. See `eventdetail.ts`.
     *
     *  Required, not optional, for the same reason `onresponded` is: a caller
     *  that quietly omitted it would render an Edit button that does nothing. */
    onedit: () => void;
    /** Asked to confirm and perform a delete, for the same block and for the
     *  same reason `onedit` is asked rather than done here. Nothing is deleted
     *  by clicking this: the caller owns the confirmation, which has three
     *  scopes, a guest count and no undo behind it. */
    ondelete: () => void;
    /** Asked to hide this event without answering it (`hidden.ts`): offered
     *  on an invitation only, and the caller owns the command and the reload,
     *  as it does for a delete. Required, like `ondelete`, so a call site
     *  cannot render a Hide that does nothing. */
    onhide: () => void;
    /** Ctrl+C (⌘C) landed on the popover itself rather than one of its
     *  focusable copy fields: the caller should remember this occurrence as
     *  what Ctrl+V will paste. Living here rather
     *  than in `App`'s key handler because *here* is the only place that
     *  knows a popover is open at all for Day and Week — `WeekGrid` owns that
     *  popover end-to-end, and `App` never sees its occurrence. One listener
     *  in the shared component covers every view. Required, like `onedit`: a
     *  caller that omitted it would swallow the chord and copy nothing. */
    oncopy: () => void;
    /** An action that finishes what the card was opened for has landed, in
     *  words for a toast: the link or the event copied, the file saved. The
     *  card closes itself first (`finish`), because the next thing done is
     *  somewhere else, and a note inside it would close with it. Copying one
     *  field stays a note: another field may be wanted. Nor is a failure
     *  this; it keeps the card, and says why there. Required, like `oncopy`:
     *  a caller that omitted it would close the card and say nothing. */
    ondone: (text: string) => void;
    /** Opens an unsaved copy. Read-only sources are fine; null means there
     * is no writable destination calendar available. */
    onduplicate: (() => void) | null;
    copies?: EventCopy[];
    calendars?: Calendar[];
    onchoosecopy?: ((copy: EventCopy) => void) | null;
  } = $props();

  const segments = $derived(descriptionSegments(detail.description));

  const hhmm = (ms: number) => formatClock(ms, clockFormat());

  const DAY_FORMAT: Intl.DateTimeFormatOptions =
    { weekday: 'short', month: 'short', day: 'numeric' };

  /** The day an **instant** falls on, read in the browser's zone — right for a
   *  timed event, whose start genuinely is an instant and whose reader is
   *  whoever is looking at the screen. */
  const dayOfInstant = (ms: number, year = false) =>
    formatDate(new Date(ms).getTime(), dateFormat(), year ? { ...DAY_FORMAT, year: 'numeric' } : DAY_FORMAT);

  /** The day a `yyyy-mm-dd` names, read in **no** zone.
   *
   *  Built through `Date.UTC` and rendered with `timeZone: 'UTC'` — both
   *  halves, and the second is the one that is easy to forget: a UTC instant
   *  formatted without it is put straight back through the browser's zone and
   *  lands a day early for every user west of it. The same pair, for the same
   *  reason, as `untilInWords` in `eventform.ts`.
   *
   *  An all-day event has no instant to read. The one the store holds is
   *  midnight in the **calendar's** zone, and this browser does not know what
   *  that zone is; reading it here is how this line used to show "Sun, Aug 9"
   *  for a trip the form beside it opened on `2026-08-10`. */
  const dayOfDate = (date: string, year = false) => {
    const [y, m, d] = date.split('-').map(Number);
    return formatDate(new Date(Date.UTC(y, m - 1, d)).getTime(), dateFormat(),
      { ...DAY_FORMAT, timeZone: 'UTC', ...(year ? { year: 'numeric' } : {}) });
  };
  /** Days from one `yyyy-mm-dd` to another, read in no zone. */
  const daysBetween = (a: string, b: string) => {
    const utc = (s: string) => { const [y, m, d] = s.split('-').map(Number); return Date.UTC(y, m - 1, d); };
    return Math.round((utc(b) - utc(a)) / 86_400_000);
  };

  /**
   * The day this popover is about — **the clicked block's**, never the row's.
   *
   * Both arms take the occurrence, and the all-day arm takes it as a *date*:
   * `occurrenceDate` moves the detail's own `start_date` onto the clicked block
   * by the whole-day distance between two instants on the same side of the same
   * event. That is the form's answer to the same question, from the same
   * function, so the two cannot drift apart on screen again — see its comment in
   * `eventform.ts` for why the subtraction has no zone in it.
   *
   * A multi-day event names both ends (`whenLine`). Its last day moves with
   * its first: `end_date` is shifted by the same whole days as `start_date`.
   *
   * One consequence worth stating, since `detail` is a live prop and these two
   * are not: the after-paint `refresh_event` no longer moves this line. It
   * never legitimately could — for a series `detail` carries the *master's*
   * instants, so a refresh moved the popover onto a day the block beneath it
   * was not on — and a genuine time change reaches the screen the way every
   * other one does, when the grid reloads.
   */
  const firstDate = $derived(
    detail.is_all_day ? occurrenceDate(detail.start_date, detail.start_ms, occurrenceStartMs) : null,
  );
  const lastDate = $derived(
    detail.is_all_day
      ? occurrenceDate(detail.end_date ?? detail.start_date, detail.start_ms, occurrenceStartMs)
      : null,
  );
  /**
   * The date line. A multi-day event says where it starts, where it ends and,
   * all day, for how many days (Plamen, 2026-11-20: the first day alone was
   * "very small amount of information" for a three-week trip). Both ends
   * carry their year when they fall in different ones. A timed event that
   * ends on a later day names both days, or 22:00–06:00 hides that it lands
   * the next morning; one that ends on the stroke of midnight is still one
   * evening.
   */
  const whenLine = $derived.by(() => {
    if (detail.is_all_day && firstDate && lastDate) {
      const n = daysBetween(firstDate, lastDate) + 1;
      if (n <= 1) return dayOfDate(firstDate);
      const year = firstDate.slice(0, 4) !== lastDate.slice(0, 4);
      return `${dayOfDate(firstDate, year)} – ${dayOfDate(lastDate, year)} · ${n} days`;
    }
    const start = new Date(occurrenceStartMs);
    const last = new Date(occurrenceEndMs - 1);
    if (occurrenceEndMs - occurrenceStartMs > 0 && start.toDateString() !== last.toDateString()) {
      const year = start.getFullYear() !== last.getFullYear();
      return `${dayOfInstant(occurrenceStartMs, year)} ${hhmm(occurrenceStartMs)} – `
        + `${dayOfInstant(occurrenceEndMs, year)} ${hhmm(occurrenceEndMs)}`;
    }
    return `${dayOfInstant(occurrenceStartMs)} · ${hhmm(occurrenceStartMs)}–${hhmm(occurrenceEndMs)}`;
  });

  /** The occurrence on the second time zone's clock, when one is set — the
   *  form's own echo line, on the card. Beside the date line rather than in
   *  it, so copying the date and time still copies one clock. */
  const second = $derived(detail.is_all_day
    ? null
    : secondClock(occurrenceStartMs, occurrenceEndMs, secondZone(), clockFormat()));

  // A neutral default so `.pop` renders (and so `offsetWidth`/`offsetHeight`
  // are measurable at all) before `onMount` below can place it for real.
  // `anchor` never changes for this component's lifetime — WeekGrid mounts a
  // fresh EventPopover per open rather than reusing one across clicks — so a
  // one-time placement in `onMount` is all this ever needs; there's nothing
  // to keep tracking after that.
  let pos = $state<{ top: number; left: number }>({ top: 0, left: 0 });
  let panelEl: HTMLDivElement | undefined = $state();

  onMount(() => {
    if (!panelEl) return;
    const viewport = { width: window.innerWidth, height: window.innerHeight };
    pos = placePopover(anchor, { width: panelEl.offsetWidth, height: panelEl.offsetHeight }, viewport);
    // `role="dialog"` + `aria-modal` says "you are in here now"; without
    // moving focus in, Tab continues from whatever the click left focused and
    // walks straight out into the grid behind the scrim — a screen reader
    // then reads a week of blocks the scrim has already made unclickable.
    // `tabindex="-1"` on the panel is what makes it a legal focus target
    // without adding it to the tab order itself.
    panelEl.focus();
  });

  // Optimistic RSVP. `chosen` is `null` until the user picks something in
  // this session, in which case it — not `detail.self_response` — is what
  // the three buttons render against; see `onresponded` above for why
  // `detail` cannot be trusted to catch up on its own.
  let chosen = $state<'accepted' | 'tentative' | 'declined' | null>(null);
  /** A response clicked on a recurring event, waiting for its scope. The
   *  question is only relevant once the user touches something (2026-08-11,
   *  by request) — at rest the popover says the cadence instead, and a
   *  one-off answers in one click with no question at all. */
  let pending = $state<'accepted' | 'tentative' | 'declined' | null>(null);

  /** No on your own meeting reaches nobody — see `owndecline.ts` — so it
   *  asks first whether the meeting is off for everyone or only for you.
   *  With one other person on it, calling it off is what No almost always
   *  means, so that answer takes focus; with more, the others may well meet
   *  without you, and marking yourself out does. */
  let askingOwnNo = $state(false);
  const leftOut = $derived(leftOutByYourNo(detail));
  const leftOutWords = $derived(
    leftOut.length === 1
      ? `${leftOut[0].display_name ?? leftOut[0].email} isn’t told and still has it on their calendar.`
      : `your ${leftOut.length} guests aren’t told and still have it on their calendars.`,
  );
  /** Cancelling is the Delete button's job, confirmation and all — this
   *  only hands over to it, so the guests' cancellation email and the scope
   *  of a series are decided where they always are. */
  function cancelOwnMeeting() {
    askingOwnNo = false;
    ondelete();
  }
  function markMeOut(e: MouseEvent) {
    askingOwnNo = false;
    void answer('declined', e);
  }

  /** What a reader learns at a glance instead of the old always-on radio:
   *  that this is one occurrence of a series, and on what cadence. */
  const REPEAT_WORDS: Record<string, string> = {
    daily: 'daily', weekdays: 'every weekday (Mon–Fri)', weekly: 'weekly',
    monthly: 'monthly', yearly: 'yearly',
  };
  const cadence = $derived.by(() => {
    if (!detail.is_recurring) return null;
    const word = REPEAT_WORDS[detail.repeat];
    // The preset's word is only the whole truth for every one. A fortnightly
    // rule is `weekly` with an interval of 2 (#181), and "Repeats weekly"
    // over it would be the popover doubling the meeting; the rule in words
    // says "Every 2 weeks on Tuesday and Thursday", as it did when that
    // rule was still custom.
    if (word && detail.repeat_interval <= 1) return `Repeats ${word}`;
    // A custom rule in its own words; an exception row (recurring by
    // parentage, carrying no rule of its own) still says what it is.
    if (detail.recurrence) return ruleInWords(detail.recurrence) ?? 'Repeats on a custom schedule';
    return 'Part of a repeating series';
  });

  /**
   * The location line, or `null` when it would only repeat itself: Google
   * routinely mints events whose location *is* the meeting URL while the
   * description spells the same URL out, and rendered verbatim the popover
   * said it twice (seen live, 2026-08-11). Only a URL echo is dropped — a
   * room stays, and so does a URL the description does not carry; deciding
   * anything cleverer about locations is `location.ts`'s documented
   * non-goal, not something to smuggle in here.
   */
  /** The calendar the event sits on, named as the calendar list names it.
   *  Google's own card ends with this line, and for a meeting room it is the
   *  room: a room is a calendar, its name is how people find their way to it,
   *  and its own address is exactly what the organizer line hides (#185).
   *  Left out when the copy picker below is showing, which names every
   *  calendar the event is on already, and when the calendar is not known. */
  const eventCalendar = $derived(calendars.find((c) => c.id === detail.calendar_id) ?? null);

  const locationShown = $derived.by(() => {
    const loc = detail.location?.trim();
    if (!loc) return null;
    if (/^https?:\/\//i.test(loc) && (detail.description ?? '').includes(loc)) return null;
    // The same echo rule, one source further along: when the location *is*
    // the link the Join button now offers, printing it again underneath that
    // button says the same thing twice — and the raw form is the one that
    // reads as `https://us02we…`, which is what `location.ts` exists to stop.
    if (joinUrl && loc === joinUrl) return null;
    return loc;
  });

  /**
   * The meeting to join: Google's structured conference data if it is there,
   * else a recognised link in `location`, else one in the description text.
   *
   * One control, not two: an event carries at most one meeting, and a second
   * Join button for the second place a link can hide would make the popover
   * argue with itself about which is the real one. Google's own field wins
   * because it is the only one that cannot be a coincidence; `location`
   * before `description` matches `open_conference`'s own order
   * (`conference_join_url` in `upcoming.rs`), which is what actually runs
   * when Join is clicked. So this does not decide what Join opens, but it is
   * what Copy link copies, besides the displayed `href` and the
   * `locationShown` echo check below — and "copies the link Join opens" holds
   * only while two implementations agree: `meetingUrl` in `location.ts` and
   * `first_recognised_url` in `upcoming.rs`. Change one, change both.
   */
  const joinUrl = $derived(
    detail.conference_uri ?? meetingUrl(detail.location) ?? meetingUrl(detail.description),
  );

  /** A response needs a scope only when both scopes are genuinely open.
   *
   *  A one-off has one occurrence. A **detached occurrence** has one too, as
   *  far as answering goes: its organizer moved that instance and no other,
   *  so "all of them" answers a question nobody asked and costs a second
   *  click on every rescheduled meeting. The invite tray already decides
   *  this rather than asking (`respond_all`: a moved master answers the
   *  series, a moved exception answers one occurrence) and the two paths
   *  disagreed — the same reschedule asked from the grid and did not from
   *  the tray.
   *
   *  A series **master** still asks, because from a master both readings are
   *  live: "I can make this week" and "I can make all of these" are
   *  different answers and the app cannot pick between them. */
  async function answer(response: 'accepted' | 'tentative' | 'declined', e: MouseEvent) {
    if (!detail.is_recurring || detail.is_series_exception) {
      respond(response, 'this', e);
      return;
    }
    pending = response;
    await tick();
    focusInitialChoice(panelEl);
  }
  /** What the three buttons call. A No on your own meeting stops at
   *  `askingOwnNo` first; everything else goes straight to `answer`. */
  async function ask(response: 'accepted' | 'tentative' | 'declined', e: MouseEvent) {
    if (response === 'declined' && leftOut.length > 0) {
      askingOwnNo = true;
      await tick();
      focusInitialChoice(panelEl);
      return;
    }
    await answer(response, e);
  }
  /** A `Set`, mirroring `CalendarPopover`: today there is only ever one RSVP
   *  target, so it never holds more than one entry, but a plain boolean
   *  would re-invent the same "which action is this even about" ambiguity
   *  a single id caused there — a Set stays correct if that ever changes. */
  let busy = $state<Set<'accepted' | 'tentative' | 'declined'>>(new Set());
  let note = $state<{ text: string; kind: 'info' | 'error' } | null>(null);
  let exporting = $state(false);

  /** False once this card is gone. A file chooser can outlive the card it was
   *  opened from, and `onclose` closes whichever card is open *now*. */
  let open = true;
  onDestroy(() => { open = false; });

  /** Closes the card, if it is still this one, and has the news said. `say`
   *  is read before any wait: props are not to be relied on after the card
   *  is destroyed. */
  function finish(say: (text: string) => void, text: string) {
    if (open) onclose();
    say(text);
  }

  /** Saves this occurrence as a file the user names.
   *
   *  The *occurrence*, which is what the card is showing — `occurrenceStartMs`
   *  and never `detail.start_ms`, the same rule the RSVP and the edit already
   *  keep, and for the same reason: a series' detail carries the master's
   *  DTSTART, not the block that was clicked. */
  async function exportIcs() {
    if (exporting) return;
    exporting = true;
    note = null;
    const say = ondone;
    try {
      const path = await exportEvent(detail.id, occurrenceStartMs, occurrenceEndMs);
      // A dismissed chooser is a decision, not a failure; saying "cancelled"
      // back to someone who just cancelled is noise.
      if (path) {
        const name = path.split(/[\\/]/).filter(Boolean).pop() ?? path;
        finish(say, `Saved ${name}`);
      }
    } catch (err) {
      note = { text: String(err), kind: 'error' };
    } finally {
      exporting = false;
    }
  }

  const queuedResponse = $derived(pendingResponse(detail.id, occurrenceStartMs));
  /** A change to this occurrence is still being written: no Edit or Delete
   *  until it lands (pending-changes spec §2.6). */
  const locked = $derived(isPending(detail.id, occurrenceStartMs));
  /** Hide, for an invitation (`canHide`). Not behind `locked` as Edit and
   *  Delete are: a hide writes nothing a pending change could race. */
  const hideable = $derived(canHide(detail));
  const shown = $derived(queuedResponse ?? chosen ?? detail.self_response);
  const savingResponse = $derived(responsePending(detail.id) || busy.size > 0);

  // For every non-recurring event, and for `scope: 'all'`, the backend
  // *does* write back and returns an `EventDetail` whose `attendees` carry
  // the new response — only a "this one" RSVP against a bare master skips
  // it (see `respond_to_event`'s own comment, and `onresponded` above). When
  // it doesn't skip, adopting the fresh list is what keeps the guest list's
  // own "you" row from reading `needsAction` while the buttons above it
  // already say otherwise. `chosen` still drives the buttons regardless —
  // this only ever affects the guest list.
  let freshAttendees = $state<Attendee[] | null>(null);
  const shownAttendees = $derived((freshAttendees ?? detail.attendees).map(a =>
    a.is_self && queuedResponse && responsePending(detail.id, occurrenceStartMs)
      ? { ...a, response_status: queuedResponse } : a));
  const organizerEmail = $derived(humanOrganizerEmail(detail.organizer_email));
  // Your own event with no guests has no guest list: a list holding only you
  // as "(organizer)" says nothing (review of Plamen's popover change).
  const extraOrganizer = $derived(
    organizerEmail && !shownAttendees.some((a) => isOrganizerGuest(a.email, organizerEmail))
      && !(detail.is_organizer && shownAttendees.length === 0)
      ? organizerEmail
      : null,
  );
  const responseError = $derived(responseFailure(detail.id, occurrenceStartMs));
  $effect(() => showResponseFailuresHere(responseError ? [responseError.key] : []));

  // `?` means MAYBE — the letter Google and Outlook both use for it, and the
  // reading everyone brought to it anyway (2026-08-10, by request; it
  // previously meant no-reply and the tilde it displaced read as nothing at
  // all). "No reply yet" is the empty ring: nothing there, honestly. Google
  // can send a `responseStatus` we do not model, so both tables are read with
  // a `needsAction` fallback rather than indexed blindly — an unknown status
  // reads as "hasn't answered", which the empty ring now *is*; the hover word
  // beside it says so in words.
  const MARK: Record<string, string> = {
    accepted: '✓',
    declined: '✕',
    tentative: '?',
    needsAction: '',
  };
  const STATUS_WORD: Record<string, string> = {
    accepted: 'accepted',
    declined: 'declined',
    tentative: 'maybe',
    needsAction: 'no reply yet',
  };

  async function respond(
    response: 'accepted' | 'tentative' | 'declined',
    scope: 'this' | 'all',
    e: MouseEvent,
  ) {
    const btn = e.currentTarget as HTMLButtonElement;
    pending = null;
    const previous = chosen;
    // `detail` is a live prop, not a snapshot: WeekGrid sets its own
    // `detail` to `null` the moment this popover closes (a scrim click,
    // Escape, or another block opening), and that closure keeps running
    // after the `await` below regardless. Reading `detail.attendees` again
    // afterward would dereference null exactly when the popover has closed
    // mid-flight — precisely the case `onresponded` below exists to still
    // handle correctly. Capture what's needed from `detail` now, before
    // anything async, and never touch the prop again in this function.
    const attendeesBaseline = JSON.stringify(detail.attendees);
    const id = detail.id;
    chosen = response;
    busy = new Set([response]);
    note = null;
    try {
      const fresh = await respondToEvent(id, response, scope, occurrenceStartMs, detail.title ?? '(no title)');
      if (JSON.stringify(fresh.attendees) !== attendeesBaseline) {
        freshAttendees = fresh.attendees;
      }
      onresponded(response);
    } catch {
      chosen = previous;
      // The queue owns the error so dismissing it on either surface sticks.
    } finally {
      busy = new Set();
      // Disabling a focused button mid-submit (just above) drops focus to
      // <body> the instant the attribute lands, before this handler even
      // gets to `finally` — the same failure `CalendarPopover`'s own
      // `toggleShown`/`toggleSync` guard against, with the same fix: reclaim
      // it once `disabled` is actually gone from the DOM.
      await tick();
      // An ask-row button (see `pending`) unmounts the moment the answer is
      // sent; focus then falls back to the panel so a keyboard user is not
      // stranded on <body>.
      if (document.activeElement === document.body) {
        if (btn.isConnected) btn.focus();
        else if (panelEl?.isConnected) panelEl.focus();
      }
    }
  }

  // A window-level listener, not one on the panel: a disabled RSVP button
  // mid-submit (see `busy` above) can drop focus to `<body>`, exactly the
  // failure `CalendarPopover`'s own comment documents — nothing short of
  // `window` hears Escape from there.
  escapeCloses(() => !locationMenu, () => onclose());

  /** What Ctrl+C puts on the OS clipboard, so a copy is also a copy in the
   *  ordinary sense — pasteable into a chat as text. The same formatters the
   *  panel renders with, so the text says what the screen says. */
  const clipboardLine = () => {
    return [detail.title ?? '(no title)', whenLine, detail.location ?? ''].filter(Boolean).join('\n');
  };

  /** Whether a click on the location opens it on a map rather than copying
   *  it: what Settings says, for a location that is a place. A link there is
   *  a meeting's, and stays a copy, as the backend would refuse it. */
  const locationOpensMap = $derived(
    !!locationShown && !locationShown.includes('://') && locationClick() !== 'copy',
  );

  async function openMap() {
    note = null;
    try {
      await openLocation(detail.id);
    } catch (e) {
      note = { text: String(e), kind: 'error' };
    }
  }

  /** The location's right-click menu: both things a click could do,
   *  whichever one Settings gave the click. Where it was asked for, in the
   *  window's pixels; `null` while closed. */
  let locationMenu = $state<{ x: number; y: number } | null>(null);
  let locationButton = $state<HTMLButtonElement | null>(null);
  let locationMenuEl = $state<HTMLDivElement | null>(null);

  async function openLocationMenu(e: MouseEvent) {
    e.preventDefault();
    const r = locationButton!.getBoundingClientRect();
    // The menu key and Shift+F10 fire this too, with a point that is not on
    // the location; the menu then opens under it, as a native one would.
    const onIt = e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom;
    locationMenu = onIt ? { x: e.clientX, y: e.clientY } : { x: r.left, y: r.bottom + 2 };
    await tick();
    if (!locationMenuEl || !locationMenu) return;
    // Kept inside the window: flipped left of the point, or above it, where
    // it would run off an edge.
    const m = locationMenuEl.getBoundingClientRect();
    const x = locationMenu.x + m.width > window.innerWidth - 4 ? Math.max(4, locationMenu.x - m.width) : locationMenu.x;
    const y = locationMenu.y + m.height > window.innerHeight - 4 ? Math.max(4, locationMenu.y - m.height) : locationMenu.y;
    locationMenu = { x, y };
    locationMenuEl.querySelector<HTMLButtonElement>('[role="menuitem"]')?.focus();
  }

  function closeLocationMenu(refocus = true) {
    locationMenu = null;
    if (refocus) locationButton?.focus();
  }

  function chooseFromLocationMenu(action: 'map' | 'copy') {
    closeLocationMenu();
    if (action === 'map') void openMap();
    else void copyField(locationShown!, 'location');
  }

  /** Every key pressed in the menu is the menu's: the panel's own bare keys
   *  (Enter joins, a letter edits or deletes) and its Escape must not see
   *  them. Up and down move between the items; Enter and Space are the
   *  focused button's own. */
  function locationMenuKey(e: KeyboardEvent) {
    e.stopPropagation();
    const items = [...locationMenuEl!.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')];
    const at = items.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === 'Escape') {
      e.preventDefault();
      closeLocationMenu();
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      const step = e.key === 'ArrowDown' ? 1 : -1;
      items[(at + step + items.length) % items.length]?.focus();
    } else if (e.key === 'Home' || e.key === 'End') {
      e.preventDefault();
      items[e.key === 'Home' ? 0 : items.length - 1]?.focus();
    } else if (e.key === 'Tab') {
      e.preventDefault();
      closeLocationMenu();
    }
  }

  // Escape with the focus somewhere other than the menu closes the menu, and
  // only the menu: the panel's own Escape, registered above this one, stands
  // aside while the menu is open.
  escapeCloses(() => !!locationMenu, () => closeLocationMenu());

  // A press anywhere but the menu closes it, and so does the panel or the
  // page scrolling out from under it: it is fixed where it was opened.
  $effect(() => {
    if (!locationMenu) return;
    const away = (e: Event) => {
      if (!locationMenuEl?.contains(e.target as Node)) closeLocationMenu(false);
    };
    window.addEventListener('pointerdown', away, true);
    window.addEventListener('scroll', away, true);
    return () => {
      window.removeEventListener('pointerdown', away, true);
      window.removeEventListener('scroll', away, true);
    };
  });

  /** Google's link to this occurrence, asked for as the card opens rather
   *  than on the click: WebKit, the engine under the Linux and macOS
   *  webviews, lets a page write the clipboard only while the click is being
   *  handled, and a write that waited on the backend first can be refused.
   *  Asked again when the card moves to another occurrence, since a series'
   *  link names the occurrence. */
  let webLink = $state<string | null>(null);
  let webLinkError = $state<string | null>(null);
  $effect(() => {
    const id = detail.id;
    const start = occurrenceStartMs;
    webLink = null;
    webLinkError = null;
    if (!detail.has_web_link) return;
    let live = true;
    eventLink(id, start).then(
      (url) => { if (live) webLink = url; },
      (err) => { if (live) webLinkError = String(err); },
    );
    return () => { live = false; };
  });

  /** The same occurrence's page, in the browser: for what Google shows there
   *  and tells nobody else, a guest's proposed new time above all. */
  async function openWebPage() {
    note = null;
    try {
      await openEventLink(detail.id, occurrenceStartMs);
    } catch (e) {
      note = { text: String(e), kind: 'error' };
    }
  }

  async function copyWebLink() {
    if (!webLink) {
      if (webLinkError) note = { text: webLinkError, kind: 'error' };
      return;
    }
    const say = ondone;
    try {
      await navigator.clipboard.writeText(webLink);
    } catch {
      note = { text: 'Could not copy event link. Try again.', kind: 'error' };
      return;
    }
    finish(say, 'Event link copied');
  }

  async function copyField(value: string, label: string) {
    try {
      await navigator.clipboard.writeText(value);
      note = { text: `Copied ${label}`, kind: 'info' };
    } catch {
      note = { text: `Could not copy ${label}. Try again.`, kind: 'error' };
    }
  }

  // Ctrl+C — ⌘C on a Mac — copies the focused field when it has one, otherwise
  // the event this popover is about. On `window` for the same reason Escape
  // is, and with one yield: a real text selection in the panel keeps native
  // copy, because taking the chord away from selected text would break the
  // older meaning of the key to serve the newer one. Shift and Alt variants
  // pass through untouched — Ctrl+Shift+C is a devtools chord in the webview.
  function onCopyKey(e: KeyboardEvent) {
    if (e.key.toLowerCase() !== 'c' || !(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey) return;
    if (document.getSelection()?.toString()) return;
    e.preventDefault();
    const field = (e.target as HTMLElement | null)?.closest<HTMLElement>('[data-copy-value]');
    if (field) {
      // The same act as pressing that button, so the same ending.
      if (field.dataset.copyLabel === 'event link') { void copyWebLink(); return; }
      copyField(field.dataset.copyValue ?? '', field.dataset.copyLabel ?? 'field');
      return;
    }
    // Fire-and-forget: the buffer `oncopy` fills is what paste reads, and a
    // webview denying clipboard access must not turn the copy into an error.
    try { navigator.clipboard?.writeText(clipboardLine()).catch(() => {}); } catch { /* no clipboard here */ }
    oncopy();
    finish(ondone, 'Event copied, Ctrl+V to paste');
  }

  function clickResponse(response: 'accepted' | 'tentative' | 'declined') {
    const button = panelEl?.querySelector<HTMLButtonElement>(
      `[data-event-response="${response}"]`,
    );
    if (!button || button.disabled) return false;
    // Use the real control so one-off responses, recurring scope questions,
    // optimistic state and focus restoration remain the click path's job.
    button.click();
    return true;
  }

  const EVENT_SHORTCUT_ACTIONS: Record<EventShortcutId, () => boolean> = {
    edit: () => {
      if (!detail.can_edit || locked) return false;
      onedit();
      return true;
    },
    delete: () => {
      if (!detail.can_edit || locked) return false;
      ondelete();
      return true;
    },
    hide: () => {
      if (!hideable) return false;
      onhide();
      return true;
    },
    yes: () => clickResponse('accepted'),
    maybe: () => clickResponse('tentative'),
    no: () => clickResponse('declined'),
    join: () => {
      if (!joinUrl) return false;
      void openConference(detail.id);
      return true;
    },
    link: () => {
      if (!webLink && !webLinkError) return false;
      void copyWebLink();
      return true;
    },
  };

  /** An open event owns these bare keys. Focused controls keep Enter's native
   * meaning — a focused Join link joins once and an RSVP button answers —
   * while Enter on the panel itself joins immediately. The choice handler
   * (arrows and Enter inside a scope question) gets the key first: a key it
   * handled must not also dispatch an event action behind the question. */
  function onPopoverKey(e: KeyboardEvent) {
    onCopyKey(e);
    if (e.defaultPrevented) return;
    if (panelEl && handleChoiceKey(panelEl, e)) return;
    if (e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;

    // Read by the physical key on a layout that writes its own script, as
    // App's own dispatcher is — see `shortcutKeyFor` (#38).
    const key = shortcutKeyFor(e.key, e.code);
    const hit = EVENT_SHORTCUT_LIST.find((s) => s.key === key || s.aliases?.includes(key));
    if (!hit) return;

    if (hit.id === 'join') {
      const target = e.target as Element | null;
      if (target && target !== panelEl
          && target.closest('a[href], button, input, select, textarea, [contenteditable="true"]')) {
        return;
      }
    }

    if (EVENT_SHORTCUT_ACTIONS[hit.id]()) e.preventDefault();
  }
</script>

<svelte:window onkeydown={onPopoverKey} />

<!-- A sibling of `.pop`, not a wrapper around it, so a click inside the
     panel — the guest list included — never reaches this button. -->
<button class="scrim" aria-label="Close" onclick={onclose}></button>

<!-- `role="dialog"` rather than `CalendarPopover`'s `role="group"`: this panel
     has a guest list, external links and three buttons, and the scrim behind
     it makes everything else unclickable — that is a dialog, and claiming it
     obliges `aria-modal` and the focus move in `onMount`. -->
<div
  class="pop"
  bind:this={panelEl}
  role="dialog"
  aria-modal="true"
  tabindex="-1"
  aria-label={detail.title ?? '(no title)'}
  style="top:{pos.top}px; left:{pos.left}px"
>
  <div class="titlerow">
    <h2 aria-label={detail.title ?? '(no title)'}><button type="button" class="copyfield"
        aria-label="Copy title" data-copy-label="title"
        data-copy-value={detail.title ?? '(no title)'}
        onclick={() => copyField(detail.title ?? '(no title)', 'title')}
        >{detail.title ?? '(no title)'}</button></h2>
    {#if eventCalendar && !(copies.length > 1 && onchoosecopy)}
      <button
        type="button"
        class="caldot"
        aria-label={eventCalendar.summary}
        title={eventCalendar.summary}
        data-copy-label="calendar name"
        data-copy-value={eventCalendar.summary}
        onclick={() => copyField(eventCalendar.summary, 'calendar name')}
      >
        <i class="dot" style="background:{calendarInk(eventCalendar.color_hex)}"></i>
      </button>
    {/if}
  </div>
  <p class="when"><button type="button" class="copyfield" aria-label="Copy date and time"
     data-copy-label="date and time"
     data-copy-value={whenLine} onclick={() => copyField(whenLine, 'date and time')}
     >{whenLine}</button>{#if second}<span class="zwhen" data-testid="popover-second-zone"
     >{second.start}–{second.end} <small>{second.label}</small></span>{/if}</p>
  {#if cadence}<p class="cadence"><button type="button" class="copyfield" aria-label="Copy repeat schedule"
                       data-copy-label="repeat schedule" data-copy-value={cadence}
                       onclick={() => copyField(cadence!, 'repeat schedule')}
                       >{cadence}</button></p>{/if}

  {#if segments.length}
    <div class="desc">
      <!-- Copy on a heading's line, at the right: alone above the text it
           floated, tiny, and read as stray (Plamen, 2026-11-20). -->
      <div class="deschead">
        <span class="desclabel">Notes</span>
        <button type="button" class="copydesc" aria-label="Copy description"
                data-copy-label="description"
                data-copy-value={detail.description ?? ''}
                onclick={() => copyField(detail.description ?? '', 'description')}>Copy</button>
      </div>
      <!-- `href` and the copied value are the destination; the text between
           the tags is the label. For a bare URL those are the same string,
           which is every link this popover drew before descriptions could
           carry an anchor with words in it. -->
      <p>{#each segments as s}{#if s.kind === 'link'}<a
              href={s.href} target="_blank" rel="noopener noreferrer"
              data-copy-label="link" data-copy-value={s.href}
              onclick={(e) => { e.preventDefault(); void openLink(s.href).catch(() => {}); }}>{s.value}</a
          >{:else}{s.value}{/if}{/each}</p>
    </div>
  {/if}

  <!-- Ctrl+C copies the focused location whichever the click does: the
       `data-copy-*` pair is what that shortcut reads. -->
  <!-- A place has a right-click menu with both; a link is a meeting's and
       has nothing to open on a map. -->
  {#if locationShown}{@const place = !locationShown.includes('://')}<p class="loc"><button type="button" class="copyfield" class:mapfield={locationOpensMap}
                            bind:this={locationButton}
                            aria-label={locationOpensMap ? 'Open location on a map' : 'Copy location'}
                            aria-haspopup={place ? 'menu' : undefined}
                            title={!place ? undefined : locationOpensMap ? 'Open on a map. Right-click to copy.' : 'Copy. Right-click to open on a map.'}
                            data-copy-label="location" data-copy-value={locationShown}
                            onclick={() => (locationOpensMap ? openMap() : copyField(locationShown!, 'location'))}
                            oncontextmenu={place ? openLocationMenu : undefined}
                            >{locationShown}</button></p>
    {#if locationMenu}
      <div class="locmenu" role="menu" aria-label="Location" tabindex="-1" bind:this={locationMenuEl}
           style="left: {locationMenu.x}px; top: {locationMenu.y}px" onkeydown={locationMenuKey}>
        <button type="button" role="menuitem" tabindex="-1" onclick={() => chooseFromLocationMenu('map')}>Open on a map</button>
        <button type="button" role="menuitem" tabindex="-1" onclick={() => chooseFromLocationMenu('copy')}>Copy location</button>
      </div>
    {/if}
  {/if}
  {#if joinUrl}
    <!-- The `href` stays for what an anchor gives away free — copy-link,
         middle-click, the status-bar preview — but a plain left click is
         taken over and sent backend-side: the webview's own `target="_blank"`
         spawn hands the browser this process's AppImage environment and
         crashes it (issue #1, `browser::open_external`). The backend
         re-derives the URL from its store rather than trusting this one. -->
    <div class="conference-actions">
      <a class="conf" href={joinUrl} target="_blank" rel="noopener noreferrer"
         data-copy-label="meeting link" data-copy-value={joinUrl}
         onclick={(e) => { e.preventDefault(); void openConference(detail.id); }}>Join video call</a>
      <button type="button" class="copy-conference" aria-label="Copy link to the video call"
              data-copy-label="meeting link" data-copy-value={joinUrl}
              onclick={() => copyField(joinUrl!, 'meeting link')}>Copy link</button>
    </div>
  {/if}
  {#if shownAttendees.length || extraOrganizer}
    {@const declined = shownAttendees.filter((a) => a.response_status === 'declined' && !a.is_self)}
    {@const others = shownAttendees.filter((a) => !a.is_self)}
    <!-- The tally, above the list, and only when somebody has said no: the
         list itself already tells you who, one line each, but on a long
         guest list "how many are out" is a counting exercise (2026-09-04).
         Silent when nobody has declined — a row saying "0 declined" would
         be furniture on every event in the app. -->
    {#if declined.length}
      <p class="tally" class:none={declined.length === others.length}>
        {declined.length === others.length
          ? (others.length === 1 ? 'The other guest declined' : 'Every guest declined')
          : `${declined.length} of ${others.length} guests declined`}
      </p>
    {/if}
    <div class="guests">
      {#if extraOrganizer}
        <button
          type="button"
          class="guest copyfield organizer-only"
          data-copy-label="organizer email"
          data-copy-value={extraOrganizer}
          aria-label="Copy organizer email"
          onclick={() => copyField(extraOrganizer, 'organizer email')}
        >
          <span class="who">{extraOrganizer} (organizer)</span>
        </button>
      {/if}
      {#each shownAttendees as a}
        {@const suffix = guestRoleSuffix(a.is_self, isOrganizerGuest(a.email, organizerEmail))}
        <!-- `title` says the word on hover: a tilde in a 13px ring was read as
             "no idea what that is" (Omarchy, 2026-08-10), and the sighted had
             no equivalent of `.sr` to fall back on. -->
        <button
          type="button"
          class="guest copyfield {a.response_status}"
          data-copy-label="guest email"
          data-copy-value={a.email}
          onclick={() => copyField(a.email, 'guest email')}
          aria-label="Copy guest email for {a.display_name ?? a.email}. {a.response_status === 'needsAction'
            ? 'Awaiting response'
            : STATUS_WORD[a.response_status] ?? 'Awaiting response'}"
          title={STATUS_WORD[a.response_status] ?? STATUS_WORD.needsAction}
        >
          <!-- The glyph carries the status, not the colour. This app takes its
               palette from the Omarchy theme, which offers no semantic green or
               red — and at 11px a tick reads faster than a hue anyway. Colour
               only reinforces: answered is full strength, everything else is
               muted. `aria-hidden` because the word follows it in `.sr`. -->
          <i class="mark" aria-hidden="true">{MARK[a.response_status] ?? MARK.needsAction}</i>
          <span class="who">{a.display_name ?? a.email}{suffix}</span>
          <span class="sr">{STATUS_WORD[a.response_status] ?? STATUS_WORD.needsAction}</span>
        </button>
      {/each}
    </div>
  {/if}

  {#if detail.can_respond}
    {#if askingOwnNo}
      <div class="own-decline ask" role="group" aria-label="No to your own meeting" data-choice-group data-testid="own-decline">
        <p>You organise this. A No only changes your answer: {leftOutWords}</p>
        <!-- The same gate as the Delete button below: no cancelling while a
             change to this occurrence is still being written. -->
        {#if detail.can_edit && !locked}
          <button type="button" data-choice data-initial-choice={leftOut.length === 1 ? '' : undefined} onclick={cancelOwnMeeting}>Cancel the meeting</button>
        {/if}
        <button type="button" data-choice data-initial-choice={leftOut.length === 1 ? undefined : ''} onclick={markMeOut}>Just mark me out</button>
        <button type="button" class="back" aria-label="Keep my answer" onclick={() => (askingOwnNo = false)}>✕</button>
      </div>
    {/if}
    {#if pending}
      <!-- The scope, asked exactly when it means something: a response has
           been chosen and this event repeats. `.scope` keeps its class so the
           one-off specs ("no scope controls at all") keep their meaning. -->
      <div class="scope ask" role="group" aria-label="Apply to" data-choice-group>
        <span>{STATUS_WORD[pending]} —</span>
        <button type="button" data-choice data-initial-choice onclick={(e) => respond(pending!, 'this', e)}>This one</button>
        <button type="button" data-choice onclick={(e) => respond(pending!, 'all', e)}>All of them</button>
        <button type="button" class="back" aria-label="Cancel" onclick={() => (pending = null)}>✕</button>
      </div>
    {/if}
    <div class="rsvp">
      <button data-event-response="accepted" class:chosen={shown === 'accepted'} disabled={savingResponse || pending !== null || askingOwnNo} onclick={(e) => ask('accepted', e)}
        >Yes</button
      >
      <button data-event-response="tentative" class:chosen={shown === 'tentative'} disabled={savingResponse || pending !== null || askingOwnNo} onclick={(e) => ask('tentative', e)}
        >Maybe</button
      >
      <button data-event-response="declined" class:chosen={shown === 'declined'} disabled={savingResponse || pending !== null || askingOwnNo} onclick={(e) => ask('declined', e)}
        >No</button
      >
    </div>
  {/if}

  {#if copies.length > 1 && onchoosecopy}
    <label class="copy-picker">
      <span>Calendar copy</span>
      <select aria-label="Calendar copy" value={detail.id} onchange={(e) => {
        const copy = copies.find((c) => c.id === Number(e.currentTarget.value));
        if (copy) onchoosecopy?.(copy);
      }}>
        {#each copies as copy (copy.id)}
          {@const calendar = calendars.find((c) => c.id === copy.calendar_id)}
          <option value={copy.id}>{calendar?.summary ?? 'Calendar'}{calendar ? ` · ${calendar.account_email}` : ` ${copy.calendar_id}`}</option>
        {/each}
      </select>
      <small>Changes apply only to this calendar’s copy.</small>
    </label>
  {/if}

  <!-- Edit and Delete require the backend to say this account may write to the calendar the
       event is on (`can_edit`, from the same `access_role` column
       `create_impl`/`update_impl` check server-side). Offering either control
       on a subscribed holiday calendar would produce a Save — or worse, a
       Delete confirmation — the server could only refuse, after the user had
       already decided to go through with it. Duplicate only needs a writable
       destination; its source calendar can be read-only. -->
  <!-- Export is ungated (#113), unlike its neighbours: writing a file changes
       nothing on anybody's calendar, so a subscribed holiday or a colleague's
       read-only event is exactly as exportable as one's own. It is also why
       the row now appears for an event that can be neither edited nor
       duplicated — there is finally something in it for those. -->
  <div class="own">
    {#if detail.can_edit && !locked}<button onclick={onedit}>Edit</button>{/if}
    {#if onduplicate}<button onclick={onduplicate}>Duplicate</button>{/if}
    <button onclick={exportIcs} disabled={exporting}>{exporting ? 'Exporting…' : 'Export'}</button>
    {#if detail.has_web_link}<button onclick={copyWebLink} disabled={!webLink && !webLinkError}
        aria-label="Copy link to this event"
        title="Copy Google Calendar's link to this event. It opens for the event's guests and anyone who can see this calendar."
        data-copy-label="event link" data-copy-value={webLink ?? undefined}>Copy link</button>
      <button onclick={openWebPage} aria-label="Open in Google Calendar"
        title="Open this event in Google Calendar, which also shows new times its guests propose.">Open in Google</button>{/if}
    {#if detail.can_edit && !locked}<button onclick={ondelete}>Delete</button>{/if}
    <!-- Not gated on `can_edit`: hiding writes nothing to the calendar, so an
         invitation on a calendar OmaCal cannot write to hides as well. -->
    {#if hideable}<button onclick={onhide} title="Take it off OmaCal without replying. Settings → Appearance can show it again.">Hide</button>{/if}
  </div>

  {#if responseError}<p class="note err" role="alert">{responseError.message}
    <button aria-label="Dismiss response error" onclick={() => dismissResponseFailure(responseError!.key)}>×</button>
  </p>{/if}
  {#if note}<p class="note" class:err={note.kind === 'error'}>{note.text}</p>{/if}
</div>

<style>
  .copy-picker { display: grid; gap: 5px; margin-top: 12px; }
  .copy-picker span, .copy-picker small { color: var(--muted); font-size: 11px; }
  .copy-picker select { min-width: 0; width: 100%; font: inherit; color: var(--text);
    background-color: var(--surface); border: 1px solid var(--hairline); border-radius: 5px; padding: 6px 26px 6px 6px; }
  .scrim { position: fixed; inset: 0; background: none; border: 0; cursor: default; z-index: 40; }

  /* `overflow-wrap: anywhere` is on the *panel*, not on the field that
     reported the bug, and that is the point of it.

     What was seen: a full-width horizontal scrollbar along the bottom of the
     popover, from an organizer address of the form
     `c_<40 hex>@group.calendar.google.com`. `.organizer` had colour and size
     and no wrap handling, so the unbreakable token pushed past 320px — and
     because `overflow-y: auto` makes the other axis `auto` too rather than
     `visible`, the panel answered with a scroller.

     Suppressing that address (see the markup) fixes the case that was reported
     and none of the others. Measured against the `unbreakable` fixture with
     this declaration removed: the panel's 2008px of scroll width comes from
     the *title* (1994px) and would come from the location (1589px) and the
     organizer (1658px) on their own — three block-level fields that had no
     wrap handling of their own. `.desc` was never a contributor; it carries
     its own `word-break: break-word`. One declaration here covers all of them
     and every field the panel gains later.

     Two fields that look like they belong on that list and do not, both
     checked rather than assumed: `.conf`'s *text* is the fixed label "Join
     video call" — the long URI is only ever in its `href` — and `.who` clips
     itself with `overflow: hidden` and an ellipsis, so its own 1684px never
     reaches the panel's scroll width.

     `anywhere` rather than `break-word` is the stronger of the two: only
     `anywhere` also counts the break when working out a box's *minimum* width,
     which is what a shrink-to-fit box would size itself against. Worth being
     honest about, though — **this panel has no such box today, and no test
     here distinguishes the two.** Swapping `anywhere` for `break-word` keeps
     every spec green (measured). It is chosen as the safer default, not
     because something currently needs it. */
  .pop { position: fixed; z-index: 41; width: 320px; max-height: 70vh; overflow-y: auto;
         background: var(--surface); border: 1px solid var(--hairline);
         border-radius: 8px; padding: 12px 14px; box-shadow: 0 8px 28px rgba(0, 0, 0, .45);
         font-size: 12px; overflow-wrap: anywhere; }
  /* The panel is focused on mount to contain the tab order, not because it is
     itself operable — a ring around the whole popover would only be noise.
     The controls inside keep theirs. */
  .pop:focus { outline: none; }
  .copyfield { appearance: none; -webkit-appearance: none; font: inherit; color: inherit;
               background: none; border: 0; padding: 0; margin: 0; text-align: left;
               cursor: copy; }
  .copyfield.mapfield { cursor: pointer; }
  /* Fixed, so the panel's own scroll box does not clip it; the panel has no
     transform, so fixed is the window's pixels, where it was asked for. */
  .locmenu { position: fixed; z-index: 42; min-width: 150px; display: flex; flex-direction: column;
             padding: 4px; border-radius: 8px; background: var(--surface); border: 1px solid var(--hairline);
             box-shadow: 0 8px 24px rgba(0, 0, 0, .35); }
  .locmenu button { text-align: left; background: none; border: 0; color: var(--text);
                    padding: 6px 10px; border-radius: 5px; font: inherit; font-size: 12px; cursor: pointer; }
  .locmenu button:hover, .locmenu button:focus-visible, .locmenu button:focus {
    background: color-mix(in srgb, var(--text) 8%, transparent); outline: none; }
  .copyfield.mapfield:hover { text-decoration: underline; text-underline-offset: 2px; }
  .copyfield:focus-visible, .copydesc:focus-visible {
    outline: 2px solid var(--accent); outline-offset: 2px; border-radius: 3px;
  }

  .titlerow { display: flex; align-items: flex-start; justify-content: space-between;
              gap: 8px; margin: 0 0 4px; }
  .titlerow h2 { flex: 1; min-width: 0; font-size: 14px; font-weight: 600;
                 margin: 0; padding: 2px 0; letter-spacing: -.01em; }
  .caldot { flex: none; display: inline-flex; align-items: center; justify-content: center;
            width: 24px; height: 24px; padding: 0; cursor: pointer;
            background: color-mix(in srgb, var(--text) 5%, transparent);
            border: 1px solid var(--hairline); border-radius: 6px; }
  .caldot .dot { width: 11px; height: 11px; border-radius: 50%; }
  .caldot:hover { border-color: var(--muted); }
  .caldot:focus-visible { outline: 1px solid var(--accent); outline-offset: 1px; }
  .when { color: var(--muted); font-size: 11px; margin: 0 0 8px; }
  .zwhen { display: block; margin-top: 2px; font-variant-numeric: tabular-nums; }
  .zwhen small { font-size: 9px; letter-spacing: .04em; opacity: .85; }

  /* `pre-wrap` on the text alone: on the whole block it also kept the line
     breaks of this markup between the heading and the text, and drew them as
     an empty line, which is what left Copy stranded on a row of its own. */
  .desc { line-height: 1.5; margin: 0 0 10px; }
  .desc p { margin: 0; white-space: pre-wrap; word-break: break-word; }
  .deschead { display: flex; align-items: center; justify-content: space-between;
              line-height: 1.2; margin: 0 0 3px; }
  .desclabel { font-size: 9.5px; font-weight: 600; letter-spacing: .06em; text-transform: uppercase;
               color: var(--muted); }
  .copydesc { appearance: none; -webkit-appearance: none;
              font: inherit; font-size: 9.5px; color: var(--muted); cursor: copy;
              border: 0; border-radius: 3px; background: none; padding: 1px 0 1px 6px; }
  .copydesc:hover { color: var(--text); }
  .desc a { color: var(--accent); }

  .loc { color: var(--muted); font-size: 11px; margin: 0 0 4px; }
  .conference-actions { display: flex; align-items: center; gap: 12px; flex-wrap: wrap;
                        margin: 0 0 8px; }
  .conf { display: inline-block; color: var(--accent); font-size: 11px;
          text-decoration: none; }
  .conf:hover { text-decoration: underline; }
  .copy-conference { appearance: none; -webkit-appearance: none; padding: 5px 8px; }

  /* Sits with the guest list rather than with the detail lines above it,
     because it is a reading of that list and not another fact about the
     event. Emphasised only when every guest is out, which is the state
     worth a second glance. */
  .tally { margin: 8px 0 -2px; font-size: 11px; color: var(--muted); }
  .tally.none { color: var(--text); font-weight: 600; }
  .guests { margin: 8px 0; display: flex; flex-direction: column; gap: 3px; }
  .guest { font-size: 11px; padding: 1px 0; display: flex; align-items: center; gap: 6px; }
  .who { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

  /* `currentColor` so the ring always matches the name beside it — one rule
     sets both, and a status can never end up with a ring in one strength and
     a name in another. */
  .mark {
    flex: none; width: 13px; height: 13px; border-radius: 50%;
    border: 1px solid currentColor; color: inherit;
    display: grid; place-items: center;
    font-size: 8px; font-style: normal; line-height: 1;
  }

  /* Answered-yes is the only row at full strength; everything else recedes.
     That inverts the old styling, where four states shared two greys and the
     difference between "coming" and "hasn't replied" was an opacity of .8. */
  .guest.accepted { color: var(--text); }
  .guest.tentative,
  .guest.needsAction { color: var(--muted); }
  .guest.declined { color: var(--muted); }
  /* Strike the name, never the ring — a struck-through ✕ is unreadable. */
  .guest.declined .who { text-decoration: line-through; }

  /* Visually hidden, still announced: the ring is decorative to a screen
     reader, so the status has to exist as text somewhere. */
  .sr {
    position: absolute; width: 1px; height: 1px; padding: 0; margin: -1px;
    overflow: hidden; clip-path: inset(50%); white-space: nowrap;
  }

  .cadence { color: var(--muted); font-size: 11px; margin: -4px 0 8px; }
  .scope, .own-decline { display: flex; gap: 8px; align-items: center; font-size: 11px;
           margin: 8px 0 6px; color: var(--muted); }
  .scope button, .own-decline button { font: inherit; font-size: 11px; color: var(--text); cursor: pointer;
                  background: color-mix(in srgb, var(--text) 6%, transparent);
                  border: 1px solid var(--hairline); border-radius: 5px; padding: 3px 8px; }
  .scope .back, .own-decline .back { background: none; border: 0; color: var(--muted); padding: 0 2px; }
  .scope .back:hover, .own-decline .back:hover { color: var(--text); }
  /* The sentence on a line of its own, the answers beneath it: a 320px panel
     has no room for both in one row. */
  .own-decline { flex-wrap: wrap; }
  .own-decline p { flex-basis: 100%; margin: 0; color: var(--text); line-height: 1.4; }

  .rsvp { display: flex; gap: 6px; margin-top: 6px; }
  .rsvp button { flex: 1; font: inherit; font-size: 11.5px; cursor: pointer;
                 background: color-mix(in srgb, var(--text) 6%, transparent);
                 color: var(--text); border: 1px solid var(--hairline);
                 border-radius: 6px; padding: 5px 0; }
  .rsvp button.chosen { background: var(--accent-fill); border-color: var(--accent-fill); color: var(--on-accent); }
  .rsvp button:disabled { opacity: .6; cursor: default; }

  /* Quieter than the RSVP row above it, and separated from it by a hairline:
     answering an invitation is what this panel is mostly for, and these two
     are the pair that change the event for everybody. */
  /* Equal widths while every action fits on one line, and whole buttons on to
     a second line when they do not: the basis is 0 so the widths come out
     equal, and `max-content` is what a line break is decided by, so no label
     is broken inside. Five actions, with Copy link, do not fit a 320px panel
     in a wide font such as the Omarchy one. */
  .own { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 8px; padding-top: 8px;
         border-top: 1px solid var(--hairline); }
  .own button { flex: 1 1 0; min-width: max-content; padding: 5px 6px; }
  .own button, .copy-conference { font: inherit; font-size: 11.5px; cursor: pointer;
                                background: none; color: var(--muted);
                                border: 1px solid var(--hairline); border-radius: 6px; }
  .own button:hover, .copy-conference:hover { color: var(--text); }

  .note { font-size: 10.5px; color: var(--muted); line-height: 1.4;
          margin: 8px 0 0; padding: 6px 8px; border-radius: 5px;
          background: color-mix(in srgb, var(--text) 6%, transparent); }
  .note.err { color: var(--error); background: color-mix(in srgb, var(--error) 9%, transparent); }
</style>
