<script>
  import { Star, Download, Copy, Check, Trash2, X, Plus, Share2 } from 'lucide-svelte';
  import { formatBytes, formatDate } from '../lib/api.js';
  import FileTypeIcon from './FileTypeIcon.svelte';

  let {
    selectedItem = null,
    checkedItems = [],
    previewCache = {},
    tagsMap = {},
    targetShares = [],
    itemActivity = [],
    shareLoading = false,
    copiedId = null,
    isImage,
    fileUrl,
    onToggleFav,
    onRename,
    onAddTag,
    onRemoveTag,
    onCreateShare,
    onCopyLink,
    onDeleteShare,
    onDelete,
    onClearChecks,
    onClose,
  } = $props();

  let editingName = $state(false);
  let editNameVal = $state('');
  let addingTag = $state(false);
  let newTagInput = $state('');
  let renameInputEl = $state(null);
  let tagInputEl = $state(null);

  let itemTags = $derived(selectedItem ? (tagsMap[selectedItem.path] || []) : []);
  let multiTotalSize = $derived(checkedItems.reduce((sum, i) => sum + (Number(i.size) || 0), 0));
  let multiFolderCount = $derived(checkedItems.filter((i) => i.isDir).length);
  let multiFileCount = $derived(checkedItems.filter((i) => !i.isDir).length);

  function splitName(item) {
    if (!item || item.isDir) return { stem: item?.name || '', ext: '' };
    const idx = item.name.lastIndexOf('.');
    if (idx <= 0) return { stem: item.name, ext: '' };
    return { stem: item.name.slice(0, idx), ext: item.name.slice(idx) };
  }

  let displayParts = $derived(splitName(selectedItem));

  function startRename() {
    if (!selectedItem) return;
    editNameVal = splitName(selectedItem).stem;
    editingName = true;
    setTimeout(() => {
      renameInputEl?.focus();
      renameInputEl?.select();
    }, 0);
  }

  function cancelRename() {
    editingName = false;
  }

  function commitRename() {
    if (!editingName) return;
    editingName = false;
    const trimmed = editNameVal.trim();
    const { stem, ext } = splitName(selectedItem);
    if (trimmed && trimmed !== stem) {
      onRename(selectedItem, trimmed + ext);
    }
  }

  function openAddTag() {
    addingTag = true;
    setTimeout(() => tagInputEl?.focus(), 0);
  }
</script>

<!-- Mobile backdrop -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  onclick={onClose}
  onkeydown={(e) => e.key === 'Escape' && onClose?.()}
  class="fixed inset-0 z-40 bg-black/40 lg:hidden"
></div>

<aside class="fixed inset-y-0 right-0 z-50 w-[272px] max-w-[90vw] h-full bg-[var(--bg-surface)] border-l border-[var(--border-color)] flex flex-col overflow-hidden text-left select-none shadow-2xl lg:static lg:z-auto lg:shadow-none shrink-0">
  {#if checkedItems.length > 1}
    <div class="p-4 flex flex-col gap-4">
      <div class="flex items-center justify-between">
        <span class="text-[13px] font-semibold text-[var(--text-primary)]">{checkedItems.length} items selected</span>
        <button onclick={onClose} class="p-1 rounded hover:bg-[var(--bg-hover)] text-[var(--text-secondary)] lg:hidden cursor-pointer" title="Close">
          <X size={14} />
        </button>
      </div>
      <div class="flex flex-col gap-2 text-[12px]">
        <div class="grid grid-cols-[84px_1fr] items-center">
          <span class="text-[var(--text-secondary)]">Items</span>
          <span class="text-[var(--text-primary)] tabular-nums">
            {#if multiFolderCount > 0 && multiFileCount > 0}
              {multiFolderCount} {multiFolderCount === 1 ? 'folder' : 'folders'}, {multiFileCount} {multiFileCount === 1 ? 'file' : 'files'}
            {:else if multiFolderCount > 0}
              {multiFolderCount} {multiFolderCount === 1 ? 'folder' : 'folders'}
            {:else}
              {multiFileCount} {multiFileCount === 1 ? 'file' : 'files'}
            {/if}
          </span>
        </div>
        <div class="grid grid-cols-[84px_1fr] items-center">
          <span class="text-[var(--text-secondary)]">Total size</span>
          <span class="text-[var(--text-primary)] tabular-nums">{formatBytes(multiTotalSize)}</span>
        </div>
      </div>
      <button
        onclick={onClearChecks}
        class="h-8 px-3 rounded-md border border-[var(--border-color)] bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[12px] font-medium text-[var(--text-primary)] cursor-pointer text-center"
      >
        Clear selection
      </button>
    </div>
  {:else if !selectedItem}
    <div class="p-4 flex flex-col items-start gap-1.5">
      <div class="w-full flex items-center justify-between">
        <span class="text-[11px] font-semibold text-[var(--text-secondary)] uppercase tracking-wide">Properties</span>
        <button onclick={onClose} class="p-1 rounded hover:bg-[var(--bg-hover)] text-[var(--text-secondary)] lg:hidden cursor-pointer" title="Close">
          <X size={14} />
        </button>
      </div>
      <p class="text-[12.5px] text-[var(--text-secondary)] mt-1">
        Select an item to view details.
      </p>
    </div>
  {:else}
    <!-- Minimal Header -->
    <div class="px-4 pt-3.5 pb-3 flex items-center gap-2 shrink-0">
      <div class="shrink-0">
        <FileTypeIcon item={selectedItem} size={16} {isImage} />
      </div>
      <div class="flex-1 min-w-0 h-[22px] flex items-center">
        {#if editingName}
          <input
            bind:this={renameInputEl}
            type="text"
            bind:value={editNameVal}
            onblur={commitRename}
            onkeydown={(e) => {
              e.stopPropagation();
              if (e.key === 'Enter') { e.preventDefault(); commitRename(); }
              else if (e.key === 'Escape') { e.preventDefault(); cancelRename(); }
            }}
            class="w-full h-[22px] leading-[22px] px-1 -ml-1 py-0 text-[13px] font-semibold bg-[var(--bg-subtle)] text-[var(--text-primary)] rounded-none select-text border-0 shadow-[inset_0_0_0_1px_var(--accent)]"
          />
        {:else}
          <button
            onclick={startRename}
            title="{selectedItem.name} — Click to rename"
            class="w-full h-[22px] leading-[22px] px-1 -ml-1 py-0 text-[13px] font-semibold text-left truncate hover:text-[var(--accent)] cursor-pointer block"
          >
            {displayParts.stem}
          </button>
        {/if}
      </div>
      <button onclick={() => onToggleFav(selectedItem)} title="Toggle favorite" class="p-1 rounded hover:bg-[var(--bg-hover)] cursor-pointer shrink-0">
        <Star size={14} fill={selectedItem.favorite ? 'currentColor' : 'none'} class={selectedItem.favorite ? 'text-[var(--text-secondary)]/55' : 'text-[var(--text-tertiary)]/35'} />
      </button>
      <button onclick={onClose} class="p-1 rounded hover:bg-[var(--bg-hover)] text-[var(--text-secondary)] lg:hidden cursor-pointer shrink-0" title="Close">
        <X size={14} />
      </button>
    </div>

    <div class="flex-1 overflow-y-auto px-4 pb-4 flex flex-col gap-4">
      {#if !selectedItem.isDir && isImage(selectedItem) && previewCache[selectedItem.path]}
        <div class="rounded-lg overflow-hidden bg-[var(--bg-subtle)] max-h-40 flex items-center justify-center">
          <img src={previewCache[selectedItem.path]} alt={selectedItem.name} class="w-full h-full object-cover" />
        </div>
      {/if}

      <!-- Primary Download button placed below preview -->
      {#if !selectedItem.isDir}
        <a
          href={fileUrl(selectedItem)}
          download={selectedItem.name}
          class="w-full h-8 flex items-center justify-center gap-1.5 px-3 rounded-md bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-white text-[12.5px] font-medium"
        >
          <Download size={14} />
          <span>Download</span>
        </a>
      {/if}

      <!-- Linear-style Property Rows -->
      <div class="flex flex-col gap-2 text-[12px]">
        <div class="grid grid-cols-[76px_1fr] items-center">
          <span class="text-[var(--text-secondary)]">Type</span>
          <span class="text-[var(--text-primary)] truncate">
            {selectedItem.isDir ? 'Folder' : (selectedItem.name.split('.').pop()?.toUpperCase() || 'File')}
          </span>
        </div>
        <div class="grid grid-cols-[76px_1fr] items-center">
          <span class="text-[var(--text-secondary)]">Size</span>
          <span class="text-[var(--text-primary)] tabular-nums">
            {selectedItem.isDir && !selectedItem.size ? '—' : formatBytes(selectedItem.size)}
          </span>
        </div>
        <div class="grid grid-cols-[76px_1fr] items-center">
          <span class="text-[var(--text-secondary)]">Modified</span>
          <span class="text-[var(--text-primary)] tabular-nums">
            {formatDate(selectedItem.lastModified)}
          </span>
        </div>
        <div class="grid grid-cols-[76px_1fr] items-start">
          <span class="text-[var(--text-secondary)] pt-0.5">Tags</span>
          <div class="flex flex-wrap items-center gap-1 min-w-0">
            {#each itemTags as t}
              <span class="inline-flex items-center gap-1 bg-[var(--bg-subtle)] rounded-full px-2 py-0.5 text-[11px] text-[var(--text-primary)]">
                {t}
                <button onclick={() => onRemoveTag(selectedItem, t)} class="text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer leading-none">×</button>
              </span>
            {/each}
            {#if addingTag}
              <input
                bind:this={tagInputEl}
                type="text"
                placeholder="Tag..."
                bind:value={newTagInput}
                onblur={() => { addingTag = false; newTagInput = ''; }}
                onkeydown={(e) => {
                  e.stopPropagation();
                  if (e.key === 'Enter' && newTagInput.trim()) {
                    e.preventDefault();
                    onAddTag(selectedItem, newTagInput.trim());
                    newTagInput = '';
                    addingTag = false;
                  } else if (e.key === 'Escape') {
                    addingTag = false;
                    newTagInput = '';
                  }
                }}
                class="w-20 h-5 px-1.5 text-[11px] rounded bg-[var(--bg-subtle)] text-[var(--text-primary)] select-text"
              />
            {:else}
              <button
                onclick={openAddTag}
                class="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded text-[11px] text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] cursor-pointer"
              >
                <Plus size={11} />
                <span>Add</span>
              </button>
            {/if}
          </div>
        </div>
      </div>

      <!-- Public links with + Create button -->
      <div class="border-t border-[var(--border-subtle)] pt-3 flex flex-col gap-1.5">
        <div class="flex items-center justify-between">
          <span class="inline-flex items-center gap-1.5 text-[11px] font-semibold text-[var(--text-secondary)] uppercase tracking-wide">
            <Share2 size={12} />
            <span>Links</span>
          </span>
          <button
            onclick={onCreateShare}
            disabled={shareLoading}
            class="inline-flex items-center gap-1 px-2 py-0.5 rounded-md border border-[var(--border-color)] bg-[var(--bg-subtle)] hover:bg-[var(--bg-hover)] text-[11.5px] font-medium text-[var(--text-primary)] cursor-pointer"
          >
            <Plus size={11} />
            <span>Create</span>
          </button>
        </div>
        {#each targetShares as s}
          <div class="flex items-center justify-between gap-2 py-1 px-2 rounded-md bg-[var(--bg-subtle)] text-[11.5px]">
            <a href={s.url || `/s/${s.token}`} target="_blank" rel="noreferrer" class="text-[var(--accent)] hover:underline truncate">
              /s/{s.token}
            </a>
            <div class="flex items-center gap-0.5 shrink-0">
              <button onclick={() => onCopyLink(s)} title="Copy link" class="p-1 rounded hover:bg-[var(--bg-hover)] text-[var(--text-secondary)] cursor-pointer">
                {#if copiedId === s.id}<Check size={12} class="text-emerald-600" />{:else}<Copy size={12} />{/if}
              </button>
              <button onclick={() => onDeleteShare(s.id)} title="Delete" class="p-1 rounded hover:bg-red-500/10 text-[var(--text-secondary)] hover:text-[var(--danger)] cursor-pointer">
                <Trash2 size={12} />
              </button>
            </div>
          </div>
        {/each}
      </div>

      <!-- Activity (hidden completely when empty, ISO dates) -->
      {#if itemActivity.length > 0}
        <div class="border-t border-[var(--border-subtle)] pt-3 flex flex-col gap-1.5">
          <span class="text-[11px] font-semibold text-[var(--text-secondary)] uppercase tracking-wide">Activity</span>
          {#each itemActivity.slice(0, 4) as act}
            <div class="flex flex-col text-[11.5px]">
              <span class="text-[var(--text-primary)] truncate">{act.subject || act.message || 'Event'}</span>
              <span class="text-[10.5px] text-[var(--text-secondary)] tabular-nums">
                {formatDate(act.datetime)}
              </span>
            </div>
          {/each}
        </div>
      {/if}
    </div>

    <!-- Bottom bar: only a small, safe Delete icon button -->
    <div class="px-3 py-2 border-t border-[var(--border-subtle)] flex items-center justify-end shrink-0">
      <button
        onclick={() => onDelete(selectedItem)}
        title="Delete"
        class="p-1.5 rounded-md text-[var(--text-secondary)] hover:text-[var(--danger)] hover:bg-red-500/10 cursor-pointer"
      >
        <Trash2 size={15} />
      </button>
    </div>
  {/if}
</aside>
