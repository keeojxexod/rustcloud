<script>
  import { Folder, Star, ArrowUp, ArrowDown, ArrowUpDown } from 'lucide-svelte';
  import ShareBadges from './ui/ShareBadges.svelte';
  import { formatSizeParts, formatDate } from '../lib/api.js';
  import FileTypeIcon from './FileTypeIcon.svelte';
  import VirtualCollection from './VirtualCollection.svelte';

  let {
    items = [],
    selectedItem = null,
    checkedPaths = new Set(),
    shiftHeld = false,
    creatingFolder = false,
    renamingPath = '',
    previewCache = {},
    sortBy = 'name',
    sortDir = 'asc',
    onEnsurePreview,
    onCommitNewFolder,
    onCommitRename,
    onCancelRename,
    onToggleSort,
    onToggleCheck,
    onToggleAll,
    onClearChecks,
    onBulkDelete,
    onBulkCut,
    onOpenFolder,
    onSelectItem,
    onDoubleClickFile,
    onContextMenu,
    onShare,
    isImage,
    trash = false,
    showPath = false,
    showIncomingIcon = true,
    scrollContainer = null,
  } = $props();
  let newFolderName = $state('New folder');
  let newFolderInput = $state(null);
  let folderCommitted = false;
  let hoveredHeader = $state('');

  let renameVal = $state('');
  let renameEl = $state(null);
  let renameDone = false;

  $effect(() => {
    if (renamingPath) {
      const target = items.find((i) => i.path === renamingPath);
      renameVal = target ? target.name : '';
      renameDone = false;
      setTimeout(() => {
        renameEl?.focus();
        renameEl?.select();
      }, 0);
    }
  });

  function finishRename(item) {
    if (renameDone || !renamingPath) return;
    renameDone = true;
    const trimmed = renameVal.trim();
    if (trimmed && trimmed !== item.name) onCommitRename?.(item, trimmed);
    else onCancelRename?.();
  }

  $effect(() => {
    if (creatingFolder) {
      newFolderName = 'New folder';
      folderCommitted = false;
      setTimeout(() => {
        newFolderInput?.focus();
        newFolderInput?.select();
      }, 0);
    }
  });

  function commitFolder() {
    if (folderCommitted || !creatingFolder) return;
    folderCommitted = true;
    onCommitNewFolder?.(newFolderName.trim() || 'New folder');
  }

  let showChecks = $derived(shiftHeld || checkedPaths.size > 0);
  let allChecked = $derived(items.length > 0 && checkedPaths.size === items.length);
  let hasAnyShared = $derived(!trash && items.some((i) => i.hasShareLink || (i.sharedWith && i.sharedWith.length > 0) || i.sharedBy));
  let summary = $derived.by(() => {
    if (items.length < 3) return null;
    let dirs = 0;
    let files = 0;
    let totalSize = 0;
    for (const item of items) {
      if (item.isDir) dirs += 1;
      else files += 1;
      totalSize += Number(item.size) || 0;
    }
    const parts = [];
    if (dirs > 0) parts.push(`${dirs} ${dirs === 1 ? 'folder' : 'folders'}`);
    if (files > 0) parts.push(`${files} ${files === 1 ? 'file' : 'files'}`);
    return { label: parts.join(' · '), size: formatSizeParts(totalSize) };
  });

  function enterHeader(name) {
    hoveredHeader = name;
  }

  function leaveHeader(name) {
    if (hoveredHeader === name) hoveredHeader = '';
  }

  function lazyLoadPreview(node, item) {
    if (trash || item.isDir || !isImage(item) || previewCache[item.path]) return {};
    const observer = new IntersectionObserver((entries) => {
      if (entries[0].isIntersecting) {
        onEnsurePreview?.(item);
        observer.disconnect();
      }
    }, { rootMargin: '150px' });
    observer.observe(node);
    return { destroy: () => observer.disconnect() };
  }
</script>

<div class="w-full select-none">
  <!-- Column header bar -->
  <div class="group/header sticky top-0 z-10 h-[32px] ml-0 mr-0 files-central-content bg-[var(--bg-surface)] flex items-center text-[11.5px] font-medium text-[var(--text-tertiary)] select-none">
    <div class="overflow-hidden shrink-0 flex items-center justify-center transition-[width,margin,opacity] duration-150 ease-out {showChecks ? 'w-6 mr-2 pl-2 opacity-100' : 'w-0 mr-0 pl-0 opacity-0 pointer-events-none'}">
      <input
        type="checkbox"
        checked={allChecked}
        onchange={onToggleAll}
        class="w-3.5 h-3.5 rounded border-[var(--border-color)] accent-[var(--accent)] cursor-pointer"
        aria-label="Select all"
      />
    </div>
    <div class="group flex-1 min-w-0 {showPath ? 'pr-3 md:w-[30%] md:flex-none md:pr-6' : ''}" data-testid="header-name" role="group" aria-label="Name column" onmouseenter={() => enterHeader('name')} onmouseleave={() => leaveHeader('name')}>
      <button onclick={() => onToggleSort('name')} class="inline-flex items-center gap-1 hover:text-[var(--text-primary)] cursor-pointer">
        <span>Name</span>
        {#if sortBy === 'name'}
          {#if sortDir === 'asc'}<ArrowUp size={11} />{:else}<ArrowDown size={11} />{/if}
        {:else}
          <ArrowUpDown size={12} class="text-[var(--text-secondary)] {hoveredHeader === 'name' ? 'opacity-100' : 'opacity-0'}" data-testid="sort-indicator-name" />
        {/if}
      </button>
    </div>
    {#if showPath}
      <div class="hidden md:flex flex-1 min-w-0 items-center justify-start px-4 whitespace-nowrap" data-testid="header-path" role="group" aria-label="Path column">
        <span>Path</span>
      </div>
    {/if}
    {#if trash}
      <div class="group hidden lg:flex w-44 xl:w-56 items-center justify-start pr-3 whitespace-nowrap shrink-0" role="group" aria-label="Original path column" onmouseenter={() => enterHeader('originalPath')} onmouseleave={() => leaveHeader('originalPath')}>
        <button onclick={() => onToggleSort('originalPath')} class="inline-flex items-center gap-1 hover:text-[var(--text-primary)] cursor-pointer">
          <span>Original path</span>
          {#if sortBy === 'originalPath'}
            {#if sortDir === 'asc'}<ArrowUp size={11} />{:else}<ArrowDown size={11} />{/if}
          {:else}
            <ArrowUpDown size={12} class="text-[var(--text-secondary)] {hoveredHeader === 'originalPath' ? 'opacity-100' : 'opacity-0'}" data-testid="sort-indicator-original-path" />
          {/if}
        </button>
      </div>
      <div class="group hidden sm:block w-32 text-right whitespace-nowrap shrink-0" role="group" aria-label="Deleted column" onmouseenter={() => enterHeader('deleted')} onmouseleave={() => leaveHeader('deleted')}>
        <button onclick={() => onToggleSort('date')} class="inline-flex items-center gap-1 hover:text-[var(--text-primary)] cursor-pointer">
          <span>Deleted</span>
          {#if sortBy === 'date'}
            {#if sortDir === 'asc'}<ArrowUp size={11} />{:else}<ArrowDown size={11} />{/if}
          {:else}
            <ArrowUpDown size={12} class="text-[var(--text-secondary)] {hoveredHeader === 'deleted' ? 'opacity-100' : 'opacity-0'}" data-testid="sort-indicator-deleted" />
          {/if}
        </button>
      </div>
    {:else}
      {#if hasAnyShared}
        <div class="hidden md:flex w-32 items-center justify-end pr-3 whitespace-nowrap shrink-0">
          <span>Shared</span>
        </div>
      {/if}
      <div class="group hidden sm:block w-28 text-right whitespace-nowrap shrink-0" data-testid="header-modified" role="group" aria-label="Modified column" onmouseenter={() => enterHeader('modified')} onmouseleave={() => leaveHeader('modified')}>
        <button onclick={() => onToggleSort('date')} class="inline-flex items-center gap-1 hover:text-[var(--text-primary)] cursor-pointer">
          <span>Modified</span>
          {#if sortBy === 'date'}
            {#if sortDir === 'asc'}<ArrowUp size={11} />{:else}<ArrowDown size={11} />{/if}
          {:else}
            <ArrowUpDown size={12} class="text-[var(--text-secondary)] {hoveredHeader === 'modified' ? 'opacity-100' : 'opacity-0'}" data-testid="sort-indicator-modified" />
          {/if}
        </button>
      </div>
    {/if}
    <div class="group flex w-24 sm:w-28 justify-end text-right whitespace-nowrap shrink-0" data-testid="size-header" role="group" aria-label="Size column" onmouseenter={() => enterHeader('size')} onmouseleave={() => leaveHeader('size')}>
      <button onclick={() => onToggleSort('size')} class="inline-flex items-center gap-1 hover:text-[var(--text-primary)] cursor-pointer">
        <span>Size</span>
        {#if sortBy === 'size'}
          {#if sortDir === 'asc'}<ArrowUp size={11} />{:else}<ArrowDown size={11} />{/if}
        {:else}
          <ArrowUpDown size={12} class="text-[var(--text-secondary)] {hoveredHeader === 'size' ? 'opacity-100' : 'opacity-0'}" data-testid="sort-indicator-size" />
        {/if}
      </button>
    </div>
  </div>

  <!-- Inline New Folder row -->
  {#if creatingFolder}
    <div class="w-full h-[38px] files-central-content border-b border-[var(--border-subtle)] flex items-center bg-[var(--accent-soft)]/50">
      <div class="flex-1 min-w-0 flex items-center gap-2.5 pr-3">
        <Folder size={19} strokeWidth={1.15} class="text-[var(--accent)] shrink-0" fill="currentColor" fill-opacity="0.12" />
        <input
          bind:this={newFolderInput}
          type="text"
          bind:value={newFolderName}
          onblur={commitFolder}
          onkeydown={(e) => {
            if (e.key === 'Enter' || e.key === 'Escape') {
              e.preventDefault();
              e.stopPropagation();
              commitFolder();
            }
          }}
          class="flex-1 max-w-xs h-[26px] px-2 text-[13px] font-medium rounded border border-[var(--accent)] bg-[var(--bg-surface)] text-[var(--text-primary)]"
        />
      </div>
    </div>
  {/if}

  <!-- Flat rows (no border-color transition -> instant theme switch!) -->
  <VirtualCollection
    items={items}
    itemHeight={38}
    scrollContainer={scrollContainer}
    selectedPath={selectedItem?.path}
    headerOffset={32}
  >
    {#snippet children(item, index)}
    {@const isChecked = checkedPaths.has(item.path)}
    {@const isFocused = selectedItem?.path === item.path}
    {@const sz = formatSizeParts(item.size, item.isDir)}
    <div
      role="button"
      tabindex="0"
      data-path={item.path}
      data-size={item.size}
      data-testid={trash ? item.name : undefined}
      onclick={(e) => {
        if (e.shiftKey) {
          onToggleCheck(item.path, index, true);
        } else if (e.ctrlKey || e.metaKey || checkedPaths.size > 0) {
          onSelectItem(item);
          onToggleCheck(item.path, index, false);
        } else {
          onSelectItem(item);
        }
      }}
      ondblclick={() => (item.isDir ? onOpenFolder(item) : onDoubleClickFile(item))}
      oncontextmenu={(e) => { e.preventDefault(); onContextMenu?.(e, item); }}
      onkeydown={(e) => e.key === 'Enter' && (item.isDir ? onOpenFolder(item) : onDoubleClickFile(item))}
      class="rc-row relative ml-0 mr-0 h-[38px] files-central-content border-b border-[var(--border-subtle)]/55 flex items-center text-left text-[13px] cursor-pointer {isFocused
        ? 'bg-[var(--accent-soft)]'
        : isChecked
          ? 'bg-[var(--bg-selected)]'
          : 'rc-row-hover'}"
    >
      {#if isFocused && renamingPath !== item.path}
        <span class="absolute left-0 top-1.5 bottom-1.5 w-[3px] rounded-r-full bg-[var(--accent)]"></span>
      {/if}
      <div
        class="overflow-hidden shrink-0 flex items-center justify-center transition-[width,margin] duration-150 ease-out {showChecks ? 'w-6 mr-2 pl-2' : 'w-0 mr-0 pl-0 pointer-events-none'}"
        role="presentation"
        onclick={(e) => e.stopPropagation()}
        onkeydown={(e) => e.stopPropagation()}
      >
        <input
          type="checkbox"
          checked={isChecked}
          onclick={(e) => onToggleCheck(item.path, index, e.shiftKey)}
          onchange={() => {}}
          class="w-3.5 h-3.5 rounded border-[var(--border-color)] accent-[var(--accent)] cursor-pointer {showChecks ? 'rc-row-check' : 'opacity-0 pointer-events-none'} {isChecked || (showChecks && isFocused) ? 'rc-check-visible' : ''}"
          aria-label="Select {item.name}"
        />
      </div>
      <div class="flex-1 min-w-0 flex items-center gap-2 pr-3 {showPath ? 'md:w-[30%] md:flex-none md:pr-6' : ''}">
        {#if !item.isDir && isImage(item)}
          <div use:lazyLoadPreview={item} class="w-5 h-5 shrink-0 flex items-center justify-center rounded overflow-hidden">
            {#if previewCache[item.path]}
              <img src={previewCache[item.path]} alt="" class="w-5 h-5 object-cover rounded" />
            {:else}
              <FileTypeIcon {item} size={item.isDir ? 19 : 15} {isImage} />
            {/if}
          </div>
        {:else}
          <div class="w-5 h-5 shrink-0 flex items-center justify-center">
            <FileTypeIcon {item} size={item.isDir ? 19 : 15} {isImage} />
          </div>
        {/if}
        {#if renamingPath === item.path}
          <input
            bind:this={renameEl}
            type="text"
            bind:value={renameVal}
            onclick={(e) => e.stopPropagation()}
            onblur={() => finishRename(item)}
            onkeydown={(e) => {
              e.stopPropagation();
              if (e.key === 'Enter') { e.preventDefault(); finishRename(item); }
              else if (e.key === 'Escape') { e.preventDefault(); renameDone = true; onCancelRename?.(); }
            }}
            class="flex-1 max-w-sm h-[22px] leading-[22px] px-1 -ml-1 py-0 text-[13px] rounded-none border-0 shadow-[inset_0_0_0_1px_var(--accent)] bg-[var(--bg-surface)] text-[var(--text-primary)] select-text"
          />
        {:else}
          <span class="truncate text-[var(--text-primary)] font-normal">{item.name}</span>
        {/if}
        {#if item.favorite}
          <Star size={11} class="text-[var(--text-tertiary)]/35 shrink-0" fill="currentColor" />
        {/if}
      </div>
      {#if showPath}
        <div class="hidden md:flex flex-1 min-w-0 items-center justify-start px-4" data-testid="file-path">
          <span class="truncate text-[11.5px] text-[var(--text-secondary)]" title={item.path ? `/${item.path}` : '/'}>{item.path ? `/${item.path}` : '/'}</span>
        </div>
      {/if}
      {#if trash}
        <div class="hidden lg:flex w-44 xl:w-56 items-center justify-start pr-3 shrink-0">
          <span class="truncate text-[11.5px] text-[var(--text-secondary)]" title={item.originalPath ? `/${item.originalPath}` : ''}>{item.originalPath ? `/${item.originalPath}` : '—'}</span>
        </div>
        <div class="hidden sm:block w-32 text-right text-[12px] text-[var(--text-secondary)] tabular-nums whitespace-nowrap shrink-0">
          {formatDate(item.deletedAt)}
        </div>
      {:else}
        {#if hasAnyShared}
        <div class="hidden md:flex w-32 items-center justify-end gap-1 pr-3 shrink-0">
          <button
            type="button"
            onclick={(e) => {
              e.stopPropagation();
              onShare?.(item);
            }}
            title="Manage sharing"
            class="inline-flex items-center gap-1 rounded-full cursor-pointer hover:opacity-85 active:scale-[0.97] transition-all"
          >
            <ShareBadges hasLink={Boolean(item.hasShareLink)} users={item.sharedWith || []} sharedBy={item.sharedBy || ''} {showIncomingIcon} />
          </button>
        </div>
        {/if}
        <div class="hidden sm:block w-28 text-right text-[12px] text-[var(--text-secondary)] tabular-nums whitespace-nowrap shrink-0">
          {formatDate(item.lastModified)}
        </div>
      {/if}
      <div class="w-24 sm:w-28 flex items-baseline justify-end gap-1 text-[12px] font-mono tabular-nums whitespace-nowrap shrink-0" data-testid="file-size">
        <span class="text-right text-[var(--text-primary)]/90">{sz.num}</span>
        <span class="text-right text-[11px] text-[var(--text-secondary)]">{sz.unit}</span>
      </div>
    </div>
    {/snippet}
  </VirtualCollection>
  {#if summary}
    <div class="files-central-content h-[38px] flex items-center text-[12px] text-[var(--text-tertiary)] select-none" data-testid="list-summary">
      <div class="shrink-0 {showChecks ? 'w-6 mr-2 pl-2' : 'w-0 mr-0 pl-0'}"></div>
      <div class="flex-1 min-w-0 flex items-center gap-2 pr-3 {showPath ? 'md:w-[30%] md:flex-none md:pr-6' : ''}">
        <span class="w-5 shrink-0"></span>
        <span class="truncate">{summary.label}</span>
      </div>
      {#if showPath}
        <div class="hidden md:flex flex-1 min-w-0 px-4"></div>
      {/if}
      {#if trash}
        <div class="hidden lg:flex w-44 xl:w-56 pr-3 shrink-0"></div>
        <div class="hidden sm:block w-32 shrink-0"></div>
      {:else}
        {#if hasAnyShared}
          <div class="hidden md:flex w-32 pr-3 shrink-0"></div>
        {/if}
        <div class="hidden sm:block w-28 shrink-0"></div>
      {/if}
      <div class="w-24 sm:w-28 flex items-baseline justify-end gap-1 text-[12px] font-mono tabular-nums whitespace-nowrap shrink-0">
        <span>{summary.size.num}</span>
        <span class="text-[11px]">{summary.size.unit}</span>
      </div>
    </div>
  {/if}
</div>
