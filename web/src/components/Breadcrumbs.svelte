<script>
  import { tick } from 'svelte';
  import { ChevronRight, Home, Share2, Star } from 'lucide-svelte';
  import ShareBadges from './ui/ShareBadges.svelte';

  let {
    rootLabel = 'All files',
    items = [],
    currentItem = null,
    onNavigate,
    onRename,
    onToggleFavorite,
    onShare,
  } = $props();

  let containerEl = $state(null);
  let collapseLevel = $state(0);
  let measurement = 0;
  let hovered = $state(false);
  let renamingPath = $state('');
  let renameValue = $state('');
  let renameInput = $state(null);
  let renameMinWidth = $state(0);
  let renameMaxWidth = $state(0);

  let itemsKey = $derived(items.map((item) => `${item.path}\u0000${item.name}`).join('|'));
  let rootCurrent = $derived(items.length === 0);
  let currentItemShared = $derived(currentItem && (currentItem.hasShareLink || currentItem.sharedWith?.length > 0 || Boolean(currentItem.sharedBy)));
  let rootCollapsed = $derived(collapseLevel >= 2);
  let visibleItems = $derived.by(() => {
    if (items.length === 0) return [];
    const lastIndex = items.length - 1;
    const withIndexes = items.map((item, index) => ({ ...item, index }));
    if (collapseLevel === 0) return withIndexes;
    if (collapseLevel === 1) {
      if (items.length <= 2) return withIndexes;
      return [
        withIndexes[0],
        { name: '...', ellipsis: true, index: -1 },
        withIndexes[lastIndex],
      ];
    }
    const last = withIndexes[lastIndex];
    if (collapseLevel === 2) {
      return items.length > 1
        ? [{ name: '...', ellipsis: true, index: -1 }, last]
        : [last];
    }
    return [last];
  });

  function measure(sequence) {
    if (!containerEl || sequence !== measurement) return;
    const overflow = containerEl.scrollWidth > containerEl.clientWidth + 1;
    if (overflow && collapseLevel < 3) {
      collapseLevel += 1;
      tick().then(() => measure(sequence));
    }
  }

  function scheduleMeasure() {
    const sequence = ++measurement;
    tick().then(() => {
      if (sequence !== measurement) return;
      collapseLevel = 0;
      return tick();
    }).then(() => measure(sequence));
  }

  function navigate(path) {
    cancelRename();
    onNavigate?.(path);
  }

  function updateRenameMaxWidth(reference = renameInput || containerEl?.querySelector('[data-testid="breadcrumb-current"]')) {
    if (!containerEl || !reference) return;
    const navRect = containerEl.getBoundingClientRect();
    const referenceRect = reference.getBoundingClientRect();
    const controlsRect = containerEl.querySelector('[data-testid="breadcrumb-controls"]')?.getBoundingClientRect();
    const controlsLeft = controlsRect?.left ?? navRect.right;
    renameMaxWidth = Math.max(renameMinWidth, controlsLeft - referenceRect.left - 8);
  }

  function startRename(crumb) {
    if (!onRename || crumb.index !== items.length - 1) return;
    const label = containerEl?.querySelector('[data-testid="breadcrumb-current"]');
    renameMinWidth = label?.getBoundingClientRect().width || 0;
    updateRenameMaxWidth(label);
    renamingPath = crumb.path;
    renameValue = crumb.name;
    tick().then(() => {
      renameInput?.focus();
      renameInput?.select();
    });
  }

  function cancelRename() {
    renamingPath = '';
    renameValue = '';
  }

  function commitRename() {
    const path = renamingPath;
    const name = renameValue.trim();
    const crumb = items.find((item) => item.path === path);
    cancelRename();
    if (crumb && name && name !== crumb.name) onRename?.(crumb, name);
  }

  function handleRenameKeydown(event) {
    if (event.key === 'Enter') {
      event.preventDefault();
      event.stopPropagation();
      commitRename();
    } else if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      cancelRename();
    }
  }

  $effect(() => {
    itemsKey;
    rootLabel;
    currentItem?.path;
    renamingPath = '';
    scheduleMeasure();
  });

  $effect(() => {
    const el = containerEl;
    if (!el) return;
    const observer = new ResizeObserver(() => {
      updateRenameMaxWidth();
      scheduleMeasure();
    });
    observer.observe(el);
    return () => observer.disconnect();
  });
</script>

<nav
  bind:this={containerEl}
  aria-label="File path"
  data-collapse-level={collapseLevel}
  class="rc-breadcrumbs flex items-center gap-0.5 min-w-0 overflow-hidden flex-1"
  onmouseenter={() => (hovered = true)}
  onmouseleave={() => (hovered = false)}
>
  {#if rootCollapsed}
    {#if rootCurrent}
      <span
        title={rootLabel}
        aria-label={rootLabel}
        aria-current="page"
        class="p-1.5 shrink-0 text-[var(--text-primary)]"
      >
        <Home size={14} />
      </span>
    {:else}
      <button
        type="button"
        title={rootLabel}
        aria-label={rootLabel}
        onclick={() => navigate('')}
        class="rc-ctrl-hover rc-breadcrumb p-1.5 rounded-[6px] cursor-pointer shrink-0 text-[var(--text-tertiary)]"
      >
        <Home size={14} />
      </button>
    {/if}
  {:else if rootCurrent}
    <span
      aria-current="page"
      class="text-[14.5px] px-0 py-1.5 font-semibold text-[var(--text-primary)] whitespace-nowrap shrink-0"
    >{rootLabel}</span>
  {:else}
    <button
      type="button"
      onclick={() => navigate('')}
      class="rc-ctrl-hover rc-breadcrumb text-[14.5px] px-0 py-1.5 rounded-[6px] cursor-pointer whitespace-nowrap shrink-0 text-[var(--text-tertiary)] font-medium"
    >{rootLabel}</button>
  {/if}

  {#if visibleItems.length > 0}
    <ChevronRight size={14} class="text-[var(--text-tertiary)]/50 shrink-0" />
  {/if}
  {#each visibleItems as crumb, visibleIndex (crumb.ellipsis ? `ellipsis-${visibleIndex}` : crumb.path)}
    {#if visibleIndex > 0}
      <ChevronRight size={14} class="text-[var(--text-tertiary)]/50 shrink-0" />
    {/if}
    {#if crumb.ellipsis}
      <span class="px-1.5 py-1.5 text-[14.5px] text-[var(--text-tertiary)] shrink-0">...</span>
    {:else if crumb.index === items.length - 1}
      <div class="flex items-center min-w-0 {collapseLevel >= 2 ? 'flex-1' : 'shrink-0'}">
        <div class="min-w-0 px-2.5 py-1.5 {collapseLevel >= 2 ? 'flex-1' : ''}">
          {#if renamingPath === crumb.path}
            <input
              bind:this={renameInput}
              bind:value={renameValue}
              size={Math.max(1, (renameValue || crumb.name).length)}
              style="min-width: {renameMinWidth}px; max-width: {renameMaxWidth}px;"
              data-testid="breadcrumb-rename-input"
              aria-label="Folder name"
              class="rc-breadcrumb-rename-input block h-[20px] w-auto max-w-full min-w-0 px-1 -ml-1 py-0 border-0 rounded-none bg-[var(--bg-subtle)] shadow-[inset_0_0_0_1px_var(--accent)] text-[14.5px] font-semibold leading-[20px] text-[var(--text-primary)] outline-none select-text"
              onkeydown={handleRenameKeydown}
              onblur={cancelRename}
            />
          {:else}
            <button
              type="button"
              title={crumb.name}
              aria-current="page"
              data-testid="breadcrumb-current"
              onclick={() => startRename(crumb)}
              class="block h-[20px] max-w-full truncate text-left text-[14.5px] font-semibold leading-[20px] text-[var(--text-primary)] whitespace-nowrap {onRename ? 'cursor-pointer' : 'cursor-default'}"
            >{crumb.name}</button>
          {/if}
        </div>
      </div>
    {:else}
      <button
        type="button"
        title={crumb.name}
        onclick={() => navigate(crumb.path)}
        class="rc-ctrl-hover rc-breadcrumb text-[14.5px] px-2.5 py-1.5 rounded-[6px] cursor-pointer whitespace-nowrap shrink-0 text-[var(--text-tertiary)] font-medium"
      >{crumb.name}</button>
    {/if}
  {/each}
  {#if currentItem && items.length > 0}
    <div class="ml-auto flex items-center gap-1 shrink-0 pl-1" data-testid="breadcrumb-controls">
      <button
        type="button"
        title={currentItem.favorite ? 'Remove from favorites' : 'Add to favorites'}
        aria-label={currentItem.favorite ? 'Remove from favorites' : 'Add to favorites'}
        data-testid="breadcrumb-favorite"
        onclick={() => onToggleFavorite?.(currentItem)}
        class="h-[28px] w-[28px] inline-flex items-center justify-center rounded-md border border-[var(--border-color)] bg-[var(--bg-surface)] hover:bg-[var(--bg-hover)] active:scale-[0.97] cursor-pointer shrink-0 transition-all {currentItem.favorite || hovered || renamingPath ? 'opacity-100' : 'opacity-0 pointer-events-none'}"
      >
        <Star size={14} fill={currentItem.favorite ? 'currentColor' : 'none'} class={currentItem.favorite ? 'text-[var(--text-secondary)]/55' : 'text-[var(--text-tertiary)]/35'} />
      </button>
      <button
        type="button"
        title={currentItem.sharedBy ? `Shared with you by ${currentItem.sharedBy}` : 'Share current folder'}
        aria-label={currentItem.sharedBy ? `Shared with you by ${currentItem.sharedBy}` : 'Share current folder'}
        data-testid="share-current-folder"
        onclick={() => onShare?.(currentItem)}
        class="h-[28px] inline-flex items-center justify-center rounded-md border border-[var(--border-color)] bg-[var(--bg-surface)] hover:bg-[var(--bg-hover)] active:scale-[0.97] cursor-pointer shrink-0 transition-all text-[12px] font-medium {currentItemShared ? 'gap-1 px-1.5 text-[var(--accent)]' : 'gap-1.5 px-2.5 text-[var(--text-primary)]'}"
      >
        {#if currentItemShared}
          <ShareBadges
            hasLink={Boolean(currentItem.hasShareLink)}
            users={currentItem.sharedWith || []}
            sharedBy={currentItem.sharedBy || ''}
            compact
            showLabel
          />
        {:else}
          <Share2 size={13} strokeWidth={1.5} />
          <span>Share</span>
        {/if}
      </button>
    </div>
  {/if}
</nav>

<style>
  .rc-breadcrumb-rename-input {
    field-sizing: content;
  }
</style>
