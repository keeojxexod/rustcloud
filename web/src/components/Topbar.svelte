<script>
  import {
    Menu,
    Plus,
    ChevronDown,
    FolderPlus,
    Upload,
    Search,
    Sun,
    Moon,
    Palette,
    Sparkles,
    Settings,
    LogOut,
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
    user,
    skin,
    theme,
    sidebarExpanded = true,
    onToggleSidebar,
    newMenuOpen = $bindable(false),
    userMenuOpen = $bindable(false),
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
    isTrash = false,
    onOpenSearch,
    onCreateFolder,
    onUploadFiles,
    onToggleTheme,
    onToggleSkin,
    onOpenSettings,
    onLogout,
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

<header class="h-[54px] w-full shrink-0 bg-[var(--bg-header)] text-[var(--text-header)] select-none z-30">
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

  <!-- Main Header Zone: Mobile menu + New (left) + Search (center) + Avatar (right) -->
  <div class="flex-1 min-w-0 h-full flex items-center justify-between px-4 gap-3 relative">
  <div class="flex items-center gap-2.5 shrink-0">
    <button
      onclick={onOpenMobileMenu}
      title="Open menu"
      class="p-2 rounded-md hover:bg-[var(--bg-active)] md:hidden cursor-pointer shrink-0"
    >
      <Menu size={19} />
    </button>

    {#if !isTrash}
    <div class="relative new-btn-wrap shrink-0">
      <button
        onclick={() => (newMenuOpen = !newMenuOpen)}
        title="Create or upload"
        class="h-[32px] inline-flex items-center gap-1.5 px-3 rounded-lg bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-white text-[13px] font-medium cursor-pointer"
      >
        <Plus size={15} />
        <span>New</span>
        <ChevronDown size={12} class="opacity-80" />
      </button>
      {#if newMenuOpen}
        <div class="absolute left-0 top-[33px] w-44 bg-[var(--bg-surface)] text-[var(--text-primary)] border border-[var(--border-color)] rounded-lg shadow-xl p-1 z-50 flex flex-col gap-0.5">
          <button
            onclick={onCreateFolder}
            class="rc-menu-item flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[12.5px] hover:bg-[var(--bg-active)] text-left cursor-pointer"
          >
            <FolderPlus size={14} class="text-[var(--text-secondary)]" />
            <span>New folder</span>
          </button>
          <label class="rc-menu-item flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[12.5px] hover:bg-[var(--bg-active)] text-left cursor-pointer">
            <Upload size={14} class="text-[var(--text-secondary)]" />
            <span>Upload files</span>
            <input type="file" multiple hidden onchange={(e) => onUploadFiles(e.target.files)} />
          </label>
        </div>
      {/if}
    </div>
    {/if}
  </div>

  <!-- Center: Google Drive-style live search bar dead-center in the header -->
  <div class="hidden md:block absolute left-1/2 -translate-x-1/2 w-[420px] lg:w-[480px] z-40">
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

  <!-- Right: Mobile search icon button + User Profile Avatar -->
  <div class="flex items-center justify-end gap-2 shrink-0 relative avatar-wrap">
    <button
      onclick={onOpenSearch}
      title="Search (Ctrl+K)"
      aria-label="Search"
      class="rc-menu-item md:hidden w-7 h-7 rounded-md flex items-center justify-center text-[var(--text-header)] hover:bg-[var(--bg-active)] transition-colors cursor-pointer"
    >
      <Search size={16} />
    </button>
    <button
      onclick={() => (userMenuOpen = !userMenuOpen)}
      title={user}
      class="w-8 h-8 rounded-full bg-[var(--accent)] text-white flex items-center justify-center text-[12px] font-semibold cursor-pointer hover:opacity-90 ring-1 ring-black/10"
    >
      {user.slice(0, 2).toUpperCase()}
    </button>
    {#if userMenuOpen}
      <div class="absolute right-0 top-[36px] w-56 bg-[var(--bg-surface)] text-[var(--text-primary)] border border-[var(--border-color)] rounded-lg shadow-xl p-1 z-50 flex flex-col gap-0.5">
        <div class="px-2.5 py-1.5 text-[11px] text-[var(--text-secondary)] border-b border-[var(--border-subtle)] mb-1">
          Signed in as <strong class="text-[var(--text-primary)] font-medium">{user}</strong>
        </div>
        <button
          onclick={onOpenSettings}
          class="rc-menu-item flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[12.5px] hover:bg-[var(--bg-active)] text-left cursor-pointer"
        >
          <Settings size={14} class="text-[var(--text-secondary)]" />
          <span>Settings</span>
        </button>
        <button
          onclick={onToggleTheme}
          class="rc-menu-item flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[12.5px] hover:bg-[var(--bg-active)] text-left cursor-pointer"
        >
          {#if theme === 'dark'}
            <Sun size={14} class="text-[var(--text-secondary)]" />
            <span>Light theme</span>
          {:else}
            <Moon size={14} class="text-[var(--text-secondary)]" />
            <span>Dark theme</span>
          {/if}
        </button>
        <button
          onclick={onToggleSkin}
          class="rc-menu-item flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[12.5px] hover:bg-[var(--bg-active)] text-left cursor-pointer"
        >
          {#if skin === 'modern'}
            <Palette size={14} class="text-[var(--text-secondary)]" />
            <span>Switch to Classic skin</span>
          {:else}
            <Sparkles size={14} class="text-[var(--text-secondary)]" />
            <span>Switch to Modern skin</span>
          {/if}
        </button>
        <div class="border-t border-[var(--border-subtle)] my-1"></div>
        <button
          onclick={onLogout}
          class="rc-menu-item flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[12.5px] text-[var(--danger)] hover:bg-[var(--bg-active)] text-left cursor-pointer"
        >
          <LogOut size={14} />
          <span>Sign out</span>
        </button>
      </div>
    {/if}
  </div>
  </div>
  </div>
</header>
