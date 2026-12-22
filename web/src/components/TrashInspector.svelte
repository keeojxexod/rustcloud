<script>
  import { RotateCcw, Trash2, X } from 'lucide-svelte';
  import { formatBytes, formatDate } from '../lib/api.js';
  import FileTypeIcon from './FileTypeIcon.svelte';

  let {
    selectedItem = null,
    checkedItems = [],
    trashItems = [],
    itemsCount = 0,
    busy = false,
    isImage,
    onRestore,
    onPermanentDelete,
    onEmptyTrash,
    onClearChecks,
    onClose,
  } = $props();

  let activeItems = $derived(checkedItems.length > 0 ? checkedItems : selectedItem ? [selectedItem] : []);
  let activeItem = $derived(activeItems[0] || null);
  let totalSize = $derived(activeItems.reduce((sum, item) => sum + (Number(item.size) || 0), 0));
  let totalFiles = $derived(trashItems.filter((item) => !item.isDir).length);
  let totalFolders = $derived(trashItems.filter((item) => item.isDir).length);
  let trashTotalSize = $derived(trashItems.reduce((sum, item) => sum + (Number(item.size) || 0), 0));

  function itemSize(item) {
    return item.isDir && !item.size ? '—' : formatBytes(item.size);
  }
</script>

<!-- Mobile backdrop -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div onclick={onClose} onkeydown={(event) => event.key === 'Escape' && onClose?.()} class="fixed inset-0 z-40 bg-black/40 lg:hidden"></div>

<aside class="fixed inset-y-0 right-0 z-50 w-[272px] max-w-[90vw] h-full bg-[var(--bg-surface)] border-l border-[var(--border-subtle)]/55 flex flex-col overflow-hidden text-left select-none shadow-2xl lg:static lg:z-auto lg:shadow-none shrink-0">
  <div class="px-4 pt-3.5 pb-3 flex items-center gap-2 shrink-0 border-b border-[var(--border-subtle)]">
    <Trash2 size={16} class="text-[var(--text-secondary)] shrink-0" />
    <span class="flex-1 text-[13px] font-semibold text-[var(--text-primary)]">
      {activeItems.length > 1 ? `${activeItems.length} Trash items` : 'Trash details'}
    </span>
    <button onclick={onClose} class="p-1 rounded hover:bg-[var(--bg-hover)] text-[var(--text-secondary)] lg:hidden cursor-pointer" title="Close">
      <X size={14} />
    </button>
  </div>

  <div class="flex-1 overflow-y-auto px-4 py-4 flex flex-col gap-4">
    {#if activeItem}
      <div class="flex items-center gap-2.5 min-w-0">
        <FileTypeIcon item={activeItem} size={18} {isImage} />
        <span class="min-w-0 truncate text-[13px] font-medium text-[var(--text-primary)]" title={activeItem.name}>{activeItem.name}</span>
      </div>

      <div class="pt-1">
        <button
          type="button"
          disabled={busy || activeItems.some((item) => !item.originalPath)}
          title={activeItems.some((item) => !item.originalPath) ? 'The server did not provide a safe original path' : 'Restore to the original location'}
          onclick={() => onRestore?.(activeItems)}
          class="w-full h-8 flex items-center justify-center gap-1.5 px-3 rounded-[6px] bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-[var(--accent-on-solid)] text-[12.5px] font-medium disabled:opacity-50 cursor-pointer"
        >
          <RotateCcw size={14} strokeWidth={1.5} />
          <span>Restore{activeItems.length > 1 ? ` (${activeItems.length})` : ''}</span>
        </button>
      </div>

      {#if activeItems.length > 1}
        <div class="flex flex-col gap-2 text-[12px]">
          <div class="grid grid-cols-[84px_1fr] items-center">
            <span class="text-[var(--text-secondary)]">Items</span>
            <span class="text-[var(--text-primary)]">{activeItems.length} selected</span>
          </div>
          <div class="grid grid-cols-[84px_1fr] items-center">
            <span class="text-[var(--text-secondary)]">Total size</span>
            <span class="text-[var(--text-primary)] font-mono tabular-nums">{totalSize > 0 ? formatBytes(totalSize) : '—'}</span>
          </div>
        </div>
      {:else}
        <div class="flex flex-col gap-2 text-[12px]">
          <div class="grid grid-cols-[84px_1fr] items-start">
            <span class="text-[var(--text-secondary)]">Type</span>
            <span class="text-[var(--text-primary)]">{activeItem.isDir ? 'Folder' : 'File'}</span>
          </div>
          <div class="grid grid-cols-[84px_1fr] items-center">
            <span class="text-[var(--text-secondary)]">Size</span>
            <span class="text-[var(--text-primary)] font-mono tabular-nums">{itemSize(activeItem)}</span>
          </div>
          <div class="grid grid-cols-[84px_1fr] items-start">
            <span class="text-[var(--text-secondary)]">Original path</span>
            <span class="text-[var(--text-primary)] break-all" title={activeItem.originalPath ? `/${activeItem.originalPath}` : ''}>{activeItem.originalPath ? `/${activeItem.originalPath}` : '—'}</span>
          </div>
          <div class="grid grid-cols-[84px_1fr] items-center">
            <span class="text-[var(--text-secondary)]">Deleted</span>
            <span class="text-[var(--text-primary)] tabular-nums">{formatDate(activeItem.deletedAt)}</span>
          </div>
        </div>
      {/if}

      <div class="pt-1">
        <button
          type="button"
          disabled={busy}
          onclick={() => onPermanentDelete?.(activeItems)}
          class="w-full h-8 flex items-center justify-center gap-1.5 px-3 rounded-[6px] border border-[var(--danger)]/40 text-[var(--danger)] hover:bg-[var(--danger)]/10 text-[12.5px] font-medium disabled:opacity-50 cursor-pointer"
        >
          <Trash2 size={14} strokeWidth={1.5} />
          <span>Permanent delete{activeItems.length > 1 ? ` (${activeItems.length})` : ''}</span>
        </button>
      </div>
    {:else}
      <div class="flex flex-col gap-3">
        <div class="flex flex-col gap-1.5">
          <span class="text-[11px] font-semibold text-[var(--text-secondary)] uppercase tracking-wide">Trash summary</span>
          <p class="text-[12.5px] text-[var(--text-secondary)]">Select an entry to view details or restore it.</p>
        </div>
        <div class="flex flex-col gap-2 text-[12px]">
          <div class="grid grid-cols-[84px_1fr] items-center">
            <span class="text-[var(--text-secondary)]">Entries</span>
            <span class="text-[var(--text-primary)] tabular-nums">{itemsCount}</span>
          </div>
          <div class="grid grid-cols-[84px_1fr] items-center">
            <span class="text-[var(--text-secondary)]">Files</span>
            <span class="text-[var(--text-primary)] tabular-nums">{totalFiles}</span>
          </div>
          <div class="grid grid-cols-[84px_1fr] items-center">
            <span class="text-[var(--text-secondary)]">Folders</span>
            <span class="text-[var(--text-primary)] tabular-nums">{totalFolders}</span>
          </div>
          <div class="grid grid-cols-[84px_1fr] items-center">
            <span class="text-[var(--text-secondary)]">Total size</span>
            <span class="text-[var(--text-primary)] font-mono tabular-nums">{trashTotalSize > 0 ? formatBytes(trashTotalSize) : '—'}</span>
          </div>
        </div>
      </div>
    {/if}

    <div class="border-t border-[var(--border-subtle)] pt-4 flex flex-col gap-2">
      <button
        type="button"
        disabled={busy || itemsCount === 0}
        onclick={onEmptyTrash}
        class="w-full h-8 flex items-center justify-center gap-1.5 px-3 rounded-[6px] border border-[var(--danger)]/40 text-[var(--danger)] hover:bg-[var(--danger)]/10 text-[12.5px] font-medium disabled:opacity-50 cursor-pointer"
      >
        <Trash2 size={14} strokeWidth={1.5} />
        <span>Empty trash</span>
      </button>
      {#if checkedItems.length > 0}
        <button type="button" onclick={onClearChecks} class="w-full h-8 px-3 rounded-md border border-[var(--border-color)] bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[12px] font-medium text-[var(--text-primary)] cursor-pointer">Clear selection</button>
      {/if}
    </div>
  </div>
</aside>
