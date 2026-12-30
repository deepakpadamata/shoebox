<script lang="ts">
  // Hold Shift and press ? on any screen: the shortcuts card shows for as long
  // as Shift is held. Typing in a field never triggers it.
  let show = $state(false);
  function down(e: KeyboardEvent) {
    if (e.key === '?' && e.shiftKey) show = true;
  }
  function up(e: KeyboardEvent) {
    if (e.key === 'Shift') show = false;
  }
</script>

<svelte:window onkeydown={down} onkeyup={up} />

{#if show}
  <div class="overlay" role="status" aria-label="Keyboard shortcuts">
    <div class="card">
      <h2>Keyboard shortcuts</h2>
      <div class="rows">
        <div class="row"><span><kbd>⌘1</kbd>–<kbd>⌘3</kbd></span><span>Photos, Favorites, People</span></div>
        <div class="row"><span><kbd>⌘,</kbd></span><span>Settings</span></div>
        <div class="row"><span><kbd>⌘F</kbd> or <kbd>/</kbd></span><span>Search</span></div>
        <div class="row"><span><kbd>⌘A</kbd></span><span>Select all</span></div>
        <div class="row"><span><kbd>⌘+</kbd> / <kbd>⌘−</kbd></span><span>Grid bigger / smaller</span></div>
        <div class="row"><span><kbd>s</kbd></span><span>Share</span></div>
        <div class="row"><span><kbd>f</kbd></span><span>Favourite</span></div>
        <div class="row"><span><kbd>i</kbd></span><span>Info panel</span></div>
        <div class="row"><span><kbd>←</kbd> <kbd>→</kbd></span><span>Previous / next photo</span></div>
        <div class="row"><span><kbd>Esc</kbd></span><span>Close / clear selection</span></div>
        <div class="row"><span><kbd>Del</kbd></span><span>Delete selected</span></div>
        <div class="row"><span><kbd>?</kbd> (hold <kbd>Shift</kbd>)</span><span>This card</span></div>
      </div>
      <p class="muted small">Shortcuts are off while typing in a field.</p>
    </div>
  </div>
{/if}

<style>
  .overlay { position: fixed; inset: 0; background: color-mix(in srgb, var(--bg) 72%, transparent); display: grid; place-items: center; z-index: 200; pointer-events: none; }
  .card { background: var(--card); border: 1px solid var(--line); border-radius: 16px; padding: 20px 24px; max-width: 440px; width: calc(100% - 40px); box-shadow: var(--shadow); }
  .card h2 { margin: 0 0 12px; font-size: 20px; }
  .rows { display: grid; gap: 2px; font-size: 15px; }
  .row { display: flex; gap: 16px; padding: 5px 0; align-items: center; }
  .row span:first-child { white-space: nowrap; min-width: 150px; }
  kbd { background: var(--surface-2); border: 1px solid var(--line); border-radius: 6px; padding: 1px 6px; font: inherit; font-size: 13px; }
  .muted { color: var(--ink-3); margin: 12px 0 0; }
</style>
