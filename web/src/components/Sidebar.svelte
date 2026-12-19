<script>
  import { Folder, Clock, Star, Tag, Share2, Activity, Trash2, HardDrive, X } from 'lucide-svelte';
  import { formatBytes } from '../lib/api.js';

  let {
    section,
    mobileOpen = false,
    quotaUsed = 0,
    quotaAvailable = 0,
    onSwitchSection,
    onCloseMobile,
  } = $props();

  const mainNav = [
    { id: 'files', label: 'All files', icon: Folder },
    { id: 'recent', label: 'Recent', icon: Clock },
    { id: 'favorites', label: 'Favorites', icon: Star },
    { id: 'tags', label: 'Tags', icon: Tag },
    { id: 'shared_others', label: 'Shared with others', icon: Share2 },
    { id: 'shared_me', label: 'Shared with me', icon: Share2 },
    { id: 'activity', label: 'Activity', icon: Activity },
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
  class="fixed inset-y-0 left-0 z-50 w-[224px] h-full bg-[var(--bg-sidebar)] border-r border-[var(--border-color)] flex flex-col select-none transition-transform duration-200 md:static md:translate-x-0 md:z-auto shrink-0 {mobileOpen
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

  <nav class="flex-1 overflow-y-auto px-2 pt-2.5 flex flex-col gap-0.5">
    {#each mainNav as item}
      {@const Icon = item.icon}
      <button
        onclick={() => selectNav(item.id)}
        class="w-full h-[31px] flex items-center gap-2.5 px-2.5 rounded-[6px] text-[13px] cursor-pointer text-left {section === item.id
          ? 'bg-[var(--bg-active)] text-[var(--text-active)] font-semibold'
          : 'text-[var(--text-primary)]/90 hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] font-medium'}"
      >
        <Icon size={15} class={section === item.id ? 'text-[var(--accent)]' : 'text-[var(--text-secondary)]'} />
        <span class="truncate">{item.label}</span>
      </button>
    {/each}
  </nav>

  <!-- Trash grouped cleanly near Storage (Google Drive style) -->
  <div class="px-2 pb-2 pt-2 border-t border-[var(--border-color)] flex flex-col gap-1">
    <button
      onclick={() => selectNav('trash')}
      class="w-full h-[30px] flex items-center gap-2.5 px-2.5 rounded-[6px] text-[13px] cursor-pointer text-left {section === 'trash'
        ? 'bg-[var(--bg-active)] text-[var(--text-active)] font-semibold'
        : 'text-[var(--text-primary)]/85 hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] font-medium'}"
    >
      <Trash2 size={15} class={section === 'trash' ? 'text-[var(--accent)]' : 'text-[var(--text-secondary)]'} />
      <span class="truncate">Trash</span>
    </button>

    {#if quotaTotal > 0}
      <div class="px-2.5 pt-2 pb-1 flex flex-col gap-1.5">
        <div class="flex items-center justify-between text-[11.5px] text-[var(--text-secondary)]">
          <span class="inline-flex items-center gap-1.5 font-medium">
            <HardDrive size={12} />
            Storage
          </span>
          <span class="tabular-nums font-medium">{quotaPct}%</span>
        </div>
        <div class="h-1.5 w-full rounded-full bg-[var(--bg-active)] overflow-hidden">
          <div class="h-full rounded-full bg-[var(--accent)]" style="width: {quotaPct}%"></div>
        </div>
        <div class="text-[11px] text-[var(--text-secondary)] tabular-nums">
          {formatBytes(quotaUsed)} of {formatBytes(quotaTotal)} used
        </div>
      </div>
    {/if}
  </div>
</aside>
