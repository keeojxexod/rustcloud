<script>
  import { Home, Clock, Star, Tag, Share2, Users, Activity, Trash2, HardDrive, X } from 'lucide-svelte';
  import { formatBytes } from '../lib/api.js';

  let {
    section,
    expanded = false,
    mobileOpen = false,
    quotaUsed = 0,
    quotaAvailable = 0,
    onSwitchSection,
    onCloseMobile,
  } = $props();

  const mainNav = [
    { id: 'files', label: 'All files', icon: Home },
    { id: 'recent', label: 'Recent', icon: Clock },
    { id: 'favorites', label: 'Favorites', icon: Star },
    { id: 'shared_others', label: 'Shared with others', icon: Share2 },
    { id: 'shared_me', label: 'Shared with me', icon: Users },
    { id: 'tags', label: 'Tags', icon: Tag },
    // { id: 'activity', label: 'Activity', icon: Activity },
  ];

  let quotaTotal = $derived(quotaUsed + quotaAvailable);
  let quotaPct = $derived(quotaTotal > 0 ? Math.min(100, Math.round((quotaUsed / quotaTotal) * 100)) : 0);

  function selectNav(id) {
    onSwitchSection(id);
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
      class="p-1 rounded hover:bg-[var(--bg-hover)] text-[var(--text-primary)] cursor-pointer"
      title="Close menu"
    >
      <X size={15} />
    </button>
  </div>

  <nav class="flex-1 overflow-y-auto px-2 {expanded ? 'md:px-2' : 'md:px-1.5'} pt-2.5 flex flex-col gap-1">
    {#each mainNav as item}
      {@const Icon = item.icon}
      <button
        onclick={() => selectNav(item.id)}
        aria-label={item.label}
        class="group relative w-full h-[36px] flex items-center {expanded ? 'md:justify-start md:px-3' : 'md:justify-center md:px-0'} gap-2.5 px-2.5 rounded-[6px] text-[13.5px] cursor-pointer text-left active:scale-[0.98] transition-transform {section === item.id
          ? 'bg-[var(--accent-soft)] text-[var(--text-active)] font-semibold'
          : 'text-[var(--text-primary)]/90 hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] font-medium'}"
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
  </nav>

  <!-- Trash grouped cleanly near Storage (Google Drive style) -->
  <div class="px-2 {expanded ? 'md:px-2' : 'md:px-1.5'} pb-2.5 pt-2 flex flex-col gap-1.5">
    <button
      onclick={() => selectNav('trash')}
      aria-label="Trash"
      class="group relative w-full h-[36px] flex items-center {expanded ? 'md:justify-start md:px-3' : 'md:justify-center md:px-0'} gap-2.5 px-2.5 rounded-[6px] text-[13.5px] cursor-pointer text-left active:scale-[0.98] transition-transform {section === 'trash'
        ? 'bg-[var(--accent-soft)] text-[var(--text-active)] font-semibold'
        : 'text-[var(--text-primary)]/85 hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] font-medium'}"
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

    {#if quotaTotal > 0}
      <div class="px-2.5 {expanded ? 'md:px-2.5' : 'md:px-1'} pt-2 pb-1 flex flex-col gap-1.5" title="{formatBytes(quotaUsed)} of {formatBytes(quotaTotal)} used ({quotaPct}%)">
        <div class="flex items-center justify-between {expanded ? '' : 'md:justify-center'} text-[11.5px] text-[var(--text-secondary)]">
          <span class="inline-flex items-center gap-1.5 font-medium">
            <HardDrive size={13} />
            <span class={expanded ? '' : 'md:hidden'}>Storage</span>
          </span>
          <span class="tabular-nums font-medium {expanded ? '' : 'md:hidden'}">{quotaPct}%</span>
        </div>
        <div class="h-1.5 w-full rounded-full bg-[var(--bg-active)] overflow-hidden">
          <div class="h-full rounded-full bg-[var(--accent)]" style="width: {quotaPct}%"></div>
        </div>
        <div class="text-[11px] text-[var(--text-secondary)] tabular-nums {expanded ? '' : 'md:hidden'}">
          {formatBytes(quotaUsed)} of {formatBytes(quotaTotal)} used
        </div>
      </div>
    {/if}
  </div>
</aside>
