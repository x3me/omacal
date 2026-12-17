<!-- ui/src/lib/Header.svelte -->
<script lang="ts">
  import { caldavReauthMessage, reauthMessage, syncLight, tzChangeMessage, type AppStatus } from './status';
  import { zoneName } from './zonename.svelte';
  import type { Calendar } from './calendars';
  import { escapeCloses } from './dismiss.svelte';
  import { listable } from './filmstrip';
  import { rangeWeeks, rowWeek } from './weeknumbers';
  import CalendarPopover from './CalendarPopover.svelte';
  import CalendarGroupSwitcher from './CalendarGroupSwitcher.svelte';
  import type { CalendarGroup } from './calendargroups';
  import InviteTray from './InviteTray.svelte';
  import { pendingResponseCount, unshownResponseFailures, dismissResponseFailure } from './responses.svelte';
  import { pendingChangeCount } from './pending.svelte';
  import SettingsModal from './SettingsModal.svelte';
  import ViewSwitcher, { type View } from './ViewSwitcher.svelte';
  import type { ChangeNotice, DeclineNotice, PendingInvite, TrayJump } from './invites';

  let {
    status, anchorMs, weekStartMs, weekStartsToday = false, weekDays = 7,
    showWeekNumbers = false, weekPanned = false, weekNumberStartMs = weekStartMs,
    yearShown = new Date(anchorMs).getFullYear(),
    signingIn = false, onCancelSignIn = () => {},
    busy, syncing = false, error, errorAction = null, onDismissError, calendars, view, onpick,
    onsettingschange, onappearancechange,
    listMode, onToggleList,
    groups = [], onapplygroup = () => {}, onsavegroups = async () => {},
    onPrev, onNext, onToday, onQuickAdd, onSearch, onSignIn, onSync, oncalendarchange, ontasks, onshortcuts,
    onWhatsNew, onRestart, onUpdate,
    invites = [], declines = [], changes = [], oninvitesanswered = () => {}, oninvitesdismissed = () => {}, oninvitejump = () => {},
    settingsOpen = $bindable(false),
    settingsTab = $bindable<'General' | 'Accounts' | 'About'>('General'),
    open = $bindable(false),
  }: {
    status: AppStatus | null;
    /** The date every view is rendered against — `App`'s own anchor. Day and
     *  Month are built from this one directly. */
    anchorMs: number;
    /** The first day Week view renders: a configured weekday boundary or the
     *  rolling range's anchored/current day. */
    weekStartMs: number;
    /** Whether Week view is the rolling range rather than a weekday-aligned
     *  calendar week. Used to name navigation by what it actually moves. */
    weekStartsToday?: boolean;
    /** Total columns in that rolling range. Ignored for fixed weeks. */
    weekDays?: 3 | 5 | 7;
    showWeekNumbers?: boolean;
    weekPanned?: boolean;
    weekNumberStartMs?: number;
    /** The year Year and Big Year are showing — `App`'s own `yearNum` or
     *  `bigYearNum`, whichever the view reads. Neither is `anchorMs`'s year:
     *  the two counters are deliberately kept apart from the anchor (see
     *  their declarations in `App`), so a title derived from the anchor
     *  named the wrong year the moment either had stepped away from it. */
    yearShown?: number;
    busy: boolean;
    /** A background sync changes the status light, not the calendar controls. */
    syncing?: boolean;
    signingIn?: boolean;
    onCancelSignIn?: () => void;
    error: string | null;
    /** A button beside the error, for a failure with a next step (a refused
     *  create's Reopen, part 3 spec §6). */
    errorAction?: { label: string; run: () => void } | null;
    /** Clears the error banner. A write's failure stays until this runs:
     *  nothing else on screen answers it. */
    onDismissError?: () => void;
    calendars: Calendar[];
    /** The view the switcher shows as current — `App`'s own `view` state,
     *  passed straight through. */
    view: View;
    /** Forwarded straight to `ViewSwitcher`'s `onpick`. */
    onpick: (v: View) => void;
    /** Whether Day, Week and Month are drawn as a list — `App`'s own state,
     *  which is the stored preference (filmstrip spec §4). */
    listMode: boolean;
    /** Asked to flip it. Not flipped here: the value is stored in the settings
     *  table, and `App` owns every write in this app. */
    onToggleList: () => void;
    /** The saved calendar groups, for the switcher beside the list toggle.
     *  Applying and storing are `App`'s, like every other write: the same
     *  apply is what ⌘1–⌘9 does with this panel closed. */
    groups?: CalendarGroup[];
    onapplygroup?: (i: number) => void;
    onsavegroups?: (next: CalendarGroup[]) => Promise<void>;
    onPrev: () => void; onNext: () => void; onToday: () => void;
    /** Opens the search overlay. A small control rather than a field: the
     *  header was emptied on purpose (settings spec §1) and putting a
     *  permanent input back into it would undo that. */
    onSearch: () => void;
    /** Opens the centred natural-language quick-add editor. */
    onQuickAdd: () => void;
    /** Asked to open the tasks list. The header no longer owns it: it sits
     *  beside the calendar in `App`'s layout rather than over it. */
    ontasks?: () => void;
    /** Passed through to `SettingsModal`'s About button (#244). */
    onshortcuts?: () => void;
    /** Passed straight through to `SettingsModal` — see its own comment. */
    onsettingschange?: (s: import('./settings').AppSettings) => void;
    /** The modal's range-input preview, kept separate from stored settings
     *  reactions so a drag only repaints appearance. */
    onappearancechange?: (s: import('./appearance').AppearancePreferences) => void;
    onSignIn: () => void; onSync: () => void; oncalendarchange: () => void;
    /** Unanswered invitations, for the tray beside the sync light — `App`'s
     *  own list, refetched on every sync. Empty renders nothing at all. */
    invites?: PendingInvite[];
    /** Guests who declined the user's own meetings — the same tray's other
     *  section, same lifecycle. */
    declines?: DeclineNotice[];
    /** Meetings the user attends that moved or were cancelled — the tray's
     *  Rescheduled/Cancelled sections, same lifecycle. */
    changes?: ChangeNotice[];
    /** A tray RSVP saved. App batches replies into a background sync and
     *  reload — the tray never mutates what it was given. */
    oninvitesanswered?: () => void;
    /** A local notice dismissal needs a refetch, not a provider sync. */
    oninvitesdismissed?: () => void;
    /** A tray row was clicked: App moves the calendar to its date. */
    oninvitejump?: (to: TrayJump) => void;
    /** Opens the latest release's page — the update notice's one action.
     *  Passed in like every other invoke, so this component stays free of
     *  Tauri imports. */
    onWhatsNew: () => void;
    /** Restarts the app — the moved-zone banner's one action, passed in for
     *  the same reason as `onWhatsNew`. */
    onRestart: () => void;
    /** Replaces the AppImage with the latest release and restarts — the
     *  update banner's action where `status.self_update` allows one. A
     *  promise, unlike its neighbours: failure comes back as the sentence
     *  the banner shows, and the button has to know to stand back up. */
    onUpdate: () => Promise<void>;
    /** Bound through to `CalendarPopover` — lets `App` open the picker
     *  straight after a sign-in, from outside the popover's own trigger. */
    open?: boolean;
    /** Parent-drivable so the application-wide Ctrl+, chord (and F1 → About)
     *  opens the same modal as the menu item, without duplicating Settings
     *  outside Header. */
    settingsOpen?: boolean;
    settingsTab?: 'General' | 'Accounts' | 'About';
  } = $props();

  // The title names the month of whatever unit is actually on screen. Week's
  // has always been the month its *Monday* falls in — the week of Mon 29 Jan
  // reads "January" even though it runs into February — but Day and Month
  // render `anchorMs`'s own month, and titling those from the week start
  // names the wrong one whenever the anchor's week began in the previous
  // month. Reachable in two keystrokes from today (`3`, then `L`: a September
  // grid titled "August"), and in one from Day view on any 1st-of-month that
  // isn't a Monday.
  const titleMs = $derived(view === 'week' ? weekStartMs : anchorMs);
  // Year and Big Year are titled by the year alone. The month-and-year
  // format above was applied to every view, so a ribbon showing all of 2026
  // was headed "September 2026" — the anchor's month, which that view does
  // not even read — and the `‹`/`›` beside it, which step whole years, looked
  // like they were doing nothing to the title (reported 2026-09-03). Formatted
  // through the same locale call as the month titles, so a locale that
  // writes its years with a suffix keeps it here too.
  // Held as the locale's own pieces rather than one string, so the year can
  // take its own colour (`--title-year`, set by a theme that wants one). The
  // `<h1>` renders them as spans that add no text of their own, so it still
  // reads exactly what `toLocaleDateString` would give.
  const titleParts = $derived(
    view === 'year' || view === 'bigyear'
      ? new Intl.DateTimeFormat(undefined, { year: 'numeric' }).formatToParts(new Date(yearShown, 0, 1))
      : new Intl.DateTimeFormat(undefined, { month: 'long', year: 'numeric' }).formatToParts(new Date(titleMs))
  );

  // Every month's title in this locale, for the slot the title sits in to
  // be as wide as the widest of them (2026-09-03). A fixed year: with the
  // tabular digits below every year is the same width, and the locale's
  // own shape — a suffix, the year first — comes through the same call the
  // shown title uses, so the slot fits whatever that locale writes.
  const TITLE_SIZERS = Array.from({ length: 12 }, (_, m) =>
    new Date(2000, m, 1).toLocaleDateString(undefined, { month: 'long', year: 'numeric' }));

  // `‹`/`›` step the current view's unit, exactly as `H`/`L` do (`App`'s own
  // `step`), so the label has to follow the view too: a control announced as
  // "Previous week" that moves the grid by a month — or, in Month view,
  // sometimes not at all and sometimes across a month boundary — is worse
  // than either behaviour on its own.
  const NAV_UNIT: Record<View, string> = {
    day: 'day', week: 'week', month: 'month', year: 'year', bigyear: 'year',
  };
  const unit = $derived(
    view === 'week' && weekStartsToday ? `${weekDays} days` : NAV_UNIT[view]
  );
  const connected = $derived((status?.accounts.length ?? 0) > 0);
  /** Accounts whose Google sign-in is dead — the backend has stopped syncing
   *  them and re-consent is the only fix, so this is the one failure with a
   *  button on it. */
  const reauth = $derived(status?.needs_reauth ?? []);
  /** CalDAV accounts whose server rejects the stored password. Their fix is
   *  the password entered again under Settings → Accounts, so their banner
   *  opens that pane rather than starting a Google sign-in. */
  const caldavReauth = $derived(status?.caldav_reauth ?? []);
  /** The connect form Accounts opens with, when the empty state's chooser
   *  sent the user there for one. */
  let settingsForm = $state<'icloud' | 'caldav' | 'webcal' | null>(null);
  /** The CalDAV account Accounts opens the Reconnect form for: the banner's
   *  one account. With two, the rows themselves say which need it. */
  let settingsReconnect = $state<string | null>(null);
  /** Whether the empty state's "Connect calendar…" menu is open. */
  let connectOpen = $state(false);

  function connectWith(kind: 'icloud' | 'caldav' | 'webcal') {
    connectOpen = false;
    menuOpen = false;
    settingsTab = 'Accounts';
    settingsForm = kind;
    settingsReconnect = null;
    settingsOpen = true;
  }
  /** The newer release, if the backend's daily check found one. */
  const update = $derived(status?.update ?? null);
  /** Dismissal is session-local on purpose: the notice returns on the next
   *  launch, which is the gentlest cadence that still eventually lands. */
  let updateDismissed = $state(false);
  /** Update was clicked and the download is in flight. Unset only by
   *  failure — on success the process restarts out from under the button,
   *  the same one-way shape as `restarting` below. */
  let updating = $state(false);
  /** What went wrong, in the sentence the backend chose for showing. Shown
   *  in the banner in place of the offer; cleared by trying again. */
  let updateError = $state<string | null>(null);
  /** The banner's button and About's, after "Check now" finds one (#259):
   *  one download, whichever was pressed. */
  async function runUpdate() {
    updating = true; updateError = null;
    try { await onUpdate(); }
    catch (e) { updateError = String(e); updating = false; }
  }
  /** Where the system zone went, when it moved out from under this process. */
  const tzChange = $derived(status?.system_tz_change ?? null);
  /** Session-local like `updateDismissed` — living with the old zone until a
   *  restart that suits is a legitimate choice, and the state that caused the
   *  banner cannot recur harder than it already has. */
  let tzChangeDismissed = $state(false);
  /** Restart was clicked; the process is about to re-exec. Never unset —
   *  either the window dies, or something went wrong beyond this button's
   *  power to fix. */
  let restarting = $state(false);

  // "Synced 4 min ago" is a function of the clock, so it has to be told the
  // clock moved. Without this it only ever recomputes when `status` changes —
  // that is, when a sync succeeds — so it froze at its last value exactly when
  // sync had stopped working and its staleness was the thing worth seeing.
  // Same shape as WeekGrid's current-time line.
  let now = $state(Date.now());
  $effect(() => {
    const id = setInterval(() => { now = Date.now(); }, 30_000);
    return () => clearInterval(id);
  });

  // The zone every time on screen is drawn in. Named in the header because
  // nothing else says it: 15:00 reads identically in Sofia and in Delhi, and
  // which one the grid means was otherwise something the user had to
  // remember. The name comes from the backend rather than from `Intl` — see
  // `zonename.svelte.ts`, and #140 for the alias that made it necessary.
  // The offset rides in the hover off `now`, so a DST change while the app
  // is open is not shown stale.
  const zone = $derived(zoneName());
  const zoneOffset = $derived(
    new Intl.DateTimeFormat(undefined, { timeZoneName: 'shortOffset' })
      .formatToParts(new Date(now))
      .find((p) => p.type === 'timeZoneName')?.value ?? ''
  );
  /**
   * The status light: one call, one answer, used for both the colour and the
   * words (spec §2). See `syncLight` — deriving them separately is how a dot
   * ends up green while announcing a failure.
   */
  const light = $derived(
    syncLight(
      {
        connected, busy: busy || syncing, error, reauth: reauth.length + caldavReauth.length > 0,
        lastSyncMs: status?.last_sync_ms ?? null,
      },
      now,
    ),
  );

  /** The hamburger's menu. Everything that used to sit in the header and is
   *  used rarely now lives here (spec §1). */
  let menuOpen = $state(false);
  /** The group switcher's panel, bound so the switcher outlives its last group
   *  for as long as that panel is open. */
  let groupsOpen = $state(false);

  function openSettings() {
    menuOpen = false;
    settingsTab = 'General';
    settingsForm = null;
    settingsReconnect = null;
    settingsOpen = true;
  }

  function openTasks() {
    menuOpen = false;
    ontasks?.();
  }

  /** Runs `fn` and shuts the menu — every item in it is a one-shot action, and
   *  a menu left standing over the thing it just did is a menu the user has to
   *  dismiss before they can see what happened. */
  function fromMenu(fn: () => void) {
    menuOpen = false;
    fn();
  }

  /**
   * **A parent-driven `open` opens the menu it now lives in.**
   *
   * `App` sets `open` after every sign-in so a freshly imported set of
   * calendars — all switched on by default — is never left syncing behind the
   * user's back without them having seen it. That worked while the picker sat
   * directly in the header; behind a closed hamburger, `open` becoming true
   * would render nothing at all and the behaviour would be silently gone.
   *
   * One-way on purpose: closing the picker leaves the menu standing, which is
   * what makes the layers behave like layers.
   */
  $effect(() => {
    if (open) menuOpen = true;
  });

  // Escape closes the menu — but only when it is the topmost thing open.
  // `CalendarPopover` has its own `window` handler, so without the `!open`
  // term one keystroke closes the picker *and* the menu it sits inside, and a
  // user who meant "not that panel" loses both.
  //
  // There is deliberately no `!settingsOpen` term beside it. It reads as the
  // matching precaution and is dead: `openSettings` closes the menu on the way
  // to opening the modal, so `menuOpen` is already false whenever the modal is
  // up. A guard that can never fire is a guard no test can prove, and this
  // file has been through that once already.
  escapeCloses(() => menuOpen && !open, () => (menuOpen = false));
</script>

<!-- `data-tauri-drag-region` here and on the title, not on a wrapper around
     everything: with `titleBarStyle: "Overlay"` there is no title bar left to
     drag the window by, and without a region named in the DOM the window
     cannot be moved at all. Tauri's injected handler walks the composed path
     from whatever was clicked and stops at the first interactive element, so
     a bare attribute means "clicks that land on *this* element" — the
     header's own free space and padding, and the title's own box. Every
     button below stays a button.

     Deliberately not `data-tauri-drag-region="deep"`, which would hand the
     whole subtree over. **The reason has changed and the constraint has not.**
     It used to be `CalendarPopover`'s open panel, which sat directly in this
     header; the picker has since moved behind the hamburger, but it moved
     *into the menu*, which is still inside this header — so the panel's
     account labels, calendar names and hint text are still here, joined now by
     the menu's own items. `"deep"` would make every one of them a place to
     drag the window from instead of a thing to read or click.

     The settings modal is the one panel this no longer covers: it renders as a
     sibling of `<header>`, outside it, so nothing about it depends on this. -->
<header class:overlay={status?.overlay_titlebar} data-tauri-drag-region>
  <div class="left">
    <!-- The title's slot: twelve hidden sizers stacked under the shown title,
         so the box never changes width and nothing after it — the arrows,
         Today, the switcher — ever moves. "September 2026" to "May 2026"
         moved the arrows by more than their own width, a misclick every
         time (reported 2026-09-03). Stacked in a grid rather than measured
         in JavaScript, so a font that lands late re-sizes the slot by
         itself. The sizers come first in the DOM so the `<h1>` paints on
         top and stays the element a drag from the title lands on; hidden
         by visibility, they take no clicks of their own. -->
    <div class="title">
      <div class="sizers" aria-hidden="true">
        {#each TITLE_SIZERS as sizer}<span>{sizer}</span>{/each}
      </div>
      <h1 data-tauri-drag-region>{#each titleParts as part}<span class:year={part.type === 'year'}>{part.value}</span>{/each}</h1>
    </div>
    {#if view === 'week' && showWeekNumbers}
      <span class="week-number" data-week-number>{weekStartsToday || weekPanned
        ? rangeWeeks(weekNumberStartMs, weekStartsToday ? weekDays : 7)
        : `Week ${rowWeek(weekNumberStartMs)}`}</span>
    {/if}
    <div class="nav">
      <button onclick={onPrev} aria-label="Previous {unit}">‹</button>
      <button onclick={onNext} aria-label="Next {unit}">›</button>
    </div>
    <button class="today" onclick={onToday}>Today</button>
    <ViewSwitcher {view} {onpick} />
    <!-- **Absent in Year and Big Year, not present and inert** (filmstrip spec
         §2): a control that does nothing is worse than one that is not there.
         `listable` is the same predicate `App`'s `F` key reads, so the key
         cannot set a preference in a view that offers no way to see or undo it.

         One button rather than two, `aria-pressed` rather than a pair of
         `aria-label`s that change under the pointer: the accessible name stays
         "List view" whichever mode it is in, and the state is the state. The
         glyph shows the mode currently on screen — `☰` while it is a list, `▦`
         while it is a grid — which is the pairing the design names it by. -->
    {#if listable(view)}
      <button
        class="filmstrip"
        aria-label="List view"
        aria-pressed={listMode}
        title="List view (F)"
        onclick={onToggleList}
      >{listMode ? '☰' : '▦'}</button>
    {/if}
    <!-- Absent until a group exists: the header was emptied on purpose
         (settings spec §1), and someone who never makes a group should never
         see a button for them. The first is made in Menu → Calendars. Kept
         while its panel is open, so deleting the last group from there does
         not yank the panel away mid-click. -->
    {#if calendars.length > 0 && (groups.length > 0 || groupsOpen)}
      <CalendarGroupSwitcher {calendars} {groups} onapply={onapplygroup} onsave={onsavegroups}
                             onchange={oncalendarchange} bind:open={groupsOpen} />
    {/if}
  </div>

  <div class="right">
    <span class="tz" title="{zone} · {zoneOffset}">{zone}</span>

    {#if status?.demo}
      <span class="demo">DEMO DATA</span>
    {/if}

    <!-- Before the sync light: the one header element that asks for an
         action, so it sits where the eye already checks state. Renders
         nothing at inbox-zero — see InviteTray. -->
    <InviteTray {invites} {declines} {changes} onanswered={oninvitesanswered} ondismissed={oninvitesdismissed} onjump={oninvitejump} />

    <!-- **Spec §2: a light, not a sentence.** `is this stale?` is a question
         answered by glancing, so the state stays in the header while the words
         move into the hover.

         `role="img"` with a name rather than a bare decorative span: a colour
         alone is not a status, and this is what a screen reader and a spec
         both read. Deliberately not `role="status"` — that is a live region and
         would announce every routine sync, which is noise for the one state
         (`synced`) that exists to be ignored. The failure case is announced by
         the error banner below, which is real text. -->
    <span
      class="light {light.state}"
      role="img"
      aria-label={light.label}
      title={light.label}
    ></span>

    <!-- Feedback floats below the header, taking no space while idle and
         never moving the calendar or an open popover's anchor. -->
    <div class="response-feedback">
      {#if pendingResponseCount() > 0}
        <span class="response-status" role="status">Saving {pendingResponseCount()}
          {pendingResponseCount() === 1 ? 'response' : 'responses'}…</span>
      {/if}
      {#if pendingChangeCount() > 0}
        <span class="response-status" role="status">Saving {pendingChangeCount()}
          {pendingChangeCount() === 1 ? 'change' : 'changes'}…</span>
      {/if}
      {#if unshownResponseFailures().length}
        <div class="response-errors">
          {#each unshownResponseFailures() as failure (failure.key)}
            <p role="alert">{failure.message}
              <button type="button" aria-label="Dismiss response error"
                      onclick={() => dismissResponseFailure(failure.key)}>×</button>
            </p>
          {/each}
        </div>
      {/if}
    </div>

    {#if !connected && !status?.demo}
      <!-- Stays in the header rather than moving behind the hamburger. The
           three controls §1 moves are all *rare*; this is the one thing a new
           user has to find, and it is the whole of the app until they do. -->
      <!-- Every kind of calendar the app connects, not only Google's: the
           other three used to wait behind ☰ → Settings → Accounts, which a new
           user has no reason to look in. Google starts its sign-in here; the
           others open Accounts with their own form already open. -->
      <div class="connectwrap">
        <button class="primary" aria-haspopup="menu" aria-expanded={connectOpen}
                onclick={() => (connectOpen = !connectOpen)} disabled={busy}>
          {busy ? 'Connecting…' : 'Connect calendar…'}
        </button>
        {#if connectOpen}
          <button class="scrim" aria-label="Close" tabindex="-1" onclick={() => (connectOpen = false)}></button>
          <div class="connectmenu" role="menu" aria-label="Connect a calendar" data-overlay>
            <button role="menuitem" onclick={() => { connectOpen = false; onSignIn(); }}>Google Calendar</button>
            <button role="menuitem" onclick={() => connectWith('icloud')}>iCloud</button>
            <button role="menuitem" onclick={() => connectWith('caldav')}>CalDAV server</button>
            <button role="menuitem" onclick={() => connectWith('webcal')}>WebCal feed</button>
          </div>
        {/if}
      </div>
    {/if}

    <button class="quick" aria-label="Quick add event" title="Quick add (Q)" onclick={onQuickAdd}>＋</button>
    <button class="search" aria-label="Search" title="Search (/)" onclick={onSearch}>⌕</button>

    <div class="menuwrap">
      <button
        class="burger"
        aria-label="Menu"
        aria-expanded={menuOpen}
        onclick={(e) => {
          menuOpen = !menuOpen;
          // WebKit does not focus a <button> on click, only on Tab — the same
          // reason `CalendarPopover.toggle` does this. Without it Escape has
          // nothing local to bubble from until the user tabs somewhere.
          if (menuOpen) (e.currentTarget as HTMLElement).focus();
        }}
      >☰</button>

      {#if menuOpen}
        <!-- Click-away, a sibling rather than a document listener: no global
             state to leak if this unmounts while open. `CalendarPopover`'s own
             scrim renders above this one when its panel is open, so dismissing
             the picker and dismissing the menu are two separate clicks —
             which is the honest behaviour for two nested layers. -->
        <button class="scrim" aria-label="Close menu" onclick={() => (menuOpen = false)}></button>

        <div class="menu" role="group" aria-label="Menu" data-overlay>
          {#if calendars.length > 0}
            <!-- **Rehomed, not rewritten.** The whole component moves inside
                 the menu with its trigger, its panel and its `bind:open`
                 intact, so everything it does — `selected` and `sync_enabled`
                 staying separate, the busy set, the keyed each — travels
                 unchanged. Its own specs mount it standalone and never knew
                 where it lived. -->
            <CalendarPopover {calendars} onchange={oncalendarchange} bind:open
                             {groups} onapplygroup={onapplygroup} onsavegroups={onsavegroups} />
          {/if}
          {#if connected && !status?.demo}
            <!-- Demo mode's seeded account never went through OAuth, so a sync
                 would only fail; offering the button at all would be a control
                 that exists solely to produce an error. Same reasoning covers
                 Add Google account: sign_in refuses server-side in demo mode
                 (demo_sync_guard) regardless of whether an account is already
                 connected. -->
            <button onclick={() => fromMenu(onSync)} disabled={busy || syncing}>Sync now</button>
            <button onclick={() => fromMenu(onSignIn)} disabled={busy}>Add Google account</button>
          {/if}
          <button onclick={openTasks}>Tasks…</button>
          <button onclick={openSettings}>Settings…</button>
        </div>
      {/if}
    </div>
  </div>
</header>


{#if settingsOpen}
  <SettingsModal
    accounts={status?.accounts ?? []}
    version={status?.version ?? ''}
    {busy}
    {signingIn}
    {onCancelSignIn}
    onclose={() => {
      settingsOpen = false;
      settingsForm = null;
      settingsReconnect = null;
    }}
    {onshortcuts}
    {calendars}
    {oncalendarchange}
    {onappearancechange}
    {onsettingschange}
    initialTab={settingsTab}
    initialAccountForm={settingsForm}
    initialReconnect={settingsReconnect}
    selfUpdate={status?.self_update ?? false}
    {updating}
    {updateError}
    onupdate={runUpdate}
    onwhatsnew={onWhatsNew}
    onupdatefound={() => (updateDismissed = false)}
    onSignIn={() => {
      settingsOpen = false;
      onSignIn();
    }}
  />
{/if}

<!-- Below the header rather than inside it, and free to wrap. The likeliest
     first-run failure is the missing config file, whose actionable half —
     "Create it with client_id and client_secret" — is the part that used to
     fall off the end of a 320px ellipsised line and live only in a title
     attribute nobody hovers. -->
{#if signingIn}
  <p class="sign-in-status" role="status">
    Waiting for Google sign-in. Closed the browser tab?
    <button type="button" onclick={onCancelSignIn}>Cancel sign-in</button>
  </p>
{/if}
{#if error}
  <p class="err" class:with-action={!!errorAction || !!onDismissError}>
    <span>{error}</span>
    {#if errorAction}<button type="button" onclick={errorAction.run}>{errorAction.label}</button>{/if}
    {#if onDismissError}<button type="button" class="dismiss" aria-label="Dismiss" onclick={onDismissError}>×</button>{/if}
  </p>
{/if}

<!-- The reconnect prompt, and the reason it is not the `error` banner above:
     `error` is transient — cleared by the next navigation, overwritten by the
     next failure — and re-consenting is the only fix for this state, so the
     message has to sit there until it happens and has to carry the button
     that does it. Never in demo mode, where no account went through OAuth and
     `sign_in` refuses server-side anyway (`demo_sync_guard`). -->
{#if reauth.length > 0 && !status?.demo}
  <p class="err reauth" data-testid="reauth-banner">
    <span>{reauthMessage(reauth)}</span>
    <button class="primary" onclick={onSignIn} disabled={busy}>
      {busy ? 'Connecting…' : 'Reconnect'}
    </button>
  </p>
{/if}
<!-- Its CalDAV twin. Same rules, a different fix: the server's password,
     entered again where the account was connected. -->
{#if caldavReauth.length > 0 && !status?.demo}
  <p class="err reauth" data-testid="caldav-reauth-banner">
    <span>{caldavReauthMessage(caldavReauth)}</span>
    <button class="primary" onclick={() => { settingsTab = 'Accounts'; settingsForm = null; settingsReconnect = caldavReauth.length === 1 ? caldavReauth[0] : null; menuOpen = false; settingsOpen = true; }}>
      Reconnect
    </button>
  </p>
{/if}

<!-- The moved-zone banner, and why it wears `.err` while the update notice
     below does not: every hour on the grid is currently drawn in a zone this
     machine has left, which is wrong *data*, not a pending option. Below
     reauth (a broken sign-in still outranks everything) and above the update
     notice. Dismissible where reauth is not: living with the old zone until
     a restart that suits is a legitimate choice, and the banner returns on
     the next launch only if the zones still disagree — which they cannot,
     because the next launch reads the new zone. -->
{#if tzChange && !tzChangeDismissed}
  <p class="err reauth" data-testid="tz-banner">
    <span>{tzChangeMessage(tzChange, zone)}</span>
    <span class="notice-actions">
      <button class="primary" disabled={restarting}
              onclick={() => { restarting = true; onRestart(); }}>
        {restarting ? 'Restarting…' : 'Restart'}
      </button>
      <button aria-label="Dismiss time zone notice" title="Dismiss"
              onclick={() => (tzChangeDismissed = true)}>×</button>
    </span>
  </p>
{/if}

<!-- Not an error and not styled as one: nothing is wrong, the calendar
     works, and a red banner for "a new version exists" would teach users to
     ignore red. Below the reauth banner because a broken sign-in outranks an
     available update in every sense a user cares about. -->
{#if update && !updateDismissed}
  <p class="notice" data-testid="update-banner">
    <!-- Two shapes of the same notice. The AppImage gets a button because
         there the update is one file write the app can do itself; every
         packaged install keeps the sentence, because its files belong to a
         package manager (see `update::may_self_update`). A failed attempt
         reports in place and leaves the offer standing — the running copy
         is untouched, so trying again is always legitimate. -->
    {#if status?.self_update}
      <span>{updateError ?? `OmaCal ${update.version} is available.`}</span>
      <span class="notice-actions">
        <button class="primary" disabled={updating} onclick={runUpdate}>
          {updating ? 'Updating…' : 'Update'}
        </button>
        <button onclick={onWhatsNew}>What's new</button>
        <button aria-label="Dismiss update notice" title="Dismiss"
                onclick={() => (updateDismissed = true)}>×</button>
      </span>
    {:else}
      <span>OmaCal {update.version} is available. Re-run the install command to update.</span>
      <span class="notice-actions">
        <button onclick={onWhatsNew}>What's new</button>
        <button aria-label="Dismiss update notice" title="Dismiss"
                onclick={() => (updateDismissed = true)}>×</button>
      </span>
    {/if}
  </p>
{/if}

<style>
  .week-number { color: var(--muted); font-size: 11px; white-space: nowrap;
                 width: 8em; font-variant-numeric: tabular-nums; }

  /* `padding-top`, moved here out of `App`'s `main` — see the comment there
     for why it is layout-neutral. A drag region covers its own box and
     nothing above it, so this is what carries the top edge of the window into
     something the user can grab; as `main` padding the same 14px was dead,
     and it is the first strip anyone reaches for to move a window. Padding
     rather than margin, deliberately: a margin is outside the element and
     would be dead in exactly the same way. */
  header { position: relative; display: flex; align-items: center; justify-content: space-between;
           gap: 12px; padding-top: 14px; margin-bottom: 12px; flex-wrap: wrap; }
  /* Room for macOS's close/minimise/zoom buttons, which `titleBarStyle:
     "Overlay"` draws *over* this webview rather than in a strip above it.
     Without it the month title renders underneath them.

     Measured, not guessed — the first guess at this was 78px. An NSWindow
     built exactly as tao builds ours (`titlebarAppearsTransparent` +
     `FullSizeContentView`; see tauri-runtime-wry's `title_bar_style`) puts the
     three buttons at x 7..61 and y 6..22, in CSS pixels from the webview's own
     top-left, on macOS 26.3.1. `App`'s `main` has already inset this header by
     its 16px gutter, so 60px more starts the title at x=76 — 15px clear of the
     zoom button, and about where a macOS toolbar's first item sits.

     Only under `.overlay`, which is `status.overlay_titlebar` and is false on
     Linux even though `tauri.conf.json` names `titleBarStyle` there too: the
     key is macOS-only, Omarchy keeps its controls in their own strip, and this
     padding would be a dead gap. */
  header.overlay { padding-left: 60px; }
  .left, .right { display: flex; align-items: center; gap: 8px; }
  h1 { font-size: var(--heading-size, 20px); font-weight: var(--heading-weight, 600); letter-spacing: -.025em; margin: 0; white-space: nowrap; }
  h1 .year { color: var(--title-year, inherit); }
  /* The parts are only there to colour the year. Tauri's drag script honours
     a bare `data-tauri-drag-region` only on the element pressed itself, so a
     press on a span would not move the window, nor a double-click maximise
     it: the spans let the press through to the `<h1>`. */
  h1 span { pointer-events: none; }
  /* The slot — see the markup. Tabular digits so the year never nudges it
     either; every sizer shares the h1's face so the widest of them is the
     widest title this locale can show. */
  .title { display: grid; font-variant-numeric: tabular-nums; }
  .title > * { grid-area: 1 / 1; }
  .sizers { visibility: hidden; display: grid; font-size: var(--heading-size, 20px); font-weight: var(--heading-weight, 600);
            letter-spacing: -.025em; white-space: nowrap; }
  .sizers > span { grid-area: 1 / 1; }
  .nav { display: flex; gap: 1px; }
  button { font: inherit; font-size: 12px; color: var(--muted); cursor: pointer;
           background: color-mix(in srgb, var(--text) 6%, transparent);
           border: 0; border-radius: 6px; padding: 4px 10px; }
  button:disabled { opacity: .5; cursor: default; }
  .nav button { width: 22px; padding: 3px 0; font-size: 14px; }
  .today { border: 1px solid color-mix(in srgb, var(--text) 12%, transparent); background: none; }
  .primary { background: var(--accent-fill); color: var(--on-accent); font-weight: 600; }
  .demo { font-size: 11.5px; }

  /* Spec §2, amended in the field. Eight pixels, no label. Healthy is a
     *muted* green now rather than the original neutral: neutral read as
     indistinguishable from idle, and a status light whose OK state cannot
     be told from its nothing state answers no question (2026-08-19). The
     two states worth acting on still borrow the variables that already
     mean those things. */
  .light { width: 8px; height: 8px; border-radius: 50%; flex: none; display: block;
           background: var(--sync-idle); }
  .light.synced { background: var(--sync-ok); }
  .light.syncing { background: var(--accent); }
  .light.failed { background: var(--error); }

  /* A glyph, not a field. The magnifier is the one control search gets in the
     header; the overlay is where the typing happens. */
  .search, .quick { font-size: 16px; line-height: 1; padding: 2px 8px; }

  /* Beside the switcher rather than inside it, and styled to sit *next to* it
     rather than as a sixth slot: the toggle is orthogonal to the view (spec
     §1), and a button sharing the switcher's joined-segment shape would read as
     a view you can be in. Pressed takes the same accent fill the active view
     slot does, because that is what "on" already looks like in this header. */
  .filmstrip { font-size: 13px; line-height: 1; padding: 4px 8px; }
  .filmstrip[aria-pressed='true'] { background: var(--accent-fill); color: var(--on-accent); }

  .menuwrap { position: relative; }
  .burger { font-size: 14px; line-height: 1; padding: 3px 8px; }
  .scrim { position: fixed; inset: 0; background: none; border: 0; cursor: default;
           z-index: 40; }
  /* Above its own scrim, and below `CalendarPopover`'s panel — which renders
     inside this one and carries its own z-index of 41. */
  .menu { position: absolute; right: 0; top: calc(100% + 6px); z-index: 41;
          min-width: 150px; display: flex; flex-direction: column; gap: 2px;
          background: var(--surface); border: 1px solid var(--hairline);
          border-radius: 8px; padding: 6px; box-shadow: 0 8px 28px rgba(0, 0, 0, .45); }
  .menu button { text-align: left; background: none; width: 100%; }
  .menu button:hover:not(:disabled) { background: color-mix(in srgb, var(--text) 6%, transparent); }
  .demo { color: var(--demo); letter-spacing: .06em; font-weight: 600; }

  .tz { font-size: 11px; color: var(--muted); letter-spacing: .03em;
        white-space: nowrap; }
  .sign-in-status { display: flex; align-items: center; gap: 12px; flex-wrap: wrap;
    color: var(--text); font-size: 12.5px; margin: 0 0 12px; }
  .sign-in-status button { font: inherit; color: var(--text); background: var(--surface);
    border: 1px solid var(--hairline); border-radius: 6px; padding: 5px 12px; cursor: pointer; }
  /* **Below every overlay, above the grid.** 42 sits over the tallest event
     block (27, or 50 mid-drag) and over the popover and the event form (41),
     so a failure about one event is still readable beside another's card —
     but under the calendar picker (44), Quick Add and Search (50) and
     Settings (60). It was 110, which covered all of them: the card is
     right-aligned while a modal is centred, so on a narrow window — or at
     150–200% interface scale, which is the same thing in CSS pixels — it
     landed on Settings' tab row and made Notifications and About
     unclickable until it was dismissed. Errors are sticky, so nothing is
     lost by letting a modal own the screen; the card is there again when it
     closes. */
  .response-feedback { position: absolute; right: 0; top: 100%; z-index: 42;
    display: flex; flex-direction: column; align-items: flex-end; gap: 6px; pointer-events: none; }
  .response-status { color: var(--muted); font-size: 11px; white-space: nowrap;
    padding: 4px 8px; background: var(--surface); border: 1px solid var(--hairline); border-radius: 6px; }
  .response-errors { pointer-events: auto;
    width: min(360px, 85vw); max-height: 50vh; overflow-y: auto; padding: 8px; border: 1px solid var(--hairline);
    border-radius: 6px; background: var(--surface); box-shadow: 0 4px 16px #0004; }
  .response-errors p { overflow-wrap: anywhere; margin: 0; padding: 4px; color: var(--error); font-size: 12px; }
  .response-errors button { float: right; }
  .err { color: var(--error); font-size: 12.5px; line-height: 1.45; margin: 0 0 12px;
         padding: 7px 10px; border-radius: 6px;
         background: color-mix(in srgb, var(--error) 9%, transparent);
         overflow-wrap: anywhere; }
  /* The banners with a button in them, the reconnect prompt and a failure
     with a next step (`errorAction`): the sentence wraps, the button stays a
     button. Inherits .err's colours — this is still a failure, just one with
     a fix attached. */
  .reauth, .with-action { display: flex; align-items: center; justify-content: space-between;
            gap: 12px; flex-wrap: wrap; }
  .reauth button, .with-action button { border: none; border-radius: 6px; padding: 5px 12px;
                   font-size: 12.5px; cursor: pointer; }
  /* The dismiss ×: quieter than the banner's one action. */
  .with-action button.dismiss { background: transparent; color: inherit; padding: 2px 8px; font-size: 15px; }
  /* The .err shape in the accent's clothes: same box, calmer colours,
     because this banner reports an option rather than a problem. */
  .notice { color: var(--text); font-size: 12.5px; line-height: 1.45;
            margin: 0 0 12px; padding: 7px 10px; border-radius: 6px;
            background: color-mix(in srgb, var(--accent) 9%, transparent);
            display: flex; align-items: center; justify-content: space-between;
            gap: 12px; flex-wrap: wrap; }
  .notice-actions { display: flex; gap: 6px; }
  .notice button { border: none; border-radius: 6px; padding: 5px 12px;
                   font-size: 12.5px; cursor: pointer;
                   background: color-mix(in srgb, var(--accent) 18%, transparent);
                   color: var(--text); }
  .notice button:hover { background: color-mix(in srgb, var(--accent) 28%, transparent); }
  /* The empty state's chooser: anchored under its button, above the grid. */
  .connectwrap { position: relative; }
  .connectmenu { position: absolute; top: calc(100% + 4px); right: 0; z-index: 61; min-width: 170px;
                 display: flex; flex-direction: column; padding: 4px; border-radius: 8px;
                 background: var(--surface); border: 1px solid var(--hairline);
                 box-shadow: 0 8px 24px rgba(0, 0, 0, .25); }
  .connectmenu button { text-align: left; background: none; border: 0; color: var(--text);
                        padding: 6px 10px; border-radius: 5px; font: inherit; cursor: pointer; }
  .connectmenu button:hover, .connectmenu button:focus-visible { background: color-mix(in srgb, var(--text) 8%, transparent); }
  .connectwrap .scrim { position: fixed; inset: 0; z-index: 60; background: none; border: 0; }
</style>
