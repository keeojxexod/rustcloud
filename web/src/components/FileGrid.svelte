<script>
  import { Folder, Star } from 'lucide-svelte';
  import FileTypeIcon from './FileTypeIcon.svelte';

  let {
    folderItems = [],
    fileItems = [],
    selectedItem = null,
    checkedPaths = new Set(),
    shiftHeld = false,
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
  } = $props();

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

  let showChecks = $derived(shiftHeld || checkedPaths.size > 0);

  function lazyLoadPreview(node, item) {
    if (!isImage(item) || previewCache[item.path]) return {};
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

<div class="p-4 select-none">
  {#if folderItems.length > 0}
    <div class="grid grid-cols-[repeat(auto-fill,minmax(170px,1fr))] gap-2 mb-4">
      {#each folderItems as item, idx (item.path)}
        {@const isChecked = checkedPaths.has(item.path)}
        {@const isFocused = selectedItem?.path === item.path}
        <div
          role="button"
          tabindex="0"
          data-path={item.path}
          onclick={(e) => {
            if (e.shiftKey) onToggleCheck(item.path, idx, true);
            else if (e.ctrlKey || e.metaKey) onToggleCheck(item.path, idx, false);
            else onSelectItem(item);
          }}
          ondblclick={() => onOpenFolder(item)}
          oncontextmenu={(e) => { e.preventDefault(); onContextMenu?.(e, item); }}
          onkeydown={(e) => e.key === 'Enter' && onOpenFolder(item)}
          class="relative h-10 flex items-center gap-2.5 px-3 rounded-lg border text-[13px] font-medium text-left truncate cursor-pointer {isFocused && renamingPath !== item.path
            ? 'border-[var(--accent)]/45 ring-2 ring-[var(--accent)]/20 bg-[var(--bg-selected)]/60 shadow-sm'
            : isFocused
              ? 'border-[var(--border-color)] bg-[var(--bg-selected)]/40'
              : isChecked
                ? 'border-transparent bg-[var(--bg-selected)]'
                : 'border-[var(--border-color)] bg-[var(--bg-subtle)]/60 hover:bg-[var(--bg-hover)]'}"
        >
          {#if showChecks}
            <!-- svelte-ignore a11y_click_events_have_key_events -->
            <input
              type="checkbox"
              checked={isChecked}
              onclick={(e) => { e.stopPropagation(); onToggleCheck(item.path, idx, e.shiftKey); }}
              onchange={() => {}}
              class="w-3.5 h-3.5 rounded border-[var(--border-color)] accent-[var(--accent)] cursor-pointer shrink-0"
            />
          {/if}
          <Folder size={15} strokeWidth={1.15} class="text-[var(--accent)] shrink-0" fill="currentColor" fill-opacity="0.12" />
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
      {/each}
    </div>
  {/if}

  {#if fileItems.length > 0}
    <div class="grid grid-cols-[repeat(auto-fill,minmax(156px,1fr))] gap-3">
      {#each fileItems as item, idx (item.path)}
        {@const isChecked = checkedPaths.has(item.path)}
        {@const isFocused = selectedItem?.path === item.path}
        <div
          role="button"
          tabindex="0"
          data-path={item.path}
          use:lazyLoadPreview={item}
          onclick={(e) => {
            if (e.shiftKey) onToggleCheck(item.path, folderItems.length + idx, true);
            else if (e.ctrlKey || e.metaKey) onToggleCheck(item.path, folderItems.length + idx, false);
            else onSelectItem(item);
          }}
          ondblclick={() => onDoubleClickFile(item)}
          oncontextmenu={(e) => { e.preventDefault(); onContextMenu?.(e, item); }}
          onkeydown={(e) => e.key === 'Enter' && onDoubleClickFile(item)}
          class="relative rounded-lg border overflow-hidden cursor-pointer {isFocused && renamingPath !== item.path
            ? 'border-[var(--accent)]/45 ring-2 ring-[var(--accent)]/20 bg-[var(--bg-selected)]/60 shadow-sm'
            : isFocused
              ? 'border-[var(--border-color)] bg-[var(--bg-selected)]/40'
              : isChecked
                ? 'border-transparent bg-[var(--bg-selected)]'
                : 'border-[var(--border-color)] bg-[var(--bg-surface)] hover:border-zinc-400/50'}"
        >
          {#if showChecks}
            <!-- svelte-ignore a11y_click_events_have_key_events -->
            <input
              type="checkbox"
              checked={isChecked}
              onclick={(e) => { e.stopPropagation(); onToggleCheck(item.path, folderItems.length + idx, e.shiftKey); }}
              onchange={() => {}}
              class="absolute top-2 left-2 z-10 w-4 h-4 rounded border-[var(--border-color)] accent-[var(--accent)] cursor-pointer shadow-xs"
            />
          {/if}
          <div class="h-[116px] flex items-center justify-center bg-[var(--bg-subtle)]/70">
            {#if isImage(item) && previewCache[item.path]}
              <img src={previewCache[item.path]} alt={item.name} class="w-full h-full object-cover" />
            {:else}
              <FileTypeIcon {item} size={32} {isImage} />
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
              <span class="flex-1 min-w-0 h-[18px] leading-[18px] block text-[12px] font-medium truncate" title={item.name}>{item.name}</span>
            {/if}
            {#if item.favorite}
              <Star size={11} class="text-[var(--text-tertiary)]/35 shrink-0" fill="currentColor" />
            {/if}
          </div>
        </div>
      {/each}
    </div>
  {/if}
</div>
