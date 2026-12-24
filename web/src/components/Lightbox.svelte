<script>
  import { onMount, onDestroy } from 'svelte';
  import { Download, ChevronLeft, ChevronRight, ArrowLeft, X } from 'lucide-svelte';

  let {
    items = [],
    totalItems = undefined,
    hasMore = false,
    onLoadMore,
    currentIndex = -1,
    previewCache = {},
    fullImageCache = {},
    inline = false,
    closable = true,
    isImage = () => false,
    isVideo = () => false,
    getFileUrl,
    onLoadFull,
    onLoadVideo,
    onDownload,
    onChangeIndex,
    onOpenFolder,
    onClose,
  } = $props();

  let viewportWidth = $state(1280);
  let loadedFullPath = $state('');
  const LOAD_MORE_THRESHOLD = 10;
  let lastLoadMoreIndex = -1;

  let item = $derived(currentIndex >= 0 && currentIndex < items.length ? items[currentIndex] : null);
  let counterTotal = $derived(totalItems === undefined ? items.length : totalItems);
  let isImageItem = $derived(item ? isImage(item) : false);
  let previewUrl = $derived(item && isImageItem ? (previewCache[item.path] || '') : '');
  let fullUrl = $derived(item && isImageItem ? (fullImageCache[item.path] || '') : '');
  let isLoadingFull = $derived(item && isImageItem ? !fullImageCache[item.path] : false);
  let isVideoItem = $derived(item ? isVideo(item) : false);
  let videoUrl = $state('');
  let videoLoading = $state(false);
  let videoError = $state(false);
  let activeVideoUrl = '';
  let videoRequest = 0;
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
    const index = currentIndex;
    const length = items.length;
    if (!item || !hasMore || !onLoadMore || length === 0) return;
    if (index >= Math.max(0, length - LOAD_MORE_THRESHOLD) && index !== lastLoadMoreIndex) {
      lastLoadMoreIndex = index;
      onLoadMore();
    }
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

  $effect(() => {
    const currentItem = item;
    const currentPath = currentItem?.path;
    const request = ++videoRequest;
    if (activeVideoUrl) {
      URL.revokeObjectURL(activeVideoUrl);
      activeVideoUrl = '';
    }
    videoUrl = '';
    videoError = false;
    if (!currentItem || !isVideoItem) {
      videoLoading = false;
      return;
    }
    videoLoading = true;
    Promise.resolve(onLoadVideo?.(currentItem))
      .then((url) => {
        if (request !== videoRequest || item?.path !== currentPath) {
          if (url) URL.revokeObjectURL(url);
          return;
        }
        videoLoading = false;
        if (url) {
          activeVideoUrl = url;
          videoUrl = url;
        } else {
          videoError = true;
        }
      })
      .catch(() => {
        if (request === videoRequest) {
          videoLoading = false;
          videoError = true;
        }
      });
  });

  onDestroy(() => {
    videoRequest += 1;
    if (activeVideoUrl) URL.revokeObjectURL(activeVideoUrl);
  });

  function handleDownload(event) {
    event.stopPropagation();
    if (onDownload) {
      event.preventDefault();
      onDownload(item);
    }
  }

  function prev() {
    if (items.length <= 1) return;
    onChangeIndex((currentIndex - 1 + items.length) % items.length);
  }

  function next() {
    if (items.length <= 1) return;
    if (currentIndex === items.length - 1 && hasMore) {
      onLoadMore?.();
      return;
    }
    onChangeIndex((currentIndex + 1) % items.length);
  }

  function onKey(e) {
    if (!item) return;
    if (e.key === 'Escape') {
      if (closable) onClose();
      return;
    }
    if (e.target?.closest?.('video, input, textarea, [contenteditable="true"]')) return;
    if (e.key === 'ArrowLeft') prev();
    else if (e.key === 'ArrowRight') next();
  }
</script>

<svelte:window onkeydown={onKey} />

{#if item}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    onclick={() => { if (!inline) onClose(); }}
    role="dialog"
    tabindex="-1"
    class={inline
      ? 'relative w-full h-full min-h-0 bg-black flex flex-col items-center justify-center z-0 select-none overflow-hidden'
      : 'fixed inset-0 bg-black flex flex-col items-center justify-center z-50 select-none'}
  >
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      onclick={(e) => e.stopPropagation()}
      class="absolute top-0 left-0 right-0 z-40 pointer-events-auto h-12 {inline ? 'px-[26px]' : 'px-2.5'} flex items-center justify-between text-white/90 text-[13px] leading-none bg-gradient-to-b from-black/60 to-transparent"
    >
      <div class="flex items-center gap-3 min-w-0 flex-1 h-8">
        {#if closable}
          <button
            type="button"
            onclick={onClose}
            title="Back"
            aria-label="Back"
            class="rc-lightbox-icon-btn h-8 w-8 rounded-md inline-flex items-center justify-center cursor-pointer shrink-0 active:scale-[0.97]"
          >
            <ArrowLeft size={16} />
          </button>
        {/if}
        <span class="text-white/90 text-[13px] font-medium truncate h-8 inline-flex items-center" title={item.name}>{item.name}</span>
        {#if counterTotal > 1}
          <span class="text-white/50 text-[13px] tabular-nums shrink-0 h-8 inline-flex items-center">{currentIndex + 1} / {counterTotal}</span>
        {/if}
        {#if isLoadingFull}
          <span class="text-white/50 text-[13px] shrink-0 h-8 inline-flex items-center">Loading full image...</span>
        {/if}
      </div>
      <div class="flex items-center gap-1.5 shrink-0 h-8">
        <a
          href={downloadUrl}
          download={item.name}
          onclick={handleDownload}
          class="rc-preview-download h-8 px-2.5 rounded-md bg-[var(--accent)] hover:bg-[var(--accent-hover)] active:scale-[0.97] transition-all inline-flex items-center gap-1.5 text-xs font-medium text-[var(--accent-on-solid)]"
        >
          <Download size={13} />
          <span class="hidden sm:inline">Download</span>
        </a>
        {#if closable}
          <button
            onclick={onClose}
            title="Close (Esc)"
            class="rc-lightbox-icon-btn h-8 w-8 rounded-md inline-flex items-center justify-center cursor-pointer active:scale-[0.97]"
          >
            <X size={16} />
          </button>
        {/if}
      </div>
    </div>

    {#if items.length > 1}
      <button
        onclick={(e) => { e.stopPropagation(); prev(); }}
        title="Previous (←)"
        class="absolute {inline ? 'left-[26px]' : 'left-3'} z-20 top-1/2 -translate-y-1/2 w-10 h-10 rounded-full bg-white/10 hover:bg-white/25 text-white flex items-center justify-center cursor-pointer active:scale-[0.97] transition-all"
      >
        <ChevronLeft size={22} />
      </button>
    {/if}

    {#key item.path}
      {#if isImageItem}
        <div class="relative {inline ? 'w-full h-full min-h-0' : 'w-[88vw] h-[80vh]'} flex items-center justify-center">
          {#if !previewUrl && (!fullUrl || loadedFullPath !== item.path)}
            <div class="text-white/60 text-sm">Loading image...</div>
          {/if}
          {#if previewUrl}
            <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
            <img
              src={previewUrl}
              alt={item.name}
              onclick={(e) => e.stopPropagation()}
              onkeydown={(e) => e.stopPropagation()}
              class="absolute inset-0 w-full h-full object-contain {inline ? 'p-4 pt-16' : 'rounded-md'}"
            />
          {/if}
          {#if fullUrl}
            <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
            <img
              src={fullUrl}
              alt=""
              aria-hidden="true"
              onclick={(e) => e.stopPropagation()}
              onkeydown={(e) => e.stopPropagation()}
              onload={() => (loadedFullPath = item.path)}
              class="absolute inset-0 w-full h-full object-contain {inline ? 'p-4 pt-16' : 'rounded-md'} transition-opacity duration-300 {loadedFullPath === item.path ? 'opacity-100' : 'opacity-0'}"
            />
          {/if}
        </div>
      {:else if isVideoItem && videoUrl}
        <!-- svelte-ignore a11y_media_has_caption -->
        <video
          src={videoUrl}
          controls
          preload="metadata"
          playsinline
          aria-label={item.name}
          onclick={(e) => e.stopPropagation()}
          class={inline ? 'w-full h-full object-contain p-4 pt-16' : 'w-[88vw] h-[80vh] object-contain rounded-md bg-black'}
        >
          Your browser does not support video.
        </video>
      {:else if isVideoItem && videoLoading}
        <div class="text-white/60 text-sm">Loading video...</div>
      {:else}
        <a
          href={downloadUrl}
          download={item.name}
          aria-label={`Download ${item.name}`}
          onclick={handleDownload}
          class="w-44 h-52 rounded-xl border border-white/15 bg-white/10 hover:bg-white/15 text-white flex flex-col items-center justify-center gap-3 p-4 text-center cursor-pointer transition-all"
        >
          <div class="px-3 py-2 rounded-md bg-white/10 text-white/85 text-lg font-semibold tracking-wider">
            {isVideoItem && videoError ? 'Unavailable' : fileExtension}
          </div>
          <div class="max-w-full truncate text-white/50 hover:text-white text-xs" title={item.name}>{item.name}</div>
        </a>
      {/if}
    {/key}

    {#if items.length > 1}
      <button
        onclick={(e) => { e.stopPropagation(); next(); }}
        title="Next (→)"
        class="absolute {inline ? 'right-[26px]' : 'right-3'} z-20 top-1/2 -translate-y-1/2 w-10 h-10 rounded-full bg-white/10 hover:bg-white/25 text-white flex items-center justify-center cursor-pointer active:scale-[0.97] transition-all"
      >
        <ChevronRight size={22} />
      </button>
    {/if}
  </div>
{/if}

<style>
  .rc-lightbox-icon-btn {
    background: rgba(255, 255, 255, 0.12);
    color: #fff;
    border: 1px solid rgba(255, 255, 255, 0.22);
    transition: background-color 140ms ease, border-color 140ms ease, box-shadow 140ms ease, transform 120ms ease;
  }
  .rc-lightbox-icon-btn:hover,
  .rc-lightbox-icon-btn:focus-visible {
    background: rgba(255, 255, 255, 0.16);
    border-color: rgba(255, 255, 255, 0.45);
    box-shadow: 0 0 0 3px rgba(255, 255, 255, 0.12), 0 0 12px 1px rgba(255, 255, 255, 0.14);
    outline: none;
  }
  .rc-preview-download {
    border: 1px solid transparent;
    box-shadow: none;
    transition: background-color 140ms ease, border-color 140ms ease, box-shadow 140ms ease;
  }
  .rc-preview-download:hover,
  .rc-preview-download:focus-visible {
    transform: none;
    border-color: color-mix(in srgb, var(--accent) 70%, transparent);
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 22%, transparent), 0 0 14px 2px color-mix(in srgb, var(--accent) 28%, transparent), 0 4px 14px color-mix(in srgb, var(--accent) 28%, transparent);
    outline: none;
  }
</style>
