<script>
  import { X, Download, ClipboardList, Share2, MoreVertical, RotateCcw } from 'lucide-svelte';

  let {
    count = 0,
    section = 'files',
    busy = false,
    activeSingle = null,
    publicShare = false,
    canEdit = true,
    editDisabled = false,
    inline = false,
    onClear,
    onRestore,
    onDownload,
    onCut,
    onShare,
    onOpenMenu,
  } = $props();
</script>

{#if count > 0}
  {#if inline}
    <div
      class="flex items-center gap-1.5 min-w-0 bg-[var(--bg-surface)] order-2 shrink-0"
      data-testid="selection-panel"
    >
      <div
        class="h-[26px] box-border inline-flex items-center gap-1 pl-2 pr-2.5 rounded-full bg-[var(--accent-soft)] text-[var(--accent)] shrink-0"
        data-testid="selection-count-pill"
      >
        <button
          type="button"
          onclick={onClear}
          title="Clear selection"
          aria-label="Clear selection"
          class="rc-sel-clear-btn h-[20px] w-[20px] flex items-center justify-center rounded-full cursor-pointer shrink-0"
        >
          <X size={12} strokeWidth={2.25} />
        </button>
        <span class="text-[12px] leading-none whitespace-nowrap">
          <strong class="font-semibold">{count}</strong> selected
        </span>
      </div>
      {#if section === 'trash'}
        <button
          type="button"
          onclick={onRestore}
          disabled={busy}
          title="Restore"
          class="rc-ctrl-hover h-[26px] justify-center inline-flex items-center gap-1.5 px-2.5 rounded-md border border-[var(--border-color)] bg-transparent text-[12px] font-medium text-[var(--text-primary)] active:scale-[0.97] transition-all cursor-pointer disabled:opacity-50"
        >
          <RotateCcw size={13} strokeWidth={1.75} />
          <span class="hidden md:inline">Restore</span>
        </button>
        <div class="relative sel-menu-wrap">
          <button
            type="button"
            onclick={onOpenMenu}
            title="More actions"
            class="rc-ctrl-hover h-[26px] w-[26px] justify-center inline-flex items-center rounded-md border border-[var(--border-color)] bg-transparent text-[var(--text-secondary)] hover:text-[var(--text-primary)] active:scale-[0.97] transition-all cursor-pointer"
          >
            <MoreVertical size={13} strokeWidth={2} />
          </button>
        </div>
      {:else}
        <button
          type="button"
          onclick={onDownload}
          title="Download"
          class="rc-ctrl-hover h-[26px] justify-center inline-flex items-center gap-1.5 px-2.5 rounded-md border border-[var(--border-color)] bg-transparent text-[12px] font-medium text-[var(--text-primary)] active:scale-[0.97] transition-all cursor-pointer"
        >
          <Download size={13} strokeWidth={1.75} />
          <span class="hidden md:inline">Download</span>
        </button>
        {#if canEdit}
          <button
            type="button"
            disabled={editDisabled}
            onclick={onCut}
            title={editDisabled ? 'Read-only shared folder' : 'Add to buffer'}
            class="h-[26px] justify-center inline-flex items-center gap-1.5 px-2.5 rounded-md border border-[var(--border-color)] bg-transparent text-[12px] font-medium text-[var(--text-primary)] transition-all {editDisabled ? 'opacity-45 cursor-not-allowed' : 'rc-ctrl-hover active:scale-[0.97] cursor-pointer'}"
          >
            <ClipboardList size={13} strokeWidth={1.75} />
            <span class="hidden lg:inline">Add to buffer</span>
          </button>
        {/if}
        {#if activeSingle && !publicShare}
          <button
            type="button"
            onclick={onShare}
            title="Share"
            class="rc-ctrl-hover h-[26px] justify-center inline-flex items-center gap-1.5 px-2.5 rounded-md border border-[var(--border-color)] bg-transparent text-[12px] font-medium text-[var(--text-primary)] active:scale-[0.97] transition-all cursor-pointer"
          >
            <Share2 size={13} strokeWidth={1.75} />
            <span class="hidden lg:inline">Share</span>
          </button>
        {/if}
        {#if canEdit}
          <div class="relative sel-menu-wrap">
            <button
              type="button"
              onclick={onOpenMenu}
              title="More actions"
              class="rc-ctrl-hover h-[26px] w-[26px] justify-center inline-flex items-center rounded-md border border-[var(--border-color)] bg-transparent text-[var(--text-secondary)] hover:text-[var(--text-primary)] active:scale-[0.97] transition-all cursor-pointer"
            >
              <MoreVertical size={13} strokeWidth={2} />
            </button>
          </div>
        {/if}
      {/if}
    </div>
  {:else}
  <div class="pointer-events-none absolute bottom-5 left-1/2 -translate-x-1/2 z-40 px-3">
    <div
      class="rc-sel-bar pointer-events-auto flex items-center gap-4 py-1.5 px-4 whitespace-nowrap"
      style="background: var(--accent); color: var(--accent-on-solid); border-radius: 9999px; border: none; box-shadow: 0 10px 28px -4px color-mix(in srgb, var(--accent) 45%, transparent), 0 4px 10px rgba(0, 0, 0, 0.14);"
      data-testid="selection-panel"
    >
      <div class="flex items-center gap-2 shrink-0">
        <button
          type="button"
          onclick={onClear}
          title="Clear selection"
          class="h-[28px] w-[28px] flex items-center justify-center rounded-[6px] text-white/90 hover:bg-white/20 hover:text-white active:scale-[0.97] transition-all cursor-pointer shrink-0"
        >
          <X size={15} strokeWidth={2} />
        </button>
        <span class="text-white text-[12.5px] shrink-0 whitespace-nowrap">
          <strong class="font-semibold">{count}</strong> selected
        </span>
      </div>
      <div class="flex items-center gap-1 shrink-0">
        {#if section === 'trash'}
          <button
            type="button"
            onclick={onRestore}
            disabled={busy}
            class="h-[28px] justify-center inline-flex items-center gap-1.5 px-3 rounded-[6px] text-[12.5px] font-medium bg-white text-[var(--accent)] hover:bg-white/90 active:scale-[0.97] transition-all cursor-pointer disabled:opacity-50"
          >
            <RotateCcw size={14} strokeWidth={1.75} />
            <span class="hidden sm:inline">Restore</span>
          </button>
          <div class="relative sel-menu-wrap">
            <button
              type="button"
              onclick={onOpenMenu}
              title="More actions"
              class="h-[28px] w-[28px] justify-center inline-flex items-center rounded-[6px] text-white/90 hover:bg-white/20 hover:text-white active:scale-[0.97] transition-all cursor-pointer"
            >
              <MoreVertical size={15} strokeWidth={2} />
            </button>
          </div>
        {:else}
          <button
            type="button"
            onclick={onDownload}
            class="h-[28px] justify-center inline-flex items-center gap-1.5 px-3 rounded-[6px] text-[12.5px] font-medium bg-white text-[var(--accent)] hover:bg-white/90 active:scale-[0.97] transition-all cursor-pointer shadow-sm"
          >
            <Download size={14} strokeWidth={1.75} />
            <span class="hidden sm:inline">Download</span>
          </button>
          {#if canEdit}
            <button
              type="button"
              disabled={editDisabled}
              onclick={onCut}
              title={editDisabled ? 'Read-only shared folder' : 'Add to buffer'}
              class="h-[28px] justify-center inline-flex items-center gap-1.5 px-2.5 rounded-[6px] text-[12.5px] font-medium text-white transition-all {editDisabled ? 'opacity-45 cursor-not-allowed' : 'hover:bg-white/20 active:scale-[0.97] cursor-pointer'}"
            >
              <ClipboardList size={14} strokeWidth={1.75} />
              <span class="hidden sm:inline">Add to buffer</span>
            </button>
          {/if}
          {#if activeSingle && !publicShare}
            <button
              type="button"
              onclick={onShare}
              class="h-[28px] justify-center inline-flex items-center gap-1.5 px-3 rounded-[6px] text-[12.5px] font-medium text-white hover:bg-white/20 active:scale-[0.97] transition-all cursor-pointer"
            >
              <Share2 size={14} strokeWidth={1.75} />
              <span class="hidden sm:inline">Share</span>
            </button>
          {/if}
          {#if canEdit}
            <div class="relative sel-menu-wrap">
              <button
                type="button"
                onclick={onOpenMenu}
                title="More actions"
                class="h-[28px] w-[28px] justify-center inline-flex items-center rounded-[6px] text-white/90 hover:bg-white/20 hover:text-white active:scale-[0.97] transition-all cursor-pointer"
              >
                <MoreVertical size={15} strokeWidth={2} />
              </button>
            </div>
          {/if}
        {/if}
      </div>
    </div>
  </div>
  {/if}
{/if}

<style>
  button.rc-sel-clear-btn {
    transition: background-color 120ms ease, color 120ms ease, scale 100ms ease;
  }
  button.rc-sel-clear-btn:hover {
    background-color: var(--accent);
    color: var(--accent-on-solid);
  }
  button.rc-sel-clear-btn:not(:disabled):active {
    scale: 0.9;
  }
</style>
