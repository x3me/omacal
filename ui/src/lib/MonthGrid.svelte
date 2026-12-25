<!-- ui/src/lib/MonthGrid.svelte -->
<script lang="ts">
  import CalendarColors from './CalendarColors.svelte';
  import LockGlyph from './LockGlyph.svelte';
  import { isFree, isPrivate } from './showas';
  import { rotate } from './weekstart';
  import { weekStartDay } from './weekstartstore.svelte';
  import { rowWeek } from './weeknumbers';
  import type { MonthPayload, UiEvent } from './api';
  import type { Rect } from './position';
  import { cursorNamesEvent, type KeyboardCursor } from './keyboardnav';
  import { MONTH_GRID_TIMED_LIMIT } from './filmstrip';

  let { month, showWeekNumbers = false, keyboardCursor = null, onopen, onedit = null, ondaypick, oncreate }: {
    month: MonthPayload;
    showWeekNumbers?: boolean;
    keyboardCursor?: KeyboardCursor | null;
    /** Same contract as `WeekGrid`'s: an anchor rect plus the clicked event,
     *  handed straight to `EventPopover` via `placePopover`. */
    onopen: (event: UiEvent, rect: Rect) => void;
    /** Right-click: straight into the editor, past the details card (#109).
     *  Same shape as `onopen`, and the caller decides what "edit" means. */
    onedit?: ((event: UiEvent, rect: Rect) => void) | null;
    /** Asks the parent to switch to Day view for this day's `start_ms`. */
    ondaypick: (startMs: number) => void;
    /** A click on empty space in a day cell. A month cell has no time in it,
     *  only a date, so this hands the parent the day's own `start_ms` and lets
     *  it apply the app's default hour — unlike `WeekGrid`'s `oncreate`, which
     *  reads a real time off where in the column the click landed. */
    oncreate: (dayStartMs: number, rect: Rect) => void;
  } = $props();

  // `pack_lanes`'s own cap, mirrored here so the row-level "+N more" can be
  // placed on the track just past the last lane a bar can occupy.
  //
  // It does *not* fix the bar strip's height: `.bars` is content-sized, so a
  // row with no bars gets a 4px strip and a two-lane row gets 36px. The cells
  // now keep their own reading budget and a busier row makes the grid scroll
  // sooner rather than taking that space from its timed lines. Unlike
  // `BigYearRibbon`, Month view therefore pays only for lanes a week uses.
  // Carried in the payload by `commands::GRID_LANE_CAP`, not agreed by hand:
  // this number also *places* the `+N more` row (`grid-row: cap + 1` below),
  // so a Rust-side change that this did not follow would put the overflow row
  // on top of the last lane of bars.
  const MAX_BAR_LANES = $derived(month.lane_cap);
  // Written Monday-first and rotated, never rewritten per setting: one
  // spelling of the seven names, and `rotate` is tested on its own.
  const MONDAY_FIRST = ['MON', 'TUE', 'WED', 'THU', 'FRI', 'SAT', 'SUN'];
  const DOW = $derived(rotate(MONDAY_FIRST, weekStartDay()));

  // Derived from a ticking clock, never computed once — WeekGrid records
  // why: an app left running overnight kept yesterday ringed as today
  // (2026-08-19, live). The focus snap makes a wake-from-suspend right the
  // moment the user looks.
  let nowMs = $state(Date.now());
  $effect(() => {
    const id = setInterval(() => { nowMs = Date.now(); }, 60_000);
    const snap = () => { nowMs = Date.now(); };
    window.addEventListener('focus', snap);
    return () => { clearInterval(id); window.removeEventListener('focus', snap); };
  });
  const todayStart = $derived.by(() => {
    const d = new Date(nowMs);
    d.setHours(0, 0, 0, 0);
    return d.getTime();
  });

  // Shared by `.bar` and `.timed`: both hand `onopen` the same
  // `{ event, rect }` shape an `EventBlock`/`AllDayBand` chip does.
  // `stopPropagation` stays belt-and-braces: `.mcell` still owns no click
  // handler of its own, and the empty-space target added below it is a
  // *sibling* button rather than an ancestor, precisely so that no click on a
  // day number, a chip or a "+N more" has to be stopped from also creating an
  // event. Handlers on the cell itself would have made every one of those a
  // propagation question.
  function openEvent(event: UiEvent, e: MouseEvent) {
    e.stopPropagation();
    onopen(event, rectOf(e));
  }

  function rectOf(e: Event): Rect {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    return { top: r.top, left: r.left, width: r.width, height: r.height };
  }

  /** Where a right press started, or `null` when none is in flight.
   *
   *  A chip cannot be dragged in Month, so there is no gesture to disambiguate
   *  from — but the press is still what is remembered and the release is what
   *  acts, because `contextmenu` fires at the press and a menu suppressed
   *  there would fire on a press that ends somewhere else entirely. */
  let rightPress: UiEvent | null = null;

  function rightDown(event: UiEvent, e: PointerEvent) {
    if (e.button !== 2) { rightPress = null; return; }
    e.stopPropagation();
    rightPress = event;
  }

  function rightUp(event: UiEvent, e: PointerEvent) {
    const armed = rightPress;
    rightPress = null;
    if (e.button !== 2 || armed !== event || !onedit) return;
    e.stopPropagation();
    onedit(event, rectOf(e));
  }

  function pickDay(startMs: number) {
    ondaypick(startMs);
  }

  function createOn(dayStartMs: number, e: MouseEvent) {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    oncreate(dayStartMs, { top: r.top, left: r.left, width: r.width, height: r.height });
  }

  function isBarSelected(lane: { start_col: number; end_col: number }, event: UiEvent,
                         cells: { start_ms: number }[]): boolean {
    if (!keyboardCursor) return false;
    const column = cells.findIndex((cell) => cell.start_ms === keyboardCursor.dayStartMs);
    return column >= lane.start_col && column <= lane.end_col
      && cursorNamesEvent(keyboardCursor, keyboardCursor.dayStartMs, event);
  }
</script>

<div class="head" class:numbered={showWeekNumbers}>
  {#if showWeekNumbers}<span aria-hidden="true"></span>{/if}
  {#each DOW as d}<span>{d}</span>{/each}
</div>

<div class="grid quiet-scroll" class:numbered={showWeekNumbers}>
  {#each month.rows as row}
    <div class="mrow">
      {#if showWeekNumbers && row.cells.length}
        <span class="row-week" data-week-number aria-label="Week {rowWeek(row.cells[0].start_ms)}">{rowWeek(row.cells[0].start_ms)}</span>
      {/if}
      <div class="bars">
        {#each row.bars as lane (`${lane.idx}:${lane.lane}`)}
          {@const ev = row.bar_events[lane.idx]}
          {@const keyboardSelected = isBarSelected(lane, ev, row.cells)}
          <button
            class="bar"
            data-combined-count={ev.copies?.length || undefined}
            style:color={ev.copies?.length ? "var(--text)" : undefined}
            class:cl={lane.cont_left}
            class:cr={lane.cont_right}
            class:pending={ev.pending}
            class:free={isFree(ev)}
            class:private={isPrivate(ev)}
            class:keyboard={keyboardSelected}
            data-kbd-selected-event={keyboardSelected ? '' : undefined}
            style="
              grid-row:{lane.lane + 1};
              grid-column:{lane.start_col + 1} / {lane.end_col + 2};
              --cal:{ev.color};
            "
            onclick={(e) => openEvent(ev, e)}
            onpointerdown={(e) => rightDown(ev, e)}
            onpointerup={(e) => rightUp(ev, e)}
            oncontextmenu={(e) => e.preventDefault()}
          >{lane.cont_left ? '‹ ' : ''}{ev.title}{#if isFree(ev)}<span class="vh">, free</span>{/if}{#if isPrivate(ev)}<span class="lock"><LockGlyph size={9} /></span>{/if}<CalendarColors colors={ev.copies?.map(copy => copy.color)} thickness={2} /></button>
        {/each}
        {#if row.bar_overflow.length}
          <!-- A span, not a button: unlike a cell's own overflow, these
               events cover several days, so there is no single day to ask
               the parent for. -->
          <div class="more" style="grid-row:{MAX_BAR_LANES + 1}; grid-column:1 / -1">
            +{row.bar_overflow.length} more
          </div>
        {/if}
      </div>

      <div class="cells">
        {#each row.cells as cell}
          <!-- `data-start-ms` on every view's day element, uniformly: it is
               how App's paste finds the day under the mouse. -->
          <div class="mcell" class:out={!cell.in_month} class:today={cell.start_ms === todayStart}
               class:keyboard={keyboardCursor?.dayStartMs === cell.start_ms}
               data-start-ms={cell.start_ms}
               data-kbd-selected-day={keyboardCursor?.dayStartMs === cell.start_ms ? '' : undefined}>
            <!-- Empty cell space, as a real control — same reasoning as
                 `WeekGrid`'s own `.newhere`, including the `tabindex="-1"`:
                 42 invisible tab stops per month would be noise, and `n`
                 reaches the same form with no target at all. -->
            <button
              class="newhere"
              aria-label="New event"
              tabindex="-1"
              onclick={(e) => createOn(cell.start_ms, e)}
            ></button>
            <button class="num" onclick={() => pickDay(cell.start_ms)}>
              {new Date(cell.start_ms).getDate()}
            </button>
            {#each cell.timed.slice(0, MONTH_GRID_TIMED_LIMIT) as ev}
              <button
                class="timed"
                class:pending={ev.pending}
                class:free={isFree(ev)}
                class:private={isPrivate(ev)}
                data-combined-count={ev.copies?.length || undefined}
                style:color={ev.copies?.length ? "var(--text)" : undefined}
                class:keyboard={keyboardCursor
                  ? cursorNamesEvent(keyboardCursor, cell.start_ms, ev)
                  : false}
                data-kbd-selected-event={keyboardCursor
                  && cursorNamesEvent(keyboardCursor, cell.start_ms, ev) ? '' : undefined}
                style="--cal:{ev.color}"
                onclick={(e) => openEvent(ev, e)}
                onpointerdown={(e) => rightDown(ev, e)}
                onpointerup={(e) => rightUp(ev, e)}
                oncontextmenu={(e) => e.preventDefault()}
              ><i class="dot" style="background:{isFree(ev) ? 'none' : ev.color}"></i>{#if isPrivate(ev)}<span class="title">{ev.title}</span><span class="lock"><LockGlyph size={9} /></span>{:else}{ev.title}{/if}{#if isFree(ev)}<span class="vh">, free</span>{/if}<CalendarColors colors={ev.copies?.map(copy => copy.color)} thickness={2} /></button>
            {/each}
            {#if cell.timed.length > MONTH_GRID_TIMED_LIMIT}
              <button class="more" onclick={() => pickDay(cell.start_ms)}>
                +{cell.timed.length - MONTH_GRID_TIMED_LIMIT} more
              </button>
            {/if}
          </div>
        {/each}
      </div>
    </div>
  {/each}
</div>

<style>
  .head { display: grid; grid-template-columns: repeat(7, 1fr); padding-bottom: 6px; }
  .head.numbered { grid-template-columns: 28px repeat(7, 1fr); }
  .head span { text-align: center; font-size: 11px; color: var(--muted);
               letter-spacing: .05em; }

  /* `flex: 1` against App's `main`, not a guess at what surrounds it — the
     day-name row above is content-sized, so this takes the rest. The grid is
     the scrollport: rows may grow to share a tall window, but never shrink
     below the reading budget carried by `.cells`. */
  .grid { display: flex; flex-direction: column; flex: 1; min-height: 0;
          overflow-y: auto; }
  .mrow { flex: 1 0 auto; display: flex; flex-direction: column;
          border-top: 1px solid var(--hairline); }
  .grid.numbered .mrow { padding-left: 28px; position: relative; }
  .row-week { position: absolute; left: 0; top: 7px; width: 28px;
              text-align: center; font-size: 10px; color: var(--muted); }
  .mrow:first-child { border-top: 0; }

  .bars { display: grid; grid-template-columns: repeat(7, 1fr);
          grid-auto-rows: 15px; gap: 2px 0; padding: 2px 0; }

  .bar { position: relative; appearance: none; -webkit-appearance: none; font: inherit;
         text-align: left; cursor: pointer; border: 0; border-left: var(--event-spine-width, 2px) solid var(--cal);
         font-size: 10.5px; border-radius: var(--event-chip-radius, 4px); padding: 1px 6px; white-space: nowrap;
         overflow: hidden; text-overflow: ellipsis; margin: 0 2px;
         /* Keep the former 16% visual tint in an opaque base. The shared
            preference supplies all actual alpha once startup applies it. */
         --event-fill: color-mix(in srgb, var(--cal) 16%, var(--bg));
         background: color-mix(in srgb, var(--cal) 16%, transparent);
         color: color-mix(in srgb, var(--cal) var(--event-ink, 60%), var(--text)); }
  /* Saving (pending-changes spec): faded and dashed until Google confirms. */
  .bar.pending { opacity: .62; outline: 1.5px dashed var(--cal); outline-offset: -1.5px; }
  :global(:root[data-event-transparency]) .bar {
    background: color-mix(
      in srgb,
      var(--event-fill) var(--event-fill-opacity),
      transparent
    );
  }
  .bar.cl { border-top-left-radius: 0; border-bottom-left-radius: 0; border-left-style: dashed; }
  .bar.cr { border-top-right-radius: 0; border-bottom-right-radius: 0; }
  /* Free and private, as `AllDayBand`'s chips draw them: a 3px `double`
     spine with what it adds over the theme's spine taken back from the
     padding, and a trailing lock the label's ellipsis stops short of. */
  .bar.free { border-left-style: double; border-left-width: 3px;
              padding-left: calc(3px + var(--event-spine-width, 2px)); }
  .bar.private { padding-right: 16px; }
  .bar .lock { position: absolute; right: 4px; top: 50%; transform: translateY(-50%);
               line-height: 0; opacity: .9; pointer-events: none; }
  .bar.keyboard { outline: 2px solid var(--accent); outline-offset: 1px; }

  /* Date + three timed lines + the cell's `+N more`, including their gaps and
     padding. A row with all-day lanes adds those above this budget instead of
     stealing height from it; once six rows no longer fit, `.grid` scrolls. */
  .cells { flex: 1 0 76px; display: grid; grid-template-columns: repeat(7, 1fr);
           min-height: 76px; }

  .mcell { display: flex; flex-direction: column; gap: 1px; padding: 3px 4px;
           border-left: 1px solid var(--hairline); min-width: 0;
           overflow: hidden; position: relative; }

  /* Covers the whole cell, paints nothing, and is held *under* the cell's own
     controls by the `z-index` pair below — explicitly, not incidentally.
     Measured, with the `z-index`es taken out of all four rules: both WebKit
     and Chromium already put `.num`, `.timed` and `.more` on top, because a
     flex item paints as an atomic inline block and both engines lift that
     above an absolutely positioned sibling. That is far too fine a point to be
     resting "is the day number clickable" on, so the order is stated instead
     of inherited — 0 here, 1 on each of the three — and `MonthGrid`'s own
     "the day number still does not" spec fails the moment they invert. */
  .newhere { appearance: none; -webkit-appearance: none; position: absolute; inset: 0;
             background: none; border: 0; padding: 0; margin: 0; font: inherit;
             cursor: cell; z-index: 0; }

  .mcell:first-child { border-left: 0; }
  /* Today's tint laid twice. A Month cell is a sliver of the column Week paints
     with the same tint, and one coat left it 1.05:1 to 1.09:1 against the next
     cell; two make it 1.11:1 to 1.18:1 (Nord's 1.18:1 was the one asked for,
     2026-12-19). Twice the same neutral is still a neutral (`ThemeStyle::today`),
     and a theme that names its own fill names it opaque, which a second coat of
     itself leaves as it is: Daylight's cell is the grey Daylight chose. The
     layer is `YearGrid`'s flat-gradient idiom; `background` takes one colour. */
  .mcell.today { background: linear-gradient(var(--today-tint), var(--today-tint)), var(--today-tint);
                 border-radius: 6px; }
  .mcell.keyboard { box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 45%, transparent);
                    border-radius: 6px; }
  .mcell.out .num { color: var(--muted); opacity: .6; }
  .mcell.out .timed { opacity: .55; }

  /* `position: relative` + `z-index: 1` on all three of the cell's own
     controls, so each stays above `.newhere` — see its comment. */
  .num { appearance: none; -webkit-appearance: none; font: inherit; cursor: pointer;
         border: 0; background: transparent; padding: 0; margin: 0; align-self: flex-start;
         font-size: 12px; color: var(--text); font-variant-numeric: tabular-nums;
         position: relative; z-index: 1; flex: none; }
  /* Today's number on the accent's badge, the mark Week's header and Year's
     grid already give it. Month had only the accent as ink, beside a
     `--today-tint` that is a neutral by design (`ThemeStyle::today`) and
     faint by design: 1.05:1 to 1.12:1 against the next cell in every built-in
     theme, 1.09:1 on Omarchy's Nord, where today was reported hard to find
     (2026-12-19). The padding is handed back as negative margin, so the
     number's line keeps its height, whatever the font's, and today's events
     start where its neighbours' do. Full strength in a neighbouring month's
     spill-over row too, where `.out` would fade it: it is still today. */
  .mcell.today .num { background: var(--accent-fill); color: var(--on-accent); font-weight: 600;
                      padding: 2px 5px; margin: -2px 0 -2px -3px; min-width: 18px;
                      box-sizing: border-box; border-radius: 999px; text-align: center;
                      opacity: 1; }

  .timed { appearance: none; -webkit-appearance: none; font: inherit;
           display: flex; align-items: center; gap: 4px; text-align: left; cursor: pointer;
           border: 0; background: transparent; padding: 0; margin: 0;
           font-size: 10.5px; color: var(--text); white-space: nowrap; overflow: hidden;
           text-overflow: ellipsis; position: relative; z-index: 1; flex: none; }
  .timed.pending { opacity: .62; outline: 1px dashed var(--cal); outline-offset: -1px; border-radius: 3px; }
  .dot { width: 6px; height: 6px; border-radius: 50%; flex: none; }
  /* A timed row has a dot where the other surfaces have a spine, so free is
     the dot's outline: a ring the same size, in the calendar's colour. */
  .timed.free .dot { box-shadow: inset 0 0 0 1.5px var(--cal); }
  /* Private: the lock trails the title. The title gets its own box only on
     these rows, so it can shrink and the lock is never the part clipped. */
  .timed .title { min-width: 0; overflow: hidden; text-overflow: ellipsis; }
  .timed .lock { flex: none; line-height: 0; opacity: .75; }
  .timed.keyboard { border-radius: 3px;
                    outline: 2px solid var(--accent); outline-offset: 1px; }

  .more { font: inherit; font-size: 10px; line-height: 1.2; color: var(--muted); opacity: .8;
          padding: 0; background: transparent; border: 0; text-align: left;
          position: relative; z-index: 1; flex: none; }
  /* Only the cell-level `+N more` is a button. The row-level one is a `div`
     covering several days at once, with no single day to hand the parent, so
     it does nothing when clicked — and must not invite the click. */
  button.more { cursor: pointer; }
</style>
