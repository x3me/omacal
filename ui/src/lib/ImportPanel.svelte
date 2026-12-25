<!-- ui/src/lib/ImportPanel.svelte -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { escapeCloses } from './dismiss.svelte';
  import { clockFormat } from './clock.svelte';
  import { dateFormat } from './date.svelte';
  import { formatClock } from './timefmt';
  import { formatDate } from './datefmt';
  import { writableCalendars, type Calendar } from './calendars';
  import ListPicker, { type ListChoice } from './ListPicker.svelte';
  import {
    fileName, planIcsImport, planSummary, runIcsImport,
    type ImportReport, type Planned,
  } from './importics';

  /** Importing an `.ics` a user dropped on the window (#67).
   *
   *  The panel is a preview first and an action second: it says what will
   *  happen — how many events, what is skipped and why, and how many guest
   *  lists are being left behind — before there is anything to confirm.
   *  That ordering is the feature. An import writes many events at once
   *  from a file the app did not author, and the one thing worse than not
   *  importing is importing something other than what the file said. */
  let { path, calendars, onclose, onimported }: {
    path: string;
    calendars: Calendar[];
    onclose: () => void;
    /** Told once the import has run, with what it did and where. The panel
     *  has nothing left to show after that: the caller closes it, and says
     *  what landed and what did not where the app says such things. */
    onimported: (report: ImportReport, calendarId: number) => void;
  } = $props();

  const options = $derived(writableCalendars(calendars));
  const choices = $derived<ListChoice[]>(
    options.map((c) => ({ id: c.id, name: c.summary, color: c.color_hex })));
  let calendarId = $state<number | null>(null);
  let plan = $state<Planned[] | null>(null);
  let busy = $state(false);
  let error = $state<string | null>(null);

  onMount(() => {
    if (calendarId === null && options.length > 0) calendarId = options[0].id;
  });
  escapeCloses(() => !busy, () => onclose());

  // Enter imports, as quick add's Enter creates: the preview is read, the
  // calendar chosen, and the one thing left is the button (2026-12-22). A
  // window listener rather than focus on the button, because the button is
  // disabled until the plan arrives and the focus would have nowhere to go.
  // What answers Enter itself keeps it: a focused button is pressed by it
  // (Cancel cancels), and the picker claims it to open or pick.
  $effect(() => {
    const onKeydown = (e: KeyboardEvent) => {
      if (e.key !== 'Enter' || e.defaultPrevented || e.isComposing || e.repeat) return;
      if (e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;
      if (e.target instanceof Element && e.target.closest('button')) return;
      e.preventDefault();
      void run();
    };
    window.addEventListener('keydown', onKeydown);
    return () => window.removeEventListener('keydown', onKeydown);
  });

  // Re-planned whenever the calendar changes: the answer depends on it —
  // its zone resolves floating times, and its own events are what "already
  // here" means.
  $effect(() => {
    const id = calendarId;
    if (id === null) return;
    plan = null;
    error = null;
    void (async () => {
      try {
        plan = await planIcsImport(id, path);
      } catch (e) {
        error = String(e);
      }
    })();
  });

  async function run() {
    if (busy || calendarId === null || importing === 0) return;
    const into = calendarId;
    busy = true;
    error = null;
    try {
      onimported(await runIcsImport(into, path), into);
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  const arriving = $derived((plan ?? []).filter((p) => p.kind === 'import'));
  const importing = $derived(arriving.length);
  const skipped = $derived((plan ?? []).filter((p) => p.kind === 'skip'));

  const DAY_FORMAT: Intl.DateTimeFormatOptions =
    { weekday: 'short', month: 'short', day: 'numeric' };

  /** When one planned event lands, in the app's own date and clock formats
   *  (#112) — the same pair `EventPopover` uses, not the locale's, because a
   *  preview reading `1:30 PM` beside a grid reading `13:30` would be the app
   *  disagreeing with itself.
   *
   *  An all-day event says its day and stops there: it has no time to show,
   *  and printing midnight would invent one. */
  function whenOf(p: { start_ms: number; all_day: boolean; date?: string | null }): string {
    // An all-day event's day is the file's own date: its instant read in this
    // webview's zone is the day before for a calendar ahead of it.
    const civil = p.all_day && p.date ? p.date.split('-').map(Number) : null;
    const dayMs = civil ? new Date(civil[0], civil[1] - 1, civil[2]).getTime() : new Date(p.start_ms).getTime();
    const day = formatDate(dayMs, dateFormat(), DAY_FORMAT);
    return p.all_day ? day : `${day} · ${formatClock(p.start_ms, clockFormat())}`;
  }
</script>

<div class="scrim" role="presentation" onclick={() => { if (!busy) onclose(); }}></div>
<div class="panel" role="dialog" aria-modal="true" aria-label="Import {fileName(path)}">
  <!-- Quick add's frame: a title, the file it came from under it, the body,
       and the buttons on a bar of their own. The file's name was the title,
       and a name a browser saved as `event-<uuid>.ics` filled the whole top
       of the panel in bold (reported 2026-12-22). It is still here, in full
       on hover, but as the line that says where the events come from. -->
  <header>
    <h2>Import events</h2>
    <p class="file" title={fileName(path)}>{fileName(path)}</p>
  </header>

  <!-- Above the scrolling body, not in it, for the picker's list (`.panel`). -->
  {#if options.length === 0}
    <p class="note none">No calendar here can be written to.</p>
  {:else}
    <!-- The app's own picker, not a `<select>`: GTK draws a select's
         field and list itself, a white-edged box with the text against
         its left edge and none of the theme's colours (same report), and
         every other calendar choice in the app shows the calendar's
         colour beside its name. -->
    <div class="pick">
      <span aria-hidden="true">Into</span>
      <ListPicker wide label="Import into" choices={choices} value={calendarId}
                  disabled={busy} onpick={(id) => { if (id !== null) calendarId = id; }} />
    </div>
  {/if}

  <div class="body">
    {#if error}
      <p class="note err" role="alert">{error}</p>
    {:else if plan === null && options.length > 0}
      <p class="note">Reading…</p>
    {:else if plan}
      <p class="summary">{planSummary(plan)}</p>
      <!-- Named, not counted — and now on both sides of the line (#112).
           The skipped list was already here on that principle; a count alone
           for what *will* arrive asked the user to trust a number about a
           file they did not write. An import writes many events at once, so
           the one thing worse than not importing is importing something
           other than what the file said, and a name and a date is what makes
           that checkable before the button rather than after it. -->
      {#if arriving.length > 0}
        <ul class="arriving quiet-scroll">
          {#each arriving as p (p.summary + p.start_ms)}
            <li>
              <span class="what">{p.summary}</span>
              <span class="when">{whenOf(p)}</span>
              {#if p.repeat}<span class="rep">{p.repeat}</span>{/if}
            </li>
          {/each}
        </ul>
      {/if}
      {#if skipped.length > 0}
        <!-- Its reason under its name, and both in full: beside each other
             the name got what the reason left, "Third Thur…". -->
        <span class="label">Skipped</span>
        <ul class="skipped quiet-scroll">
          {#each skipped as s (s.summary + s.reason)}
            <li><span class="what">{s.summary}</span><span class="why">{s.reason}</span></li>
          {/each}
        </ul>
      {/if}
      <p class="fine">Guests are never invited by an import.</p>
    {/if}
  </div>

  <footer>
    <button class="quiet" onclick={onclose} disabled={busy}>Cancel</button>
    <span class="grow"></span>
    <!-- Quick add's key hint, out of the button's name: a screen reader
         hears "Import 2", and the key is for the eye. -->
    <button class="go" onclick={run} disabled={busy || importing === 0}>
      {busy ? 'Importing…' : `Import ${importing}`}{#if !busy}<kbd aria-hidden="true">Enter</kbd>{/if}
    </button>
  </footer>
</div>

<style>
  /* Quick add's scrim and panel. Centred by its insets rather than a
     transform: a transform makes the panel the containing block of the
     picker's fixed list, and the panel's own clipping then cut the list off
     at its edge. Nor may the panel clip at all: WebKitGTK cuts the fixed list
     at an `overflow: hidden` panel even so, where Chromium and Playwright's
     WebKit do not (2026-12-23), and a scrolling body does the same. So the
     body scrolls, the panel does not clip, and the picker sits outside both. */
  .scrim { position: fixed; inset: 0; z-index: 40; border: 0;
           background: color-mix(in srgb, var(--bg) 48%, transparent); }
  .panel { position: fixed; z-index: 41; inset: 0; margin: auto;
           width: 460px; max-width: calc(100vw - 32px);
           height: fit-content; max-height: min(80vh, 640px);
           display: flex; flex-direction: column;
           color: var(--text); background: var(--surface);
           border: 1px solid var(--hairline); border-radius: 12px;
           box-shadow: 0 18px 60px rgba(0, 0, 0, .55); font-size: 13px; }

  header { padding: 16px 18px 12px; }
  h2 { margin: 0; font-size: 17px; font-weight: 650; letter-spacing: -.015em; }
  .file { margin: 3px 0 0; color: var(--muted); font-size: 12.5px;
          overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

  .body { display: flex; flex-direction: column; gap: 10px; min-height: 0;
          overflow-y: auto; padding: 0 18px 16px; }
  .body > p { margin: 0; }

  /* The picker's field takes the row's height, the height of quick add's
     buttons, rather than its own line's. */
  .pick { display: flex; flex: none; align-items: stretch; gap: 10px; height: 30px;
          padding: 2px 18px 10px; }
  .none { margin: 0; padding: 2px 18px 10px; }
  .pick > span { align-self: center; color: var(--muted); }

  .summary { font-weight: 500; }
  .note { color: var(--muted); }
  /* Quick add's error: tinted, so it reads as the answer and not a hint. */
  .note.err { padding: 6px 8px; border-radius: 6px; font-size: 12px; line-height: 1.4;
              color: var(--error); background: color-mix(in srgb, var(--error) 9%, transparent); }

  /* Quick add's card: rows on a faint fill, a hairline between them. Each
     list keeps its own height cap, so a long file's skipped list still shows
     without scrolling past every event it will import. */
  .arriving, .skipped { list-style: none; margin: 0; padding: 0; flex: none;
                        max-height: 30vh; overflow-y: auto;
                        border: 1px solid var(--hairline); border-radius: 8px;
                        background: color-mix(in srgb, var(--text) 3%, transparent); }
  li + li { border-top: 1px solid var(--hairline); }
  .arriving li { display: flex; align-items: baseline; gap: 8px; padding: 7px 10px; }
  .arriving .what { flex: 1 1 auto; min-width: 0; overflow: hidden;
                    text-overflow: ellipsis; white-space: nowrap; }
  .when { flex: none; color: var(--muted); font-size: 12px; font-variant-numeric: tabular-nums; }
  /* Quick add's matched chip: a cadence is a property of the row, not more
     of its time. */
  .rep { flex: none; padding: 1px 7px; border-radius: 999px; color: var(--muted);
         font-size: 11px; background: color-mix(in srgb, var(--accent) 12%, transparent); }
  .skipped li { display: flex; flex-direction: column; gap: 2px; padding: 7px 10px; }
  .skipped .what { overflow-wrap: anywhere; }
  .why { color: var(--muted); font-size: 12px; line-height: 1.4; }
  .label { margin: 4px 0 -4px; color: var(--muted); font-size: 10.5px;
           letter-spacing: .06em; text-transform: uppercase; }
  .fine { color: var(--muted); font-size: 12px; }

  footer { display: flex; align-items: center; gap: 7px; padding: 10px 14px;
           border-top: 1px solid var(--hairline); }
  .grow { flex: 1; }
  /* `font: inherit` and then the longhands, quick add's reason: a size in the
     shorthand beside `inherit` drops the whole declaration. */
  footer button { font: inherit; font-size: 13px; line-height: 1.2; padding: 6px 12px;
                  border-radius: 6px; border: 1px solid var(--hairline); background: none;
                  color: var(--text); cursor: pointer; }
  footer .quiet { color: var(--muted); border-color: transparent; }
  footer .quiet:hover:not(:disabled) { color: var(--text); }
  footer .go { background: var(--accent-fill); color: var(--on-accent);
               border-color: var(--accent-fill); font-weight: 600; }
  /* A button that cannot be pressed still has to be read. Fading the whole
     button took its label and its fill towards each other, so the fill goes
     instead, and the label is a quieter muted over the panel. */
  footer button:disabled { color: color-mix(in srgb, var(--muted) 82%, transparent); cursor: default; }
  footer .go:disabled { background: none; border-color: var(--hairline); }
  /* Quick add's hint on its button, and its reason: the button's ink, all of
     it, with only the box's line fainter. */
  footer kbd { margin-left: 6px; padding: 1px 4px; border-radius: 4px; color: inherit;
               border: 1px solid color-mix(in srgb, currentColor 45%, transparent);
               font: inherit; font-size: 10px; font-weight: 500; line-height: 1.3; }
</style>
