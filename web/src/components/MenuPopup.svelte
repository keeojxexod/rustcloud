<script>
  import { tick } from 'svelte';

  let {
    x = 0,
    y = 0,
    anchor = null,
    items = [],
    onClose = () => {},
    center = false,
    pointer = null,
  } = $props();

  let menuEl = $state(null);
  let left = $state(8);
  let top = $state(8);
  let ready = $state(false);

  $effect(() => {
    const currentX = x;
    const currentY = y;
    const currentAnchor = anchor;
    const currentCenter = center;
    const currentPointer = pointer;
    const currentItems = items;
    ready = false;
    tick().then(() => {
      if (!menuEl || currentItems.length === 0) return;
      const rect = menuEl.getBoundingClientRect();
      const margin = 8;
      const gap = 4;
      const maxLeft = Math.max(margin, window.innerWidth - rect.width - margin);
      const maxTop = Math.max(margin, window.innerHeight - rect.height - margin);
      let desiredLeft;
      let desiredTop;
      if (currentPointer) {
        const offset = 12;
        const right = currentPointer.x + offset;
        const leftSide = currentPointer.x - rect.width - offset;
        const below = currentPointer.y + offset;
        const above = currentPointer.y - rect.height - offset;
        desiredLeft = right + rect.width <= window.innerWidth - margin ? right : leftSide;
        desiredTop = below + rect.height <= window.innerHeight - margin ? below : above;
      } else {
        desiredLeft = currentCenter ? currentX - rect.width / 2 : currentX;
        desiredTop = currentCenter ? currentY - rect.height / 2 : currentY;
      }
      left = Math.max(margin, Math.min(desiredLeft, maxLeft));
      top = Math.max(margin, Math.min(desiredTop, maxTop));
      if (!currentCenter && !currentPointer && currentAnchor && currentY + rect.height > window.innerHeight - margin) {
        const above = currentAnchor.top - rect.height - gap;
        if (above >= margin) top = above;
      }
      ready = true;
    });
  });

  function select(item, event) {
    if (item.disabled) return;
    const rect = event.currentTarget.getBoundingClientRect();
    const origin = { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
    onClose();
    item.onSelect?.(origin);
  }

  function handleKeydown(event) {
    if (items.length === 0 || event.key !== 'Escape') return;
    event.preventDefault();
    event.stopImmediatePropagation();
    onClose();
  }
</script>

<svelte:window onkeydowncapture={handleKeydown} />

{#if items.length > 0}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    data-testid="menu-popup"
    class="fixed inset-0 z-[100] overflow-hidden"
    onclick={onClose}
    oncontextmenu={(event) => { event.preventDefault(); onClose(); }}
  >
    <div
      bind:this={menuEl}
      style="left: {left}px; top: {top}px; visibility: {ready ? 'visible' : 'hidden'};"
      class="fixed w-48 max-h-[calc(100vh-16px)] overflow-y-auto bg-[var(--bg-surface)] border border-[var(--border-color)] rounded-lg shadow-xl p-1 flex flex-col gap-0.5 text-[12.5px] text-[var(--text-primary)] select-none"
      onclick={(event) => event.stopPropagation()}
    >
      {#each items as entry}
        {#if entry.separator}
          <div class="border-t border-[var(--border-subtle)] my-0.5"></div>
        {:else if entry.href}
          <a
            href={entry.href}
            download={entry.download}
            onclick={onClose}
            class="rc-menu-item flex items-center gap-2.5 px-2.5 py-1.5 rounded-md text-left {entry.danger ? 'text-[var(--danger)]' : ''}"
          >
            {#if entry.icon}
              {@const Icon = entry.icon}
              <Icon size={14} class={entry.danger ? '' : 'text-[var(--text-secondary)]'} />
            {/if}
            <span>{entry.label}</span>
          </a>
        {:else}
          <button
            type="button"
            disabled={entry.disabled}
            title={entry.title}
            onclick={(event) => select(entry, event)}
            class="rc-menu-item w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-md text-left cursor-pointer disabled:opacity-50 disabled:cursor-default {entry.danger ? 'text-[var(--danger)]' : ''}"
          >
            {#if entry.icon}
              {@const Icon = entry.icon}
              <Icon size={14} class={entry.danger ? '' : 'text-[var(--text-secondary)]'} />
            {/if}
            <span>{entry.label}</span>
          </button>
        {/if}
      {/each}
    </div>
  </div>
{/if}
