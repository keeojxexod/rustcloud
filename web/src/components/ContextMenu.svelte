<script>
  import { CheckSquare, Square, Star, FolderOpen, Download, Pencil, FolderInput, Share2, Info, Trash2, RotateCcw } from 'lucide-svelte';

  let {
    x = 0,
    y = 0,
    item = null,
    isChecked = false,
    fileUrl,
    onToggleSelect,
    onToggleFav,
    onOpen,
    onRename,
    onMove,
    onShare,
    onDetails,
    onDelete,
    onRestore,
    onPermanentDelete,
    trash = false,
    onClose,
  } = $props();
</script>

{#if item}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    onclick={onClose}
    oncontextmenu={(e) => { e.preventDefault(); onClose(); }}
    class="fixed inset-0 z-50"
  >
    <div
      onclick={(e) => e.stopPropagation()}
      style="left: {Math.max(8, Math.min(x, window.innerWidth - 208))}px; top: {Math.max(8, Math.min(y, window.innerHeight - 360))}px;"
      class="fixed w-48 max-h-[calc(100vh-16px)] overflow-y-auto bg-[var(--bg-surface)] border border-[var(--border-color)] rounded-lg shadow-xl p-1 flex flex-col gap-0.5 text-[12.5px] text-[var(--text-primary)] select-none"
    >
      <button
        onclick={() => { onToggleSelect?.(item); onClose(); }}
        class="rc-menu-item flex items-center gap-2.5 px-2.5 py-1.5 rounded-md hover:bg-[var(--bg-active)] text-left cursor-pointer"
      >
        {#if isChecked}
          <CheckSquare size={14} class="text-[var(--accent)]" />
          <span>Deselect</span>
        {:else}
          <Square size={14} class="text-[var(--text-secondary)]" />
          <span>Select</span>
        {/if}
      </button>
      <div class="border-t border-[var(--border-subtle)] my-0.5"></div>
      {#if trash}
        <button
          onclick={() => { onRestore?.([item]); onClose(); }}
          disabled={!item.originalPath}
          title={!item.originalPath ? 'The server did not provide a safe original path' : 'Restore to the original location'}
          class="rc-menu-item flex items-center gap-2.5 px-2.5 py-1.5 rounded-md hover:bg-[var(--bg-active)] text-left cursor-pointer disabled:opacity-50"
        >
          <RotateCcw size={14} class="text-[var(--text-secondary)]" />
          <span>Restore</span>
        </button>
        <button
          onclick={() => { onPermanentDelete?.([item]); onClose(); }}
          class="rc-menu-item flex items-center gap-2.5 px-2.5 py-1.5 rounded-md hover:bg-[var(--danger)]/10 text-[var(--danger)] text-left cursor-pointer"
        >
          <Trash2 size={14} />
          <span>Permanent delete</span>
        </button>
      {:else}
      <button
        onclick={() => { onToggleFav(item); onClose(); }}
        class="rc-menu-item flex items-center gap-2.5 px-2.5 py-1.5 rounded-md hover:bg-[var(--bg-active)] text-left cursor-pointer"
      >
        <Star size={14} class="text-[var(--text-secondary)]" fill={item.favorite ? '#f59e0b' : 'none'} color={item.favorite ? '#f59e0b' : 'currentColor'} />
        <span>{item.favorite ? 'Remove favorite' : 'Add to favorites'}</span>
      </button>
      <button
        onclick={() => { onOpen(item); onClose(); }}
        class="rc-menu-item flex items-center gap-2.5 px-2.5 py-1.5 rounded-md hover:bg-[var(--bg-active)] text-left cursor-pointer"
      >
        <FolderOpen size={14} class="text-[var(--text-secondary)]" />
        <span>Open</span>
      </button>
      {#if !item.isDir}
        <a
          href={fileUrl(item)}
          download={item.name}
          onclick={onClose}
          class="rc-menu-item flex items-center gap-2.5 px-2.5 py-1.5 rounded-md hover:bg-[var(--bg-active)] text-left"
        >
          <Download size={14} class="text-[var(--text-secondary)]" />
          <span>Download</span>
        </a>
      {/if}
      <div class="border-t border-[var(--border-subtle)] my-0.5"></div>
      <button
        onclick={() => { onRename(item); onClose(); }}
        class="rc-menu-item flex items-center gap-2.5 px-2.5 py-1.5 rounded-md hover:bg-[var(--bg-active)] text-left cursor-pointer"
      >
        <Pencil size={14} class="text-[var(--text-secondary)]" />
        <span>Rename</span>
      </button>
      <button
        onclick={() => { onMove(item); onClose(); }}
        class="rc-menu-item flex items-center gap-2.5 px-2.5 py-1.5 rounded-md hover:bg-[var(--bg-active)] text-left cursor-pointer"
      >
        <FolderInput size={14} class="text-[var(--text-secondary)]" />
        <span>Move</span>
      </button>
      <button
        onclick={() => { onShare(item); onClose(); }}
        class="rc-menu-item flex items-center gap-2.5 px-2.5 py-1.5 rounded-md hover:bg-[var(--bg-active)] text-left cursor-pointer"
      >
        <Share2 size={14} class="text-[var(--text-secondary)]" />
        <span>Share</span>
      </button>
      <button
        onclick={() => { onDetails?.(item); onClose(); }}
        class="rc-menu-item flex items-center gap-2.5 px-2.5 py-1.5 rounded-md hover:bg-[var(--bg-active)] text-left cursor-pointer"
      >
        <Info size={14} class="text-[var(--text-secondary)]" />
        <span>Details</span>
      </button>
      <div class="border-t border-[var(--border-subtle)] my-0.5"></div>
      <button
        onclick={() => { onDelete(item); onClose(); }}
        class="rc-menu-item flex items-center gap-2.5 px-2.5 py-1.5 rounded-md hover:bg-[var(--danger)]/10 text-[var(--danger)] text-left cursor-pointer"
      >
        <Trash2 size={14} />
        <span>Delete</span>
      </button>
      {/if}
    </div>
  </div>
{/if}
