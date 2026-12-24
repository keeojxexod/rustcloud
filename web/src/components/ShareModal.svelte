<script>
  import { Link2, Copy, Check, X, User, ChevronDown, Eye, Pencil, Ban, AlertCircle } from 'lucide-svelte';
  import FileTypeIcon from './FileTypeIcon.svelte';

  let {
    open = false,
    item = null,
    itemsCount = 1,
    shares = [],
    loading = false,
    error = '',
    copiedId = null,
    isImage = null,
    currentUser = '',
    ownerId = '',
    onCreateLink,
    onShareUser,
    onSearchSharees,
    onCopyLink,
    onDeleteShare,
    onClose,
  } = $props();

  let username = $state('');
  let shareeSuggestions = $state([]);
  let showSuggestions = $state(false);
  let shareeTimer;
  let dialogEl = $state(null);
  let openMenuId = $state(null); // share.id | 'link' | null
  let openMenuPos = $state({ top: 0, right: 0 });

  $effect(() => {
    if (open && item) {
      openMenuId = null;
      setTimeout(() => dialogEl?.focus(), 0);
    }
  });

  async function onUsernameInput() {
    clearTimeout(shareeTimer);
    if (!onSearchSharees) return;
    shareeTimer = setTimeout(async () => {
      const q = username.trim();
      const res = await onSearchSharees(q);
      const existing = new Set(peopleShares.map((s) => s.share_with));
      shareeSuggestions = (res || [])
        .filter((sug) => !existing.has(sug.id))
        .sort((a, b) => (a.label || a.id || '').localeCompare(b.label || b.id || '', undefined, { sensitivity: 'base' }))
        .slice(0, 20);
      showSuggestions = true;
    }, 150);
  }

  const permCode = { view: 1, edit: 31 };
  const permOptions = [
    { id: 'view', label: 'View only', icon: Eye },
    { id: 'edit', label: 'Can edit', icon: Pencil },
    { id: 'none', label: 'Remove access', icon: Ban, danger: true },
  ];
  const linkPermOptions = [
    { id: 'view', label: 'View only', icon: Eye },
    { id: 'edit', label: 'Can edit', icon: Pencil },
    { id: 'none', label: 'No access', icon: Ban },
  ];

  let linkShares = $derived(shares.filter((s) => !!s.token));
  let activeLink = $derived(linkShares[0] || null);
  let curLinkPerm = $derived(activeLink ? permValue(activeLink.permissions) : 'none');
  let peopleShares = $derived(shares.filter((s) => !s.token));

  function permValue(p) {
    const num = Number(p);
    if (num & 2 || num & 4 || num & 8 || num & 16 || num === 31) return 'edit';
    return 'view';
  }

  function permLabel(val, isLink = false) {
    if (val === 'edit') return 'Can edit';
    if (val === 'view') return 'View only';
    return isLink ? 'No access' : 'Remove access';
  }

  let effectiveOwner = $derived(ownerId || currentUser);
  let isOwner = $derived(!currentUser || !effectiveOwner || currentUser === effectiveOwner);

  function permIcon(val) {
    if (val === 'edit') return Pencil;
    if (val === 'view') return Eye;
    return Ban;
  }

  let LinkPermIcon = $derived(permIcon(curLinkPerm));

  function addSuggestedUser(sug) {
    if (peopleShares.some((s) => s.share_with === sug.id)) {
      username = '';
      shareeSuggestions = [];
      showSuggestions = false;
      return;
    }
    onShareUser?.({
      shareWith: sug.id,
      permissions: permCode.view,
    });
    username = '';
    shareeSuggestions = [];
    showSuggestions = false;
  }

  function handleUserPermChange(s, val) {
    openMenuId = null;
    if (val === 'none') {
      onDeleteShare?.(s.id);
      return;
    }
    const nextCode = permCode[val] ?? 1;
    if (permValue(s.permissions) === val) return;
    onDeleteShare?.(s.id);
    onShareUser?.({
      shareWith: s.share_with,
      permissions: nextCode,
    });
  }

  function handleLinkPermChange(val) {
    openMenuId = null;
    if (val === 'none') {
      if (activeLink) onDeleteShare?.(activeLink.id);
      return;
    }
    const nextCode = permCode[val] ?? 1;
    if (activeLink) {
      if (permValue(activeLink.permissions) === val) return;
      onDeleteShare?.(activeLink.id);
    }
    onCreateLink?.({ permissions: nextCode });
  }
</script>

{#if open && item}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    onclick={() => { openMenuId = null; onClose?.(); }}
    class="rc-modal-overlay fixed inset-0 z-[80] flex items-center justify-center p-3 sm:p-4"
  >
    <div
      bind:this={dialogEl}
      onclick={(e) => { e.stopPropagation(); openMenuId = null; }}
      onkeydown={(e) => {
        if (e.key === 'Escape') {
          e.stopPropagation();
          if (openMenuId) openMenuId = null;
          else onClose?.();
        } else {
          e.stopPropagation();
        }
      }}
      role="dialog"
      tabindex="-1"
      aria-modal="true"
      aria-label="Share"
      class="rc-modal-panel w-full max-w-[440px] max-h-[90vh] bg-[var(--bg-surface)] border border-[var(--border-color)] shadow-2xl overflow-visible flex flex-col select-none"
    >
      <!-- Header with progress bar underneath -->
      <div class="rc-modal-header relative">
        <FileTypeIcon {item} size={18} {isImage} />
        <div class="flex-1 min-w-0">
          <div class="text-[14px] font-semibold text-[var(--text-primary)] truncate">
            {itemsCount > 1 ? `Share ${itemsCount} items` : `Share "${item.name}"`}
          </div>
        </div>
        <button
          onclick={onClose}
          title="Close"
          class="rc-dialog-close"
        >
          <X size={16} />
        </button>
        {#if loading}
          <div class="absolute bottom-0 left-0 right-0 h-[2px] overflow-hidden pointer-events-none">
            <div class="rc-shimmer h-full w-1/2"></div>
          </div>
        {/if}
      </div>

      <div class="p-4 sm:p-5 flex flex-col gap-4 flex-1 min-h-0">
        <!-- Short calm explanation -->
        <p class="text-[12px] leading-relaxed text-[var(--text-secondary)] -mt-1">
          {#if isOwner}
            Choose who can access this item and what they can do. Changes are saved automatically.
          {:else}
            Shared with you by {effectiveOwner}. Only the owner can change access settings.
          {/if}
        </p>

        {#if error}
          <div class="flex items-start gap-2 px-3 py-2 rounded-lg border border-red-500/30 bg-red-500/10 text-[12px] text-[var(--danger)]">
            <AlertCircle size={14} class="shrink-0 mt-0.5" />
            <span class="min-w-0 break-words">{error}</span>
          </div>
        {/if}

        {#if isOwner}
          <!-- Username input with suggestions -->
          <div class="relative">
          <input
            type="text"
            placeholder="Add people by username..."
            bind:value={username}
            oninput={onUsernameInput}
            onfocus={onUsernameInput}
            onclick={onUsernameInput}
            onblur={() => setTimeout(() => { shareeSuggestions = []; showSuggestions = false; }, 150)}
            class="rc-search-input w-full h-9 px-3 rounded-lg border border-[var(--border-color)] bg-[var(--bg-subtle)] focus:bg-[var(--bg-surface)] focus:border-[var(--accent)] text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] select-text transition-colors"
          />
          {#if showSuggestions && (shareeSuggestions.length > 0 || username.trim().length > 0)}
            <div class="absolute left-0 right-0 top-[40px] z-30 rounded-lg border border-[var(--border-color)] bg-[var(--bg-surface)] shadow-xl p-1 flex flex-col gap-0.5 max-h-48 overflow-y-auto">
              {#if shareeSuggestions.length > 0}
                {#each shareeSuggestions as sug (sug.id)}
                  <button
                    type="button"
                    onmousedown={(e) => {
                      e.preventDefault();
                      addSuggestedUser(sug);
                    }}
                    class="rc-menu-item px-2.5 py-1.5 rounded-md text-left text-[12.5px] text-[var(--text-primary)] cursor-pointer flex items-center justify-between gap-2"
                  >
                    <span class="flex items-center gap-2 min-w-0">
                      <span class="relative overflow-hidden w-5 h-5 rounded-full bg-[var(--bg-active)] text-[var(--text-secondary)] inline-flex items-center justify-center shrink-0">
                        <User size={11} />
                        <img
                          src={`/remote.php/dav/avatars/${encodeURIComponent(sug.id)}/64.png`}
                          alt=""
                          aria-hidden="true"
                          loading="lazy"
                          class="absolute inset-0 w-full h-full object-cover"
                          onerror={(e) => { e.currentTarget.style.display = 'none'; }}
                        />
                      </span>
                      <span class="truncate">{sug.label}</span>
                    </span>
                    <span class="text-[11px] text-[var(--text-tertiary)] shrink-0">@{sug.id}</span>
                  </button>
                {/each}
              {:else}
                <div class="px-2.5 py-2 text-[12px] text-[var(--text-tertiary)] text-center">
                  No users found
                </div>
              {/if}
            </div>
          {/if}
        </div>
        {/if}

        <!-- People with access -->
        <div class="flex flex-col gap-2">
          <span class="text-[11px] font-semibold uppercase tracking-wide text-[var(--text-tertiary)]">People with access</span>
          {#if effectiveOwner || peopleShares.length > 0}
            <div class="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-subtle)]/40 divide-y divide-[var(--border-subtle)] max-h-[240px] overflow-y-auto">
              {#if effectiveOwner}
                <div class="flex items-center justify-between gap-2.5 px-3 py-2 text-[13px]">
                  <div class="flex items-center gap-2.5 min-w-0 flex-1">
                    <span class="relative overflow-hidden w-7 h-7 rounded-full bg-[var(--bg-active)] text-[var(--text-secondary)] inline-flex items-center justify-center shrink-0">
                      <User size={14} />
                      <img
                        src={`/remote.php/dav/avatars/${encodeURIComponent(effectiveOwner)}/64.png`}
                        alt=""
                        aria-hidden="true"
                        loading="lazy"
                        class="absolute inset-0 w-full h-full object-cover"
                        onerror={(e) => { e.currentTarget.style.display = 'none'; }}
                      />
                    </span>
                    <span class="text-[var(--text-primary)] font-medium truncate">{effectiveOwner}</span>
                  </div>
                  <span class="text-[12px] text-[var(--text-tertiary)] shrink-0">Owner</span>
                </div>
              {/if}
              {#each peopleShares as s (s.id)}
                {@const curPerm = permValue(s.permissions)}
                {@const CurIcon = permIcon(curPerm)}
                <div class="flex items-center justify-between gap-2.5 px-3 py-2 text-[13px]">
                  <div class="flex items-center gap-2.5 min-w-0 flex-1">
                    <span class="relative overflow-hidden w-7 h-7 rounded-full bg-[var(--bg-active)] text-[var(--text-secondary)] inline-flex items-center justify-center shrink-0">
                      <User size={14} />
                      {#if s.share_with}
                        <img
                          src={`/remote.php/dav/avatars/${encodeURIComponent(s.share_with)}/64.png`}
                          alt=""
                          aria-hidden="true"
                          loading="lazy"
                          class="absolute inset-0 w-full h-full object-cover"
                          onerror={(e) => { e.currentTarget.style.display = 'none'; }}
                        />
                      {/if}
                    </span>
                    <span class="text-[var(--text-primary)] font-medium truncate">{s.share_with || 'User'}</span>
                  </div>
                  {#if isOwner}
                  <div class="relative shrink-0">
                    <button
                      type="button"
                      disabled={loading}
                      onclick={(e) => {
                        e.stopPropagation();
                        if (openMenuId === s.id) {
                          openMenuId = null;
                        } else {
                          const r = e.currentTarget.getBoundingClientRect();
                          openMenuPos = { top: r.bottom + 4, right: window.innerWidth - r.right };
                          openMenuId = s.id;
                        }
                      }}
                      class="rc-ctrl-hover h-7 px-2.5 rounded-md border border-[var(--border-color)] bg-[var(--bg-surface)] active:scale-[0.97] text-[12px] font-medium text-[var(--text-primary)] inline-flex items-center gap-1.5 cursor-pointer disabled:opacity-50 transition-all whitespace-nowrap"
                    >
                      <CurIcon size={12} strokeWidth={1.75} class="text-[var(--text-secondary)] shrink-0" />
                      <span>{permLabel(curPerm)}</span>
                      <ChevronDown size={12} class="text-[var(--text-secondary)]" />
                    </button>
                    {#if openMenuId === s.id}
                      <div
                        onclick={(e) => e.stopPropagation()}
                        style="position: fixed; top: {openMenuPos.top}px; right: {openMenuPos.right}px;"
                        class="min-w-[168px] w-max bg-[var(--bg-surface)] border border-[var(--border-color)] rounded-lg shadow-xl p-1 z-[100] flex flex-col gap-0.5 text-[12.5px]"
                      >
                        {#each permOptions as opt}
                          {@const Icon = opt.icon}
                          <button
                            type="button"
                            onclick={() => handleUserPermChange(s, opt.id)}
                            class="rc-menu-item flex items-center gap-2 px-2.5 py-1.5 rounded-md text-left cursor-pointer whitespace-nowrap {opt.danger ? 'text-[var(--danger)] hover:bg-[var(--danger-hover-bg)]' : 'text-[var(--text-primary)]'}"
                          >
                            <Icon size={13} strokeWidth={1.5} class={opt.danger ? 'text-[var(--danger)] shrink-0' : 'text-[var(--text-secondary)] shrink-0'} />
                            <span class="flex-1">{opt.label}</span>
                            {#if curPerm === opt.id}<Check size={12} class="text-[var(--accent)] shrink-0" />{/if}
                          </button>
                        {/each}
                      </div>
                    {/if}
                  </div>
                  {:else}
                    <span class="inline-flex items-center gap-1.5 text-[12px] text-[var(--text-secondary)] shrink-0">
                      <CurIcon size={12} strokeWidth={1.75} class="text-[var(--text-secondary)] shrink-0" />
                      <span>{permLabel(curPerm)}</span>
                    </span>
                  {/if}
                </div>
              {/each}
            </div>
          {:else}
            <div class="text-[12px] text-[var(--text-tertiary)]">
              No users added yet.
            </div>
          {/if}
        </div>

        <!-- Link access -->
        <div class="pt-3 border-t border-[var(--border-subtle)] flex flex-col gap-2">
          <span class="text-[11px] font-semibold uppercase tracking-wide text-[var(--text-tertiary)]">Link access</span>
          <div class="flex items-center justify-between gap-2.5 px-2.5 py-2 rounded-lg bg-[var(--bg-subtle)]/60 border border-[var(--border-subtle)] text-[13px]">
            <div class="flex items-center gap-2.5 min-w-0 flex-1">
              <span class="w-7 h-7 rounded-full bg-[var(--bg-active)] text-[var(--text-secondary)] inline-flex items-center justify-center shrink-0">
                <Link2 size={14} />
              </span>
              <span class="text-[var(--text-primary)] font-medium truncate">Anyone with the link</span>
            </div>
            {#if isOwner}
            <div class="relative shrink-0">
              <button
                type="button"
                disabled={loading}
                onclick={(e) => {
                  e.stopPropagation();
                  openMenuId = openMenuId === 'link' ? null : 'link';
                }}
                class="rc-ctrl-hover h-7 px-2.5 rounded-md border border-[var(--border-color)] bg-[var(--bg-surface)] active:scale-[0.97] text-[12px] font-medium text-[var(--text-primary)] inline-flex items-center gap-1.5 cursor-pointer disabled:opacity-50 transition-all whitespace-nowrap"
              >
                <LinkPermIcon size={12} strokeWidth={1.75} class="text-[var(--text-secondary)] shrink-0" />
                <span>{permLabel(curLinkPerm, true)}</span>
                <ChevronDown size={12} class="text-[var(--text-secondary)]" />
              </button>
              {#if openMenuId === 'link'}
                <div
                  onclick={(e) => e.stopPropagation()}
                  class="absolute right-0 top-[32px] min-w-[168px] w-max bg-[var(--bg-surface)] border border-[var(--border-color)] rounded-lg shadow-xl p-1 z-40 flex flex-col gap-0.5 text-[12.5px]"
                >
                  {#each linkPermOptions as opt}
                    {@const Icon = opt.icon}
                    <button
                      type="button"
                      onclick={() => handleLinkPermChange(opt.id)}
                      class="rc-menu-item flex items-center gap-2 px-2.5 py-1.5 rounded-md text-left cursor-pointer whitespace-nowrap text-[var(--text-primary)]"
                    >
                      <Icon size={13} strokeWidth={1.5} class="text-[var(--text-secondary)] shrink-0" />
                      <span class="flex-1">{opt.label}</span>
                      {#if curLinkPerm === opt.id}<Check size={12} class="text-[var(--accent)] shrink-0" />{/if}
                    </button>
                  {/each}
                </div>
              {/if}
            </div>
            {:else}
              <span class="inline-flex items-center gap-1.5 text-[12px] text-[var(--text-secondary)] shrink-0">
                <LinkPermIcon size={12} strokeWidth={1.75} class="text-[var(--text-secondary)] shrink-0" />
                <span>{permLabel(curLinkPerm, true)}</span>
              </span>
            {/if}
          </div>

          {#if activeLink}
            <button
              type="button"
              onclick={() => onCopyLink?.(activeLink)}
              class="rc-ctrl-hover w-full h-9 rounded-lg border border-[var(--border-color)] bg-[var(--bg-surface)] active:scale-[0.97] text-[var(--text-primary)] text-[12.5px] font-medium inline-flex items-center justify-center gap-2 cursor-pointer transition-all"
            >
              {#if copiedId === activeLink.id}
                <Check size={14} class="text-emerald-600" />
                <span>Link copied</span>
              {:else}
                <Copy size={14} />
                <span>Copy link</span>
              {/if}
            </button>
          {/if}
        </div>
      </div>
    </div>
  </div>
{/if}
