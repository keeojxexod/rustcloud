<script>
  import { ChevronLeft, ChevronRight } from 'lucide-svelte';
  import Logo from '../lib/Logo.svelte';

  let {
    sidebarExpanded = true,
    onToggleSidebar,
    onGoHome,
  } = $props();
</script>

<div class="rc-sidebar-surface hidden md:flex items-center w-full h-[54px] shrink-0 {sidebarExpanded ? 'justify-between px-3.5' : 'justify-center px-1'} bg-[var(--bg-sidebar)] border-r border-[var(--border-subtle)]/55 transition-all duration-200">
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
      <ChevronLeft size={17} strokeWidth={1.5} />
    {:else}
      <ChevronRight size={17} strokeWidth={1.5} />
    {/if}
  </button>
</div>
