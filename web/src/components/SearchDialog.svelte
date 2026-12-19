<script>
  import { Search, Clock, X } from 'lucide-svelte';
  import FileTypeIcon from './FileTypeIcon.svelte';
  import { formatDate } from '../lib/api.js';

  let {
    open = false,
    searchQuery = $bindable(''),
    searchResults = [],
    recentItems = [],
    searching = false,
    onSearchInput,
    onOpenSearchList,
    onSelectSearchResult,
    onSelectRecent,
    onClose,
  } = $props();

  let inputEl = $state(null);
  let activeIndex = $state(0);

  let activeList = $derived(searchQuery.trim() ? searchResults : recentItems.slice(0, 10));

  $effect(() => {
    if (open) {
      activeIndex = 0;
      setTimeout(() => inputEl?.focus(), 20);
    }
  });

  $effect(() => {
    searchQuery;
    searchResults;
    activeIndex = 0;
  });

  function handleWindowKey(e) {
    if (!open) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      onClose();
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      if (activeList.length > 0) activeIndex = (activeIndex + 1) % activeList.length;
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      if (activeList.length > 0) activeIndex = (activeIndex - 1 + activeList.length) % activeList.length;
    } else if (e.key === 'Enter' && activeList.length > 0) {
      e.preventDefault();
      const target = activeList[activeIndex];
      if (searchQuery.trim()) onSelectSearchResult(target);
      else onSelectRecent(target);
    }
  }
</script>

<svelte:window onkeydown={handleWindowKey} />

{#if open}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    onclick={onClose}
    class="fixed inset-0 z-50 bg-black/40 backdrop-blur-[2px] flex items-start justify-center pt-[12vh] px-4"
  >
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      onclick={(e) => e.stopPropagation()}
      class="w-full max-w-[560px] bg-[var(--bg-surface)] border border-[var(--border-color)] rounded-xl shadow-2xl overflow-hidden flex flex-col max-h-[68vh]"
    >
      <div class="h-12 px-4 border-b border-[var(--border-color)] flex items-center gap-3 shrink-0">
        <Search size={16} class="text-[var(--text-tertiary)] shrink-0" />
        <input
          bind:this={inputEl}
          type="text"
          placeholder="Search files and folders..."
          bind:value={searchQuery}
          oninput={onSearchInput}
          class="flex-1 bg-transparent text-[14px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] outline-none"
        />
        {#if searchQuery}
          <button
            type="button"
            onclick={() => { searchQuery = ''; onSearchInput(); inputEl?.focus(); }}
            class="p-1 rounded hover:bg-[var(--bg-hover)] text-[var(--text-tertiary)] cursor-pointer"
          >
            <X size={14} />
          </button>
        {/if}
        <kbd class="text-[10px] font-medium text-[var(--text-tertiary)] bg-[var(--bg-subtle)] border border-[var(--border-color)] rounded px-1.5 py-0.5 hidden sm:inline">
          ESC
        </kbd>
      </div>

      <div class="flex-1 overflow-y-auto p-1.5">
        {#if searchQuery.trim()}
          {#if searching}
            <div class="py-8 text-center text-[12.5px] text-[var(--text-tertiary)]">Searching...</div>
          {:else if searchResults.length === 0}
            <div class="py-8 text-center text-[12.5px] text-[var(--text-tertiary)]">No matching files found</div>
          {:else}
            <div class="flex items-center justify-between px-2.5 py-1.5 text-[11px] font-medium text-[var(--text-secondary)]">
              <span>{searchResults.length} results</span>
              <button
                type="button"
                onclick={(e) => { e.stopPropagation(); onOpenSearchList(); }}
                class="text-[var(--accent)] font-semibold hover:underline cursor-pointer"
              >
                Open list view
              </button>
            </div>
            {#each searchResults as res, idx}
              <button
                type="button"
                onclick={() => onSelectSearchResult(res)}
                onmouseenter={() => (activeIndex = idx)}
                class="w-full px-2.5 py-2 rounded-lg flex items-center gap-2.5 text-left cursor-pointer {activeIndex === idx ? 'bg-[var(--bg-hover)]' : ''}"
              >
                <FileTypeIcon item={{ name: res.title || res.subline || '', isDir: res.resourceType === 'collection' }} size={15} />
                <div class="flex-1 min-w-0">
                  <div class="text-[13px] font-medium text-[var(--text-primary)] truncate">{res.title || res.subline}</div>
                  {#if res.subline}
                    <div class="text-[11px] text-[var(--text-secondary)] truncate">{res.subline}</div>
                  {/if}
                </div>
              </button>
            {/each}
          {/if}
        {:else}
          <div class="px-2.5 py-1.5 text-[11px] font-medium text-[var(--text-secondary)] flex items-center gap-1.5">
            <Clock size={12} />
            <span>Recent files</span>
          </div>
          {#if recentItems.length === 0}
            <div class="py-8 text-center text-[12.5px] text-[var(--text-tertiary)]">No recent files</div>
          {:else}
            {#each recentItems.slice(0, 10) as item, idx}
              <button
                type="button"
                onclick={() => onSelectRecent(item)}
                onmouseenter={() => (activeIndex = idx)}
                class="w-full px-2.5 py-2 rounded-lg flex items-center gap-2.5 text-left cursor-pointer {activeIndex === idx ? 'bg-[var(--bg-hover)]' : ''}"
              >
                <FileTypeIcon {item} size={15} />
                <span class="flex-1 text-[13px] font-medium text-[var(--text-primary)] truncate">{item.name}</span>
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

      <div class="px-3 py-1.5 border-t border-[var(--border-subtle)] bg-[var(--bg-subtle)]/50 text-[11px] text-[var(--text-secondary)] flex items-center gap-3">
        <span>↑↓ Navigate</span>
        <span>↵ Open</span>
        <span>Esc Close</span>
      </div>
    </div>
  </div>
{/if}
