<script>
  import { tick } from 'svelte';
  import { ChevronRight, Home } from 'lucide-svelte';

  let {
    rootLabel = 'All files',
    items = [],
    onNavigate,
  } = $props();

  let containerEl = $state(null);
  let collapseLevel = $state(0);
  let measurement = 0;

  let itemsKey = $derived(items.map((item) => `${item.path}\u0000${item.name}`).join('|'));
  let rootCurrent = $derived(items.length === 0);
  let rootCollapsed = $derived(collapseLevel >= 2);
  let visibleItems = $derived.by(() => {
    if (items.length === 0) return [];
    const lastIndex = items.length - 1;
    const withIndexes = items.map((item, index) => ({ ...item, index }));
    if (collapseLevel === 0) return withIndexes;
    if (collapseLevel === 1) {
      if (items.length <= 2) return withIndexes;
      return [
        withIndexes[0],
        { name: '...', ellipsis: true, index: -1 },
        withIndexes[lastIndex],
      ];
    }
    const last = withIndexes[lastIndex];
    if (collapseLevel === 2) {
      return items.length > 1
        ? [{ name: '...', ellipsis: true, index: -1 }, last]
        : [last];
    }
    return [last];
  });

  function measure(sequence) {
    if (!containerEl || sequence !== measurement) return;
    const overflow = containerEl.scrollWidth > containerEl.clientWidth + 1;
    if (overflow && collapseLevel < 3) {
      collapseLevel += 1;
      tick().then(() => measure(sequence));
    }
  }

  function scheduleMeasure() {
    const sequence = ++measurement;
    tick().then(() => {
      if (sequence !== measurement) return;
      collapseLevel = 0;
      return tick();
    }).then(() => measure(sequence));
  }

  $effect(() => {
    itemsKey;
    rootLabel;
    scheduleMeasure();
  });

  $effect(() => {
    const el = containerEl;
    if (!el) return;
    const observer = new ResizeObserver(scheduleMeasure);
    observer.observe(el);
    return () => observer.disconnect();
  });
</script>

<nav
  bind:this={containerEl}
  aria-label="File path"
  data-collapse-level={collapseLevel}
  class="rc-breadcrumbs flex items-center gap-0.5 min-w-0 overflow-hidden flex-1"
>
  {#if rootCollapsed}
    {#if rootCurrent}
      <span
        title={rootLabel}
        aria-label={rootLabel}
        aria-current="page"
        class="p-1.5 shrink-0 text-[var(--text-primary)]"
      >
        <Home size={14} />
      </span>
    {:else}
      <button
        type="button"
        title={rootLabel}
        aria-label={rootLabel}
        onclick={() => onNavigate?.('')}
        class="rc-ctrl-hover rc-breadcrumb p-1.5 rounded-[6px] cursor-pointer shrink-0 text-[var(--text-tertiary)]"
      >
        <Home size={14} />
      </button>
    {/if}
  {:else if rootCurrent}
    <span
      aria-current="page"
      class="text-[14.5px] px-0 py-1.5 font-semibold text-[var(--text-primary)] whitespace-nowrap shrink-0"
    >{rootLabel}</span>
  {:else}
    <button
      type="button"
      onclick={() => onNavigate?.('')}
      class="rc-ctrl-hover rc-breadcrumb text-[14.5px] px-0 py-1.5 rounded-[6px] cursor-pointer whitespace-nowrap shrink-0 text-[var(--text-tertiary)] font-medium"
    >{rootLabel}</button>
  {/if}

  {#if visibleItems.length > 0}
    <ChevronRight size={14} class="text-[var(--text-tertiary)]/50 shrink-0" />
  {/if}
  {#each visibleItems as crumb, visibleIndex (crumb.ellipsis ? `ellipsis-${visibleIndex}` : crumb.path)}
    {#if visibleIndex > 0}
      <ChevronRight size={14} class="text-[var(--text-tertiary)]/50 shrink-0" />
    {/if}
    {#if crumb.ellipsis}
      <span class="px-1.5 py-1.5 text-[14.5px] text-[var(--text-tertiary)] shrink-0">...</span>
    {:else if crumb.index === items.length - 1}
      <span
        title={crumb.name}
        aria-current="page"
        class="text-[14.5px] px-2.5 py-1.5 font-semibold text-[var(--text-primary)] whitespace-nowrap {collapseLevel >= 2 ? 'min-w-0 flex-1 truncate' : 'shrink-0'}"
      >{crumb.name}</span>
    {:else}
      <button
        type="button"
        title={crumb.name}
        onclick={() => onNavigate?.(crumb.path)}
        class="rc-ctrl-hover rc-breadcrumb text-[14.5px] px-2.5 py-1.5 rounded-[6px] cursor-pointer whitespace-nowrap shrink-0 text-[var(--text-tertiary)] font-medium"
      >{crumb.name}</button>
    {/if}
  {/each}
</nav>
