<script>
  import { tick } from 'svelte';

  let {
    items = [],
    itemHeight = 38,
    gap = 0,
    columnGap = null,
    columns = 1,
    scrollContainer = null,
    selectedPath = null,
    headerOffset = 0,
    overscan = 6,
    children,
  } = $props();

  let containerEl = $state(null);
  let scrollTop = $state(0);
  let viewportHeight = $state(600);
  let offsetTop = $state(0);
  let frame = 0;

  let rowCount = $derived(Math.ceil(items.length / Math.max(1, columns)));
  let step = $derived(itemHeight + gap);
  let totalHeight = $derived(rowCount > 0 ? rowCount * itemHeight + (rowCount - 1) * gap : 0);
  let startRow = $derived.by(() => {
    const relative = Math.max(0, scrollTop + headerOffset - offsetTop);
    return Math.min(rowCount, Math.max(0, Math.floor(relative / Math.max(1, step)) - overscan));
  });
  let endRow = $derived.by(() => {
    const relative = Math.max(0, scrollTop + headerOffset - offsetTop);
    const visibleRows = Math.ceil((relative + viewportHeight) / Math.max(1, step)) + overscan;
    return Math.min(rowCount, Math.max(startRow, visibleRows));
  });
  let visibleEntries = $derived.by(() => {
    const entries = [];
    for (let row = startRow; row < endRow; row++) {
      const first = row * columns;
      const last = Math.min(items.length, first + columns);
      for (let index = first; index < last; index++) {
        entries.push({ item: items[index], index, row, column: index % columns });
      }
    }
    return entries;
  });

  function measure() {
    const scroller = scrollContainer;
    const node = containerEl;
    if (!scroller || !node) return;
    const scrollerRect = scroller.getBoundingClientRect();
    const nodeRect = node.getBoundingClientRect();
    offsetTop = nodeRect.top - scrollerRect.top + scroller.scrollTop;
    viewportHeight = Math.max(0, scroller.clientHeight - headerOffset);
    scrollTop = scroller.scrollTop;
  }

  function scheduleMeasure() {
    if (frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      measure();
    });
  }

  function ensureVisible(index) {
    const scroller = scrollContainer;
    const node = containerEl;
    if (!scroller || !node) return;
    const scrollerRect = scroller.getBoundingClientRect();
    const nodeRect = node.getBoundingClientRect();
    const contentOffset = nodeRect.top - scrollerRect.top + scroller.scrollTop;
    const row = Math.floor(index / Math.max(1, columns));
    const top = contentOffset + row * (itemHeight + gap);
    const bottom = top + itemHeight;
    const viewTop = scroller.scrollTop + headerOffset;
    const viewBottom = scroller.scrollTop + scroller.clientHeight;
    if (top >= viewTop && bottom <= viewBottom) return;
    const visibleHeight = Math.max(1, scroller.clientHeight - headerOffset);
    const target = top - headerOffset - Math.max(0, (visibleHeight - itemHeight) / 2);
    scroller.scrollTop = Math.max(0, target);
  }

  $effect(() => {
    const scroller = scrollContainer;
    const node = containerEl;
    if (!scroller || !node) return;
    measure();
    scroller.addEventListener('scroll', scheduleMeasure, { passive: true });
    const observer = new ResizeObserver(scheduleMeasure);
    observer.observe(scroller);
    observer.observe(node);
    return () => {
      scroller.removeEventListener('scroll', scheduleMeasure);
      observer.disconnect();
      if (frame) cancelAnimationFrame(frame);
      frame = 0;
    };
  });

  $effect(() => {
    items.length;
    columns;
    itemHeight;
    gap;
    headerOffset;
    tick().then(() => measure());
  });

  $effect(() => {
    const path = selectedPath;
    if (!path || !scrollContainer || !containerEl) return;
    const index = items.findIndex((item) => item.path === path);
    if (index < 0) return;
    tick().then(() => ensureVisible(index));
  });
</script>

<div bind:this={containerEl} class="relative w-full" style="height:{totalHeight}px">
  <div
    class="grid"
    style="grid-template-columns:repeat({Math.max(1, columns)},minmax(0,1fr));grid-auto-rows:{itemHeight}px;row-gap:{gap}px;column-gap:{columnGap ?? gap}px;height:{totalHeight}px;align-content:start"
  >
    {#each visibleEntries as entry (entry.item.path)}
      <div
        class="min-w-0"
        style="grid-row:{entry.row + 1};grid-column:{entry.column + 1};height:{itemHeight}px"
      >
        {#if children}
          {@render children(entry.item, entry.index)}
        {/if}
      </div>
    {/each}
  </div>
</div>
