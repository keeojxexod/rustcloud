<script>
  import { Home, Clock, Star, Tag, Share2, Users, Trash2, X, Settings, Sun, Moon, LogOut, Search, AlertTriangle } from 'lucide-svelte';
  import { formatBytes } from '../lib/api.js';

  let {
    section,
    expanded = false,
    mobileOpen = false,
    user = '',
    avatarVersion = 0,
    theme = 'light',
    quotaUsed = 0,
    quotaAvailable = 0,
    userMenuOpen = $bindable(false),
    onSwitchSection,
    onCloseMobile,
    onOpenSearch,
    onOpenSettings,
    onToggleTheme,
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
  let quotaFreeRatio = $derived(quotaTotal > 0 ? quotaAvailable / quotaTotal : 1);
  let quotaLow = $derived(quotaTotal > 0 && quotaFreeRatio <= 0.10);
  let quotaCritical = $derived(quotaTotal > 0 && quotaFreeRatio <= 0.03);
  function formatQuotaBytes(bytes) {
    return formatBytes(bytes).replace(/\.0 GB$/, ' GB');
  }
  let quotaSummary = $derived(quotaTotal > 0
    ? `${quotaPct}% (used ${formatQuotaBytes(quotaUsed)} of ${formatQuotaBytes(quotaTotal)})`
    : '');
  let initials = $derived(user ? user.slice(0, 2).toUpperCase() : '?');
  let avatarFailed = $state(false);
  $effect(() => { user; avatarFailed = false; });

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
  class="rc-sidebar-surface fixed inset-y-0 left-0 z-50 w-[224px] {expanded ? 'md:w-[224px]' : 'md:w-[58px]'} h-full md:h-auto md:flex-1 md:min-h-0 bg-[var(--bg-sidebar)] border-r border-[var(--border-subtle)]/55 flex flex-col select-none transition-all duration-200 md:static md:translate-x-0 md:z-auto shrink-0 {mobileOpen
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
      <X size={15} strokeWidth={1.25} />
    </button>
  </div>

  <nav class="flex-1 overflow-y-auto px-2 {expanded ? 'md:px-2' : 'md:px-1.5'} pt-1 flex flex-col gap-0">
    <button
      onclick={openSearch}
      aria-label="Search"
      data-tooltip={expanded || mobileOpen ? 'off' : 'Search'}
      data-tooltip-delay="1000"
      data-tooltip-placement="right"
      class="group relative w-full h-[32px] flex items-center font-normal {expanded ? 'mb-2 md:justify-start md:px-3' : 'mb-0 md:justify-center md:px-0'} gap-2.5 px-2.5 rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-subtle)] shadow-none text-[13.5px] cursor-pointer text-left transition-colors text-[var(--text-secondary)] {expanded ? 'rc-search-input' : ''} hover:text-[var(--text-primary)] {expanded ? 'md:border' : 'md:border-0 md:bg-transparent'}"
    >
      <Search size={16} strokeWidth={1.25} class="shrink-0" />
      <span class="truncate {expanded ? '' : 'md:hidden'}">Search</span>
      <kbd class="ml-auto px-1.5 py-0.5 rounded border border-[var(--border-color)] bg-[var(--bg-surface)] text-[10px] font-medium text-[var(--text-tertiary)] {expanded ? '' : 'md:hidden'}">Ctrl+K</kbd>
    </button>
    {#each mainNav as item}
      {@const Icon = item.icon}
      <button
        onclick={() => selectNav(item.id)}
        aria-label={item.label}
        data-tooltip={!expanded && !mobileOpen ? item.label : 'off'}
        data-tooltip-delay="1000"
      data-tooltip-placement="right"
        class="group relative w-full h-[32px] flex items-center font-normal {expanded ? 'md:justify-start md:px-3' : 'md:justify-center md:px-0'} gap-2.5 px-2.5 rounded-[6px] text-[13.5px] cursor-pointer text-left transition-transform {section === item.id
          ? 'bg-[var(--accent-soft)] text-[var(--text-active)] font-normal'
          : 'text-[var(--text-primary)]/90 hover:bg-[var(--bg-active)] hover:text-[var(--text-primary)] font-normal'}"
      >
        {#if section === item.id}
          <span class="hidden md:block absolute left-0 top-1.5 bottom-1.5 w-[3px] rounded-r-full bg-[var(--accent)]"></span>
        {/if}
        <Icon size={16} strokeWidth={1.25} class="shrink-0 {section === item.id ? 'text-[var(--accent)]' : 'text-[var(--text-secondary)]'}" />
        <span class="truncate {expanded ? '' : 'md:hidden'}">{item.label}</span>
      </button>
    {/each}
    <div class="h-px mx-3 my-0 bg-[var(--border-subtle)]/55"></div>
    <button
      onclick={() => selectNav('trash')}
      aria-label="Trash"
      data-tooltip={!expanded && !mobileOpen ? 'Trash' : 'off'}
      data-tooltip-delay="1000"
      data-tooltip-placement="right"
      class="group relative w-full h-[32px] flex items-center font-normal {expanded ? 'md:justify-start md:px-3' : 'md:justify-center md:px-0'} gap-2.5 px-2.5 rounded-[6px] text-[13.5px] cursor-pointer text-left transition-transform {section === 'trash'
        ? 'bg-[var(--accent-soft)] text-[var(--text-active)] font-normal'
        : 'text-[var(--text-primary)]/85 hover:bg-[var(--bg-active)] hover:text-[var(--text-primary)] font-normal'}"
    >
      {#if section === 'trash'}
        <span class="hidden md:block absolute left-0 top-1.5 bottom-1.5 w-[3px] rounded-r-full bg-[var(--accent)]"></span>
      {/if}
      <Trash2 size={16} strokeWidth={1.25} class="shrink-0 {section === 'trash' ? 'text-[var(--accent)]' : 'text-[var(--text-secondary)]'}" />
      <span class="truncate {expanded ? '' : 'md:hidden'}">Trash</span>
    </button>
  </nav>

  <!-- Profile stays at the bottom of the sidebar. -->
  <div class="relative profile-menu-wrap px-2 {expanded ? 'md:px-2' : 'md:px-1.5'} pb-2.5 pt-2 border-t border-[var(--border-subtle)]/55">
    {#if userMenuOpen}
      <div class="absolute bottom-[calc(100%+8px)] left-0 w-56 bg-[var(--bg-surface)] text-[var(--text-primary)] border border-[var(--border-color)] rounded-lg shadow-xl p-1 z-50 flex flex-col gap-0.5">
        <div class="px-2.5 py-1.5 text-[11px] text-[var(--text-secondary)] border-b border-[var(--border-subtle)] mb-1">
          {#if quotaSummary}
            <span class={quotaLow ? (quotaCritical ? 'text-red-600 dark:text-red-400 font-medium' : 'text-amber-600 dark:text-amber-400 font-medium') : ''}>{quotaSummary}</span>
            {#if quotaLow}
              <div class="mt-0.5 font-medium flex items-center gap-1 {quotaCritical ? 'text-red-600 dark:text-red-400' : 'text-amber-600 dark:text-amber-400'}">
                <AlertTriangle size={12} class="shrink-0" />
                <span>Storage space is running low</span>
              </div>
            {/if}
          {:else}
            Signed in as <strong class="text-[var(--text-primary)] font-medium">{user}</strong>
          {/if}
        </div>
        <button
          onclick={onToggleTheme}
          class="rc-menu-item flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[12.5px] hover:bg-[var(--bg-active)] text-left cursor-pointer"
        >
          {#if theme === 'dark'}
            <Sun size={14} strokeWidth={1.25} class="text-[var(--text-secondary)]" />
            <span>Light theme</span>
          {:else}
            <Moon size={14} strokeWidth={1.25} class="text-[var(--text-secondary)]" />
            <span>Dark theme</span>
          {/if}
        </button>
        <button
          onclick={onOpenSettings}
          class="rc-menu-item flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[12.5px] hover:bg-[var(--bg-active)] text-left cursor-pointer"
        >
          <Settings size={14} strokeWidth={1.25} class="text-[var(--text-secondary)]" />
          <span>Settings</span>
        </button>
        <div class="border-t border-[var(--border-subtle)] my-1"></div>
        <button
          onclick={onLogout}
          class="rc-menu-item flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[12.5px] text-[var(--danger)] hover:bg-[var(--bg-active)] text-left cursor-pointer"
        >
          <LogOut size={14} strokeWidth={1.25} />
          <span>Sign out</span>
        </button>
      </div>
    {/if}

    <div class="flex items-center gap-1">
      <button
        onclick={() => (userMenuOpen = !userMenuOpen)}
        aria-label={user}
        data-tooltip={expanded || mobileOpen ? 'off' : user}
        data-tooltip-delay="1000"
      data-tooltip-placement="right"
        class="rc-profile-button min-w-0 flex-1 h-10 flex items-center {expanded ? 'md:justify-start md:px-2' : 'md:justify-center md:px-0'} gap-2.5 px-2 rounded-[6px] text-left cursor-pointer hover:bg-[var(--bg-active)]"
      >
        <span class="relative w-8 h-8 shrink-0">
          <span class="relative overflow-hidden w-8 h-8 rounded-full {avatarFailed || !user ? 'bg-[var(--accent)] text-[var(--accent-on-solid)]' : 'bg-[var(--bg-subtle)]'} flex items-center justify-center text-[12px] font-semibold ring-1 ring-black/10">
            {#if user && !avatarFailed}
              <img
                src={`/remote.php/dav/avatars/${encodeURIComponent(user)}/64.png${avatarVersion ? `?v=${avatarVersion}` : ''}`}
                alt=""
                aria-hidden="true"
                class="absolute inset-0 w-full h-full object-cover"
                onerror={() => { avatarFailed = true; }}
              />
            {:else}
              <span>{initials}</span>
            {/if}
          </span>
          {#if quotaLow}
            <span
              title="Storage space is running low"
              class="{expanded ? 'hidden' : 'flex'} md:flex {expanded ? 'md:hidden' : ''} absolute -top-1 -right-1 w-4 h-4 rounded-full bg-[var(--bg-surface)] border border-[var(--border-color)] items-center justify-center shadow-xs {quotaCritical ? 'text-red-500' : 'text-amber-500'}"
            >
              <AlertTriangle size={10} strokeWidth={2.25} />
            </span>
          {/if}
        </span>
        <span class="truncate text-[13px] font-normal text-[var(--text-primary)] {expanded ? '' : 'md:hidden'}">{user}</span>
        {#if quotaLow}
          <AlertTriangle
            size={16}
            title="Storage space is running low"
            class="ml-auto mr-1 shrink-0 {expanded ? '' : 'md:hidden'} {quotaCritical ? 'text-red-500' : 'text-amber-500'}"
          />
        {/if}
      </button>
    </div>
  </div>
</aside>
