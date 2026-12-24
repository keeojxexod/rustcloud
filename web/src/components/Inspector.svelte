<script>
  import { onDestroy } from 'svelte';
  import { Star, Download, Copy, Check, Trash2, X, Plus, Share2, ClipboardList, MoreVertical, RotateCcw, Activity, History, UserRound, LoaderCircle } from 'lucide-svelte';
  import ShareBadges from './ui/ShareBadges.svelte';
  import { formatBytes, formatDate, formatDateTime, formatSizeParts } from '../lib/api.js';
  import FileTypeIcon from './FileTypeIcon.svelte';
  import MenuPopup from './MenuPopup.svelte';
  import AutoScrollbar from './AutoScrollbar.svelte';
  import { activityTime, activityText, groupActivityByDay } from '../lib/activity.js';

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
    restoreLoading = false,
    versionsError = '',
    onRestoreVersion,
    onRequestDeleteVersion,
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
  let versionMenu = $state(null);
  let activityExpanded = $state(false);
  let versionsExpanded = $state(false);

  let visibleActivity = $derived(activityExpanded ? itemActivity : itemActivity.slice(0, 10));
  let visibleVersions = $derived(versionsExpanded ? fileVersions : fileVersions.slice(0, 10));
  let activityGroups = $derived(groupActivityByDay(visibleActivity));

  let inspectorEl = $state(null);
  let inspectorScrollEl = $state(null);
  let inspectorScrolling = $state(false);
  let inspectorScrollTimer;
  onDestroy(() => clearTimeout(inspectorScrollTimer));

  function onInspectorScroll() {
    versionMenu = null;
    inspectorScrolling = true;
    clearTimeout(inspectorScrollTimer);
    inspectorScrollTimer = setTimeout(() => { inspectorScrolling = false; }, 900);
  }

  let previousItemPath = '';
  $effect(() => {
    const path = selectedItem?.path || '';
    if (path === previousItemPath) return;
    previousItemPath = path;
    activityExpanded = false;
    versionsExpanded = false;
    versionMenu = null;
  });

  let itemTags = $derived(
    selectedItem
      ? [...(tagsMap[selectedItem.path] || [])].sort((a, b) => a.localeCompare(b, undefined, { sensitivity: 'base' }))
      : []
  );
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
    if (!selectedItem || !onRename) return;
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
    setTimeout(() => tagInputEl?.focus({ preventScroll: true }), 0);
  }

  function openVersionMenu(event, version, index) {
    event.stopPropagation();
    const isContextMenu = event.type === 'contextmenu';
    if (isContextMenu) event.preventDefault();
    if (versionMenu?.index === index) {
      versionMenu = null;
      return;
    }
    const rect = event.currentTarget.getBoundingClientRect();
    const hasPointerPosition = isContextMenu || (event.type === 'click' && event.detail > 0);
    versionMenu = {
      version,
      index,
      x: hasPointerPosition ? event.clientX : rect.left + rect.width / 2,
      y: hasPointerPosition ? event.clientY : rect.top + rect.height / 2,
      anchor: hasPointerPosition ? null : { top: rect.top, bottom: rect.bottom },
      center: !hasPointerPosition,
      pointer: hasPointerPosition ? { x: event.clientX, y: event.clientY } : null,
    };
  }

  function versionActions(version) {
    return [
      ...(!version.isCurrent ? [{
        label: 'Restore version',
        icon: RotateCcw,
        onSelect: () => onRestoreVersion?.(version),
      }] : []),
      {
        label: 'Download version',
        icon: Download,
        onSelect: () => onDownloadVersion?.(version),
      },
      {
        label: 'Delete version',
        icon: Trash2,
        danger: true,
        disabled: version.isCurrent,
        title: version.isCurrent ? 'Current version cannot be deleted' : undefined,
        onSelect: () => onRequestDeleteVersion?.(version),
      },
    ];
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

<svelte:window onclick={() => { actionMenuOpen = false; }} />

<aside bind:this={inspectorEl} class="rc-inspector fixed inset-y-0 right-0 z-50 w-[272px] max-w-[90vw] h-full bg-[var(--bg-surface)] border-l border-[var(--border-subtle)]/55 flex flex-col overflow-hidden text-left select-none shadow-2xl lg:static lg:z-auto lg:shadow-none shrink-0">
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
          <span class="text-[var(--text-primary)] font-mono tabular-nums">{formatBytes(multiTotalSize)}</span>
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
          {#if onRename}
            <button
              onclick={startRename}
              title="{selectedItem.name} — Click to rename"
              class="w-full h-[22px] leading-[22px] px-1 -ml-1 py-0 text-[13px] font-semibold text-left truncate hover:text-[var(--accent)] cursor-pointer block"
            >
              {displayParts.stem}
            </button>
          {:else}
            <span
              title={selectedItem.name}
              class="w-full h-[22px] leading-[22px] px-1 -ml-1 py-0 text-[13px] font-semibold text-left truncate block"
            >
              {displayParts.stem}
            </span>
          {/if}
        {/if}
      </div>
      <button onclick={() => onToggleFav(selectedItem)} title="Toggle favorite" class="p-1 rounded hover:bg-[var(--bg-hover)] cursor-pointer shrink-0">
        <Star size={14} fill={selectedItem.favorite ? 'currentColor' : 'none'} class={selectedItem.favorite ? 'text-[var(--text-secondary)]/55' : 'text-[var(--text-tertiary)]/35'} />
      </button>
      <button onclick={onClose} class="p-1 rounded hover:bg-[var(--bg-hover)] text-[var(--text-secondary)] lg:hidden cursor-pointer shrink-0" title="Close">
        <X size={14} />
      </button>
    </div>

    <div
      bind:this={inspectorScrollEl}
      class="rc-scroll-hover flex-1 overflow-y-auto px-4 pb-4 flex flex-col gap-4"
      onscroll={onInspectorScroll}
    >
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
          data-testid="inspector-download"
          class="w-full h-8 shrink-0 flex items-center justify-center gap-1.5 px-3 rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[var(--text-primary)] text-[12.5px] font-medium transition-all"
        >
          <Download size={14} strokeWidth={1.5} />
          <span>Download</span>
        </a>
      {:else}
        <button
          onclick={() => onDownloadZip?.(selectedItem)}
          data-testid="inspector-download-zip"
          class="w-full h-8 shrink-0 flex items-center justify-center gap-1.5 px-3 rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[var(--text-primary)] text-[12.5px] font-medium transition-all cursor-pointer"
        >
          <Download size={14} strokeWidth={1.5} />
          <span>Download ZIP</span>
        </button>
      {/if}

      <!-- Linear-style Property Rows -->
      <div class="flex flex-col gap-2 text-[12px]">
        <div class="grid grid-cols-[76px_1fr] items-center">
          <span class="text-[var(--text-secondary)]">Type</span>
          <span class="text-[var(--text-primary)] truncate text-right">
            {selectedItem.isDir ? 'Folder' : (selectedItem.name.split('.').pop()?.toUpperCase() || 'File')}
          </span>
        </div>
        <div class="grid grid-cols-[76px_1fr] items-center" data-testid="property-size">
          <span class="text-[var(--text-secondary)]">Size</span>
          <span class="text-[var(--text-primary)] font-mono tabular-nums text-right">
            {selectedItem.isDir && !selectedItem.size ? '—' : `${formatSizeParts(selectedItem.size).num} ${formatSizeParts(selectedItem.size).unit}`}
          </span>
        </div>
        <div class="grid grid-cols-[76px_1fr] items-center">
          <span class="text-[var(--text-secondary)]">Modified</span>
          <span class="text-[var(--text-primary)] tabular-nums text-right">
            {formatDate(selectedItem.lastModified)}
          </span>
        </div>
        <div class="grid grid-cols-[76px_1fr] items-start">
          <span class="text-[var(--text-secondary)] pt-0.5">Tags</span>
          <div class="relative flex flex-wrap items-center justify-end gap-1 min-w-0 min-h-6" data-testid="inspector-tags">
            {#each itemTags as t}
              <span class="inline-flex items-center gap-1 bg-[var(--bg-subtle)] border border-[var(--border-subtle)] rounded-full pl-2 pr-1 py-0.5 text-[11px] text-[var(--text-primary)]">
                <span class="truncate max-w-[140px]">{t}</span>
                <button
                  type="button"
                  onclick={() => onRemoveTag(selectedItem, t)}
                  aria-label="Remove tag {t}"
                  title="Remove tag"
                  class="w-4 h-4 rounded-full inline-flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--bg-active)] hover:text-[var(--text-primary)] active:scale-90 transition-colors cursor-pointer shrink-0"
                >
                  <X size={11} strokeWidth={2} />
                </button>
              </span>
            {/each}
            {#if addingTag}
              <div class="relative w-full mt-0.5">
                <input
                  bind:this={tagInputEl}
                  data-testid="tag-input"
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
                  class="w-full h-6 px-2 text-[11px] rounded bg-[var(--bg-surface)] border border-[var(--border-color)] text-[var(--text-primary)] select-text"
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
                type="button"
                onclick={openAddTag}
                data-testid="tag-add-btn"
                class="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded text-[11px] text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] active:scale-95 transition-all cursor-pointer"
              >
                <Plus size={11} />
                <span>Add</span>
              </button>
            {/if}
          </div>
        </div>
      </div>

      <!-- Command bar below Tags: Share + Add to buffer + More (Delete) -->
      <div class="flex items-center gap-1.5 pt-1" data-testid="inspector-command-bar">
        <button
          type="button"
          onclick={onCreateShare}
          disabled={shareLoading}
          title="Share"
          class="h-7 inline-flex items-center justify-center rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-surface)] hover:bg-[var(--bg-hover)] active:scale-[0.97] text-[12px] font-medium cursor-pointer transition-all disabled:opacity-50 {targetShares.length > 0 ? 'gap-1 px-1.5 text-[var(--accent)]' : 'px-2.5 gap-1.5 text-[var(--text-primary)]'}"
        >
          {#if targetShares.length > 0}
            <ShareBadges
              hasLink={targetShares.some((s) => s.share_type === 3 || s.token)}
              users={targetShares.filter((s) => !s.token && s.share_with).map((s) => s.share_with_displayname || s.share_with)}
              compact
              showLabel
            />
          {:else}
            <Share2 size={13} strokeWidth={1.5} />
            <span>Share</span>
          {/if}
        </button>
        <button
          type="button"
          data-testid="inspector-add-to-buffer"
          onclick={() => onMove?.(selectedItem)}
          title="Add to buffer"
          class="h-7 px-2.5 inline-flex items-center justify-center gap-1.5 rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-surface)] hover:bg-[var(--bg-hover)] active:scale-[0.97] text-[var(--text-primary)] text-[12px] font-medium cursor-pointer transition-all"
        >
          <ClipboardList size={13} strokeWidth={1.5} />
          <span>Add to buffer</span>
        </button>
        <div class="relative">
          <button
            type="button"
            onclick={(e) => { e.stopPropagation(); actionMenuOpen = !actionMenuOpen; }}
            title="More actions"
            class="h-7 w-7 inline-flex items-center justify-center rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-surface)] hover:bg-[var(--bg-hover)] active:scale-[0.97] text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer transition-all"
          >
            <MoreVertical size={13} strokeWidth={1.75} />
          </button>
          {#if actionMenuOpen}
            <div class="absolute right-0 top-[30px] z-30 min-w-[130px] rounded-lg border border-[var(--border-color)] bg-[var(--bg-surface)] py-1 shadow-lg">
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

      <!-- Activity (hidden completely when empty, ISO dates) -->
      {#if itemActivity.length > 0}
        <div class="border-t border-[var(--border-subtle)] mt-2 pt-5 flex flex-col gap-2 select-text" data-testid="file-activity">
          <span class="inline-flex items-center gap-1.5 mb-1.5 text-[11.5px] font-medium text-[var(--text-secondary)] tracking-wider">
            <Activity size={12} strokeWidth={1.5} />
            <span>Activity</span>
          </span>
          {#each activityGroups as group}
            <div class="flex flex-col gap-1" data-testid="activity-day" data-day={group.day}>
              <div class="text-[10.5px] font-medium text-[var(--text-secondary)]">{group.day}</div>
              {#each group.items as act}
                <div class="activity-row grid grid-cols-[30px_16px_minmax(0,1fr)] items-start gap-x-1 py-0.5 text-[11.5px] select-text" data-testid="activity-row">
                  <time class="pt-px text-[10.5px] text-[var(--text-secondary)] tabular-nums">{activityTime(act.datetime)}</time>
                  <span
                    class="relative mt-px w-4 h-4 inline-flex items-center justify-center rounded-full bg-[var(--bg-active)] text-[9px] font-semibold text-[var(--text-secondary)] overflow-hidden"
                    role="img"
                    aria-label={act.user || 'Unknown user'}
                    data-tooltip={act.user || 'Unknown user'}
                    data-testid="activity-user"
                  >
                    {#if act.user}
                      <span>{act.user.slice(0, 1).toUpperCase()}</span>
                      <img
                        src={`/remote.php/dav/avatars/${encodeURIComponent(act.user)}/64.png`}
                        alt=""
                        aria-hidden="true"
                        loading="lazy"
                        class="absolute inset-0 w-full h-full object-cover"
                        onerror={(event) => { event.currentTarget.style.display = 'none'; }}
                      />
                    {:else}
                      <UserRound size={10} strokeWidth={1.5} />
                    {/if}
                  </span>
                  <span data-testid="activity-text" class="min-w-0 text-[var(--text-primary)] whitespace-normal break-words leading-[1.35]">{activityText(act)}</span>
                </div>
              {/each}
            </div>
          {/each}
          {#if itemActivity.length > 10}
            <button
              type="button"
              data-testid="activity-show-all"
              class="self-start text-[11.5px] text-[var(--accent)] hover:underline cursor-pointer"
              onclick={() => (activityExpanded = !activityExpanded)}
            >
              {activityExpanded ? 'Show less' : 'Show all'}
            </button>
          {/if}
        </div>
      {/if}

      {#if !selectedItem.isDir && selectedItem.fileId && (restoreLoading || versionsError || fileVersions.length > 1)}
        <div class="border-t border-[var(--border-subtle)] mt-2 pt-5 flex flex-col gap-2" data-testid="file-versions">
          <div class="flex items-center justify-between">
            <span class="inline-flex items-center gap-1.5 text-[11.5px] font-medium text-[var(--text-secondary)] tracking-wider">
              <History size={12} strokeWidth={1.5} />
              <span>Versions</span>
            </span>
            {#if restoreLoading}<span class="text-[10.5px] text-[var(--text-tertiary)]">Restoring...</span>{:else if versionsLoading}<span class="text-[10.5px] text-[var(--text-tertiary)]">Loading...</span>{/if}
          </div>
          {#if restoreLoading}
            <div class="py-2 flex items-center gap-1.5 text-[11.5px] text-[var(--text-secondary)]" data-testid="restore-progress" role="status" aria-live="polite">
              <LoaderCircle size={12} class="animate-spin" />
              <span>Restoring version...</span>
            </div>
          {:else if versionsLoading}
            <div class="py-3 text-center text-[11.5px] text-[var(--text-tertiary)]">Loading versions...</div>
          {:else if versionsError}
            <div class="py-2 text-[11.5px] text-[var(--danger)]">{versionsError}</div>
          {:else if fileVersions.length === 0}
            <div class="py-2 text-[11.5px] text-[var(--text-tertiary)]">No versions yet</div>
          {:else}
            <div class="flex flex-col gap-0.5">
              {#each visibleVersions as version, versionIndex}
                <div
                  role="button"
                  tabindex="0"
                  aria-label={`Version actions: ${formatDateTime(version.date)}`}
                  data-tooltip="off"
                  class="version-row rc-menu-item relative flex items-center gap-2 px-2 -mx-2 py-1.5 rounded-md hover:bg-[var(--bg-active)] cursor-pointer {versionMenu?.index === versionIndex ? 'bg-[var(--bg-active)]' : ''}"
                  data-version-timestamp={version.timestamp}
                  data-version-current={version.isCurrent ? 'true' : 'false'}
                  onclick={(event) => openVersionMenu(event, version, versionIndex)}
                  oncontextmenu={(event) => openVersionMenu(event, version, versionIndex)}
                  onkeydown={(event) => {
                    if (event.key === 'Enter' || event.key === ' ') {
                      event.preventDefault();
                      openVersionMenu(event, version, versionIndex);
                    }
                  }}
                >
                  <FileTypeIcon item={selectedItem} size={14} {isImage} />
                  <div class="flex-1 min-w-0 flex items-center gap-1.5">
                    <span class="text-[11.5px] text-[var(--text-primary)] tabular-nums truncate">{formatDateTime(version.date)}</span>
                    <span class="ml-auto text-[10.5px] text-[var(--text-secondary)] font-mono tabular-nums shrink-0">{formatSizeParts(version.size).num} {formatSizeParts(version.size).unit}</span>
                  </div>
                </div>
              {/each}
              {#if fileVersions.length > 10}
                <button
                  type="button"
                  data-testid="versions-show-all"
                  class="self-start text-[11.5px] text-[var(--accent)] hover:underline cursor-pointer"
                  onclick={() => (versionsExpanded = !versionsExpanded)}
                >
                  {versionsExpanded ? 'Show less' : 'Show all'}
                </button>
              {/if}
            </div>
          {/if}
        </div>
      {/if}
    </div>
  {/if}
</aside>

<AutoScrollbar
  scrollContainer={inspectorScrollEl}
  trackContainer={inspectorEl}
  active={inspectorScrolling}
  zIndex={60}
/>

{#if versionMenu}
  <MenuPopup
    x={versionMenu.x}
    y={versionMenu.y}
    anchor={versionMenu.anchor}
    items={versionActions(versionMenu.version)}
    onClose={() => (versionMenu = null)}
    center={versionMenu.center}
    pointer={versionMenu.pointer}
  />
{/if}
