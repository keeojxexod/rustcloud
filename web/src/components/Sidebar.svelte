<script>
  import { Home, Clock, Star, Tag, Share2, Users, Trash2, X, Settings, Sun, Moon, Palette, Sparkles, LogOut, Search } from 'lucide-svelte';
  import { formatBytes } from '../lib/api.js';

  let {
    section,
    expanded = false,
    mobileOpen = false,
    user = '',
    skin = 'modern',
    theme = 'light',
    quotaUsed = 0,
    quotaAvailable = 0,
    userMenuOpen = $bindable(false),
    onSwitchSection,
    onCloseMobile,
    onOpenSearch,
    onOpenSettings,
    onToggleTheme,
    onToggleSkin,
    onLogout,
  } = $props();

  const mainNav = [
    { id: 'files', label: 'All files', icon: Home },
    { id: 'recent', label: 'Recent', icon: Clock },
    { id: 'favorites', label: 'Favorites', icon: Star },
    { id: 'shared_others', label: 'Shared with others', icon: Share2 },
    { id: 'shared_me', label: 'Shared with me', icon: Users },
    { id: 'tags', label: 'Tags', icon: Tag },
  ];

  let quotaTotal = $derived(quotaUsed + quotaAvailable);
  let quotaPct = $derived(quotaTotal > 0 ? Math.min(100, Math.round((quotaUsed / quotaTotal) * 100)) : 0);
  function formatQuotaBytes(bytes) {
    return formatBytes(bytes).replace(/\.0 GB$/, ' GB');
  }
  let quotaSummary = $derived(quotaTotal > 0
    ? `${quotaPct}% (used ${formatQuotaBytes(quotaUsed)} of ${formatQuotaBytes(quotaTotal)})`
    : '');
  let initials = $derived(user ? user.slice(0, 2).toUpperCase() : '?');

  function selectNav(id) {
    userMenuOpen = false;
    onSwitchSection(id);
    onCloseMobile?.();
  }

  function openSearch() {
    userMenuOpen = false;
    onOpenSearch?.();
    onCloseMobile?.();
  }
</script>

{#if mobileOpen}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    onclick={onCloseMobile}
    onkeydown={(e) => e.key === 'Escape' && onCloseMobile()}
    class="fixed inset-0 z-40 bg-black/40 md:hidden"
  ></div>
{/if}

<aside
  class="fixed inset-y-0 left-0 z-50 w-[224px] {expanded ? 'md:w-[224px]' : 'md:w-[58px]'} h-full bg-[var(--bg-sidebar)] border-r border-[var(--border-subtle)]/55 flex flex-col select-none transition-all duration-200 md:static md:translate-x-0 md:z-auto shrink-0 {mobileOpen
    ? 'translate-x-0 shadow-2xl'
    : '-translate-x-full'}"
>
  <div class="px-3 pt-2.5 pb-1 flex items-center justify-between md:hidden">
    <span class="text-[13px] font-semibold text-[var(--text-primary)]">Menu</span>
    <button
      onclick={onCloseMobile}
      class="p-1 rounded hover:bg-[var(--bg-active)] text-[var(--text-primary)] cursor-pointer"
      title="Close menu"
    >
      <X size={15} />
    </button>
  </div>

  <nav class="flex-1 overflow-y-auto px-2 {expanded ? 'md:px-2' : 'md:px-1.5'} pt-2.5 flex flex-col gap-1">
    <button
      onclick={openSearch}
      aria-label="Search"
      data-tooltip="off"
      class="group relative w-full h-[36px] flex items-center {expanded ? 'md:justify-start md:px-3' : 'md:justify-center md:px-0'} gap-2.5 px-2.5 mb-1 rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-active)] shadow-inner text-[13.5px] cursor-pointer text-left active:scale-[0.98] transition-transform text-[var(--text-secondary)] {expanded ? 'hover:bg-[var(--bg-surface)] rc-search-input' : 'hover:bg-[var(--bg-active)]'} hover:text-[var(--text-primary)] {expanded ? 'md:border md:bg-active md:shadow-inner md:mb-1' : 'md:border-0 md:bg-transparent md:shadow-none md:mb-0'}"
    >
      <Search size={17} strokeWidth={1.6} class="shrink-0" />
      <span class="truncate {expanded ? '' : 'md:hidden'}">Search</span>
      <kbd class="ml-auto px-1.5 py-0.5 rounded border border-[var(--border-color)] bg-[var(--bg-surface)] text-[10px] font-medium text-[var(--text-tertiary)] {expanded ? '' : 'md:hidden'}">Ctrl+K</kbd>
      {#if !expanded}
        <span class="pointer-events-none hidden md:group-hover:flex items-center absolute left-[calc(100%+10px)] top-1/2 -translate-y-1/2 z-50 px-2.5 py-1 rounded-[6px] bg-[var(--bg-surface)] border border-[var(--border-color)] text-[12px] font-medium text-[var(--text-primary)] whitespace-nowrap shadow-[0_4px_12px_rgba(31,29,26,0.10)]">
          Search
        </span>
      {/if}
    </button>
    {#each mainNav as item}
      {@const Icon = item.icon}
      <button
        onclick={() => selectNav(item.id)}
        aria-label={item.label}
        class="group relative w-full h-[36px] flex items-center {expanded ? 'md:justify-start md:px-3' : 'md:justify-center md:px-0'} gap-2.5 px-2.5 rounded-[6px] text-[13.5px] cursor-pointer text-left active:scale-[0.98] transition-transform {section === item.id
          ? 'bg-[var(--accent-soft)] text-[var(--text-active)] font-semibold'
          : 'text-[var(--text-primary)]/90 hover:bg-[var(--bg-active)] hover:text-[var(--text-primary)] font-medium'}"
      >
        {#if section === item.id}
          <span class="hidden md:block absolute left-0 top-1.5 bottom-1.5 w-[3px] rounded-r-full bg-[var(--accent)]"></span>
        {/if}
        <Icon size={17} strokeWidth={1.6} class="shrink-0 {section === item.id ? 'text-[var(--accent)]' : 'text-[var(--text-secondary)]'}" />
        <span class="truncate {expanded ? '' : 'md:hidden'}">{item.label}</span>
        {#if !expanded}
          <span class="pointer-events-none hidden md:group-hover:flex items-center absolute left-[calc(100%+10px)] top-1/2 -translate-y-1/2 z-50 px-2.5 py-1 rounded-[6px] bg-[var(--bg-surface)] border border-[var(--border-color)] text-[12px] font-medium text-[var(--text-primary)] whitespace-nowrap shadow-[0_4px_12px_rgba(31,29,26,0.10)]">
            {item.label}
          </span>
        {/if}
      </button>
    {/each}
    <div class="h-px mx-3 my-0 bg-[var(--border-color)]"></div>
    <button
      onclick={() => selectNav('trash')}
      aria-label="Trash"
      class="group relative w-full h-[36px] flex items-center {expanded ? 'md:justify-start md:px-3' : 'md:justify-center md:px-0'} gap-2.5 px-2.5 rounded-[6px] text-[13.5px] cursor-pointer text-left active:scale-[0.98] transition-transform {section === 'trash'
        ? 'bg-[var(--accent-soft)] text-[var(--text-active)] font-semibold'
        : 'text-[var(--text-primary)]/85 hover:bg-[var(--bg-active)] hover:text-[var(--text-primary)] font-medium'}"
    >
      {#if section === 'trash'}
        <span class="hidden md:block absolute left-0 top-1.5 bottom-1.5 w-[3px] rounded-r-full bg-[var(--accent)]"></span>
      {/if}
      <Trash2 size={17} strokeWidth={1.6} class="shrink-0 {section === 'trash' ? 'text-[var(--accent)]' : 'text-[var(--text-secondary)]'}" />
      <span class="truncate {expanded ? '' : 'md:hidden'}">Trash</span>
      {#if !expanded}
        <span class="pointer-events-none hidden md:group-hover:flex items-center absolute left-[calc(100%+10px)] top-1/2 -translate-y-1/2 z-50 px-2.5 py-1 rounded-[6px] bg-[var(--bg-surface)] border border-[var(--border-color)] text-[12px] font-medium text-[var(--text-primary)] whitespace-nowrap shadow-[0_4px_12px_rgba(31,29,26,0.10)]">
          Trash
        </span>
      {/if}
    </button>
  </nav>

  <!-- Profile stays at the bottom of the sidebar. -->
  <div class="relative profile-menu-wrap px-2 {expanded ? 'md:px-2' : 'md:px-1.5'} pb-2.5 pt-2 border-t border-[var(--border-subtle)]/55">
    {#if userMenuOpen}
      <div class="absolute bottom-[calc(100%+8px)] left-0 w-56 bg-[var(--bg-surface)] text-[var(--text-primary)] border border-[var(--border-color)] rounded-lg shadow-xl p-1 z-50 flex flex-col gap-0.5">
        <div class="px-2.5 py-1.5 text-[11px] text-[var(--text-secondary)] border-b border-[var(--border-subtle)] mb-1">
          {#if quotaSummary}
            <span>{quotaSummary}</span>
          {:else}
            Signed in as <strong class="text-[var(--text-primary)] font-medium">{user}</strong>
          {/if}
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

    <div class="flex items-center gap-1">
      <button
        onclick={() => (userMenuOpen = !userMenuOpen)}
        aria-label={user}
        data-tooltip={expanded || mobileOpen ? 'off' : user}
        class="min-w-0 flex-1 h-10 flex items-center {expanded ? 'md:justify-start md:px-2' : 'md:justify-center md:px-0'} gap-2.5 px-2 rounded-[6px] text-left cursor-pointer hover:bg-[var(--bg-active)]"
      >
        <span class="w-8 h-8 rounded-full bg-[var(--accent)] text-white flex items-center justify-center text-[12px] font-semibold shrink-0 ring-1 ring-black/10">
          {initials}
        </span>
        <span class="truncate text-[13px] font-medium text-[var(--text-primary)] {expanded ? '' : 'md:hidden'}">{user}</span>
      </button>
    </div>
  </div>
</aside>
