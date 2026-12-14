<!-- ui/src/lib/CommandPalette.svelte -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { escapeCloses } from './dismiss.svelte';
  import { filterPaletteRows, type PaletteRow } from './palette';

  let {
    rows,
    onrun,
    onclose,
  }: {
    rows: readonly PaletteRow[];
    onrun: (row: PaletteRow) => void;
    onclose: () => void;
  } = $props();

  let query = $state('');
  let active = $state(0);
  let fieldEl: HTMLInputElement | undefined = $state();
  let listEl: HTMLDivElement | undefined = $state();

  const matches = $derived(filterPaletteRows(rows, query));
  const activeIndex = $derived(matches.length === 0 ? -1 : Math.min(active, matches.length - 1));

  onMount(() => fieldEl?.focus());

  // Nothing opens over the palette; running a command unmounts it first.
  escapeCloses(() => true, () => onclose());

  $effect(() => {
    if (activeIndex < 0) return;
    const opt = listEl?.querySelector<HTMLElement>(`#command-palette-opt-${activeIndex}`);
    opt?.scrollIntoView({ block: 'nearest' });
  });

  function handleKey(e: KeyboardEvent) {
    if (e.key === 'ArrowDown' && matches.length > 0) {
      e.preventDefault();
      active = Math.min(activeIndex + 1, matches.length - 1);
    } else if (e.key === 'ArrowUp' && matches.length > 0) {
      e.preventDefault();
      active = Math.max(activeIndex - 1, 0);
    } else if (e.key === 'Enter' && matches.length > 0 && !e.isComposing) {
      e.preventDefault();
      onrun(matches[activeIndex]);
    }
  }
</script>

<button class="scrim" type="button" aria-label="Close command palette" onclick={onclose}></button>

<div class="panel" role="dialog" aria-modal="true" aria-label="Command palette">
  <input
    bind:this={fieldEl}
    bind:value={query}
    oninput={() => { active = 0; }}
    onkeydown={handleKey}
    type="text"
    role="combobox"
    aria-expanded="true"
    aria-autocomplete="list"
    aria-controls="command-palette-list"
    aria-activedescendant={activeIndex >= 0 ? `command-palette-opt-${activeIndex}` : undefined}
    aria-label="Type a command"
    placeholder="Type a command…"
    autocomplete="off"
    spellcheck="false"
  />

  <div
    bind:this={listEl}
    id="command-palette-list"
    class="list"
    role="listbox"
    aria-label="Commands"
    hidden={matches.length === 0}
  >
    {#each matches as row, i (row.id)}
      <button
        type="button"
        tabindex="-1"
        class="row"
        class:active={activeIndex === i}
        id="command-palette-opt-{i}"
        role="option"
        aria-selected={activeIndex === i}
        onclick={() => onrun(row)}
      >
        <span class="group">{row.group}</span>
        <span class="text">{row.text}</span>
        {#if row.label}<kbd>{row.label}</kbd>{/if}
      </button>
    {/each}
  </div>

  {#if matches.length === 0}
    <p class="none">No commands</p>
  {/if}
</div>

<style>
  /* Same transparent scrim and anchored-near-top shell as `SearchOverlay`, so
     filtering does not re-centre the panel under the pointer. */
  .scrim { position: fixed; inset: 0; background: none; border: 0; cursor: default; z-index: 50; }

  /* Height is capped against both 70vh and the viewport below `top` so a small
     Linux window scrolls `.list` rather than clipping the panel off screen. */
  .panel { position: fixed; z-index: 51; top: 12vh; left: 50%; transform: translateX(-50%);
           width: 460px; max-width: calc(100vw - 32px);
           max-height: min(70vh, calc(100vh - 12vh - 16px));
           display: flex; flex-direction: column; overflow: hidden;
           background: var(--surface); border: 1px solid var(--hairline);
           border-radius: 10px; box-shadow: 0 12px 40px rgba(0, 0, 0, .5);
           font-size: 12px; color: var(--text); }

  input { font: inherit; font-size: 14px; color: var(--text); background: none;
          border: 0; border-bottom: 1px solid var(--hairline);
          padding: 12px 14px; width: 100%; box-sizing: border-box; flex: none; }
  input:focus { outline: none; }

  .list { display: flex; flex-direction: column; flex: 1; min-height: 0;
          padding: 4px; overflow-y: auto; }
  .list[hidden] { display: none; }

  .row { display: flex; align-items: center; gap: 10px; width: 100%;
         text-align: left; font: inherit; cursor: pointer; background: none;
         border: 0; border-radius: 6px; padding: 7px 10px; color: var(--text);
         box-sizing: border-box; }
  .row:hover, .row:focus-visible, .row.active {
    background: color-mix(in srgb, var(--text) 7%, transparent);
  }

  .group { flex: none; width: 98px; font-size: 9.5px; font-weight: 600;
           letter-spacing: .05em; text-transform: uppercase; color: var(--muted); }
  .row.active .group { color: var(--accent); }

  .text { flex: 1; min-width: 0; font-size: 12px; font-weight: 500;
          overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

  kbd { flex: none; min-width: 1.6em; padding: 2px 6px;
        border: 1px solid var(--hairline); border-radius: 4px;
        background: var(--bg); color: var(--muted);
        font: inherit; font-size: 11px; text-align: center; }
  .row.active kbd { color: var(--text); }

  .none { font-size: 11px; margin: 0; padding: 10px 14px; color: var(--muted); }
</style>
