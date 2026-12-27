<!-- ui/src/lib/ProposalPanel.svelte -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { escapeCloses } from './dismiss.svelte';
  import { clockFormat } from './clock.svelte';
  import { dateFormat } from './date.svelte';
  import { formatClock } from './timefmt';
  import { formatDate } from './datefmt';
  import type { Proposal } from './proposal';

  /** A guest's proposed new time, from the `.ics` on the email about it.
   *
   *  Google tells its own calendar about these and nobody else, so the email
   *  is the only way one reaches this app (`src-tauri/src/proposal.rs`). Both
   *  times are shown, the calendar's and the file's, because the answer is a
   *  comparison; the panel writes nothing and the caller owns the move. */
  let { proposal, onmove, onclose }: {
    proposal: Proposal;
    onmove: () => void;
    onclose: () => void;
  } = $props();

  let primary = $state<HTMLButtonElement | null>(null);
  onMount(() => primary?.focus());
  escapeCloses(() => true, () => onclose());

  const who = $derived(proposal.from_name ?? proposal.from_email ?? 'A guest');
  /** Accepted already, by hand or in Google Calendar: nothing left to move. */
  const done = $derived(
    proposal.start_ms === proposal.proposed_start_ms && proposal.end_ms === proposal.proposed_end_ms);
  const passed = $derived(proposal.proposed_start_ms < Date.now());

  const DAY_FORMAT: Intl.DateTimeFormatOptions = { weekday: 'short', month: 'short', day: 'numeric' };
  const day = (ms: number) => formatDate(ms, dateFormat(), DAY_FORMAT);
  const at = (ms: number) => `${day(ms)} · ${formatClock(ms, clockFormat())}`;
  /** The day once, unless the meeting runs past midnight. */
  const span = (start: number, end: number) =>
    `${at(start)} – ${day(start) === day(end) ? formatClock(end, clockFormat()) : at(end)}`;
</script>

<div class="scrim" role="presentation" onclick={onclose}></div>
<div class="panel" role="dialog" aria-modal="true" aria-label="Proposed new time">
  <header>
    <h2>{who} proposes a new time</h2>
    <p class="title" title={proposal.title ?? undefined}>{proposal.title ?? '(no title)'}</p>
  </header>

  <div class="body">
    <dl>
      <div><dt>Now</dt><dd class="now">{span(proposal.start_ms, proposal.end_ms)}</dd></div>
      <div><dt>Proposed</dt><dd class="new">{span(proposal.proposed_start_ms, proposal.proposed_end_ms)}</dd></div>
    </dl>
    {#if !proposal.from_is_guest}
      <!-- Anybody can write such a file. Said, not refused: a guest may answer
           from an address the invitation did not go to. -->
      <p class="note warn">{proposal.from_email ?? 'Whoever sent this'} is not on this meeting’s guest list.</p>
    {/if}
    {#if done}
      <p class="note">The meeting is already at this time.</p>
    {:else}
      {#if passed}<p class="note warn">The proposed time has already passed.</p>{/if}
      <p class="fine">
        {#if proposal.repeats}Only this date moves. The other dates stay as they are.{/if}
        Keeping the current time sends nothing to anybody.
      </p>
    {/if}
  </div>

  <footer>
    {#if done}
      <span class="grow"></span>
      <button class="go" bind:this={primary} onclick={onclose}>Close</button>
    {:else}
      <button class="quiet" onclick={onclose}>Keep current time</button>
      <span class="grow"></span>
      <!-- Named for what it does, as the drag's own dialog names it. -->
      <button class="go" bind:this={primary} onclick={onmove}>
        {proposal.mails_guests ? 'Move and notify guests' : 'Move meeting'}
      </button>
    {/if}
  </footer>
</div>

<style>
  /* The import panel's frame: the same kind of file opened it. */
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
  h2 { margin: 0; font-size: 17px; font-weight: 650; letter-spacing: -.015em; overflow-wrap: anywhere; }
  .title { margin: 3px 0 0; color: var(--muted); font-size: 12.5px;
           overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

  .body { display: flex; flex-direction: column; gap: 10px; min-height: 0;
          overflow-y: auto; padding: 0 18px 16px; }
  .body > p { margin: 0; }
  dl { margin: 0; border: 1px solid var(--hairline); border-radius: 8px;
       background: color-mix(in srgb, var(--text) 3%, transparent); }
  dl > div { display: flex; align-items: baseline; gap: 10px; padding: 8px 10px; }
  dl > div + div { border-top: 1px solid var(--hairline); }
  dt { flex: 0 0 64px; color: var(--muted); font-size: 12px; }
  dd { margin: 0; min-width: 0; font-variant-numeric: tabular-nums; }
  .now { color: var(--muted); }
  .new { font-weight: 600; }
  .note { padding: 6px 8px; border-radius: 6px; font-size: 12px; line-height: 1.4;
          background: color-mix(in srgb, var(--text) 6%, transparent); }
  .note.warn { color: var(--error); background: color-mix(in srgb, var(--error) 9%, transparent); }
  .fine { color: var(--muted); font-size: 12px; line-height: 1.4; }

  footer { display: flex; align-items: center; gap: 7px; padding: 10px 14px;
           border-top: 1px solid var(--hairline); }
  .grow { flex: 1; }
  footer button { font: inherit; font-size: 13px; line-height: 1.2; padding: 6px 12px;
                  border-radius: 6px; border: 1px solid var(--hairline); background: none;
                  color: var(--text); cursor: pointer; }
  footer .quiet { color: var(--muted); border-color: transparent; }
  footer .quiet:hover { color: var(--text); }
  footer .go { background: var(--accent-fill); color: var(--on-accent);
               border-color: var(--accent-fill); font-weight: 600; }
</style>
