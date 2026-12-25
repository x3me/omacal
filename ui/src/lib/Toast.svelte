<!-- ui/src/lib/Toast.svelte -->
<script lang="ts" module>
  /** One piece of news. `id` tells two of the same words apart, so the
   *  second import of the same file still gets its full time on screen. */
  export type ToastNews = { id: number; text: string };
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
  let { news, ondone, ms = 4000 }: {
    news: ToastNews | null;
    ondone: () => void;
    ms?: number;
  } = $props();

  $effect(() => {
    if (!news) return;
    const timer = setTimeout(ondone, ms);
    return () => clearTimeout(timer);
  });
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
      </p>
    {/key}
  {/if}
</div>

<style>
  /* Bottom centre, over everything, and never in the way: it takes no
     pointer, so a click meant for the grid under it lands there. */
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
  @keyframes rise { from { opacity: 0; transform: translateY(6px); } }
  @media (prefers-reduced-motion: reduce) { .toast { animation: none; } }
</style>
