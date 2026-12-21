<script>
  import { onMount } from 'svelte';
  import { Download, ChevronLeft, ChevronRight, X } from 'lucide-svelte';

  let {
    items = [],
    currentIndex = -1,
    previewCache = {},
    fullImageCache = {},
    inline = false,
    isImage = () => false,
    getFileUrl,
    onLoadFull,
    onChangeIndex,
    onOpenFolder,
    onClose,
  } = $props();

  let viewportWidth = $state(1280);

  let item = $derived(currentIndex >= 0 && currentIndex < items.length ? items[currentIndex] : null);
  let isImageItem = $derived(item ? isImage(item) : false);
  let displayUrl = $derived(
    item && isImageItem ? (fullImageCache[item.path] || previewCache[item.path] || '') : ''
  );
  let isLoadingFull = $derived(item && isImageItem ? !fullImageCache[item.path] : false);
  let fileExtension = $derived(item
    ? (item.name.includes('.') ? item.name.split('.').pop()?.toUpperCase() || 'FILE' : 'FILE')
    : '');
  let downloadUrl = $derived(item ? getFileUrl(item) : '');
  let allBreadcrumbs = $derived.by(() => {
    if (!item) return [];
    const parts = (item.path || '')
      .replace(/^\/+|\/+$/g, '')
      .split('/')
      .filter(Boolean);
    const fileName = item.name || parts[parts.length - 1] || '';
    // Lightbox items are files, so the last path segment is the file itself.
    const folderParts = parts.length > 0 ? parts.slice(0, -1) : [];
    const result = [{ name: 'All files', path: '', isFile: false }];
    let path = '';
    for (const name of folderParts) {
      path = path ? `${path}/${name}` : name;
      result.push({ name, path, isFile: false });
    }
    if (fileName) result.push({ name: fileName, path: item.path || fileName, isFile: true });
    return result;
  });
  let breadcrumbs = $derived.by(() => {
    const all = allBreadcrumbs;
    if (all.length <= 3) return all;
    // Keep the root and the last two segments when the path needs more room.
    const availableWidth = Math.max(240, viewportWidth - 360);
    const estimatedWidth = all.reduce((sum, crumb) => sum + crumb.name.length * 7 + 32, 0);
    if (estimatedWidth <= availableWidth) return all;
    return [all[0], { name: '...', path: '', ellipsis: true }, ...all.slice(-2)];
  });

  onMount(() => {
    const updateViewport = () => { viewportWidth = window.innerWidth; };
    updateViewport();
    window.addEventListener('resize', updateViewport);
    return () => window.removeEventListener('resize', updateViewport);
  });

  $effect(() => {
    if (item && isImageItem && !fullImageCache[item.path]) {
      onLoadFull?.(item);
    }
    // Preload the next image in the background so switching is instant
    if (item && isImageItem && items.length > 1) {
      const nextItem = items[(currentIndex + 1) % items.length];
      if (nextItem && isImage(nextItem) && !fullImageCache[nextItem.path]) {
        const t = setTimeout(() => onLoadFull?.(nextItem), 150);
        return () => clearTimeout(t);
      }
    }
  });

  function prev() {
    if (items.length <= 1) return;
    onChangeIndex((currentIndex - 1 + items.length) % items.length);
  }

  function next() {
    if (items.length <= 1) return;
    onChangeIndex((currentIndex + 1) % items.length);
  }

  function onKey(e) {
    if (!item) return;
    if (e.key === 'Escape') onClose();
    else if (e.key === 'ArrowLeft') prev();
    else if (e.key === 'ArrowRight') next();
  }
</script>

<svelte:window onkeydown={onKey} />

{#if item}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    onclick={() => { if (!inline) onClose(); }}
    onkeydown={onKey}
    role="dialog"
    tabindex="-1"
    class={inline
      ? 'relative w-full h-full min-h-0 bg-black/92 flex flex-col items-center justify-center z-0 select-none overflow-hidden'
      : 'fixed inset-0 bg-black/92 flex flex-col items-center justify-center z-50 select-none'}
  >
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      onclick={(e) => e.stopPropagation()}
      class="absolute top-0 left-0 right-0 h-12 px-4 flex items-center justify-between text-white/90 text-[13px] bg-gradient-to-b from-black/60 to-transparent"
    >
      <div class="flex items-center gap-3 min-w-0 flex-1">
        <nav aria-label="File path" class="flex items-center min-w-0 overflow-hidden">
          {#each breadcrumbs as crumb, index}
            {#if index > 0}
              <ChevronRight size={12} class="text-white/35 shrink-0" />
            {/if}
            {#if crumb.ellipsis}
              <span class="px-1 text-white/45 shrink-0">...</span>
            {:else if crumb.isFile}
              <span class="max-w-[220px] truncate font-medium text-white/90">{crumb.name}</span>
            {:else}
              <button
                type="button"
                onclick={(e) => { e.stopPropagation(); onOpenFolder?.(crumb.path); }}
                class="max-w-[180px] truncate px-1 py-0.5 rounded text-white/65 hover:text-white hover:bg-white/10 cursor-pointer"
              >{crumb.name}</button>
            {/if}
          {/each}
        </nav>
        {#if items.length > 1}
          <span class="text-white/50 text-xs tabular-nums shrink-0">{currentIndex + 1} / {items.length}</span>
        {/if}
        {#if isLoadingFull}
          <span class="text-white/50 text-xs shrink-0">Loading full image...</span>
        {/if}
      </div>
      <div class="flex items-center gap-1.5 shrink-0">
        <a
          href={downloadUrl}
          download={item.name}
          class="h-8 px-2.5 rounded-md bg-[var(--accent)] hover:bg-[var(--accent-hover)] inline-flex items-center gap-1.5 text-xs font-medium text-[var(--accent-on-solid)]"
        >
          <Download size={13} />
          <span class="hidden sm:inline">Download</span>
        </a>
        <button
          onclick={onClose}
          title="Close (Esc)"
          class="h-8 w-8 rounded-md bg-white/10 hover:bg-white/20 inline-flex items-center justify-center cursor-pointer"
        >
          <X size={16} />
        </button>
      </div>
    </div>

    {#if items.length > 1}
      <button
        onclick={(e) => { e.stopPropagation(); prev(); }}
        title="Previous (←)"
        class="absolute left-3 top-1/2 -translate-y-1/2 w-10 h-10 rounded-full bg-white/10 hover:bg-white/25 text-white flex items-center justify-center cursor-pointer"
      >
        <ChevronLeft size={22} />
      </button>
    {/if}

    {#key item.path}
      {#if isImageItem}
        {#if displayUrl}
          <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
          <img
            src={displayUrl}
            alt={item.name}
            onclick={(e) => e.stopPropagation()}
            onkeydown={(e) => e.stopPropagation()}
            class={inline ? 'w-full h-full object-contain p-4 pt-16' : 'w-[88vw] h-[80vh] object-contain rounded-md'}
          />
        {:else}
          <div class="text-white/60 text-sm">Loading image...</div>
        {/if}
      {:else}
        <div class="w-44 h-52 rounded-xl border border-white/15 bg-white/10 flex flex-col items-center justify-center gap-3 p-4 text-center">
          <div class="px-3 py-2 rounded-md bg-white/10 text-white/85 text-lg font-semibold tracking-wider">
            {fileExtension}
          </div>
          <div class="max-w-full truncate text-white/50 text-xs" title={item.name}>{item.name}</div>
        </div>
      {/if}
    {/key}

    {#if items.length > 1}
      <button
        onclick={(e) => { e.stopPropagation(); next(); }}
        title="Next (→)"
        class="absolute right-3 top-1/2 -translate-y-1/2 w-10 h-10 rounded-full bg-white/10 hover:bg-white/25 text-white flex items-center justify-center cursor-pointer"
      >
        <ChevronRight size={22} />
      </button>
    {/if}
  </div>
{/if}
