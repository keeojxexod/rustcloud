<script>
  import {
    Menu,
    Search,
    X,
    Share2,
    Users,
    Star,
    Clock,
    Tag,
    Activity,
    Trash2,
    PanelLeftClose,
    PanelLeftOpen,
  } from 'lucide-svelte';
  import Logo from '../lib/Logo.svelte';
  import FileTypeIcon from './FileTypeIcon.svelte';

  let {
    sidebarExpanded = true,
    onToggleSidebar,
    searchQuery = $bindable(''),
    searchResults = [],
    searching = false,
    onSearchInput,
    onOpenSearchList,
    onSelectSearchResult,
    onSwitchSection,
    onOpenMobileMenu,
    onGoHome,
    wide = false,
    onOpenSearch,
    commandPanel,
  } = $props();

  const quickSections = [
    { id: 'recent', label: 'Recent', icon: Clock },
    { id: 'favorites', label: 'Favorites', icon: Star },
    { id: 'shared_others', label: 'Shared with others', icon: Share2 },
    { id: 'shared_me', label: 'Shared with me', icon: Users },
  ];

  let searchFocused = $state(false);
  let activeIdx = $state(-1);

  function onSearchKey(e) {
    if (e.key === 'Escape') {
      searchFocused = false;
      activeIdx = -1;
      e.target.blur();
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      if (searchResults.length > 0) {
        activeIdx = (activeIdx + 1) % searchResults.length;
        setTimeout(() => document.querySelector(`[data-search-idx="${activeIdx}"]`)?.scrollIntoView({ block: 'nearest' }), 0);
      }
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      if (searchResults.length > 0) {
        activeIdx = activeIdx <= 0 ? searchResults.length - 1 : activeIdx - 1;
        setTimeout(() => document.querySelector(`[data-search-idx="${activeIdx}"]`)?.scrollIntoView({ block: 'nearest' }), 0);
      }
    } else if (e.key === 'Enter') {
      e.preventDefault();
      if (activeIdx >= 0 && searchResults[activeIdx]) {
        onSelectSearchResult?.(searchResults[activeIdx]);
        searchFocused = false;
        activeIdx = -1;
      } else if (searchQuery.trim()) {
        onOpenSearchList?.();
        searchFocused = false;
        activeIdx = -1;
      }
    }
  }
</script>

<header class="h-[54px] w-full shrink-0 bg-[var(--bg-surface)] text-[var(--text-header)] select-none z-30">
  <div class="relative max-w-[1312px] mx-auto w-full h-full flex items-center">
  <!-- Left: Sidebar Header Zone (same width & background as sidebar, with continuous right divider) -->
  <div class="hidden md:flex items-center {sidebarExpanded ? 'w-[224px] justify-between px-3.5' : 'w-[58px] justify-center px-1'} h-full bg-[var(--bg-sidebar)] border-r border-[var(--border-subtle)]/55 shrink-0 transition-all duration-200">
    {#if sidebarExpanded}
      <button
        type="button"
        onclick={() => onGoHome?.()}
        title="Go to Home"
        class="flex items-center gap-2 min-w-0 cursor-pointer hover:opacity-80 transition-opacity"
      >
        <div class="text-[var(--accent)] shrink-0">
          <Logo size={20} />
        </div>
        <span class="text-[15px] font-semibold tracking-tight truncate">Rustcloud</span>
      </button>
    {/if}
    <button
      type="button"
      onclick={() => onToggleSidebar?.()}
      title={sidebarExpanded ? 'Collapse sidebar' : 'Expand sidebar'}
      class="h-7 w-7 flex items-center justify-center rounded-md text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer shrink-0 transition-colors"
    >
      {#if sidebarExpanded}
        <PanelLeftClose size={16} strokeWidth={1.6} />
      {:else}
        <PanelLeftOpen size={16} strokeWidth={1.6} />
      {/if}
    </button>
  </div>

  <!-- Main Header Zone: Mobile menu + Command panel + Search actions -->
  <div class="flex-1 min-w-0 h-full flex items-center justify-between px-4 gap-3 relative md:mx-px md:px-0 md:gap-0">
  <div class="flex items-center gap-2.5 shrink-0">
    <button
      onclick={onOpenMobileMenu}
      title="Open menu"
      class="p-2 rounded-md hover:bg-[var(--bg-active)] md:hidden cursor-pointer shrink-0"
    >
      <Menu size={19} />
    </button>
  </div>

  <div class="flex-1 min-w-0 h-full flex items-center px-2 bg-[var(--bg-surface)]">
    {@render commandPanel?.()}
  </div>

  <!-- Center: Google Drive-style live search bar temporarily hidden -->
  <div class="hidden absolute left-1/2 -translate-x-1/2 w-[420px] lg:w-[480px] z-40">
    <div class="relative flex items-center">
      <Search size={15} class="absolute left-3.5 text-[var(--text-tertiary)] pointer-events-none" />
      <input
        type="text"
        placeholder="Search files and folders..."
        bind:value={searchQuery}
        oninput={() => { activeIdx = -1; onSearchInput?.(); }}
        onfocus={() => (searchFocused = true)}
        onblur={() => setTimeout(() => (searchFocused = false), 150)}
        onkeydown={onSearchKey}
        class="rc-search-input w-full h-[36px] pl-10 pr-14 rounded-lg bg-[var(--bg-subtle)] border border-[var(--border-color)] text-[13.5px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:bg-[var(--bg-surface)] focus:border-[var(--accent)]/60 select-text"
      />
      {#if searchQuery}
        <button
          type="button"
          onclick={() => { searchQuery = ''; activeIdx = -1; onSearchInput?.(); }}
          title="Clear"
          class="absolute right-2 p-1 rounded-md hover:bg-[var(--bg-active)] text-[var(--text-tertiary)] cursor-pointer"
        >
          <X size={14} />
        </button>
      {:else}
        <kbd class="absolute right-2.5 text-[10.5px] font-medium bg-[var(--bg-surface)] border border-[var(--border-color)] rounded px-1.5 py-0.5 leading-none text-[var(--text-tertiary)] pointer-events-none">
          Ctrl+K
        </kbd>
      {/if}
    </div>

    {#if searchFocused && !searchQuery.trim()}
      <div class="absolute left-0 right-0 top-[42px] bg-[var(--bg-surface)] border border-[var(--border-color)] rounded-lg shadow-2xl p-1.5 flex flex-col gap-0.5">
        <div class="px-2.5 py-1 text-[11px] font-semibold text-[var(--text-tertiary)] uppercase tracking-wide">
          Quick jump
        </div>
        {#each quickSections as qs}
          {@const Icon = qs.icon}
          <button
            type="button"
            onmousedown={(e) => {
              e.preventDefault();
              onSwitchSection?.(qs.id);
              searchFocused = false;
            }}
            class="rc-menu-item w-full px-2.5 py-2 rounded-md flex items-center gap-2.5 text-left text-[13.5px] text-[var(--text-primary)] cursor-pointer"
          >
            <Icon size={15} class="text-[var(--accent)] shrink-0" />
            <span>{qs.label}</span>
          </button>
        {/each}
      </div>
    {:else if searchFocused && searchQuery.trim()}
      <div class="absolute left-0 right-0 top-[42px] bg-[var(--bg-surface)] border border-[var(--border-color)] rounded-lg shadow-2xl overflow-hidden flex flex-col">
        <div class="max-h-[300px] overflow-y-auto p-1.5 flex flex-col gap-0.5">
          {#if searching}
            <div class="py-5 text-center text-[13px] text-[var(--text-tertiary)]">Searching...</div>
          {:else if searchResults.length === 0}
            <div class="py-5 text-center text-[13px] text-[var(--text-tertiary)]">No matching files found</div>
          {:else}
            {#each searchResults as res, idx}
              <button
                type="button"
                data-search-idx={idx}
                onmousedown={(e) => {
                  e.preventDefault();
                  onSelectSearchResult?.(res);
                  searchFocused = false;
                }}
                onmouseenter={() => (activeIdx = idx)}
                class="rc-menu-item w-full px-2.5 py-2 rounded-md flex items-center gap-2.5 text-left cursor-pointer {activeIdx === idx ? 'bg-[var(--bg-active)]' : ''}"
              >
                <FileTypeIcon item={{ name: res.title || res.subline || '', isDir: res.resourceType === 'collection' }} size={16} />
                <div class="flex-1 min-w-0">
                  <div class="text-[13.5px] font-medium text-[var(--text-primary)] truncate">{res.title || res.subline}</div>
                  {#if res.subline}
                    <div class="text-[11px] text-[var(--text-tertiary)] truncate">{res.subline}</div>
                  {/if}
                </div>
              </button>
            {/each}
          {/if}
        </div>
        {#if !searching && searchResults.length > 0}
          <div class="border-t border-[var(--border-subtle)] bg-[var(--bg-surface)] px-3 py-2 flex items-center justify-between text-[12px] shrink-0">
            <span class="text-[var(--text-tertiary)]">{searchResults.length} found</span>
            <button
              type="button"
              onmousedown={(e) => {
                e.preventDefault();
                onOpenSearchList?.();
                searchFocused = false;
              }}
              class="text-[var(--accent)] font-medium hover:underline cursor-pointer"
            >
              ↵ All results
            </button>
          </div>
        {/if}
      </div>
    {/if}
  </div>

  <!-- Right: Mobile search icon button -->
  <div class="flex items-center justify-end gap-2 shrink-0">
    <button
      onclick={onOpenSearch}
      title="Search (Ctrl+K)"
      aria-label="Search"
      class="rc-menu-item md:hidden w-7 h-7 rounded-md flex items-center justify-center text-[var(--text-header)] hover:bg-[var(--bg-active)] transition-colors cursor-pointer"
    >
      <Search size={16} />
    </button>
  </div>
  </div>
  </div>
</header>
