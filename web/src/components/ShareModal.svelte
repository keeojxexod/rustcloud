<script>
  import { Link2, Users, Eye, Pencil, Copy, Check, Trash2, ChevronDown, ChevronRight, X } from 'lucide-svelte';
  import FileTypeIcon from './FileTypeIcon.svelte';

  let {
    open = false,
    item = null,
    itemsCount = 1,
    shares = [],
    loading = false,
    copiedId = null,
    isImage = null,
    onCreateLink,
    onShareUser,
    onSearchSharees,
    onCopyLink,
    onDeleteShare,
    onClose,
  } = $props();

  let mode = $state('link'); // 'link' | 'people'
  let linkPerm = $state('edit'); // 'view' | 'edit'
  let userPerm = $state('edit'); // 'view' | 'edit'
  let username = $state('');
  let shareeSuggestions = $state([]);
  let shareeTimer;
  let dialogEl = $state(null);

  $effect(() => {
    if (open && item) setTimeout(() => dialogEl?.focus(), 0);
  });

  async function onUsernameInput() {
    clearTimeout(shareeTimer);
    if (!onSearchSharees) return;
    shareeTimer = setTimeout(async () => {
      shareeSuggestions = await onSearchSharees(username.trim());
    }, 150);
  }
  let showLinkSettings = $state(false);
  let password = $state('');
  let expireDate = $state('');
  let note = $state('');
  let hideDownload = $state(false);

  const permCode = { view: 1, edit: 31 };

  let linkShares = $derived(shares.filter((s) => !!s.token));
  let peopleShares = $derived(shares.filter((s) => !s.token));

  function submitLink() {
    onCreateLink?.({
      permissions: permCode[linkPerm] ?? 31,
      password: password.trim() || undefined,
      expireDate: expireDate || undefined,
      note: note.trim() || undefined,
      hideDownload,
    });
  }

  function submitUser(e) {
    e?.preventDefault();
    const u = username.trim();
    if (!u) return;
    onShareUser?.({
      shareWith: u,
      permissions: permCode[userPerm] ?? 31,
    });
    username = '';
  }

  function permLabel(p) {
    const num = Number(p);
    if (num === 4) return 'Upload only';
    if (num & 2 || num & 4 || num & 8 || num & 16 || num === 31) return 'Can edit';
    return 'View only';
  }
</script>

{#if open && item}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    onclick={onClose}
    class="rc-modal-overlay fixed inset-0 z-[80] flex items-center justify-center p-3 sm:p-4"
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
      aria-label="Share"
      class="rc-modal-panel w-full max-w-[440px] max-h-[90vh] bg-[var(--bg-surface)] border border-[var(--border-color)] shadow-2xl overflow-hidden flex flex-col select-none"
    >
      <!-- Header -->
      <div class="rc-modal-header">
        <FileTypeIcon {item} size={18} {isImage} />
        <div class="flex-1 min-w-0">
          <div class="text-[14px] font-semibold text-[var(--text-primary)] truncate">
            {itemsCount > 1 ? `Share ${itemsCount} items` : `Share "${item.name}"`}
          </div>
        </div>
        <button
          onclick={onClose}
          title="Close"
          class="p-1.5 rounded-md text-[var(--text-secondary)] hover:bg-[var(--bg-active)] hover:text-[var(--text-primary)] cursor-pointer"
        >
          <X size={16} />
        </button>
      </div>

      <!-- Clear mode switch: Public link vs People -->
      <div class="px-5 pt-4">
        <div class="grid grid-cols-2 rounded-lg border border-[var(--border-color)] bg-[var(--bg-subtle)] p-0.5 text-[12.5px] font-medium">
          <button
            onclick={() => (mode = 'link')}
            class="inline-flex items-center justify-center gap-1.5 py-1.5 rounded-md cursor-pointer {mode === 'link'
              ? 'bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-xs'
              : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)]'}"
          >
            <Link2 size={13} />
            <span>Public link</span>
          </button>
          <button
            onclick={() => (mode = 'people')}
            class="inline-flex items-center justify-center gap-1.5 py-1.5 rounded-md cursor-pointer {mode === 'people'
              ? 'bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-xs'
              : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)]'}"
          >
            <Users size={13} />
            <span>People</span>
          </button>
        </div>
      </div>

      <div class="p-4 sm:p-5 flex flex-col gap-3.5 flex-1 min-h-0 overflow-y-auto">
        {#if mode === 'link'}
          <!-- Radio cards for Public link access -->
          <div class="flex flex-col gap-2">
            <button
              onclick={() => (linkPerm = 'edit')}
              class="w-full p-3 rounded-xl border text-left flex items-center gap-3 cursor-pointer transition-colors {linkPerm === 'edit'
                ? 'border-[var(--accent)]/60 bg-[var(--accent-soft)]'
                : 'border-[var(--border-color)] bg-[var(--bg-subtle)]/50 hover:bg-[var(--bg-hover)]'}"
            >
              <Pencil size={16} class={linkPerm === 'edit' ? 'text-[var(--accent)] shrink-0' : 'text-[var(--text-secondary)] shrink-0'} />
              <div class="flex-1 min-w-0">
                <div class="text-[13px] font-medium text-[var(--text-primary)]">Can edit</div>
                <div class="text-[11.5px] text-[var(--text-secondary)]">Anyone with the link can edit and upload</div>
              </div>
              <div class="w-4 h-4 rounded-full border-2 flex items-center justify-center shrink-0 {linkPerm === 'edit' ? 'border-[var(--accent)]' : 'border-[var(--text-tertiary)]/50'}">
                {#if linkPerm === 'edit'}<div class="w-2 h-2 rounded-full bg-[var(--accent)]"></div>{/if}
              </div>
            </button>

            <button
              onclick={() => (linkPerm = 'view')}
              class="w-full p-3 rounded-xl border text-left flex items-center gap-3 cursor-pointer transition-colors {linkPerm === 'view'
                ? 'border-[var(--accent)]/60 bg-[var(--accent-soft)]'
                : 'border-[var(--border-color)] bg-[var(--bg-subtle)]/50 hover:bg-[var(--bg-hover)]'}"
            >
              <Eye size={16} class={linkPerm === 'view' ? 'text-[var(--accent)] shrink-0' : 'text-[var(--text-secondary)] shrink-0'} />
              <div class="flex-1 min-w-0">
                <div class="text-[13px] font-medium text-[var(--text-primary)]">View only</div>
                <div class="text-[11.5px] text-[var(--text-secondary)]">Anyone with the link can view and download</div>
              </div>
              <div class="w-4 h-4 rounded-full border-2 flex items-center justify-center shrink-0 {linkPerm === 'view' ? 'border-[var(--accent)]' : 'border-[var(--text-tertiary)]/50'}">
                {#if linkPerm === 'view'}<div class="w-2 h-2 rounded-full bg-[var(--accent)]"></div>{/if}
              </div>
            </button>
          </div>

          <!-- Link-only advanced settings -->
          <div class="border border-[var(--border-subtle)] rounded-xl px-3 py-2">
            <button
              onclick={() => (showLinkSettings = !showLinkSettings)}
              class="w-full flex items-center justify-between text-[12px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer"
            >
              <span>Link settings (password, expiry, download)</span>
              {#if showLinkSettings}<ChevronDown size={13} />{:else}<ChevronRight size={13} />{/if}
            </button>
            {#if showLinkSettings}
              <div class="mt-2.5 pt-2.5 border-t border-[var(--border-subtle)] flex flex-col gap-2.5 text-[12px]">
                <label class="flex items-center justify-between gap-3 cursor-pointer">
                  <span class="text-[var(--text-secondary)]">Hide download button</span>
                  <input type="checkbox" bind:checked={hideDownload} class="accent-[var(--accent)] w-3.5 h-3.5 cursor-pointer" />
                </label>
                <input
                  type="password"
                  placeholder="Password (optional)"
                  bind:value={password}
                  class="h-8 px-2.5 rounded-lg border border-[var(--border-color)] bg-[var(--bg-subtle)] text-[12px] text-[var(--text-primary)] select-text"
                />
                <input
                  type="date"
                  bind:value={expireDate}
                  class="h-8 px-2.5 rounded-lg border border-[var(--border-color)] bg-[var(--bg-subtle)] text-[12px] text-[var(--text-primary)] select-text"
                />
                <input
                  type="text"
                  placeholder="Note for recipient (optional)"
                  bind:value={note}
                  class="h-8 px-2.5 rounded-lg border border-[var(--border-color)] bg-[var(--bg-subtle)] text-[12px] text-[var(--text-primary)] select-text"
                />
              </div>
            {/if}
          </div>

          <button
            onclick={submitLink}
            disabled={loading}
            class="w-full h-9 rounded-lg bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-[var(--accent-on-solid)] text-[13px] font-medium inline-flex items-center justify-center gap-2 cursor-pointer disabled:opacity-60"
          >
            <Link2 size={15} />
            <span>Create public link</span>
          </button>

          {#if linkShares.length > 0}
            <div class="flex flex-col gap-1.5 pt-1 border-t border-[var(--border-subtle)]">
              <span class="text-[11px] font-semibold text-[var(--text-tertiary)] uppercase tracking-wide">Active links</span>
              {#each linkShares as s (s.id)}
                <div class="flex items-center justify-between gap-2 px-2.5 py-2 rounded-lg bg-[var(--bg-subtle)] border border-[var(--border-subtle)] text-[12px]">
                  <div class="min-w-0 flex-1 flex flex-col">
                    <a href={s.url || `/s/${s.token}`} target="_blank" rel="noreferrer" class="text-[var(--accent)] hover:underline truncate font-medium">
                      /s/{s.token}
                    </a>
                    <span class="text-[10.5px] text-[var(--text-tertiary)]">{permLabel(s.permissions)}</span>
                  </div>
                  <div class="flex items-center gap-1 shrink-0">
                    <button
                      onclick={() => onCopyLink?.(s)}
                      title="Copy link"
                      class="p-1.5 rounded-md hover:bg-[var(--bg-active)] text-[var(--text-secondary)] cursor-pointer"
                    >
                      {#if copiedId === s.id}<Check size={13} class="text-emerald-600" />{:else}<Copy size={13} />{/if}
                    </button>
                    <button
                      onclick={() => onDeleteShare?.(s.id)}
                      title="Delete link"
                      class="p-1.5 rounded-md hover:bg-[var(--bg-active)] text-[var(--text-secondary)] hover:text-[var(--danger)] cursor-pointer"
                    >
                      <Trash2 size={13} />
                    </button>
                  </div>
                </div>
              {/each}
            </div>
          {/if}
        {:else}
          <!-- People tab -->
          <div class="flex flex-col gap-2">
            <button
              onclick={() => (userPerm = 'edit')}
              class="w-full p-3 rounded-xl border text-left flex items-center gap-3 cursor-pointer transition-colors {userPerm === 'edit'
                ? 'border-[var(--accent)]/60 bg-[var(--accent-soft)]'
                : 'border-[var(--border-color)] bg-[var(--bg-subtle)]/50 hover:bg-[var(--bg-hover)]'}"
            >
              <Pencil size={16} class={userPerm === 'edit' ? 'text-[var(--accent)] shrink-0' : 'text-[var(--text-secondary)] shrink-0'} />
              <div class="flex-1 min-w-0">
                <div class="text-[13px] font-medium text-[var(--text-primary)]">Can edit</div>
                <div class="text-[11.5px] text-[var(--text-secondary)]">User can edit, upload, and delete</div>
              </div>
              <div class="w-4 h-4 rounded-full border-2 flex items-center justify-center shrink-0 {userPerm === 'edit' ? 'border-[var(--accent)]' : 'border-[var(--text-tertiary)]/50'}">
                {#if userPerm === 'edit'}<div class="w-2 h-2 rounded-full bg-[var(--accent)]"></div>{/if}
              </div>
            </button>

            <button
              onclick={() => (userPerm = 'view')}
              class="w-full p-3 rounded-xl border text-left flex items-center gap-3 cursor-pointer transition-colors {userPerm === 'view'
                ? 'border-[var(--accent)]/60 bg-[var(--accent-soft)]'
                : 'border-[var(--border-color)] bg-[var(--bg-subtle)]/50 hover:bg-[var(--bg-hover)]'}"
            >
              <Eye size={16} class={userPerm === 'view' ? 'text-[var(--accent)] shrink-0' : 'text-[var(--text-secondary)] shrink-0'} />
              <div class="flex-1 min-w-0">
                <div class="text-[13px] font-medium text-[var(--text-primary)]">View only</div>
                <div class="text-[11.5px] text-[var(--text-secondary)]">User can only view and download</div>
              </div>
              <div class="w-4 h-4 rounded-full border-2 flex items-center justify-center shrink-0 {userPerm === 'view' ? 'border-[var(--accent)]' : 'border-[var(--text-tertiary)]/50'}">
                {#if userPerm === 'view'}<div class="w-2 h-2 rounded-full bg-[var(--accent)]"></div>{/if}
              </div>
            </button>
          </div>

          <form onsubmit={submitUser} class="flex flex-col gap-2.5">
            <div class="relative">
              <input
                type="text"
                placeholder="Search user..."
                bind:value={username}
                oninput={onUsernameInput}
                onfocus={onUsernameInput}
                class="w-full h-9 px-3 rounded-lg border border-[var(--border-color)] bg-[var(--bg-subtle)] text-[12.5px] text-[var(--text-primary)] select-text"
              />
              {#if shareeSuggestions.length > 0}
                <div class="mt-1 rounded-lg border border-[var(--border-color)] bg-[var(--bg-surface)] shadow-md p-1 flex flex-col gap-0.5 max-h-36 overflow-y-auto">
                  {#each shareeSuggestions as sug (sug.id)}
                    <button
                      type="button"
                      onclick={() => {
                        username = sug.id;
                        shareeSuggestions = [];
                      }}
                      class="rc-menu-item px-2.5 py-1.5 rounded-md text-left text-[12.5px] text-[var(--text-primary)] cursor-pointer flex items-center justify-between"
                    >
                      <span>{sug.label}</span>
                      <span class="text-[11px] text-[var(--text-tertiary)]">@{sug.id}</span>
                    </button>
                  {/each}
                </div>
              {/if}
            </div>
            <button
              type="submit"
              disabled={loading || !username.trim()}
              class="w-full h-9 rounded-lg bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-[var(--accent-on-solid)] text-[13px] font-medium inline-flex items-center justify-center gap-2 cursor-pointer disabled:opacity-50"
            >
              <Users size={15} />
              <span>Share with user</span>
            </button>
          </form>

          {#if peopleShares.length > 0}
            <div class="flex flex-col gap-1.5 pt-1 border-t border-[var(--border-subtle)]">
              <span class="text-[11px] font-semibold text-[var(--text-tertiary)] uppercase tracking-wide">People with access</span>
              {#each peopleShares as s (s.id)}
                <div class="flex items-center justify-between gap-2 px-2.5 py-2 rounded-lg bg-[var(--bg-subtle)] border border-[var(--border-subtle)] text-[12px]">
                  <div class="min-w-0 flex-1 flex flex-col">
                    <span class="text-[var(--text-primary)] font-medium truncate">{s.share_with || 'User'}</span>
                    <span class="text-[10.5px] text-[var(--text-tertiary)]">{permLabel(s.permissions)}</span>
                  </div>
                  <button
                    onclick={() => onDeleteShare?.(s.id)}
                    title="Remove access"
                    class="p-1.5 rounded-md hover:bg-[var(--bg-active)] text-[var(--text-secondary)] hover:text-[var(--danger)] cursor-pointer shrink-0"
                  >
                    <Trash2 size={13} />
                  </button>
                </div>
              {/each}
            </div>
          {:else}
            <div class="py-6 text-center text-[12px] text-[var(--text-tertiary)]">
              No server users added yet.
            </div>
          {/if}
        {/if}
      </div>
    </div>
  </div>
{/if}
