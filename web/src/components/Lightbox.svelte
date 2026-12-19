<script>
  import { Download, ChevronLeft, ChevronRight, Play, Pause, X } from 'lucide-svelte';

  let {
    items = [],
    currentIndex = -1,
    previewCache = {},
    fullImageCache = {},
    getFileUrl,
    onLoadFull,
    onChangeIndex,
    onClose,
  } = $props();

  let playing = $state(false);
  let timer;

  let item = $derived(currentIndex >= 0 && currentIndex < items.length ? items[currentIndex] : null);
  let displayUrl = $derived(
    item ? (fullImageCache[item.path] || previewCache[item.path] || '') : ''
  );
  let isLoadingFull = $derived(item ? !fullImageCache[item.path] : false);
  let downloadUrl = $derived(item ? getFileUrl(item) : '');

  $effect(() => {
    if (item && !fullImageCache[item.path]) {
      onLoadFull?.(item);
    }
    // Preload the next image in the background so switching is instant
    if (item && items.length > 1) {
      const nextItem = items[(currentIndex + 1) % items.length];
      if (nextItem && !fullImageCache[nextItem.path]) {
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

  function togglePlay() {
    playing = !playing;
  }

  $effect(() => {
    clearInterval(timer);
    if (playing && item && items.length > 1) {
      timer = setInterval(() => {
        next();
      }, 3000);
    }
    return () => clearInterval(timer);
  });

  $effect(() => {
    if (!item) playing = false;
  });

  function onKey(e) {
    if (!item) return;
    if (e.key === 'Escape') onClose();
    else if (e.key === 'ArrowLeft') prev();
    else if (e.key === 'ArrowRight') next();
    else if (e.key === ' ') {
      e.preventDefault();
      togglePlay();
    }
  }
</script>

<svelte:window onkeydown={onKey} />

{#if item}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    onclick={onClose}
    onkeydown={onKey}
    role="dialog"
    tabindex="-1"
    class="fixed inset-0 bg-black/92 flex flex-col items-center justify-center z-50 select-none"
  >
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      onclick={(e) => e.stopPropagation()}
      class="absolute top-0 left-0 right-0 h-12 px-4 flex items-center justify-between text-white/90 text-[13px] bg-gradient-to-b from-black/60 to-transparent"
    >
      <div class="flex items-center gap-3 min-w-0">
        <span class="truncate font-medium">{item.name}</span>
        {#if items.length > 1}
          <span class="text-white/50 text-xs tabular-nums shrink-0">{currentIndex + 1} / {items.length}</span>
        {/if}
        {#if isLoadingFull}
          <span class="text-white/50 text-xs shrink-0">Loading full image...</span>
        {/if}
      </div>
      <div class="flex items-center gap-1.5 shrink-0">
        {#if items.length > 1}
          <button
            onclick={togglePlay}
            title={playing ? 'Pause slideshow (Space)' : 'Start slideshow (Space)'}
            class="h-8 px-2.5 rounded-md bg-white/10 hover:bg-white/20 inline-flex items-center gap-1.5 text-xs cursor-pointer"
          >
            {#if playing}<Pause size={13} /><span>Pause</span>{:else}<Play size={13} /><span>Slideshow</span>{/if}
          </button>
        {/if}
        <a
          href={downloadUrl}
          download={item.name}
          class="h-8 px-2.5 rounded-md bg-[var(--accent)] hover:bg-[var(--accent-hover)] inline-flex items-center gap-1.5 text-xs font-medium text-white"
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
      {#if displayUrl}
        <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
        <img
          src={displayUrl}
          alt={item.name}
          onclick={(e) => e.stopPropagation()}
          onkeydown={(e) => e.stopPropagation()}
          class="w-[88vw] h-[80vh] object-contain rounded-md"
        />
      {:else}
        <div class="text-white/60 text-sm">Loading image...</div>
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
