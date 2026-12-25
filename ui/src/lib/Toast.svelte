<!-- ui/src/lib/Toast.svelte -->
<script lang="ts" module>
  /** One piece of news. `id` tells two of the same words apart, so the
   *  second import of the same file still gets its full time on screen. */
  export type ToastNews = {
    id: number;
    text: string;
    /** One way back out of what was just done ("Undo"). */
    action?: { label: string; run: () => void };
  };
</script>

<script lang="ts">
  /** Word that something the user asked for is done, and nothing to answer:
   *  it goes by itself. For news that needs no decision, where a dialog
   *  with a Done button asked for one (an import, 2026-12-22). A loss is not
   *  this: a write the server refused belongs in the header's error, which
   *  stays until dismissed, because it should not fade on a timer.
   *
   *  The region is always mounted and only its words change, so a screen
   *  reader that watches the region hears them; one inserted with its words
   *  already in it is announced by some and not others. */
  let { news, ondone }: { news: ToastNews | null; ondone: () => void } = $props();

  /** Long enough to read, and twice that when there is a button to decide
   *  about and reach. */
  const READ_MS = 4000;
  const ACT_MS = 8000;

  let hovered = $state(false);
  let focused = $state(false);
  // A button that is gone reports neither the pointer nor the focus leaving
  // it, and the next toast must not inherit either.
  $effect(() => { void news?.id; hovered = false; focused = false; });

  // Never while the button is under the pointer or holds the focus: it would
  // go from under the press.
  $effect(() => {
    if (!news || hovered || focused) return;
    const timer = setTimeout(ondone, news.action ? ACT_MS : READ_MS);
    return () => clearTimeout(timer);
  });

  function act(action: NonNullable<ToastNews['action']>) {
    ondone();
    action.run();
  }
</script>

<div class="region" role="status" aria-live="polite">
  {#if news}
    {#key news.id}
      <p class="toast">
        <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true" focusable="false">
          <path d="M3.5 8.5l3 3 6-7" fill="none" stroke="currentColor" stroke-width="1.8"
                stroke-linecap="round" stroke-linejoin="round" />
        </svg>
        <span>{news.text}</span>
        {#if news.action}
          {@const action = news.action}
          <button type="button" onclick={() => act(action)}
                  onpointerenter={() => (hovered = true)} onpointerleave={() => (hovered = false)}
                  onfocus={() => (focused = true)} onblur={() => (focused = false)}>{action.label}</button>
        {/if}
      </p>
    {/key}
  {/if}
</div>

<style>
  /* Bottom centre, over everything, and never in the way: it takes no
     pointer, so a click meant for the grid under it lands there. Only its
     button does. */
  .region { position: fixed; left: 50%; bottom: 24px; z-index: 70; transform: translateX(-50%);
            pointer-events: none; max-width: calc(100vw - 32px); }
  /* Quick add's surface, at the size of one line. */
  .toast { display: flex; align-items: center; gap: 8px; margin: 0; padding: 9px 14px;
           font-size: 13px; color: var(--text); background: var(--surface);
           border: 1px solid var(--hairline); border-radius: 10px;
           box-shadow: 0 10px 32px rgba(0, 0, 0, .45);
           animation: rise 160ms ease-out; }
  .toast span { min-width: 0; overflow-wrap: anywhere; }
  svg { flex: none; color: var(--accent); }
  button { flex: none; pointer-events: auto; margin: -4px -6px -4px 4px; padding: 4px 9px;
           font: inherit; font-weight: 600; color: var(--text); cursor: pointer;
           background: color-mix(in srgb, var(--text) 8%, transparent);
           border: 1px solid var(--hairline); border-radius: 6px; }
  button:hover { background: color-mix(in srgb, var(--text) 14%, transparent); }
  button:focus-visible { outline: 1px solid var(--accent); outline-offset: 1px; }
  @keyframes rise { from { opacity: 0; transform: translateY(6px); } }
  @media (prefers-reduced-motion: reduce) { .toast { animation: none; } }
</style>
