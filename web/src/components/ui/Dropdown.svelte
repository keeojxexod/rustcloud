<script>
  /**
   * Reusable floating dropdown container that closes on outside pointerdown or Escape.
   */
  let {
    open = $bindable(false),
    align = 'left', // 'left' | 'right'
    widthClass = 'w-40',
    topPx = 32,
    children,
  } = $props();

  let wrapEl = $state(null);

  function onWindowPointerDown(e) {
    if (open && wrapEl && !wrapEl.contains(e.target)) {
      open = false;
    }
  }

  function onWindowKeyDown(e) {
    if (open && e.key === 'Escape') {
      open = false;
    }
  }
</script>

<svelte:window onpointerdowncapture={onWindowPointerDown} onkeydown={onWindowKeyDown} />

{#if open}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <div
    bind:this={wrapEl}
    onclick={(e) => e.stopPropagation()}
    style="top: {topPx}px;"
    class="absolute {align === 'right' ? 'right-0' : 'left-0'} {widthClass} bg-[var(--bg-surface)] border border-[var(--border-color)] rounded-lg shadow-xl p-1 z-50 flex flex-col gap-0.5 text-[12.5px]"
  >
    {@render children?.()}
  </div>
{/if}
