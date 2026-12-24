<script>
  import { Link2, Users } from 'lucide-svelte';

  let {
    hasLink = false,
    users = [],
    sharedBy = '',
    showIncomingIcon = true,
    maxUsers = 3,
    compact = false,
    showLabel = false,
  } = $props();

  let sizeCls = $derived(compact ? 'w-4.5 h-4.5 text-[9.5px]' : 'w-5 h-5 text-[10px]');
  let plusCls = $derived(compact ? 'h-4.5 px-1 text-[9px]' : 'h-5 px-1.5 text-[9.5px]');
  let iconSize = $derived(compact ? 10 : 11);

  let effectiveUsers = $derived.by(() => {
    const list = users || [];
    if (list.length <= maxUsers) return { visible: list, overflow: 0 };
    const overflow = list.length - maxUsers;
    // Never show "+1": show one fewer avatar so it becomes "+2"
    if (overflow === 1 && maxUsers > 1) {
      return { visible: list.slice(0, maxUsers - 1), overflow: 2 };
    }
    return { visible: list.slice(0, maxUsers), overflow };
  });
</script>

{#if sharedBy}
  {#if showIncomingIcon}
    <span
      title="Shared with you by {sharedBy}"
      class="{sizeCls} rounded-full bg-[var(--accent-soft)] text-[var(--accent)] inline-flex items-center justify-center shrink-0"
    >
      <Users size={iconSize} strokeWidth={2} />
    </span>
  {/if}
  <span
    title="Shared by {sharedBy}"
    class="relative overflow-hidden {sizeCls} rounded-full bg-[var(--bg-active)] border border-[var(--bg-surface)] text-[var(--text-primary)] font-semibold inline-flex items-center justify-center shrink-0"
  >
    <span>{String(sharedBy).slice(0, 1).toUpperCase()}</span>
    <img
      src={`/remote.php/dav/avatars/${encodeURIComponent(sharedBy)}/64.png`}
      alt=""
      aria-hidden="true"
      loading="lazy"
      class="absolute inset-0 w-full h-full object-cover"
      onerror={(e) => { e.currentTarget.style.display = 'none'; }}
    />
  </span>
{:else}
  {#if hasLink}
    <span
      title="Shared by link"
      class="{sizeCls} rounded-full bg-[var(--accent-soft)] text-[var(--accent)] inline-flex items-center justify-center shrink-0"
    >
      <Link2 size={iconSize} strokeWidth={2} />
    </span>
  {/if}
  {#if effectiveUsers.visible.length > 0}
    <span class="inline-flex items-center -space-x-1 shrink-0">
      {#each effectiveUsers.visible as u}
        <span
          title="Shared with {u}"
          class="relative overflow-hidden {sizeCls} rounded-full bg-[var(--bg-active)] border border-[var(--bg-surface)] text-[var(--text-primary)] font-semibold inline-flex items-center justify-center"
        >
          <span>{String(u).slice(0, 1).toUpperCase()}</span>
          <img
            src={`/remote.php/dav/avatars/${encodeURIComponent(u)}/64.png`}
            alt=""
            aria-hidden="true"
            loading="lazy"
            class="absolute inset-0 w-full h-full object-cover"
            onerror={(e) => { e.currentTarget.style.display = 'none'; }}
          />
        </span>
      {/each}
      {#if effectiveUsers.overflow > 0}
        <span
          title="And {effectiveUsers.overflow} more"
          class="{plusCls} rounded-full bg-[var(--bg-subtle)] border border-[var(--bg-surface)] text-[var(--text-secondary)] font-semibold inline-flex items-center justify-center"
        >
          +{effectiveUsers.overflow}
        </span>
      {/if}
    </span>
  {/if}
  {#if showLabel && ((hasLink && !users?.length) || (!hasLink && users?.length === 1))}
    <span class="text-[12px] font-medium text-[var(--text-primary)] ml-0.5">Shared</span>
  {/if}
{/if}
