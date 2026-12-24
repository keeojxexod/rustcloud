<script>
  import { onMount } from 'svelte';
  import {
    Download,
    Folder,
    FolderPlus,
    List,
    LayoutGrid,
    ChevronRight,
    ChevronDown,
    ArrowUp,
    ArrowDown,
    ClipboardList,
    Trash2,
    Pencil,
    X,
    Check,
    File as FileIcon,
    ArrowLeft,
  } from 'lucide-svelte';
  import { formatSizeParts, formatDate } from '../lib/api.js';
  import FileTypeIcon from './FileTypeIcon.svelte';

  let { token = '' } = $props();

  let info = $state(null);
  let loading = $state(true);
  let error = $state('');
  let currentPath = $state('');
  let items = $state([]);
  let viewMode = $state('list');
  let sortBy = $state('name');
  let sortDir = $state('asc');
  let typeFilter = $state('all');
  let filterMenuOpen = $state(false);
  let sortMenuOpen = $state(false);
  let checkedPaths = $state(new Set());
  let previewItem = $state(null);
  let renamingPath = $state('');
  let renameValue = $state('');
  let creatingFolder = $state(false);
  let newFolderName = $state('');
  let buffer = $state([]); // array of { path, name, isDir }
  let bufferMenuOpen = $state(false);
  let busy = $state(false);

  const apiBase = $derived(`/s/${encodeURIComponent(token)}`);

  function isImage(item) {
    if (!item || item.isDir) return false;
    const ct = (item.contentType || '').toLowerCase();
    if (ct.startsWith('image/')) return true;
    return /\.(png|jpe?g|gif|webp|bmp|svg)$/i.test(item.name || '');
  }

  function isVideo(item) {
    if (!item || item.isDir) return false;
    const ct = (item.contentType || '').toLowerCase();
    if (ct.startsWith('video/')) return true;
    return /\.(mp4|webm|mov|m4v|ogv)$/i.test(item.name || '');
  }

  function downloadUrl(item) {
    const p = item?.path ?? '';
    return p ? `${apiBase}/download?path=${encodeURIComponent(p)}` : `${apiBase}/download`;
  }

  function fileUrl(item) {
    return downloadUrl(item);
  }

  async function fetchInfo() {
    loading = true;
    error = '';
    try {
      const res = await fetch(`${apiBase}/api/info`);
      if (!res.ok) {
        const text = await res.text().catch(() => '');
        throw new Error(text || (res.status === 404 ? 'This shared link does not exist or has expired.' : `Error (${res.status})`));
      }
      info = await res.json();
      if (info.itemType === 'file') {
        previewItem = {
          name: info.name,
          path: '',
          isDir: false,
          size: info.size || 0,
          lastModified: info.lastModified || null,
          contentType: info.contentType || '',
        };
      } else {
        await loadList('');
      }
    } catch (err) {
      error = err.message || 'Failed to load shared link';
    } finally {
      loading = false;
    }
  }

  async function loadList(path = '') {
    loading = true;
    error = '';
    try {
      const q = path ? `?path=${encodeURIComponent(path)}` : '';
      const res = await fetch(`${apiBase}/api/list${q}`);
      if (!res.ok) throw new Error(`Failed to list folder (${res.status})`);
      const data = await res.json();
      currentPath = data.path || '';
      items = data.items || [];
      checkedPaths = new Set();
    } catch (err) {
      error = err.message || 'Failed to load folder';
    } finally {
      loading = false;
    }
  }

  onMount(() => {
    fetchInfo();
  });

  let breadcrumbs = $derived.by(() => {
    if (!currentPath) return [];
    const parts = currentPath.split('/').filter(Boolean);
    return parts.map((name, i) => ({
      name,
      path: parts.slice(0, i + 1).join('/'),
    }));
  });

  let displayedItems = $derived.by(() => {
    let list = items;
    if (typeFilter === 'folders') list = list.filter((i) => i.isDir);
    else if (typeFilter === 'images') list = list.filter((i) => !i.isDir && isImage(i));
    else if (typeFilter === 'videos') list = list.filter((i) => !i.isDir && isVideo(i));
    else if (typeFilter === 'files') list = list.filter((i) => !i.isDir);

    const dir = sortDir === 'asc' ? 1 : -1;
    return [...list].sort((a, b) => {
      if (a.isDir !== b.isDir) return a.isDir ? -1 : 1;
      if (sortBy === 'size') return ((a.size || 0) - (b.size || 0)) * dir;
      if (sortBy === 'date') {
        const da = a.lastModified ? new Date(a.lastModified).getTime() : 0;
        const db = b.lastModified ? new Date(b.lastModified).getTime() : 0;
        return (da - db) * dir;
      }
      return (a.name || '').localeCompare(b.name || '', undefined, { sensitivity: 'base' }) * dir;
    });
  });

  let allChecked = $derived(displayedItems.length > 0 && displayedItems.every((i) => checkedPaths.has(i.path)));
  let checkedItems = $derived(items.filter((i) => checkedPaths.has(i.path)));

  function toggleCheck(item) {
    const next = new Set(checkedPaths);
    if (next.has(item.path)) next.delete(item.path);
    else next.add(item.path);
    checkedPaths = next;
  }

  function toggleAll() {
    if (allChecked) checkedPaths = new Set();
    else checkedPaths = new Set(displayedItems.map((i) => i.path));
  }

  function openItem(item) {
    if (item.isDir) {
      loadList(item.path);
    } else {
      previewItem = item;
    }
  }

  async function postJson(endpoint, body) {
    busy = true;
    error = '';
    try {
      const res = await fetch(`${apiBase}${endpoint}`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(body),
      });
      if (!res.ok) {
        const text = await res.text().catch(() => '');
        throw new Error(text || `Action failed (${res.status})`);
      }
      await loadList(currentPath);
    } catch (err) {
      error = err.message || 'Action failed';
    } finally {
      busy = false;
    }
  }

  async function handleCreateFolder() {
    const name = newFolderName.trim();
    if (!name) return;
    creatingFolder = false;
    newFolderName = '';
    await postJson('/api/mkdir', { path: currentPath, name });
  }

  async function handleCommitRename(item) {
    const nextName = renameValue.trim();
    renamingPath = '';
    if (!nextName || nextName === item.name) return;
    await postJson('/api/rename', { path: item.path, newName: nextName });
  }

  async function handleDeletePaths(paths) {
    if (!paths.length) return;
    if (!confirm(`Delete ${paths.length} item(s)?`)) return;
    await postJson('/api/delete', { paths });
  }

  function addToBuffer(list) {
    const map = new Map(buffer.map((b) => [b.path, b]));
    for (const it of list) map.set(it.path, { path: it.path, name: it.name, isDir: it.isDir });
    buffer = [...map.values()];
    checkedPaths = new Set();
  }

  async function moveBufferHere() {
    if (!buffer.length) return;
    bufferMenuOpen = false;
    const sources = buffer.map((b) => b.path);
    buffer = [];
    await postJson('/api/move', { sources, destDir: currentPath });
  }

  const typeFilterLabels = {
    all: 'All types',
    folders: 'Folders',
    files: 'Files',
    images: 'Images',
    videos: 'Videos',
  };
  const sortLabels = { name: 'Name', date: 'Modified', size: 'Size' };
</script>

<svelte:window onclick={() => { filterMenuOpen = false; sortMenuOpen = false; bufferMenuOpen = false; }} />

<div class="h-screen w-screen flex flex-col bg-[var(--bg-surface)] text-[var(--text-primary)] overflow-hidden">
  <!-- Minimal public header: clickable logo + breadcrumbs + actions -->
  <header class="h-[52px] shrink-0 border-b border-[var(--border-color)] px-4 sm:px-6 flex items-center justify-between gap-3 select-none">
    <div class="flex items-center gap-2 min-w-0 flex-1">
      <button
        type="button"
        onclick={() => {
          if (info?.itemType === 'folder') {
            previewItem = null;
            loadList('');
          }
        }}
        class="inline-flex items-center gap-2 px-1.5 py-1 rounded-[6px] hover:bg-[var(--bg-hover)] active:scale-[0.97] transition-all cursor-pointer shrink-0"
        title="Rustcloud"
      >
        <img src="/logo.svg" alt="Rustcloud" class="w-6 h-6" onerror={(e) => { e.currentTarget.style.display = 'none'; }} />
        <span class="font-semibold text-[15px] tracking-tight text-[var(--text-primary)]">{info?.name || 'Rustcloud'}</span>
      </button>

      {#if info?.itemType === 'folder' && !previewItem && breadcrumbs.length > 0}
        {#each breadcrumbs as crumb (crumb.path)}
          <ChevronRight size={14} class="text-[var(--text-tertiary)] shrink-0" />
          <button
            type="button"
            onclick={() => loadList(crumb.path)}
            class="px-2 py-1 rounded-[6px] hover:bg-[var(--bg-hover)] active:scale-[0.97] text-[13.5px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] truncate cursor-pointer transition-all"
          >
            {crumb.name}
          </button>
        {/each}
      {/if}
    </div>

    <div class="flex items-center gap-1.5 shrink-0">
      {#if info?.canEdit && info?.itemType === 'folder' && !previewItem}
        {#if buffer.length > 0}
          <div class="relative">
            <button
              type="button"
              onclick={(e) => { e.stopPropagation(); bufferMenuOpen = !bufferMenuOpen; }}
              class="h-[30px] px-2.5 inline-flex items-center gap-1.5 rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-surface)] hover:bg-[var(--bg-hover)] active:scale-[0.97] text-[12.5px] font-medium cursor-pointer transition-all"
            >
              <span class="px-1.5 py-0.5 rounded bg-[var(--accent)] text-[var(--accent-on-solid)] text-[11px] font-semibold leading-none">{buffer.length}</span>
              <span>Buffer</span>
            </button>
            {#if bufferMenuOpen}
              <div
                onclick={(e) => e.stopPropagation()}
                class="absolute right-0 top-[34px] w-72 rounded-lg border border-[var(--border-color)] bg-[var(--bg-surface)] shadow-xl p-2 z-50 flex flex-col gap-1.5"
              >
                <div class="flex items-center justify-between px-1 text-[11px] font-semibold uppercase text-[var(--text-tertiary)]">
                  <span>Buffer</span>
                  <button type="button" onclick={() => (buffer = [])} class="hover:text-[var(--text-primary)] cursor-pointer">Empty buffer</button>
                </div>
                <div class="max-h-48 overflow-y-auto divide-y divide-[var(--border-subtle)]">
                  {#each buffer as b (b.path)}
                    <div class="flex items-center justify-between gap-2 px-1 py-1.5 text-[12.5px]">
                      <span class="truncate">{b.name}</span>
                      <button type="button" onclick={() => (buffer = buffer.filter((x) => x.path !== b.path))} class="text-[var(--text-tertiary)] hover:text-[var(--danger)] cursor-pointer">
                        <X size={13} />
                      </button>
                    </div>
                  {/each}
                </div>
                <button
                  type="button"
                  onclick={moveBufferHere}
                  class="w-full h-8 rounded-[6px] bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-[var(--accent-on-solid)] text-[12.5px] font-medium cursor-pointer"
                >
                  Move here
                </button>
              </div>
            {/if}
          </div>
        {/if}
        <button
          type="button"
          onclick={() => { creatingFolder = true; newFolderName = 'New folder'; }}
          class="h-[30px] px-2.5 inline-flex items-center gap-1.5 rounded-[6px] bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-[var(--accent-on-solid)] active:scale-[0.97] text-[12.5px] font-medium cursor-pointer transition-all"
        >
          <FolderPlus size={14} />
          <span class="hidden sm:inline">New folder</span>
        </button>
      {/if}

      {#if info?.itemType === 'folder' && !previewItem}
        <div class="inline-flex rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-subtle)] p-0.5">
          <button
            type="button"
            onclick={() => (viewMode = 'list')}
            title="List view"
            class="h-[24px] w-[26px] inline-flex items-center justify-center rounded-[4px] cursor-pointer {viewMode === 'list' ? 'bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-xs' : 'text-[var(--text-secondary)]'}"
          >
            <List size={14} />
          </button>
          <button
            type="button"
            onclick={() => (viewMode = 'grid')}
            title="Grid view"
            class="h-[24px] w-[26px] inline-flex items-center justify-center rounded-[4px] cursor-pointer {viewMode === 'grid' ? 'bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-xs' : 'text-[var(--text-secondary)]'}"
          >
            <LayoutGrid size={14} />
          </button>
        </div>
      {/if}

      {#if info && !previewItem}
        <a
          href={currentPath ? `${apiBase}/download?path=${encodeURIComponent(currentPath)}` : `${apiBase}/download`}
          class="h-[30px] px-3 inline-flex items-center gap-1.5 rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-surface)] hover:bg-[var(--bg-hover)] active:scale-[0.97] text-[12.5px] font-medium text-[var(--text-primary)] transition-all"
        >
          <Download size={14} />
          <span class="hidden sm:inline">{info.itemType === 'folder' ? 'Download ZIP' : 'Download'}</span>
        </a>
      {/if}
    </div>
  </header>

  {#if error}
    <div class="px-6 py-3 bg-red-500/10 text-[var(--danger)] text-[13px] border-b border-red-500/20 flex items-center justify-between">
      <span>{error}</span>
      <button type="button" onclick={() => (error = '')} class="cursor-pointer"><X size={14} /></button>
    </div>
  {/if}

  {#if previewItem}
    <!-- File preview with right properties panel -->
    <div class="flex-1 min-h-0 flex overflow-hidden">
      <div class="flex-1 min-w-0 bg-black relative flex flex-col items-center justify-center overflow-hidden">
        {#if info?.itemType === 'folder'}
          <button
            type="button"
            onclick={() => (previewItem = null)}
            class="absolute top-3 left-4 z-20 h-8 px-2.5 inline-flex items-center gap-1.5 rounded-md bg-white/15 hover:bg-white/25 text-white text-[12.5px] font-medium cursor-pointer"
          >
            <ArrowLeft size={14} />
            <span>Back</span>
          </button>
        {/if}
        {#if isImage(previewItem)}
          <img src={fileUrl(previewItem)} alt={previewItem.name} class="max-w-full max-h-full object-contain" />
        {:else if isVideo(previewItem)}
          <video src={fileUrl(previewItem)} controls class="max-w-full max-h-full"></video>
        {:else}
          <div class="flex flex-col items-center gap-3 text-white/80">
            <FileIcon size={48} strokeWidth={1.25} />
            <span class="text-[14px]">{previewItem.name}</span>
          </div>
        {/if}
      </div>

      <aside class="w-[272px] shrink-0 border-l border-[var(--border-color)] bg-[var(--bg-surface)] p-4 flex flex-col gap-4 select-none">
        <div class="flex items-center gap-2 min-w-0">
          <FileTypeIcon item={previewItem} size={18} {isImage} />
          <span class="text-[13.5px] font-semibold truncate">{previewItem.name}</span>
        </div>
        <a
          href={downloadUrl(previewItem)}
          download={previewItem.name}
          class="w-full h-8 inline-flex items-center justify-center gap-1.5 rounded-[6px] bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-[var(--accent-on-solid)] active:scale-[0.97] text-[12.5px] font-medium transition-all"
        >
          <Download size={14} />
          <span>Download</span>
        </a>
        <div class="flex flex-col gap-2 text-[12px] pt-1 border-t border-[var(--border-subtle)]">
          <div class="flex justify-between">
            <span class="text-[var(--text-secondary)]">Type</span>
            <span>{previewItem.name.split('.').pop()?.toUpperCase() || 'File'}</span>
          </div>
          <div class="flex justify-between">
            <span class="text-[var(--text-secondary)]">Size</span>
            <span class="font-mono tabular-nums">{formatSizeParts(previewItem.size).num} {formatSizeParts(previewItem.size).unit}</span>
          </div>
          {#if previewItem.lastModified}
            <div class="flex justify-between">
              <span class="text-[var(--text-secondary)]">Modified</span>
              <span class="tabular-nums">{formatDate(previewItem.lastModified)}</span>
            </div>
          {/if}
        </div>
      </aside>
    </div>
  {:else if info?.itemType === 'folder'}
    <!-- Folder browser -->
    <div class="flex-1 min-h-0 flex flex-col relative overflow-hidden">
      <!-- Filter & Sort bar -->
      <div class="px-4 sm:px-6 h-[44px] shrink-0 flex items-center gap-2 select-none">
        <div class="relative">
          <button
            type="button"
            onclick={(e) => { e.stopPropagation(); filterMenuOpen = !filterMenuOpen; sortMenuOpen = false; }}
            class="rc-ctrl-hover h-[26px] inline-flex items-center gap-1.5 pl-2.5 pr-2 rounded-md border border-[var(--border-color)] text-[12px] font-medium cursor-pointer"
          >
            <span>{typeFilterLabels[typeFilter]}</span>
            <ChevronDown size={12} />
          </button>
          {#if filterMenuOpen}
            <div onclick={(e) => e.stopPropagation()} class="absolute left-0 top-[30px] w-36 rounded-lg border border-[var(--border-color)] bg-[var(--bg-surface)] shadow-xl p-1 z-40 flex flex-col gap-0.5 text-[12.5px]">
              {#each Object.entries(typeFilterLabels) as [key, label]}
                <button
                  type="button"
                  onclick={() => { typeFilter = key; filterMenuOpen = false; }}
                  class="rc-menu-item flex items-center justify-between px-2.5 py-1.5 rounded-md text-left cursor-pointer"
                >
                  <span>{label}</span>
                  {#if typeFilter === key}<Check size={12} class="text-[var(--accent)]" />{/if}
                </button>
              {/each}
            </div>
          {/if}
        </div>
        <div class="relative">
          <button
            type="button"
            onclick={(e) => { e.stopPropagation(); sortMenuOpen = !sortMenuOpen; filterMenuOpen = false; }}
            class="rc-ctrl-hover h-[26px] inline-flex items-center gap-1.5 pl-2.5 pr-2 rounded-md border border-[var(--border-color)] text-[12px] font-medium cursor-pointer"
          >
            <span>{sortLabels[sortBy]}</span>
            <ChevronDown size={12} />
          </button>
          {#if sortMenuOpen}
            <div onclick={(e) => e.stopPropagation()} class="absolute left-0 top-[30px] w-32 rounded-lg border border-[var(--border-color)] bg-[var(--bg-surface)] shadow-xl p-1 z-40 flex flex-col gap-0.5 text-[12.5px]">
              {#each Object.entries(sortLabels) as [key, label]}
                <button
                  type="button"
                  onclick={() => { sortBy = key; sortMenuOpen = false; }}
                  class="rc-menu-item flex items-center justify-between px-2.5 py-1.5 rounded-md text-left cursor-pointer"
                >
                  <span>{label}</span>
                  {#if sortBy === key}<Check size={12} class="text-[var(--accent)]" />{/if}
                </button>
              {/each}
            </div>
          {/if}
        </div>
        <button
          type="button"
          onclick={() => (sortDir = sortDir === 'asc' ? 'desc' : 'asc')}
          class="rc-ctrl-hover h-[26px] w-[26px] inline-flex items-center justify-center rounded-md border border-[var(--border-color)] cursor-pointer"
          title="Toggle sort direction"
        >
          {#if sortDir === 'asc'}<ArrowUp size={13} />{:else}<ArrowDown size={13} />{/if}
        </button>
      </div>

      {#if creatingFolder}
        <div class="px-4 sm:px-6 pb-2 flex items-center gap-2">
          <input
            type="text"
            bind:value={newFolderName}
            onkeydown={(e) => {
              if (e.key === 'Enter') handleCreateFolder();
              else if (e.key === 'Escape') creatingFolder = false;
            }}
            class="h-8 px-2.5 rounded-[6px] border border-[var(--accent)] bg-[var(--bg-surface)] text-[13px] outline-none select-text"
            placeholder="Folder name"
          />
          <button type="button" onclick={handleCreateFolder} class="h-8 px-3 rounded-[6px] bg-[var(--accent)] text-[var(--accent-on-solid)] text-[12.5px] font-medium cursor-pointer">Create</button>
          <button type="button" onclick={() => (creatingFolder = false)} class="h-8 px-3 rounded-[6px] border border-[var(--border-color)] text-[12.5px] cursor-pointer">Cancel</button>
        </div>
      {/if}

      <div class="flex-1 overflow-y-auto px-4 sm:px-6 pb-20">
        {#if loading}
          <div class="py-12 text-center text-[13px] text-[var(--text-tertiary)]">Loading...</div>
        {:else if displayedItems.length === 0}
          <div class="py-12 text-center text-[13px] text-[var(--text-tertiary)]">This folder is empty.</div>
        {:else if viewMode === 'list'}
          <table class="w-full text-[13px] border-collapse">
            <thead>
              <tr class="text-left text-[12px] text-[var(--text-secondary)] border-b border-[var(--border-subtle)]">
                <th class="w-8 py-2"><input type="checkbox" checked={allChecked} onchange={toggleAll} class="cursor-pointer" /></th>
                <th class="py-2 font-medium">Name</th>
                <th class="py-2 font-medium text-right hidden sm:table-cell w-32">Modified</th>
                <th class="py-2 font-medium text-right w-24">Size</th>
                {#if info.canEdit}<th class="w-20"></th>{/if}
              </tr>
            </thead>
            <tbody class="divide-y divide-[var(--border-subtle)]/60">
              {#each displayedItems as item (item.path)}
                <tr class="hover:bg-[var(--bg-hover)]/70 transition-colors {checkedPaths.has(item.path) ? 'bg-[var(--bg-active)]/50' : ''}">
                  <td class="py-2"><input type="checkbox" checked={checkedPaths.has(item.path)} onchange={() => toggleCheck(item)} class="cursor-pointer" /></td>
                  <td class="py-2">
                    {#if renamingPath === item.path}
                      <input
                        type="text"
                        bind:value={renameValue}
                        onblur={() => handleCommitRename(item)}
                        onkeydown={(e) => {
                          if (e.key === 'Enter') handleCommitRename(item);
                          else if (e.key === 'Escape') renamingPath = '';
                        }}
                        class="h-7 px-2 rounded border border-[var(--accent)] bg-[var(--bg-surface)] text-[13px] outline-none select-text"
                      />
                    {:else}
                      <button
                        type="button"
                        onclick={() => openItem(item)}
                        class="inline-flex items-center gap-2.5 text-left cursor-pointer hover:text-[var(--accent)]"
                      >
                        {#if item.isDir}
                          <Folder size={16} class="text-[var(--accent)] shrink-0" />
                        {:else}
                          <FileTypeIcon {item} size={16} {isImage} />
                        {/if}
                        <span class="truncate">{item.name}</span>
                      </button>
                    {/if}
                  </td>
                  <td class="py-2 text-right text-[12px] text-[var(--text-secondary)] tabular-nums hidden sm:table-cell">{formatDate(item.lastModified)}</td>
                  <td class="py-2 text-right text-[12px] font-mono text-[var(--text-secondary)] tabular-nums">
                    {item.isDir && !item.size ? '—' : `${formatSizeParts(item.size).num} ${formatSizeParts(item.size).unit}`}
                  </td>
                  {#if info.canEdit}
                    <td class="py-2 text-right">
                      <div class="inline-flex items-center gap-1">
                        <button type="button" onclick={() => { renamingPath = item.path; renameValue = item.name; }} title="Rename" class="p-1 rounded hover:bg-[var(--bg-active)] text-[var(--text-secondary)] cursor-pointer"><Pencil size={13} /></button>
                        <button type="button" onclick={() => handleDeletePaths([item.path])} title="Delete" class="p-1 rounded hover:bg-red-500/10 text-[var(--text-secondary)] hover:text-[var(--danger)] cursor-pointer"><Trash2 size={13} /></button>
                      </div>
                    </td>
                  {/if}
                </tr>
              {/each}
            </tbody>
          </table>
        {:else}
          <div class="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 gap-3 pt-2">
            {#each displayedItems as item (item.path)}
              <button
                type="button"
                onclick={() => openItem(item)}
                class="p-3 rounded-lg border border-[var(--border-subtle)] hover:border-[var(--border-color)] hover:bg-[var(--bg-hover)]/60 flex flex-col items-center gap-2 text-center cursor-pointer transition-all"
              >
                {#if item.isDir}
                  <Folder size={36} class="text-[var(--accent)]" />
                {:else}
                  <FileTypeIcon {item} size={36} {isImage} />
                {/if}
                <span class="text-[12.5px] truncate w-full">{item.name}</span>
              </button>
            {/each}
          </div>
        {/if}
      </div>

      <!-- Floating selection pill -->
      {#if checkedPaths.size > 0}
        <div class="pointer-events-none absolute bottom-5 left-1/2 -translate-x-1/2 z-40 px-3">
          <div
            class="pointer-events-auto flex items-center gap-4 py-1.5 px-4 whitespace-nowrap"
            style="background: var(--accent); color: var(--accent-on-solid); border-radius: 9999px; box-shadow: 0 10px 28px -4px color-mix(in srgb, var(--accent) 45%, transparent), 0 4px 10px rgba(0, 0, 0, 0.14);"
          >
            <div class="flex items-center gap-2 shrink-0">
              <button type="button" onclick={() => (checkedPaths = new Set())} class="h-[28px] w-[28px] inline-flex items-center justify-center rounded-[6px] text-white/90 hover:bg-white/20 active:scale-[0.97] cursor-pointer transition-all">
                <X size={15} />
              </button>
              <span class="text-white text-[12.5px] whitespace-nowrap"><strong class="font-semibold">{checkedPaths.size}</strong> selected</span>
            </div>
            <div class="flex items-center gap-1 shrink-0">
              {#if checkedItems.length === 1}
                <a
                  href={downloadUrl(checkedItems[0])}
                  download={checkedItems[0].name}
                  class="h-[28px] px-3 inline-flex items-center gap-1.5 rounded-[6px] bg-white text-[var(--accent)] hover:bg-white/90 active:scale-[0.97] text-[12.5px] font-medium transition-all"
                >
                  <Download size={14} />
                  <span>Download</span>
                </a>
              {/if}
              {#if info.canEdit}
                <button
                  type="button"
                  onclick={() => addToBuffer(checkedItems)}
                  class="h-[28px] px-2.5 inline-flex items-center gap-1.5 rounded-[6px] text-white hover:bg-white/20 active:scale-[0.97] text-[12.5px] font-medium cursor-pointer transition-all"
                >
                  <ClipboardList size={14} />
                  <span>Add to buffer</span>
                </button>
                <button
                  type="button"
                  onclick={() => handleDeletePaths([...checkedPaths])}
                  class="h-[28px] px-2.5 inline-flex items-center gap-1.5 rounded-[6px] text-white hover:bg-red-500/80 active:scale-[0.97] text-[12.5px] font-medium cursor-pointer transition-all"
                >
                  <Trash2 size={14} />
                  <span>Delete</span>
                </button>
              {/if}
            </div>
          </div>
        </div>
      {/if}
    </div>
  {:else if loading}
    <div class="flex-1 flex items-center justify-center text-[13.5px] text-[var(--text-tertiary)]">Loading...</div>
  {/if}
</div>
