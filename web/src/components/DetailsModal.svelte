<script>
  import { X, Tag, Share2, Activity, Copy, Check, Trash2, Plus } from 'lucide-svelte';
  import FileTypeIcon from './FileTypeIcon.svelte';
  import { formatBytes, formatDate } from '../lib/api.js';

  let {
    open = false,
    item = null,
    tags = [],
    allTags = [],
    shares = [],
    activity = [],
    copiedId = null,
    isImage = null,
    onAddTag,
    onRemoveTag,
    onCopyLink,
    onDeleteShare,
    onOpenShare,
    onClose,
  } = $props();

  let newTag = $state('');
  let dialogEl = $state(null);

  $effect(() => {
    if (open && item) setTimeout(() => dialogEl?.focus(), 0);
  });

  let tagSuggestions = $derived(
    allTags
      .filter((t) => !tags.includes(t) && (!newTag.trim() || t.toLowerCase().includes(newTag.trim().toLowerCase())))
      .slice(0, 8)
  );
  function submitTag(e) {
    e?.preventDefault();
    const t = newTag.trim();
    if (!t || !item) return;
    onAddTag?.(item, t);
    newTag = '';
  }
</script>

{#if open && item}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    onclick={onClose}
    class="rc-modal-overlay fixed inset-0 z-[80] flex items-center justify-center p-4"
  >
    <div
      bind:this={dialogEl}
      onclick={(e) => e.stopPropagation()}
      onkeydown={(e) => {
        if (e.key === 'Escape') { e.stopPropagation(); onClose?.(); }
        else e.stopPropagation();
      }}
      role="dialog"
      tabindex="-1"
      aria-modal="true"
      aria-label="Details"
      class="rc-modal-panel w-full max-w-[460px] bg-[var(--bg-surface)] border border-[var(--border-color)] shadow-2xl overflow-hidden flex flex-col max-h-[80vh] select-none"
    >
      <div class="rc-modal-header">
        <FileTypeIcon {item} size={18} {isImage} />
        <div class="flex-1 min-w-0">
          <div class="text-[14px] font-semibold text-[var(--text-primary)] truncate">{item.name}</div>
          <div class="text-[11.5px] text-[var(--text-secondary)] tabular-nums">
            {#if item.isDir}Folder{:else}<span class="font-mono">{formatBytes(item.size)}</span>{/if} · {formatDate(item.lastModified)}
          </div>
        </div>
        <button onclick={onClose} title="Close" class="p-1.5 rounded-md text-[var(--text-secondary)] hover:bg-[var(--bg-active)] cursor-pointer">
          <X size={16} />
        </button>
      </div>

      <div class="p-5 flex flex-col gap-5 overflow-y-auto text-[12.5px]">
        <!-- Tags -->
        <div class="flex flex-col gap-2">
          <span class="inline-flex items-center gap-1.5 text-[11px] font-semibold text-[var(--text-tertiary)] uppercase tracking-wide">
            <Tag size={12} /> Tags
          </span>
          <div class="flex flex-wrap items-center gap-1.5">
            {#each tags as t}
              <span class="inline-flex items-center gap-1 bg-[var(--bg-subtle)] border border-[var(--border-subtle)] rounded-full px-2.5 py-0.5 text-[11.5px] text-[var(--text-primary)]">
                {t}
                <button onclick={() => onRemoveTag?.(item, t)} class="text-[var(--text-tertiary)] hover:text-[var(--text-primary)] cursor-pointer leading-none">×</button>
              </span>
            {/each}
          </div>
          <form onsubmit={submitTag} class="flex flex-col gap-1.5">
            <div class="flex items-center gap-2">
              <input
                type="text"
                placeholder="Add tag..."
                bind:value={newTag}
                class="flex-1 h-8 px-2.5 rounded-lg border border-[var(--border-color)] bg-[var(--bg-subtle)] text-[12px] text-[var(--text-primary)] select-text"
              />
              <button type="submit" disabled={!newTag.trim()} class="h-8 px-2.5 rounded-lg border border-[var(--border-color)] bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[12px] font-medium inline-flex items-center gap-1 cursor-pointer disabled:opacity-50">
                <Plus size={12} /> Add
              </button>
            </div>
            {#if tagSuggestions.length > 0}
              <div class="flex flex-wrap gap-1">
                {#each tagSuggestions as sug}
                  <button
                    type="button"
                    onclick={() => { onAddTag?.(item, sug); newTag = ''; }}
                    class="px-2 py-0.5 rounded-full bg-[var(--accent-soft)] text-[var(--accent)] text-[11px] font-medium hover:opacity-85 cursor-pointer"
                  >#{sug}</button>
                {/each}
              </div>
            {/if}
          </form>
        </div>

        <!-- Shares -->
        <div class="flex flex-col gap-2 pt-3 border-t border-[var(--border-subtle)]">
          <div class="flex items-center justify-between">
            <span class="inline-flex items-center gap-1.5 text-[11px] font-semibold text-[var(--text-tertiary)] uppercase tracking-wide">
              <Share2 size={12} /> Shares
            </span>
            <button onclick={() => { onClose?.(); onOpenShare?.(item); }} class="text-[11.5px] font-medium text-[var(--accent)] hover:underline cursor-pointer">
              Manage sharing
            </button>
          </div>
          {#if shares.length === 0}
            <div class="text-[12px] text-[var(--text-tertiary)]">Not shared yet.</div>
          {:else}
            {#each shares as s (s.id)}
              <div class="flex items-center justify-between gap-2 px-2.5 py-2 rounded-lg bg-[var(--bg-subtle)] text-[12px]">
                <div class="min-w-0 flex-1 truncate">
                  {#if s.token}
                    <a href={s.url || `/s/${s.token}`} target="_blank" rel="noreferrer" class="text-[var(--accent)] hover:underline">/s/{s.token}</a>
                  {:else}
                    <span class="text-[var(--text-primary)]">{s.share_with || 'User'}</span>
                  {/if}
                </div>
                <div class="flex items-center gap-1 shrink-0">
                  {#if s.token}
                    <button onclick={() => onCopyLink?.(s)} class="p-1 rounded hover:bg-[var(--bg-active)] text-[var(--text-secondary)] cursor-pointer">
                      {#if copiedId === s.id}<Check size={13} class="text-emerald-600" />{:else}<Copy size={13} />{/if}
                    </button>
                  {/if}
                  <button onclick={() => onDeleteShare?.(s.id)} class="p-1 rounded hover:bg-[var(--bg-active)] text-[var(--text-secondary)] hover:text-[var(--danger)] cursor-pointer">
                    <Trash2 size={13} />
                  </button>
                </div>
              </div>
            {/each}
          {/if}
        </div>

        <!-- Activity -->
        <div class="flex flex-col gap-2 pt-3 border-t border-[var(--border-subtle)]">
          <span class="inline-flex items-center gap-1.5 text-[11px] font-semibold text-[var(--text-tertiary)] uppercase tracking-wide">
            <Activity size={12} /> Activity
          </span>
          {#if activity.length === 0}
            <div class="text-[12px] text-[var(--text-tertiary)]">No activity recorded.</div>
          {:else}
            {#each activity.slice(0, 8) as act}
              <div class="flex items-center justify-between gap-3 text-[12px]">
                <span class="text-[var(--text-primary)] truncate">{act.subject || act.message || 'Event'}</span>
                <span class="text-[11px] text-[var(--text-tertiary)] tabular-nums shrink-0">{formatDate(act.datetime)}</span>
              </div>
            {/each}
          {/if}
        </div>
      </div>
    </div>
  </div>
{/if}
