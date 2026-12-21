<script>
  import { Star, Download, Copy, Check, Trash2, X, Plus, Share2, FolderInput, MoreVertical, RotateCcw } from 'lucide-svelte';
  import { formatBytes, formatDate, formatSizeParts } from '../lib/api.js';
  import FileTypeIcon from './FileTypeIcon.svelte';

  let {
    selectedItem = null,
    checkedItems = [],
    previewCache = {},
    previewActive = false,
    tagsMap = {},
    allTags = [],
    targetShares = [],
    itemActivity = [],
    fileVersions = [],
    versionsLoading = false,
    versionsError = '',
    onRestoreVersion,
    onDeleteVersion,
    onDownloadVersion,
    shareLoading = false,
    copiedId = null,
    isImage,
    fileUrl,
    onDownloadZip,
    onMove,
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
  let actionMenuOpen = $state(false);
  let versionMenuId = $state(null);

  let itemTags = $derived(selectedItem ? (tagsMap[selectedItem.path] || []) : []);
  let tagSuggestions = $derived.by(() => {
    const counts = new Map();
    for (const arr of Object.values(tagsMap)) {
      for (const t of arr || []) counts.set(t, (counts.get(t) || 0) + 1);
    }
    const q = newTagInput.trim().toLowerCase();
    return [...allTags]
      .filter((t) => !itemTags.includes(t) && (!q || t.toLowerCase().includes(q)))
      .sort((a, b) => (counts.get(b) || 0) - (counts.get(a) || 0) || a.localeCompare(b))
      .slice(0, 7);
  });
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

{#if !previewActive}
  <!-- Mobile backdrop -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    onclick={onClose}
    onkeydown={(e) => e.key === 'Escape' && onClose?.()}
    class="fixed inset-0 z-40 bg-black/40 lg:hidden"
  ></div>
{/if}

<svelte:window onclick={() => { actionMenuOpen = false; versionMenuId = null; }} />

<aside class="rc-inspector fixed inset-y-0 right-0 z-50 w-[272px] max-w-[90vw] h-full bg-[var(--bg-surface)] border-l border-[var(--border-subtle)]/55 flex flex-col overflow-hidden text-left select-none shadow-2xl lg:static lg:z-auto lg:shadow-none shrink-0">
  {#if !previewActive && checkedItems.length > 1}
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
      {#if !previewActive && !selectedItem.isDir && isImage(selectedItem) && previewCache[selectedItem.path]}
        <div class="rounded-lg overflow-hidden bg-[var(--bg-subtle)] max-h-40 flex items-center justify-center">
          <img src={previewCache[selectedItem.path]} alt={selectedItem.name} class="w-full h-full object-cover" />
        </div>
      {/if}

      <!-- Secondary Download button placed below preview -->
      {#if !selectedItem.isDir}
        <a
          href={fileUrl(selectedItem)}
          download={selectedItem.name}
          class="w-full h-8 flex items-center justify-center gap-1.5 px-3 rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[var(--text-primary)] text-[12.5px] font-medium active:scale-[0.98] transition-all"
        >
          <Download size={14} strokeWidth={1.5} />
          <span>Download</span>
        </a>
      {:else}
        <button
          onclick={() => onDownloadZip?.(selectedItem)}
          class="w-full h-8 flex items-center justify-center gap-1.5 px-3 rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[var(--text-primary)] text-[12.5px] font-medium active:scale-[0.98] transition-all cursor-pointer"
        >
          <Download size={14} strokeWidth={1.5} />
          <span>Download ZIP</span>
        </button>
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
              <div class="relative flex flex-col gap-1 w-full mt-0.5">
                <input
                  bind:this={tagInputEl}
                  type="text"
                  placeholder="Tag..."
                  bind:value={newTagInput}
                  onblur={() => setTimeout(() => { addingTag = false; newTagInput = ''; }, 120)}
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
                  class="w-full h-6 px-2 text-[11px] rounded bg-[var(--bg-subtle)] border border-[var(--border-color)] text-[var(--text-primary)] select-text"
                />
                {#if tagSuggestions.length > 0}
                  <div class="absolute left-0 right-0 top-[28px] z-30 rounded-md border border-[var(--border-color)] bg-[var(--bg-surface)] py-1 shadow-lg max-h-44 overflow-y-auto">
                    {#each tagSuggestions as sug}
                      <button
                        type="button"
                        onmousedown={(e) => {
                          e.preventDefault();
                          onAddTag(selectedItem, sug);
                          newTagInput = '';
                          addingTag = false;
                        }}
                        class="w-full px-2.5 py-1 text-left text-[11.5px] text-[var(--text-primary)] hover:bg-[var(--bg-hover)] cursor-pointer truncate"
                      >#{sug}</button>
                    {/each}
                  </div>
                {/if}
              </div>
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

      <!-- Command bar below Tags: Move + More (Delete) -->
      <div class="flex items-center gap-1.5 pt-1">
        <button
          type="button"
          onclick={() => onMove?.(selectedItem)}
          title="Move"
          class="h-7 px-2.5 inline-flex items-center gap-1.5 rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-subtle)] hover:bg-[var(--bg-hover)] text-[var(--text-primary)] text-[12px] font-medium cursor-pointer"
        >
          <FolderInput size={13} strokeWidth={1.5} />
          <span>Move</span>
        </button>
        <div class="relative">
          <button
            type="button"
            onclick={(e) => { e.stopPropagation(); actionMenuOpen = !actionMenuOpen; }}
            title="More actions"
            class="h-7 w-7 inline-flex items-center justify-center rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-subtle)] hover:bg-[var(--bg-hover)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer"
          >
            <MoreVertical size={13} strokeWidth={1.75} />
          </button>
          {#if actionMenuOpen}
            <div class="absolute left-0 top-[30px] z-30 min-w-[130px] rounded-lg border border-[var(--border-color)] bg-[var(--bg-surface)] py-1 shadow-lg">
              <button
                type="button"
                onclick={() => {
                  actionMenuOpen = false;
                  onDelete(selectedItem);
                }}
                class="w-full px-3 py-1.5 text-left text-[12.5px] font-medium text-[var(--danger)] hover:bg-[var(--danger-hover-bg)] inline-flex items-center gap-2 cursor-pointer"
              >
                <Trash2 size={13} strokeWidth={1.5} />
                <span>Delete</span>
              </button>
            </div>
          {/if}
        </div>
      </div>

      <!-- Public links with + Create button -->
      <div class="border-t border-[var(--border-subtle)] mt-2 pt-5 flex flex-col gap-2">
        <div class="flex items-center justify-between">
          <span class="inline-flex items-center gap-1.5 text-[11.5px] font-medium text-[var(--text-secondary)] tracking-wider">
            <Share2 size={12} strokeWidth={1.5} />
            <span>Links</span>
          </span>
          <button
            onclick={onCreateShare}
            disabled={shareLoading}
            class="h-7 px-2.5 inline-flex items-center gap-1 rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-subtle)] hover:bg-[var(--bg-hover)] text-[12px] font-medium text-[var(--text-primary)] cursor-pointer"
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
          <span class="text-[11.5px] font-medium text-[var(--text-secondary)] tracking-wider">Activity</span>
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

      {#if !selectedItem.isDir && selectedItem.fileId}
        <div class="border-t border-[var(--border-subtle)] mt-2 pt-4 flex flex-col gap-2" data-testid="file-versions">
          <div class="flex items-center justify-between">
            <span class="text-[11.5px] font-medium text-[var(--text-secondary)] tracking-wider">Versions</span>
            {#if versionsLoading}<span class="text-[10.5px] text-[var(--text-tertiary)]">Loading...</span>{/if}
          </div>
          {#if versionsLoading}
            <div class="py-3 text-center text-[11.5px] text-[var(--text-tertiary)]">Loading versions...</div>
          {:else if versionsError}
            <div class="py-2 text-[11.5px] text-[var(--danger)]">{versionsError}</div>
          {:else if fileVersions.length === 0}
            <div class="py-2 text-[11.5px] text-[var(--text-tertiary)]">No versions yet</div>
          {:else}
            <div class="flex flex-col gap-0.5">
              {#each fileVersions as version (version.timestamp)}
                <div
                  class="group/version relative flex items-center gap-2 px-2 py-1.5 rounded-md hover:bg-[var(--bg-hover)]"
                  data-version-timestamp={version.timestamp}
                  data-version-current={version.isCurrent ? 'true' : 'false'}
                >
                  <FileTypeIcon item={selectedItem} size={14} {isImage} />
                  <div class="flex-1 min-w-0 flex flex-col gap-0.5">
                    <div class="flex items-center gap-1.5 min-w-0">
                      <span class="text-[11.5px] text-[var(--text-primary)] tabular-nums truncate">{formatDate(version.date)}</span>
                      {#if version.isCurrent}<span class="text-[9.5px] px-1 py-0.5 rounded bg-[var(--accent-soft)] text-[var(--accent)] shrink-0">Current</span>{/if}
                    </div>
                    <span class="text-[10.5px] text-[var(--text-secondary)] tabular-nums">{formatSizeParts(version.size).num} {formatSizeParts(version.size).unit}</span>
                  </div>
                  <div class="relative shrink-0 opacity-0 group-hover/version:opacity-100 focus-within:opacity-100">
                    <button
                      type="button"
                      title="Version actions"
                      aria-label="Version actions"
                      onclick={(e) => { e.stopPropagation(); versionMenuId = versionMenuId === version.timestamp ? null : version.timestamp; }}
                      class="h-6 w-6 inline-flex items-center justify-center rounded hover:bg-[var(--bg-active)] text-[var(--text-secondary)] cursor-pointer"
                    >
                      <MoreVertical size={13} strokeWidth={1.75} />
                    </button>
                    {#if versionMenuId === version.timestamp}
                      <div class="absolute right-0 top-[26px] z-50 min-w-[160px] rounded-lg border border-[var(--border-color)] bg-[var(--bg-surface)] py-1 shadow-lg">
                        <button
                          type="button"
                          disabled={version.isCurrent}
                          title={version.isCurrent ? 'Current version cannot be restored' : 'Restore version'}
                          onclick={(e) => { e.stopPropagation(); versionMenuId = null; onRestoreVersion?.(version); }}
                          class="w-full px-3 py-1.5 text-left text-[12px] font-medium text-[var(--text-primary)] hover:bg-[var(--bg-active)] disabled:opacity-40 disabled:cursor-default inline-flex items-center gap-2 cursor-pointer"
                        >
                          <RotateCcw size={13} strokeWidth={1.5} />
                          <span>Restore version</span>
                        </button>
                        <button
                          type="button"
                          onclick={(e) => { e.stopPropagation(); versionMenuId = null; onDownloadVersion?.(version); }}
                          class="w-full px-3 py-1.5 text-left text-[12px] font-medium text-[var(--text-primary)] hover:bg-[var(--bg-active)] inline-flex items-center gap-2 cursor-pointer"
                        >
                          <Download size={13} strokeWidth={1.5} />
                          <span>Download version</span>
                        </button>
                        <button
                          type="button"
                          disabled={version.isCurrent}
                          title={version.isCurrent ? 'Current version cannot be deleted' : 'Delete version'}
                          onclick={(e) => { e.stopPropagation(); versionMenuId = null; onDeleteVersion?.(version); }}
                          class="w-full px-3 py-1.5 text-left text-[12px] font-medium text-[var(--danger)] hover:bg-[var(--danger-hover-bg)] disabled:opacity-40 disabled:cursor-default inline-flex items-center gap-2 cursor-pointer"
                        >
                          <Trash2 size={13} strokeWidth={1.5} />
                          <span>Delete version</span>
                        </button>
                      </div>
                    {/if}
                  </div>
                </div>
              {/each}
            </div>
          {/if}
        </div>
      {/if}
    </div>
  {/if}
</aside>
