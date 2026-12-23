<script>
  import { tick, untrack } from 'svelte';
  import { Search, Clock, X } from 'lucide-svelte';
  import FileTypeIcon from './FileTypeIcon.svelte';
  import AutoScrollbar from './AutoScrollbar.svelte';
  import { formatDate } from '../lib/api.js';

  let {
    open = false,
    searchQuery = $bindable(''),
    searchResults = [],
    resultItems = [],
    recentItems = [],
    recentLoading = false,
    previewCache = {},
    isImage = () => false,
    onEnsurePreview,
    searching = false,
    searchError = '',
    onSearchInput,
    onOpenSearchList,
    onSelectSearchResult,
    onSelectRecent,
    onClose,
  } = $props();

  let inputEl = $state(null);
  let resultsEl = $state(null);
  let activeIndex = $state(0);
  let hoverIndex = $state(-1);
  let isScrolling = $state(false);
  let scrollHideTimer;

  let showViewAll = $derived(!searching && !searchError && !!searchQuery.trim() && searchResults.length > 0);
  let activeList = $derived.by(() => {
    if (searching || searchError) return [];
    const items = searchQuery.trim() ? searchResults : recentItems.slice(0, 10);
    return showViewAll ? [{ viewAll: true }, ...items] : items;
  });

  function resultItem(res, idx) {
    return resultItems[idx] || {
      ...res,
      name: res.title || res.subline || '',
      isDir: res.resourceType === 'collection',
    };
  }

  $effect(() => {
    if (open) {
      activeIndex = 0;
      hoverIndex = -1;
      const items = searchQuery.trim() ? resultItems : recentItems.slice(0, 10);
      untrack(() => items.forEach((item) => onEnsurePreview?.(item)));
      setTimeout(() => inputEl?.focus(), 20);
    }
  });

  $effect(() => {
    searchQuery;
    searchResults;
    searchError;
    activeIndex = 0;
    hoverIndex = -1;
  });

  // Only keyboard navigation scrolls the active item into view. Mouse hover
  // deliberately has its own index and never triggers this effect.
  $effect(() => {
    activeIndex;
    if (!open) return;
    tick().then(() => {
      if (!open) return;
      resultsEl?.querySelector(`[data-search-index="${activeIndex}"]`)?.scrollIntoView({ block: 'nearest' });
    });
  });

  function onResultsScroll() {
    isScrolling = true;
    clearTimeout(scrollHideTimer);
    scrollHideTimer = setTimeout(() => (isScrolling = false), 900);
  }

  function moveActive(direction) {
    if (activeList.length === 0) return;
    hoverIndex = -1;
    activeIndex = (activeIndex + direction + activeList.length) % activeList.length;
  }

  function openActive() {
    const target = activeList[activeIndex];
    if (!target) return;
    if (target.viewAll) onOpenSearchList();
    else if (searchQuery.trim()) onSelectSearchResult(target);
    else onSelectRecent(target);
  }

  function handleWindowKey(e) {
    if (!open) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      onClose();
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      moveActive(1);
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      moveActive(-1);
    } else if (e.key === 'Enter' && activeList.length > 0) {
      e.preventDefault();
      e.stopImmediatePropagation();
      openActive();
    }
  }
</script>

<svelte:window onkeydown={handleWindowKey} />

{#if open}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    onpointerdown={(e) => { if (e.target === e.currentTarget) onClose(); }}
    class="rc-modal-overlay fixed inset-0 z-50 flex items-start justify-center pt-[12vh] px-4"
  >
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      onclick={(e) => e.stopPropagation()}
      role="dialog"
      tabindex="-1"
      aria-modal="true"
      aria-label="Search"
      class="rc-modal-panel w-full max-w-[560px] bg-[var(--bg-surface)] border border-[var(--border-color)] shadow-2xl overflow-hidden flex flex-col max-h-[68vh]"
    >
      <div class="rc-modal-header">
        <Search size={16} class="text-[var(--text-tertiary)] shrink-0" />
        <input
          bind:this={inputEl}
          type="text"
          placeholder="Search files and folders..."
          value={searchQuery}
          oninput={(event) => {
            searchQuery = event.currentTarget.value;
            onSearchInput?.();
          }}
          onkeydown={(event) => {
            if ((event.ctrlKey || event.metaKey) && event.code === 'KeyV') event.stopPropagation();
          }}
          class="flex-1 min-w-0 bg-transparent text-[14px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] outline-none"
        />
        <button
          type="button"
          onclick={onClose}
          class="p-1 rounded hover:bg-[var(--bg-hover)] text-[var(--text-tertiary)] cursor-pointer shrink-0"
          aria-label="Close search"
          title="Close search"
        >
          <X size={14} />
        </button>
      </div>

      <div class="relative h-[2px] shrink-0 overflow-hidden pointer-events-none">
        {#if searching || recentLoading}
          <div class="absolute inset-0 overflow-hidden" role="progressbar" aria-label="Searching">
            <div class="rc-shimmer h-full w-1/2"></div>
          </div>
        {:else}
          <div class="h-px bg-[var(--border-subtle)]"></div>
        {/if}
      </div>

      <div
        bind:this={resultsEl}
        onscroll={onResultsScroll}
        onmouseleave={() => (hoverIndex = -1)}
        class="rc-overlay-scroll flex-1 overflow-y-auto p-1.5"
      >
        {#if searchQuery.trim()}
          {#if searching}
            <div class="py-8 text-center text-[12.5px] text-[var(--text-tertiary)]" aria-live="polite">Searching...</div>
          {:else if searchError}
            <div class="py-8 text-center text-[12.5px] text-[var(--danger)]" role="alert">{searchError}</div>
          {:else if searchResults.length === 0}
            <div class="py-8 text-center text-[12.5px] text-[var(--text-tertiary)]">No matching files found</div>
          {:else}
            <button
              type="button"
              data-search-index="0"
              onclick={(e) => { e.stopPropagation(); onOpenSearchList(); }}
              onmouseenter={() => (hoverIndex = 0)}
              class="w-full px-2.5 py-2 rounded-md flex items-center gap-2.5 text-left text-[13px] font-medium text-[var(--text-primary)] cursor-pointer {activeIndex === 0 ? 'bg-[var(--accent-soft)]' : hoverIndex === 0 ? 'rc-row-hover' : ''}"
            >
              <Search size={32} strokeWidth={1} class="shrink-0 text-[var(--text-secondary)]" />
              <span class="truncate">View all results for &quot;{searchQuery.trim()}&quot;</span>
            </button>
            <div class="px-2.5 py-3 text-[11px] font-medium text-[var(--text-secondary)]" data-testid="search-results-count">
              {searchResults.length === 30 ? 'First 30 results' : `${searchResults.length} results found`}
            </div>
            {#each searchResults as res, idx}
              {@const item = resultItem(res, idx)}
              {@const resultPath = item.path || res.subline || ''}
              <button
                type="button"
                data-search-index={idx + 1}
                onclick={() => onSelectSearchResult(res)}
                onmouseenter={() => (hoverIndex = idx + 1)}
                class="w-full px-2.5 py-2 rounded-md flex items-center gap-2.5 text-left cursor-pointer {activeIndex === idx + 1 ? 'bg-[var(--accent-soft)]' : hoverIndex === idx + 1 ? 'rc-row-hover' : ''}"
              >
                {#if !item.isDir && isImage(item) && previewCache[item.path]}
                  <img src={previewCache[item.path]} alt="" class="w-8 h-8 rounded-[4px] object-cover shrink-0" />
                {:else}
                  <FileTypeIcon {item} size={32} {isImage} />
                {/if}
                <div class="flex-1 min-w-0">
                  <div class="text-[13px] font-normal text-[var(--text-primary)] truncate">{res.title || res.subline}</div>
                  {#if resultPath}
                    <div class="mt-0.5 min-w-0">
                      <span class="block max-w-full truncate text-[11px] text-[var(--text-tertiary)]" title={resultPath}>{resultPath}</span>
                    </div>
                  {/if}
                </div>
              </button>
            {/each}
          {/if}
        {:else}
          <div class="px-2.5 py-3 text-[11px] font-medium text-[var(--text-secondary)] flex items-center gap-1.5">
            <Clock size={12} />
            <span>Recent files</span>
          </div>
          {#if !recentLoading && recentItems.length === 0}
            <div class="py-8 text-center text-[12.5px] text-[var(--text-tertiary)]">No recent files</div>
          {:else}
            {#each recentItems.slice(0, 10) as item, idx}
              <button
                type="button"
                data-search-index={idx}
                onclick={() => onSelectRecent(item)}
                onmouseenter={() => (hoverIndex = idx)}
                class="w-full px-2.5 py-2 rounded-md flex items-center gap-2.5 text-left cursor-pointer {activeIndex === idx ? 'bg-[var(--accent-soft)]' : hoverIndex === idx ? 'rc-row-hover' : ''}"
              >
                {#if !item.isDir && isImage(item) && previewCache[item.path]}
                  <img src={previewCache[item.path]} alt="" class="w-8 h-8 rounded-[4px] object-cover shrink-0" />
                {:else}
                  <FileTypeIcon {item} size={32} {isImage} />
                {/if}
                <span class="flex-1 text-[13px] font-normal text-[var(--text-primary)] truncate">{item.name}</span>
                {#if item.lastModified}
                  <small class="text-[11px] text-[var(--text-secondary)] tabular-nums shrink-0">
                    {formatDate(item.lastModified)}
                  </small>
                {/if}
              </button>
            {/each}
          {/if}
        {/if}
      </div>
      <AutoScrollbar scrollContainer={resultsEl} active={isScrolling} zIndex={60} />

      <div class="px-3 py-1.5 border-t border-[var(--border-subtle)] bg-[var(--bg-subtle)]/50 text-[11px] text-[var(--text-secondary)] flex items-center gap-3">
        <span>↑↓ Navigate</span>
        <span>↵ Open</span>
        <span>Esc Close</span>
      </div>
    </div>
  </div>
{/if}
