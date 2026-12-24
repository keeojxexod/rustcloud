<script>
  import { onMount } from 'svelte';
  import { Folder, Star } from 'lucide-svelte';
  import { formatSizeParts } from '../lib/api.js';
  import FileTypeIcon from './FileTypeIcon.svelte';
  import VirtualCollection from './VirtualCollection.svelte';

  let {
    folderItems = [],
    fileItems = [],
    selectedItem = null,
    checkedPaths = new Set(),
    shiftHeld = false,
    alwaysShowChecks = false,
    renamingPath = '',
    previewCache = {},
    onToggleCheck,
    onEnsurePreview,
    onCommitRename,
    onCancelRename,
    onOpenFolder,
    onSelectItem,
    onDoubleClickFile,
    onContextMenu,
    isImage,
    trash = false,
    scrollContainer = null,
  } = $props();

  let viewportWidth = $state(1280);
  let columns = $derived(viewportWidth >= 1024 ? 5 : viewportWidth >= 768 ? 4 : viewportWidth >= 640 ? 3 : 2);

  onMount(() => {
    const update = () => { viewportWidth = window.innerWidth; };
    update();
    window.addEventListener('resize', update);
    return () => window.removeEventListener('resize', update);
  });

  let renameVal = $state('');
  let renameEl = $state(null);
  let renameDone = false;

  $effect(() => {
    if (renamingPath) {
      const target = [...folderItems, ...fileItems].find((i) => i.path === renamingPath);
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

  function middleTruncate(name, maxLen = 20) {
    if (!name || name.length <= maxLen) return name;
    const dot = name.lastIndexOf('.');
    const ext = dot > 0 && name.length - dot <= 7 ? name.slice(dot) : '';
    const stem = ext ? name.slice(0, dot) : name;
    const keep = Math.max(6, maxLen - ext.length - 1);
    const head = Math.ceil(keep * 0.65);
    const tail = Math.max(2, keep - head);
    return `${stem.slice(0, head)}…${stem.slice(-tail)}${ext}`;
  }

  function fileExtBadge(name) {
    const dot = name.lastIndexOf('.');
    if (dot <= 0 || dot === name.length - 1) return 'FILE';
    return name.slice(dot + 1).toUpperCase().slice(0, 5);
  }

  let showChecks = $derived(shiftHeld || alwaysShowChecks || checkedPaths.size > 0);
  let hoveredPath = $state('');
  let focusedPath = $state('');
  let summary = $derived.by(() => {
    if (folderItems.length + fileItems.length < 3) return null;
    let totalSize = 0;
    for (const item of folderItems) totalSize += Number(item.size) || 0;
    for (const item of fileItems) totalSize += Number(item.size) || 0;
    const parts = [];
    if (folderItems.length > 0) parts.push(`${folderItems.length} ${folderItems.length === 1 ? 'folder' : 'folders'}`);
    if (fileItems.length > 0) parts.push(`${fileItems.length} ${fileItems.length === 1 ? 'file' : 'files'}`);
    return { label: parts.join(' · '), size: formatSizeParts(totalSize) };
  });

  function checkVisible(item, isChecked, isFocused) {
    return isChecked || alwaysShowChecks || (showChecks && (
      isFocused || hoveredPath === item.path || focusedPath === item.path
    ));
  }

  function onCardMouseEnter(item) {
    hoveredPath = item.path;
  }

  function onCardMouseLeave(item) {
    if (hoveredPath === item.path) hoveredPath = '';
  }

  function onCardFocusIn(item) {
    focusedPath = item.path;
  }

  function onCardFocusOut(event, item) {
    if (!event.currentTarget.contains(event.relatedTarget) && focusedPath === item.path) {
      focusedPath = '';
    }
  }

  function lazyLoadPreview(node, item) {
    if (trash || !isImage(item) || previewCache[item.path]) return {};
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

<div class="px-0 py-5 select-none">
  {#if folderItems.length > 0}
    <div class="mb-5">
      <VirtualCollection
        items={folderItems}
        itemHeight={40}
        gap={12}
        columnGap={16}
        {columns}
        {scrollContainer}
        selectedPath={selectedItem?.path}
      >
        {#snippet children(item, index)}
        {@const isChecked = checkedPaths.has(item.path)}
        {@const isFocused = selectedItem?.path === item.path}
        <div
          role="button"
          tabindex="0"
          data-path={item.path}
          data-testid={trash ? item.name : undefined}
          onclick={(e) => {
            if (e.shiftKey) onToggleCheck(item.path, index, true);
            else if (e.ctrlKey || e.metaKey || checkedPaths.size > 0) { onSelectItem(item); onToggleCheck(item.path, index, false); }
            else onSelectItem(item);
          }}
          ondblclick={() => onOpenFolder(item)}
          oncontextmenu={(e) => { e.preventDefault(); onContextMenu?.(e, item); }}
          onkeydown={(e) => e.key === 'Enter' && onOpenFolder(item)}
          onmouseenter={() => onCardMouseEnter(item)}
          onmouseleave={() => onCardMouseLeave(item)}
          onfocusin={() => onCardFocusIn(item)}
          onfocusout={(e) => onCardFocusOut(e, item)}
          class="group rc-grid-card relative h-10 flex items-center gap-2.5 px-3 rounded-[10px] text-[13px] font-medium text-left truncate cursor-pointer transition-shadow {isFocused
            ? 'bg-[var(--accent-soft)] rc-grid-card-focused'
            : isChecked
              ? 'bg-[var(--bg-selected)] rc-grid-card-checked'
              : 'bg-[var(--bg-subtle)]/75 border border-[var(--border-subtle)] shadow-[0_1px_2px_rgba(0,0,0,0.03)]'} {hoveredPath === item.path && !isFocused && !isChecked ? 'rc-grid-card-hover rc-folder-card-hover' : ''}"
        >
          <div class="w-4 h-4 flex items-center justify-center shrink-0">
            {#if checkVisible(item, isChecked, isFocused)}
              <!-- svelte-ignore a11y_click_events_have_key_events -->
              <input
                type="checkbox"
                checked={isChecked}
                onclick={(e) => { e.stopPropagation(); onToggleCheck(item.path, index, e.shiftKey); }}
                onchange={() => {}}
                class="w-3.5 h-3.5 rounded border-[var(--border-color)] accent-[var(--accent)] cursor-pointer shrink-0"
                aria-label="Select {item.name}"
              />
            {:else}
              <Folder size={15} strokeWidth={1.15} class="text-[var(--accent)] shrink-0" fill="currentColor" fill-opacity="0.12" />
            {/if}
          </div>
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
              class="flex-1 min-w-0 h-[20px] leading-[20px] py-0 px-1 -ml-1 text-[13px] font-medium rounded-none border-0 shadow-[inset_0_0_0_1px_var(--accent)] bg-[var(--bg-surface)] text-[var(--text-primary)] select-text"
            />
          {:else}
            <span class="flex-1 min-w-0 h-[20px] leading-[20px] truncate">{item.name}</span>
          {/if}
          {#if item.favorite}
            <Star size={11} class="text-[var(--text-tertiary)]/35 shrink-0" fill="currentColor" />
          {/if}
        </div>
        {/snippet}
      </VirtualCollection>
    </div>
  {/if}

  {#if fileItems.length > 0}
    <VirtualCollection
      items={fileItems}
      itemHeight={156}
      gap={16}
      columnGap={16}
      {columns}
      {scrollContainer}
      selectedPath={selectedItem?.path}
    >
      {#snippet children(item, index)}
        {@const isChecked = checkedPaths.has(item.path)}
        {@const isFocused = selectedItem?.path === item.path}
        <div
          role="button"
          tabindex="0"
          data-path={item.path}
          data-testid={trash ? item.name : undefined}
          use:lazyLoadPreview={item}
          onclick={(e) => {
            if (e.shiftKey) onToggleCheck(item.path, folderItems.length + index, true);
            else if (e.ctrlKey || e.metaKey || checkedPaths.size > 0) { onSelectItem(item); onToggleCheck(item.path, folderItems.length + index, false); }
            else onSelectItem(item);
          }}
          ondblclick={() => onDoubleClickFile(item)}
          oncontextmenu={(e) => { e.preventDefault(); onContextMenu?.(e, item); }}
          onkeydown={(e) => e.key === 'Enter' && onDoubleClickFile(item)}
          onmouseenter={() => onCardMouseEnter(item)}
          onmouseleave={() => onCardMouseLeave(item)}
          onfocusin={() => onCardFocusIn(item)}
          onfocusout={(e) => onCardFocusOut(e, item)}
          class="group rc-grid-card relative h-full rounded-[10px] overflow-hidden cursor-pointer transition-shadow {isFocused
            ? 'bg-[var(--accent-soft)] rc-grid-card-focused'
            : isChecked
              ? 'bg-[var(--bg-selected)] rc-grid-card-checked'
              : 'bg-[var(--bg-surface)] shadow-[0_1px_2px_rgba(0,0,0,0.04),0_0_0_1px_var(--border-subtle)] hover:shadow-[0_4px_12px_rgba(0,0,0,0.06),0_0_0_1px_var(--border-color)]'} {hoveredPath === item.path && !isFocused && !isChecked ? 'rc-grid-card-hover' : ''}"
        >
          {#if checkVisible(item, isChecked, isFocused)}
            <!-- svelte-ignore a11y_click_events_have_key_events -->
            <input
              type="checkbox"
              checked={isChecked}
              onclick={(e) => { e.stopPropagation(); onToggleCheck(item.path, folderItems.length + index, e.shiftKey); }}
              onchange={() => {}}
              class="absolute top-2 left-3 z-10 w-4 h-4 rounded border border-white/90 bg-black/35 backdrop-blur-[4px] accent-[var(--accent)] cursor-pointer shadow-xs"
              aria-label="Select {item.name}"
            />
          {/if}
          <div class="rc-grid-card-preview relative h-[116px] flex items-center justify-center ring-1 ring-inset ring-black/8 dark:ring-white/10 {isFocused
            ? 'bg-[var(--accent-soft)]'
            : isChecked
              ? 'bg-[var(--bg-selected)]'
              : 'bg-[var(--bg-subtle)]/70'}">
            {#if isImage(item) && previewCache[item.path]}
              <img src={previewCache[item.path]} alt={item.name} class="w-full h-full object-cover" />
            {:else if isImage(item)}
              <FileTypeIcon {item} size={32} {isImage} />
            {:else}
              <div class="px-3 py-1.5 rounded-[6px] bg-[var(--bg-surface)] border border-[var(--border-color)] shadow-[0_1px_2px_rgba(0,0,0,0.04)] text-[13px] font-semibold tracking-wider text-[var(--text-secondary)]">
                {fileExtBadge(item.name)}
              </div>
            {/if}
            {#if isChecked}
              <div class="pointer-events-none absolute inset-0 bg-[var(--border-strong)]/40" aria-hidden="true"></div>
            {/if}
          </div>
          <div class="px-2.5 py-2 border-t border-[var(--border-subtle)] text-left flex items-center gap-1.5 min-w-0">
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
                class="flex-1 min-w-0 h-[18px] leading-[18px] py-0 px-0.5 -ml-0.5 text-[12px] font-medium rounded-none border-0 shadow-[inset_0_0_0_1px_var(--accent)] bg-[var(--bg-surface)] text-[var(--text-primary)] select-text"
              />
            {:else}
              <span class="flex-1 min-w-0 h-[18px] leading-[18px] block text-[12px] font-medium truncate" title={item.name}>{middleTruncate(item.name)}</span>
            {/if}
            {#if item.favorite}
              <Star size={11} class="text-[var(--text-tertiary)]/35 shrink-0" fill="currentColor" />
            {/if}
          </div>
        </div>
      {/snippet}
    </VirtualCollection>
  {/if}
  {#if summary}
    <div class="files-central-content pt-2 pb-1 flex items-center justify-between text-[12px] text-[var(--text-tertiary)] select-none" data-testid="grid-summary">
      <span>{summary.label}</span>
      <span class="font-mono tabular-nums">{summary.size.num} {summary.size.unit}</span>
    </div>
  {/if}
</div>
